//! Spiele in einem Emulator auf dem Rechner starten (Standard: VICE `x64sc`, auch Denise
//! und C64EMUL8R).
//!
//! Breadbin legt eine Kopie des Inhalts in einen eigenen Ordner (auch aus ZIP-Archiven, von
//! Netzlaufwerken und vom USB-Stick eines Ultimate) und ruft den Emulator mit dieser Datei auf.
//! Die Kopie bleibt liegen: Speichert ein Spiel auf seine Diskette, ist der Stand beim nächsten
//! Start noch da. Bei Spielen mit mehreren Disketten bekommt VICE eine Wechselliste
//! (`-flipname`); die nächste Diskette legt man in VICE über „Fliplist“ ein (GTK-Fassung: Alt+N, SDL-Fassung: Menü F12).
//! VICE bekommt außerdem einen Monitor-Port: „Einlegen“ und „Bildschirmfoto“ in Breadbin gehen
//! darüber (siehe `vicemon.rs`).
//! Amiga-Spiele starten in Amiberry, WinUAE, FS-UAE oder vAmiga (siehe `amiga.rs`).

use crate::amiga::{self, Emu};
use crate::db;
use crate::launch::{device_file_name, read_location};
use crate::tr;
use crate::vc20;
use anyhow::{Context, Result, bail};
use rusqlite::Connection;
use serde::Serialize;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

/// Aufruf, wenn nichts anderes eingestellt ist. `{file}` wird durch den Pfad ersetzt.
pub const DEFAULT_ARGS: &str = "-autostart {file}";
/// Vorgabe für Denise: Abbilder als letzte Argumente startet er selbst (`LOAD"*",8,1`, PRG, CRT …).
pub const DENISE_ARGS: &str = "{file}";

/// C64EMUL8R: Diskette ohne Neustart ins offene Fenster geben (dort heißt `-attach` das, anders als in VICE).
const EMUL8R_ATTACH_ARGS: &str = "-attach {file}";

/// Vorgabe-Aufruf für dieses Programm; leer bei Amiga-Emulatoren, dort setzt Breadbin alles je Spiel.
pub fn default_args(emulator: &str) -> &'static str {
    if Emu::detect(emulator).is_some() {
        ""
    } else if is_denise(emulator) {
        DENISE_ARGS
    } else {
        DEFAULT_ARGS
    }
}

/// Was der Emulator starten kann. VICE kennt alle diese Formate selbst (auch P00, T64 und TAP).
fn extension(format: &str) -> Option<&'static str> {
    Some(match format {
        "PRG" => "prg",
        "P00" => "p00",
        "T64" => "t64",
        "TAP" => "tap",
        "CRT" => "crt",
        "D64" => "d64",
        "D71" => "d71",
        "D81" => "d81",
        "G64" => "g64",
        "ADF" => "adf",
        _ => return None,
    })
}

#[derive(Serialize, Debug, Clone)]
pub struct EmuResult {
    pub message: String,
    /// Datei, die der Emulator bekommen hat.
    pub file: String,
}

/// Kennung der Plattform mit eigenen Emulatoren.
const AMIGA: &str = "amiga";
/// Einstellung: Ordner mit Kickstart-ROMs (leer = der Emulator nimmt seine eigenen). Bleibt auf diesem Rechner.
pub const KICKSTART_DIR: &str = "kickstart_dir";

/// Höchstzahl eingestellter Emulatoren.
pub const MAX_EMULATORS: usize = 8;

/// Ein eingestellter Emulator: Programm und Aufrufzeile (leer = Vorgabe des Programms).
#[derive(Serialize, serde::Deserialize, Debug, Clone, PartialEq, Default)]
pub struct Emulator {
    pub path: String,
    #[serde(default)]
    pub args: String,
}

/// Schlüssel in den Einstellungen: Nr. 1 unter den alten Namen (ältere Fassungen finden ihn so
/// weiter), die übrigen als `emulator_path_2`, `emulator_args_2` …
fn keys(i: usize) -> (String, String) {
    if i == 0 {
        ("emulator_path".into(), "emulator_args".into())
    } else {
        (
            format!("emulator_path_{}", i + 1),
            format!("emulator_args_{}", i + 1),
        )
    }
}

/// Alle eingestellten Emulatoren in ihrer Reihenfolge (ohne leere).
pub fn list(conn: &Connection) -> Vec<Emulator> {
    let get = |k: &str| db::get_setting(conn, k).ok().flatten().unwrap_or_default();
    (0..MAX_EMULATORS)
        .map(|i| {
            let (p, a) = keys(i);
            Emulator {
                path: get(&p).trim().to_string(),
                args: get(&a),
            }
        })
        .filter(|e| !e.path.is_empty())
        .collect()
}

/// Speichert die Liste (leere Einträge fallen weg, höchstens `MAX_EMULATORS`). Die VICE-Vorgabe
/// wird nicht gespeichert, damit spätere Fassungen ihre eigene nehmen.
pub fn save_list(conn: &Connection, emulators: &[Emulator]) -> Result<()> {
    let list: Vec<&Emulator> = emulators
        .iter()
        .filter(|e| !e.path.trim().is_empty())
        .take(MAX_EMULATORS)
        .collect();
    for i in 0..MAX_EMULATORS {
        let (p, a) = keys(i);
        let (path, args) = match list.get(i) {
            Some(e) => {
                let args = e.args.trim();
                let args = if args == DEFAULT_ARGS || args == default_args(&e.path) {
                    ""
                } else {
                    args
                };
                (e.path.trim(), args)
            }
            None => ("", ""),
        };
        if i == 0 || !path.is_empty() {
            db::set_setting(conn, &p, path)?;
            db::set_setting(conn, &a, args)?;
        } else {
            conn.execute("DELETE FROM settings WHERE key IN (?, ?)", [&p, &a])?;
        }
    }
    Ok(())
}

/// Anzeigename eines Emulators: Programmname ohne Endung, z. B. „x64sc“, „denise“.
pub fn display_name(path: &str) -> String {
    if is_emul8r(path) {
        // AppImages tragen Fassung und Architektur im Namen.
        return "C64EMUL8R".into();
    }
    let name = path
        .trim_end_matches(['/', '\\'])
        .rsplit(['/', '\\'])
        .next()
        .unwrap_or_default();
    name.strip_suffix(".app")
        .or_else(|| name.strip_suffix(".exe"))
        .unwrap_or(name)
        .to_string()
}

/// Emulatorfamilie für die Optionen je Spiel: „vice“, „denise“, „c64emul8r“ oder der Programmname.
pub fn family(path: &str) -> String {
    if let Some(e) = Emu::detect(path) {
        e.family().into()
    } else if is_vice(path) {
        "vice".into()
    } else if is_emul8r(path) {
        EMUL8R.into()
    } else {
        program_stem(path)
    }
}

/// Dateiname ohne Endung (.exe, .app), klein geschrieben; Windows-Pfade auch unter Unix.
fn program_stem(path: &str) -> String {
    let name = path
        .trim_end_matches(['/', '\\'])
        .rsplit(['/', '\\'])
        .next()
        .unwrap_or_default()
        .to_ascii_lowercase();
    name.trim_end_matches(".exe")
        .trim_end_matches(".app")
        .to_string()
}

/// Sieht nach, ob der Pfad nach Denise aussieht (deniseemu.sourceforge.io).
pub fn is_denise(path: &str) -> bool {
    program_stem(path) == "denise"
}

/// Familienname von C64EMUL8R.
pub const EMUL8R: &str = "c64emul8r";

/// Sieht nach, ob der Pfad nach C64EMUL8R aussieht (polytricity.itch.io/c64emul8r), auch als AppImage mit
/// Fassung im Namen („C64EMUL8R-0.4.44-linux-x86_64.AppImage“). Das Installationsprogramm zählt nicht.
pub fn is_emul8r(path: &str) -> bool {
    let stem = program_stem(path);
    stem.starts_with(EMUL8R) && !stem.contains("setup")
}

/// Formate, die dieser Emulator nicht kennt: C64EMUL8R hat nur ein 1541-Laufwerk und überginge D71 und
/// D81 wortlos.
fn check_format(emulator: &str, format: &str) -> Result<()> {
    if is_emul8r(emulator) && matches!(format, "D71" | "D81") {
        bail!(tr!(
            "C64EMUL8R kennt nur 1541-Disketten (D64, G64) – {format} bitte mit VICE starten.",
            "C64EMUL8R only supports 1541 disks (D64, G64) – please use VICE for {format}."
        ));
    }
    Ok(())
}

/// Sieht nach, ob der Pfad nach VICE aussieht (dann gibt es die Wechselliste für mehrere Disketten).
pub fn is_vice(path: &str) -> bool {
    let stem = program_stem(path);
    // Snap: „vice-jz.x64sc“; Flatpak: „net.sf.VICE“
    let stem = stem.rsplit('.').next().unwrap_or_default();
    stem == "vice" || db::PLATFORMS.iter().any(|p| p.vice.contains(&stem))
}

/// Rechner (Kennungen aus [`db::PLATFORMS`]), deren Spiele dieser Emulator starten kann. VICE bringt für jeden ein
/// eigenes Programm mit; Amiga-Emulatoren können nur den Amiga, alle anderen nur den C64.
pub fn platforms(path: &str) -> Vec<&'static str> {
    if Emu::detect(path).is_some() {
        return vec![AMIGA];
    }
    let vice = is_vice(path);
    db::PLATFORMS
        .iter()
        .filter(|p| p.id == db::DEFAULT_PLATFORM || vice && !p.vice.is_empty())
        .map(|p| p.id)
        .collect()
}

/// Das VICE-Programm für `platform` zum eingestellten Emulator: passt er schon, er selbst, sonst das Schwesterprogramm
/// im selben Ordner (`…/x64sc.app` → `…/xplus4.app`, `x64sc.exe` → `xplus4.exe`, Snap `vice-jz.x64sc` →
/// `vice-jz.xplus4`). Einen reinen C64-Emulator meldet es klar als unpassend.
fn program_for(emulator: &str, platform: &db::Platform) -> Result<String> {
    let c64 = platform.id == db::DEFAULT_PLATFORM;
    match (Emu::detect(emulator), platform.id == AMIGA) {
        (Some(_), true) => return Ok(emulator.to_string()),
        (Some(_), false) => bail!(tr!(
            "{} startet nur Amiga-Spiele. Für {} bitte VICE in den Einstellungen eintragen und damit starten.",
            "{} only runs Amiga games. For {}, please add VICE in Settings and launch with it.",
            display_name(emulator),
            platform.name
        )),
        (None, true) => bail!(tr!(
            "{} startet keine Amiga-Spiele. Bitte Amiberry, WinUAE, FS-UAE oder vAmiga in den Einstellungen eintragen und damit starten.",
            "{} does not run Amiga games. Please add Amiberry, WinUAE, FS-UAE or vAmiga in Settings and launch with it.",
            display_name(emulator)
        )),
        (None, false) => {}
    }
    if !is_vice(emulator) {
        if c64 {
            return Ok(emulator.to_string());
        }
        bail!(tr!(
            "{} startet nur C64-Spiele. Für {} bitte VICE in den Einstellungen eintragen und damit starten.",
            "{} only runs C64 games. For {}, please add VICE in Settings and launch with it.",
            display_name(emulator),
            platform.name
        ));
    }
    let stem = program_stem(emulator);
    let stem = stem.rsplit('.').next().unwrap_or_default();
    if platform.vice.contains(&stem) || (c64 && stem == "vice") {
        return Ok(emulator.to_string());
    }
    let wanted = platform.vice[0];
    let trimmed = emulator.trim_end_matches(['/', '\\']);
    let cut = trimmed.rfind(['/', '\\']).map_or(0, |i| i + 1);
    let (dir, name) = trimmed.split_at(cut);
    let sibling = name
        .to_ascii_lowercase()
        .find(stem)
        .map(|i| format!("{dir}{}{wanted}{}", &name[..i], &name[i + stem.len()..]))
        .filter(|p| stem != "vice" && Path::new(p).exists());
    sibling.with_context(|| {
        tr!(
            "Für {} braucht es {wanted} aus VICE. Neben {emulator} liegt es nicht – bitte {wanted} in den Einstellungen als Emulator eintragen.",
            "{} needs {wanted} from VICE. It is not next to {emulator} – please add {wanted} as an emulator in Settings.",
            platform.name
        )
    })
}

/// VICE-Option für das Modell eines Spiels (ohne Angabe die Vorgabe der Plattform); leer beim C64.
fn model_args(platform: &db::Platform, model: &str) -> Vec<String> {
    let model = match db::normalize_model(platform.id, model) {
        "" => platform.models.first().map_or("", |m| m.0),
        m => m,
    };
    if model.is_empty() {
        Vec::new()
    } else {
        vec!["-model".into(), model.into()]
    }
}

/// Übliche Orte, an denen VICE liegt – nur was es auf diesem Rechner wirklich gibt.
///
/// Durchsucht den Suchpfad, die üblichen Programmordner und – weil es VICE für Windows nur als
/// ZIP gibt – auch Benutzerordner (Downloads, Desktop …) und die Wurzel aller Festplatten und
/// Wechseldatenträger nach Ordnern mit „vice“ im Namen (eine Ebene, dazu Ordner wie
/// „Emulatoren“ oder „C64“ eine Ebene tiefer).
pub fn find_emulators() -> Vec<String> {
    let home =
        std::env::var_os(if cfg!(windows) { "USERPROFILE" } else { "HOME" }).map(PathBuf::from);
    search(home.as_deref())
}

fn search(home: Option<&Path>) -> Vec<String> {
    let mut found: Vec<PathBuf> = Vec::new();
    let mut add = |p: PathBuf| {
        if (p.is_file() || (cfg!(target_os = "macos") && p.is_dir())) && !found.contains(&p) {
            found.push(p);
        }
    };
    let exe = if cfg!(windows) { "x64sc.exe" } else { "x64sc" };

    // Suchpfad (Linux-Pakete, Homebrew, Windows mit PATH-Eintrag)
    if let Some(path) = std::env::var_os("PATH") {
        for dir in std::env::split_paths(&path) {
            add(dir.join(exe));
        }
    }
    let mut roots: Vec<PathBuf> = Vec::new();
    if cfg!(target_os = "macos") {
        roots.push("/Applications".into());
        add("/opt/homebrew/bin/x64sc".into());
        add("/usr/local/bin/x64sc".into());
    } else if cfg!(windows) {
        for var in ["ProgramFiles", "ProgramFiles(x86)"] {
            if let Some(v) = std::env::var_os(var) {
                roots.push(v.into());
            }
        }
        if let Some(v) = std::env::var_os("LOCALAPPDATA") {
            roots.push(Path::new(&v).join("Programs"));
        }
        roots.extend(drive_roots());
    } else {
        add("/usr/bin/x64sc".into());
        add("/usr/local/bin/x64sc".into());
        add("/var/lib/flatpak/exports/bin/net.sf.VICE".into());
        roots.push("/opt".into());
        // Snap: Befehle heißen dort „<paket>.x64sc“
        if let Ok(entries) = std::fs::read_dir("/snap/bin") {
            for e in entries.flatten() {
                if e.file_name().to_string_lossy().ends_with("x64sc") {
                    add(e.path());
                }
            }
        }
    }
    if let Some(home) = home {
        if cfg!(target_os = "linux") {
            add(home.join(".local/share/flatpak/exports/bin/net.sf.VICE"));
            add(home.join(".local/bin/x64sc"));
        }
        roots.push(home.to_path_buf());
        for sub in [
            "Applications",
            "Downloads",
            "Desktop",
            "Documents",
            "Programme",
            "Programs",
        ] {
            roots.push(home.join(sub));
        }
        if cfg!(windows) {
            // Desktop und Dokumente liegen oft in OneDrive
            roots.push(home.join("OneDrive"));
            roots.push(home.join("OneDrive").join("Desktop"));
            roots.push(home.join("OneDrive").join("Documents"));
        }
    }

    // Ordner wie „vice-arm64-sdl2-3.9“, „GTK3VICE-3.9-win64“, „WinVICE-3.1-x64“; dazu Sammelordner
    // wie „C:\Emulatoren“ eine Ebene tiefer und doppelt verschachtelte ZIP-Ordner.
    let mut vice_dirs: Vec<PathBuf> = Vec::new();
    for root in &roots {
        for d in subdirs(root) {
            let name = lower_name(&d);
            if name.contains("vice") {
                vice_dirs.push(d);
            } else if ["emu", "c64", "commodore", "retro"]
                .iter()
                .any(|k| name.contains(k))
            {
                vice_dirs.extend(
                    subdirs(&d)
                        .into_iter()
                        .filter(|s| lower_name(s).contains("vice")),
                );
            }
        }
    }
    let nested: Vec<PathBuf> = vice_dirs
        .iter()
        .flat_map(|d| {
            subdirs(d)
                .into_iter()
                .filter(|s| lower_name(s).contains("vice"))
        })
        .collect();
    vice_dirs.extend(nested);
    // Denise: „Denise.app“ direkt im Programmordner, sonst Ordner mit „denise“ im Namen
    let denise_exe = if cfg!(windows) {
        "Denise.exe"
    } else {
        "denise"
    };
    if let Some(path) = std::env::var_os("PATH") {
        for dir in std::env::split_paths(&path) {
            add(dir.join(denise_exe));
        }
    }
    let mut denise_dirs: Vec<PathBuf> = Vec::new();
    for root in &roots {
        if cfg!(target_os = "macos") {
            add(root.join("Denise.app"));
            add(root.join("denise.app"));
        }
        for d in subdirs(root) {
            let name = lower_name(&d);
            if name.contains("denise") {
                denise_dirs.push(d);
            } else if ["emu", "c64", "commodore", "retro"]
                .iter()
                .any(|k| name.contains(k))
            {
                denise_dirs.extend(
                    subdirs(&d)
                        .into_iter()
                        .filter(|s| lower_name(s).contains("denise")),
                );
            }
        }
    }
    vice_dirs.sort();
    vice_dirs.dedup();
    vice_dirs.reverse(); // neueste Fassung zuerst
    for d in vice_dirs {
        if cfg!(target_os = "macos") {
            add(d.join("x64sc.app"));
        }
        add(d.join("bin").join(exe));
        add(d.join(exe));
    }
    denise_dirs.sort();
    denise_dirs.dedup();
    for d in denise_dirs {
        if cfg!(target_os = "macos") {
            add(d.join("Denise.app"));
            add(d.join("denise.app"));
        }
        add(d.join(denise_exe));
    }
    for p in emul8r_paths(&roots, home) {
        add(p);
    }
    for p in amiga_paths(&roots) {
        add(p);
    }
    found
        .into_iter()
        .map(|p| p.to_string_lossy().into_owned())
        .collect()
}

/// Mögliche Orte der Amiga-Emulatoren: Suchpfad, Programmordner und Ordner mit dem Namen des Emulators.
fn amiga_paths(roots: &[PathBuf]) -> Vec<PathBuf> {
    let programs: &[&str] = if cfg!(windows) {
        &["Amiberry.exe", "winuae64.exe", "winuae.exe", "fs-uae.exe"]
    } else {
        &["amiberry", "fs-uae"]
    };
    let mut out = Vec::new();
    let mut dirs: Vec<PathBuf> = std::env::var_os("PATH")
        .map(|p| std::env::split_paths(&p).collect())
        .unwrap_or_default();
    if cfg!(target_os = "macos") {
        for app in ["Amiberry.app", "FS-UAE.app", "vAmiga.app"] {
            out.extend(roots.iter().map(|r| r.join(app)));
        }
        dirs.push("/opt/homebrew/bin".into());
    } else if cfg!(target_os = "linux") {
        dirs.push("/usr/bin".into());
        dirs.push("/usr/local/bin".into());
    }
    for root in roots {
        dirs.extend(subdirs(root).into_iter().filter(|d| {
            let n = lower_name(d);
            ["amiberry", "winuae", "fs-uae"]
                .iter()
                .any(|k| n.contains(k))
        }));
    }
    for d in dirs {
        out.extend(programs.iter().map(|p| d.join(p)));
    }
    out
}

/// Mögliche Orte von C64EMUL8R: der Pfad, den es beim Start selbst für andere Programme hinterlegt
/// (`install-path.txt`), der Suchpfad, Programmordner und – unter Linux – AppImages in Benutzerordnern.
fn emul8r_paths(roots: &[PathBuf], home: Option<&Path>) -> Vec<PathBuf> {
    let mut out = Vec::new();
    let data = if cfg!(windows) {
        std::env::var_os("APPDATA").map(PathBuf::from)
    } else if cfg!(target_os = "macos") {
        home.map(|h| h.join("Library/Application Support"))
    } else {
        home.map(|h| h.join(".config"))
    };
    if let Some(text) =
        data.and_then(|d| std::fs::read_to_string(d.join(EMUL8R).join("install-path.txt")).ok())
    {
        let p = PathBuf::from(text.trim());
        // macOS: das Programm im Paket → das Paket selbst (Start über `open`)
        let app = p
            .ancestors()
            .find(|a| a.extension().is_some_and(|e| e == "app"));
        let p = app.map(Path::to_path_buf).unwrap_or(p);
        if is_emul8r(&p.to_string_lossy()) {
            out.push(p);
        }
    }
    let names: &[&str] = if cfg!(windows) {
        &["C64EMUL8R.exe"]
    } else {
        &["c64emul8r", "C64EMUL8R"]
    };
    let mut dirs: Vec<PathBuf> = std::env::var_os("PATH")
        .map(|p| std::env::split_paths(&p).collect())
        .unwrap_or_default();
    if let Some(v) = std::env::var_os("LOCALAPPDATA").filter(|_| cfg!(windows)) {
        dirs.push(Path::new(&v).join("C64EMUL8R")); // Installationsprogramm
    }
    for root in roots {
        if cfg!(target_os = "macos") {
            out.push(root.join("C64EMUL8R.app"));
        }
        for d in subdirs(root) {
            let name = lower_name(&d);
            if name.contains("emul8r") {
                dirs.push(d);
            } else if ["emu", "c64", "commodore", "retro"]
                .iter()
                .any(|k| name.contains(k))
            {
                dirs.extend(
                    subdirs(&d)
                        .into_iter()
                        .filter(|s| lower_name(s).contains("emul8r")),
                );
            }
        }
        if cfg!(target_os = "linux") {
            let mut images: Vec<PathBuf> = std::fs::read_dir(root)
                .into_iter()
                .flatten()
                .flatten()
                .map(|e| e.path())
                .filter(|p| lower_name(p).ends_with(".appimage") && is_emul8r(&p.to_string_lossy()))
                .collect();
            images.sort();
            images.reverse(); // neueste Fassung zuerst
            out.extend(images);
        }
    }
    for d in dirs {
        if cfg!(target_os = "macos") {
            out.push(d.join("C64EMUL8R.app"));
        }
        // Ein Name genügt: Dateisysteme ohne Groß-/Kleinschreibung fänden sonst beide.
        out.extend(names.iter().map(|n| d.join(n)).find(|p| p.is_file()));
    }
    out
}

/// Unterordner (ohne versteckte); Fehler zählen als leer.
fn subdirs(dir: &Path) -> Vec<PathBuf> {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return Vec::new();
    };
    entries
        .flatten()
        .filter(|e| e.file_type().map(|t| t.is_dir()).unwrap_or(false))
        .filter(|e| !e.file_name().to_string_lossy().starts_with('.'))
        .map(|e| e.path())
        .collect()
}

fn lower_name(p: &Path) -> String {
    p.file_name()
        .map(|n| n.to_string_lossy().to_ascii_lowercase())
        .unwrap_or_default()
}

/// Wurzeln aller Festplatten und Wechseldatenträger (C:\, D:\ …), ohne Netz- und CD-Laufwerke,
/// damit getrennte Netzlaufwerke die Suche nicht aufhalten.
#[cfg(windows)]
fn drive_roots() -> Vec<PathBuf> {
    use windows_sys::Win32::Storage::FileSystem::{GetDriveTypeW, GetLogicalDrives};
    use windows_sys::Win32::System::Diagnostics::Debug::SetThreadErrorMode;
    const DRIVE_REMOVABLE: u32 = 2;
    const DRIVE_FIXED: u32 = 3;
    // Keine Meldung „Kein Datenträger im Laufwerk“ bei leeren Kartenlesern
    const SEM_FAILCRITICALERRORS: u32 = 0x0001;
    const SEM_NOOPENFILEERRORBOX: u32 = 0x8000;
    let mut old = 0u32;
    // SAFETY: einfache Win32-Aufrufe ohne Zeiger außer dem eigenen Puffer bzw. `old`.
    unsafe {
        SetThreadErrorMode(SEM_FAILCRITICALERRORS | SEM_NOOPENFILEERRORBOX, &mut old);
    }
    let mask = unsafe { GetLogicalDrives() };
    let mut out = Vec::new();
    for i in 0..26u32 {
        if mask & (1 << i) == 0 {
            continue;
        }
        let root = format!("{}:\\", (b'A' + i as u8) as char);
        let wide: Vec<u16> = root.encode_utf16().chain(std::iter::once(0)).collect();
        let kind = unsafe { GetDriveTypeW(wide.as_ptr()) };
        if kind == DRIVE_FIXED || kind == DRIVE_REMOVABLE {
            out.push(PathBuf::from(root));
        }
    }
    unsafe {
        SetThreadErrorMode(old, std::ptr::null_mut());
    }
    out
}

#[cfg(not(windows))]
fn drive_roots() -> Vec<PathBuf> {
    Vec::new()
}

/// Zerlegt die Aufrufzeile in Teile; `"…"` hält Leerzeichen zusammen.
fn split_args(s: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut cur = String::new();
    let mut quoted = false;
    let mut any = false;
    for c in s.chars() {
        match c {
            '"' => {
                quoted = !quoted;
                any = true;
            }
            c if c.is_whitespace() && !quoted => {
                if any {
                    out.push(std::mem::take(&mut cur));
                    any = false;
                }
            }
            c => {
                cur.push(c);
                any = true;
            }
        }
    }
    if any {
        out.push(cur);
    }
    out
}

/// Programm und Argumente für den Aufruf. Unter macOS wird eine `.app` über `open` gestartet.
pub fn command_line(
    emulator: &str,
    args: &str,
    file: &Path,
    fliplist: Option<&Path>,
) -> (String, Vec<String>) {
    command_line_with(emulator, args, "", file, fliplist)
}

/// Wie `command_line`, mit zusätzlichen Optionen dieses Spiels (`extra`, z. B. „-ntsc -reu“). Sie
/// stehen vor den allgemeinen Optionen und damit vor der Datei, wie VICE es verlangt.
pub fn command_line_with(
    emulator: &str,
    args: &str,
    extra: &str,
    file: &Path,
    fliplist: Option<&Path>,
) -> (String, Vec<String>) {
    command_line_full(emulator, args, extra, &[], file, fliplist)
}

/// Wie `command_line_with`, dazu fertige Argumente `pre` (z. B. das REU-Abbild), die unverändert
/// vor den Optionen des Spiels stehen – Pfade darin dürfen Leerzeichen enthalten.
pub fn command_line_full(
    emulator: &str,
    args: &str,
    extra: &str,
    pre: &[String],
    file: &Path,
    fliplist: Option<&Path>,
) -> (String, Vec<String>) {
    let file_s = file.to_string_lossy();
    // Leer oder die VICE-Vorgabe: Vorgabe des eingestellten Programms (Denise kennt „-autostart“ nicht).
    let template = if args.trim().is_empty() || args.trim() == DEFAULT_ARGS {
        default_args(emulator)
    } else {
        args
    };
    let mut parts = split_args(template);
    if !parts.iter().any(|p| p.contains("{file}")) {
        parts.push("{file}".into());
    }
    let mut list: Vec<String> = Vec::new();
    if let Some(f) = fliplist.filter(|_| is_vice(emulator)) {
        list.push("-flipname".into());
        list.push(f.to_string_lossy().into_owned());
    }
    list.extend(pre.iter().cloned());
    list.extend(
        split_args(extra)
            .into_iter()
            .filter(|p| !p.contains("{file}")),
    );
    list.extend(parts.into_iter().map(|p| p.replace("{file}", &file_s)));

    program_line(emulator, list)
}

/// Programm und fertige Argumente; unter macOS für eine `.app` über `open`.
fn program_line(emulator: &str, list: Vec<String>) -> (String, Vec<String>) {
    let emulator = emulator.trim();
    if cfg!(target_os = "macos") && emulator.trim_end_matches('/').ends_with(".app") {
        let mut v = vec![
            "-n".to_string(),
            "-a".to_string(),
            emulator.to_string(),
            "--args".to_string(),
        ];
        v.extend(list);
        ("open".into(), v)
    } else {
        (emulator.to_string(), list)
    }
}

/// Legt einen Inhalt im Emulator-Ordner ab (vorhandene Kopie bleibt – sie kann Spielstände enthalten).
fn place(
    conn: &Connection,
    sha1: &str,
    dir: &Path,
    password_for: &dyn Fn(&str) -> String,
) -> Result<PathBuf> {
    let d = db::details(conn, sha1)?;
    let format = d.row.format.as_str();
    let Some(ext) = extension(format) else {
        bail!(tr!(
            "Format {format} kann der Emulator nicht starten.",
            "The emulator cannot start format {format}."
        ));
    };
    let mut name = device_file_name(&d.row.title, sha1, ext);
    if format == "ADF" {
        name = amiga::safe_name(&name);
    }
    let path = dir.join(name);
    if path.exists() {
        return Ok(path);
    }
    // Erst lokale Fundorte, dann Netz und Gerät
    let mut locs: Vec<&db::Location> = d.locations.iter().collect();
    locs.sort_by_key(|l| l.source_kind != "local");
    let mut last_err = None;
    for loc in locs {
        match read_location(loc, password_for) {
            Ok(mut data) => {
                if format == "ADF" && amiga::is_gzip(&data) {
                    data = amiga::unpack_adz(&data)?;
                }
                std::fs::create_dir_all(dir)?;
                let tmp = path.with_extension("tmp");
                std::fs::write(&tmp, &data)?;
                std::fs::rename(&tmp, &path)?;
                return Ok(path);
            }
            Err(e) => last_err = Some(e),
        }
    }
    Err(last_err.unwrap_or_else(|| {
        anyhow::anyhow!(tr!(
            "Für diesen Eintrag ist kein Speicherort bekannt",
            "No storage location is known for this entry"
        ))
    }))
}

/// Legt `sha1` in Laufwerk 8 ein (Kopie im Emulator-Ordner wie beim Start): bei VICE im zuletzt
/// gestarteten Fenster über den Monitor, bei C64EMUL8R durch einen zweiten Aufruf – der gibt die
/// Diskette an das offene Fenster weiter (läuft keines, öffnet er eines).
pub fn insert(
    conn: &Connection,
    sha1: &str,
    emulator: &str,
    dir: &Path,
    password_for: &dyn Fn(&str) -> String,
) -> Result<String> {
    let format = db::details(conn, sha1)?.row.format;
    // Meldet einen Emulator, der dieses Spiel gar nicht starten könnte.
    program_for(emulator, db::platform_of(conn, sha1)?)?;
    if format == "ADF" {
        bail!(tr!(
            "Bei Amiga-Emulatoren wechselt man die Diskette im Emulator selbst.",
            "With Amiga emulators, disks are changed in the emulator itself."
        ));
    }
    if !matches!(format.as_str(), "D64" | "D71" | "D81" | "G64") {
        bail!(tr!(
            "Einlegen geht nur mit Disketten.",
            "Only disks can be inserted."
        ));
    }
    check_format(emulator, &format)?;
    // „Einlegen“ geht an das zuletzt gestartete VICE; läuft dort ein anderer Rechner, wäre die Diskette fehl am Platz.
    let platform = db::platform_of(conn, sha1)?;
    if is_vice(emulator)
        && let Some(running) = crate::vicemon::session_platform()
        && running != platform.id
    {
        bail!(tr!(
            "Das zuletzt gestartete VICE läuft als {}, diese Diskette ist für {}.",
            "The VICE started last is running as {}, but this disk is for {}.",
            db::platform(running).name,
            platform.name
        ));
    }
    let file = place(conn, sha1, dir, password_for)?;
    if is_emul8r(emulator) {
        let (program, argv) = command_line(emulator, EMUL8R_ATTACH_ARGS, &file, None);
        spawn(&program, &argv, dir)?;
        return Ok(tr!(
            "An C64EMUL8R übergeben (Laufwerk 8).",
            "Handed to C64EMUL8R (drive 8)."
        ));
    }
    let short = format!("{}.{}", &sha1[..sha1.len().min(12)], format.to_lowercase());
    crate::vicemon::attach(&file, &short)?;
    Ok(tr!(
        "In VICE eingelegt (Laufwerk 8).",
        "Inserted in VICE (drive 8)."
    ))
}

/// Startet das Programm, ohne darauf zu warten.
fn spawn(program: &str, argv: &[String], dir: &Path) -> Result<()> {
    let mut child = Command::new(program)
        .args(argv)
        .current_dir(dir)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .with_context(|| {
            tr!(
                "Emulator lässt sich nicht starten: {program}",
                "Cannot start the emulator: {program}"
            )
        })?;
    // Nicht warten, aber den Prozess später einsammeln (sonst bleibt unter Unix ein Zombie).
    std::thread::spawn(move || {
        let _ = child.wait();
    });
    Ok(())
}

/// Aufruf für ein VC20-Spiel: Speicherstufe und bei rohen Modulen alle Teile.
struct Vc20Start {
    memory: vc20::Memory,
    /// Argumente vor den Optionen des Nutzers.
    pre: Vec<String>,
    /// Modulteile stehen schon in `pre`, `-autostart` entfällt.
    module: bool,
    /// Statt der Kopie zu starten: aufbereitetes PRG oder Diskette mit allen Teilen, siehe [`vc20::prepare`].
    file: Option<PathBuf>,
}

fn vc20_start(
    conn: &Connection,
    d: &db::Details,
    file: &Path,
    dir: &Path,
    password_for: &dyn Fn(&str) -> String,
) -> Result<Vc20Start> {
    let format = d.row.format.as_str();
    let data = std::fs::read(file)?;
    let memory = vc20::start_memory(d, &data);
    let read = |sha1: &str| Ok(std::fs::read(place(conn, sha1, dir, password_for)?)?);
    let Some(vc20::Module { parts, sys }) = vc20::module(conn, d, &data, &read)? else {
        let load =
            (format == "PRG" && data.len() > 2).then(|| u16::from_le_bytes([data[0], data[1]]));
        let (ext, bytes) = match vc20::prepare(d, &data, password_for) {
            Some(vc20::Prepared::Prg(b)) => ("start.prg", Some(b)),
            Some(vc20::Prepared::Disk(b)) => ("start.d64", Some(b)),
            None => ("", None),
        };
        let prepared = match bytes {
            Some(b) => {
                let p = file.with_extension(ext);
                std::fs::write(&p, b)?;
                Some(p)
            }
            None => None,
        };
        return Ok(Vc20Start {
            file: prepared,
            memory,
            pre: vc20::xvic_args(memory, vc20::Start::Autostart { load }),
            module: false,
        });
    };
    let mut files = Vec::new();
    for (b, bytes) in &parts {
        let p = file.with_extension(format!("{:04x}.prg", b.address()));
        std::fs::write(&p, bytes)?;
        files.push((*b, p));
    }
    let parts: Vec<(vc20::Block, &Path)> = files.iter().map(|(b, p)| (*b, p.as_path())).collect();
    Ok(Vc20Start {
        memory,
        pre: vc20::xvic_args(memory, vc20::Start::Module { parts: &parts, sys }),
        module: true,
        file: None,
    })
}

/// Aufrufzeile des Nutzers ohne die Startdatei (`-autostart {file}`), für Module.
fn args_without_file(args: &str) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for a in split_args(args) {
        if a.contains("{file}") {
            if out.last().is_some_and(|l| l.starts_with('-')) {
                out.pop();
            }
        } else {
            out.push(a);
        }
    }
    out
}

/// Modell für ein Amiga-Spiel: Angabe am Spiel, sonst was der Dateiname nahelegt („AGA“), sonst A500.
fn amiga_model(row: &db::GameRow, locations: &[db::Location]) -> &'static str {
    match db::normalize_model(AMIGA, &row.model) {
        "" => locations
            .iter()
            .find_map(|l| {
                let name = if l.member.is_empty() {
                    &l.path
                } else {
                    &l.member
                };
                amiga::model_from_name(name.rsplit(['/', '\\']).next().unwrap_or_default())
            })
            .unwrap_or(amiga::DEFAULT_MODEL),
        m => m,
    }
}

/// Programm und Argumente für einen Amiga-Emulator; eigene Optionen stehen hinter denen von Breadbin.
fn amiga_command(
    emu: Emu,
    emulator: &str,
    mut list: Vec<String>,
    own: &str,
) -> (String, Vec<String>) {
    let app = cfg!(target_os = "macos") && emulator.trim_end_matches('/').ends_with(".app");
    if app && emu == Emu::VAmiga {
        // Nimmt Dateien nur als Dokument an, nicht als Argument.
        list.splice(0..0, ["-a".to_string(), emulator.to_string()]);
        return ("open".into(), list);
    }
    list.extend(
        split_args(own)
            .into_iter()
            .filter(|p| !p.contains("{file}")),
    );
    if app {
        list.splice(0..0, ["-n", "-a", emulator, "--args"].map(str::to_string));
        ("open".into(), list)
    } else {
        (emulator.to_string(), list)
    }
}

#[allow(clippy::too_many_arguments)]
fn start_amiga(
    conn: &Connection,
    sha1: &str,
    disks: &[String],
    emu: Emu,
    emulator: &str,
    args: &str,
    dir: &Path,
    password_for: &dyn Fn(&str) -> String,
) -> Result<EmuResult> {
    let d = db::details(conn, sha1)?;
    let model = amiga_model(&d.row, &d.locations);
    let kick_dir = db::get_setting(conn, KICKSTART_DIR)?.unwrap_or_default();
    let kick = match kick_dir.trim() {
        k if k.is_empty() || emu == Emu::VAmiga => None,
        k => Some(amiga::find_kickstart(Path::new(k), model)?),
    };
    let mut files = vec![place(conn, sha1, dir, password_for)?];
    if let Some(pos) = disks.iter().position(|s| s == sha1) {
        // Ab der gestarteten Diskette, die davor kommen ans Ende.
        for s in disks[pos + 1..].iter().chain(&disks[..pos]) {
            let p = place(conn, s, dir, password_for)?;
            if !files.contains(&p) {
                files.push(p);
            }
        }
    }
    // Die VICE-Vorgabe steht noch bei Einträgen, die ohne eigene Aufrufzeile gespeichert wurden.
    let args = if args.trim() == DEFAULT_ARGS {
        ""
    } else {
        args
    };
    let extra = db::emu_options_of(conn, &[sha1.to_string()], emu.family()).unwrap_or_default();
    let (program, argv) = amiga_command(
        emu,
        emulator,
        emu.args(model, kick.as_deref(), &files),
        &format!("{args} {extra}"),
    );
    spawn(&program, &argv, dir)?;
    let name = display_name(emulator);
    let model_name = db::platform(AMIGA)
        .models
        .iter()
        .find(|m| m.0 == model)
        .map_or(model, |m| m.1);
    let message = if emu == Emu::VAmiga {
        tr!(
            "Im Emulator gestartet ({name}). Modell und Kickstart gelten so, wie sie in vAmiga eingestellt sind.",
            "Started in the emulator ({name}). Model and Kickstart are the ones set in vAmiga."
        )
    } else if files.len() > 1 {
        tr!(
            "Im Emulator gestartet ({name}, {model_name}); alle {} Disketten liegen dort zum Wechseln bereit.",
            "Started in the emulator ({name}, {model_name}); all {} disks are ready to swap there.",
            files.len()
        )
    } else {
        tr!(
            "Im Emulator gestartet ({name}, {model_name}).",
            "Started in the emulator ({name}, {model_name})."
        )
    };
    Ok(EmuResult {
        message,
        file: files[0].to_string_lossy().into_owned(),
    })
}

/// Startet `sha1` im Emulator. `disks` sind (in Reihenfolge) alle Disketten desselben Spiels,
/// einschließlich `sha1`; sie kommen in die Wechselliste.
pub fn start(
    conn: &Connection,
    sha1: &str,
    disks: &[String],
    emulator: &str,
    args: &str,
    dir: &Path,
    password_for: &dyn Fn(&str) -> String,
) -> Result<EmuResult> {
    let emulator = emulator.trim();
    if emulator.is_empty() {
        bail!(tr!(
            "Kein Emulator eingestellt (Einstellungen).",
            "No emulator set (Settings)."
        ));
    }
    if !Path::new(emulator).exists() {
        bail!(tr!(
            "Emulator nicht gefunden: {emulator}",
            "Emulator not found: {emulator}"
        ));
    }
    let row = db::details(conn, sha1)?.row;
    let platform = db::platform(&row.platform);
    let program = program_for(emulator, platform)?;
    // Die eingestellte Aufrufzeile gilt dem eingestellten Programm; das Schwesterprogramm kennt ihre Optionen
    // vielleicht nicht (etwa `-VICIIfull`) und startete dann gar nicht.
    let args = if program == emulator { args } else { "" };
    let emulator = program.as_str();
    if let Some(emu) = Emu::detect(emulator) {
        return start_amiga(conn, sha1, disks, emu, emulator, args, dir, password_for);
    }
    check_format(emulator, &row.format)?;
    let mut file = place(conn, sha1, dir, password_for)?;
    let mut fliplist = None;
    if disks.len() > 1 && disks.iter().any(|s| s == sha1) {
        let mut text = String::from("# Vice fliplist file\n\nUNIT 8\n");
        // Ab der gestarteten Diskette, die davor kommen ans Ende (VICE blättert im Kreis).
        let pos = disks.iter().position(|s| s == sha1).unwrap_or(0);
        for s in disks[pos..].iter().chain(disks[..pos].iter()) {
            let p = place(conn, s, dir, password_for)?;
            text.push_str(&p.to_string_lossy());
            text.push('\n');
        }
        let list = file.with_extension("vfl");
        std::fs::write(&list, text)?;
        fliplist = Some(list);
    }
    let extra =
        crate::db::emu_options_of(conn, &[sha1.to_string()], &family(emulator)).unwrap_or_default();
    // REU-Abbild neben der Startdatei? Dann als Kopie neben die Startdatei im Emulator-Ordner.
    let mut pre = Vec::new();
    let details = db::details(conn, sha1)?;
    let mut vc20 = None;
    if platform.id == "vc20" {
        let mut v = vc20_start(conn, &details, &file, dir, password_for)?;
        pre = std::mem::take(&mut v.pre);
        if let Some(f) = v.file.take() {
            file = f;
        }
        vc20 = Some(v);
    } else if !format!(" {args} {extra}").contains(" -model") {
        pre = model_args(platform, &row.model);
    }
    let mut reu_note = String::new();
    let reu = (platform.id == db::DEFAULT_PLATFORM)
        .then(|| crate::reu::find(&details, true, password_for))
        .flatten();
    if let Some(comp) = reu {
        let image = file.with_extension("reu");
        let have = std::fs::metadata(&image).map(|m| m.len()).unwrap_or(0);
        if crate::reu::emulator_args(emulator, &image, comp.size()).is_some() {
            if have != comp.size() {
                let data = comp.read(password_for)?;
                let tmp = image.with_extension("reu.tmp");
                std::fs::write(&tmp, &data)?;
                std::fs::rename(&tmp, &image)?;
            }
            pre = crate::reu::emulator_args(emulator, &image, comp.size()).unwrap_or_default();
            let kb = crate::reu::size_kb(comp.size());
            reu_note = tr!(" Mit REU-Abbild ({kb} KB).", " With REU image ({kb} KB).");
        } else {
            reu_note = tr!(
                " Das REU-Abbild neben der Datei lädt Breadbin nur in VICE, Denise und C64EMUL8R mit.",
                " Breadbin loads the REU image next to the file only in VICE, Denise and C64EMUL8R."
            );
        }
    }
    // VICE: Monitor-Port für Einlegen und Bildschirmfoto (nicht, wenn der Nutzer selbst einen setzt).
    let mut monitor = None;
    if is_vice(emulator) && !format!("{args} {extra}").contains("remotemonitor") {
        let port = crate::vicemon::free_port()?;
        let mut with = crate::vicemon::monitor_args(port);
        with.extend(pre);
        pre = with;
        monitor = Some(port);
    }
    let (program, argv) = if vc20.as_ref().is_some_and(|v| v.module) {
        pre.extend(split_args(&extra));
        pre.extend(args_without_file(args));
        program_line(emulator, pre)
    } else {
        command_line_full(emulator, args, &extra, &pre, &file, fliplist.as_deref())
    };
    spawn(&program, &argv, dir)?;
    if let Some(port) = monitor {
        crate::vicemon::register(port, platform.id);
    }
    let name = Path::new(emulator)
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_default();
    let message = if fliplist.is_some() && is_vice(emulator) {
        tr!(
            "Im Emulator gestartet ({name}); weitere Disketten mit „Einlegen“ in den Details oder über die Wechselliste (Fliplist) von VICE, meist Alt+N.",
            "Started in the emulator ({name}); insert further disks with “Insert” in the details or via VICE's fliplist, usually Alt+N."
        )
    } else if fliplist.is_some() && is_emul8r(emulator) {
        tr!(
            "Im Emulator gestartet (C64EMUL8R); weitere Disketten mit „Einlegen“ in den Details.",
            "Started in the emulator (C64EMUL8R); insert further disks with “Insert” in the details."
        )
    } else {
        tr!(
            "Im Emulator gestartet ({name}).",
            "Started in the emulator ({name})."
        )
    };
    let mut message = message + &reu_note;
    if let Some(v) = &vc20 {
        let mem = v.memory.label();
        message += &tr!(" Speicher: {mem}.", " Memory: {mem}.");
    }
    Ok(EmuResult {
        message,
        file: file.to_string_lossy().into_owned(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn vice_erkennen() {
        assert!(is_vice("/Applications/vice-arm64-sdl2-3.9/x64sc.app"));
        assert!(is_vice("/Applications/vice-arm64-sdl2-3.9/x64sc.app/"));
        assert!(is_vice("C:\\GTK3VICE-3.9-win64\\bin\\x64sc.exe"));
        assert!(is_vice("/usr/bin/x64"));
        assert!(is_vice("/var/lib/flatpak/exports/bin/net.sf.VICE"));
        assert!(is_vice("/snap/bin/vice-jz.x64sc"));
        assert!(!is_vice("/opt/denise/Denise"));
        assert!(is_vice("/Applications/vice-arm64-sdl2-3.9/xplus4.app"));
        assert_eq!(platforms("/usr/bin/x64sc"), ["c64", "c16", "vc20"]);
        assert_eq!(platforms("C:\\Emu\\Denise.exe"), ["c64"]);
        assert!(is_denise("/Applications/denise.app"));
        assert!(is_denise("C:\\Emu\\Denise\\Denise.exe"));
        assert!(!is_denise("/usr/bin/x64sc"));
    }

    #[test]
    fn amiga_emulatoren() {
        let amiga = db::platform("amiga");
        let c64 = db::platform("c64");
        for p in ["/usr/bin/amiberry", "C:\\Emu\\winuae64.exe"] {
            assert_eq!(platforms(p), ["amiga"]);
            assert_eq!(program_for(p, amiga).unwrap(), p);
            assert!(program_for(p, c64).is_err());
        }
        for p in ["/usr/bin/x64sc", "/usr/bin/denise", "/usr/bin/c64emul8r"] {
            assert!(!platforms(p).contains(&"amiga"), "{p}");
            assert!(program_for(p, amiga).is_err());
        }
        let own = "--log {file}";
        let (p, a) = amiga_command(Emu::Amiberry, "/usr/bin/amiberry", vec!["-G".into()], own);
        assert_eq!(
            (p.as_str(), a),
            ("/usr/bin/amiberry", vec!["-G".to_string(), "--log".into()])
        );
        if cfg!(target_os = "macos") {
            let (p, a) = amiga_command(Emu::VAmiga, "/A/vAmiga.app", vec!["/t/a.adf".into()], own);
            assert_eq!(
                (p.as_str(), a.join(" ")),
                ("open", "-a /A/vAmiga.app /t/a.adf".into())
            );
            let (_, a) = amiga_command(Emu::Amiberry, "/A/Amiberry.app", vec!["-G".into()], "");
            assert_eq!(a.join(" "), "-n -a /A/Amiberry.app --args -G");
        }
    }

    #[test]
    fn emul8r_erkennen_und_aufrufen() {
        for p in [
            "/Applications/C64EMUL8R.app/",
            "C:\\Emu\\C64EMUL8R.exe",
            "/usr/bin/c64emul8r",
            "/home/x/C64EMUL8R-0.4.44-linux-x86_64.AppImage",
        ] {
            assert!(is_emul8r(p), "{p}");
            assert_eq!(family(p), "c64emul8r");
            assert_eq!(display_name(p), "C64EMUL8R");
        }
        assert!(!is_emul8r("C:\\X\\C64EMUL8R-0.4.44-win64-setup.exe"));
        assert!(!is_emul8r("/usr/bin/x64sc"));
        let f = Path::new("/tmp/a b.d64");
        let (_, a) = command_line("/usr/bin/c64emul8r", "", f, Some(Path::new("x")));
        assert_eq!(a, ["-autostart", "/tmp/a b.d64"], "keine Wechselliste");
        let (_, a) = command_line("/usr/bin/c64emul8r", EMUL8R_ATTACH_ARGS, f, None);
        assert_eq!(a, ["-attach", "/tmp/a b.d64"]);
        assert!(check_format("/usr/bin/c64emul8r", "D81").is_err());
        assert!(check_format("/usr/bin/c64emul8r", "D64").is_ok());
        assert!(check_format("/usr/bin/x64sc", "D81").is_ok());
    }

    #[test]
    fn emul8r_suchen() {
        let h = tempfile::tempdir().unwrap();
        let mk = |rel: &str| {
            let p = h.path().join(rel);
            std::fs::create_dir_all(p.parent().unwrap()).unwrap();
            std::fs::write(&p, b"").unwrap();
            p
        };
        let exe = if cfg!(windows) {
            "C64EMUL8R.exe"
        } else {
            "c64emul8r"
        };
        let mut want = vec![
            mk(&format!("Downloads/C64EMUL8R-0.4.44-win64/{exe}")),
            mk(&format!("Emulatoren/c64emul8r/{exe}")),
        ];
        mk("Downloads/C64EMUL8R-0.4.44-win64-setup.exe");
        if cfg!(target_os = "linux") {
            want.push(mk("Downloads/C64EMUL8R-0.4.44-linux-x86_64.AppImage"));
        }
        if cfg!(target_os = "macos") {
            // Hinterlegter Pfad zeigt auf das Programm im Paket, gesucht ist das Paket.
            let bin = mk("Woanders/C64EMUL8R.app/Contents/MacOS/C64EMUL8R");
            let txt = mk("Library/Application Support/c64emul8r/install-path.txt");
            std::fs::write(txt, bin.to_string_lossy().as_bytes()).unwrap();
            want.push(h.path().join("Woanders/C64EMUL8R.app"));
        }
        let got = search(Some(h.path()));
        for p in &want {
            assert!(
                got.iter().any(|g| Path::new(g) == p.as_path()),
                "{p:?} fehlt in {got:?}"
            );
        }
        assert!(!got.iter().any(|g| g.contains("setup")), "{got:?}");
    }

    #[test]
    fn aufrufzeile_denise() {
        let f = Path::new("/tmp/a b.d64");
        let (_, a) = command_line("/opt/denise/denise", "", f, None);
        assert_eq!(a, ["/tmp/a b.d64"]);
        let (_, a) = command_line("/opt/denise/denise", DEFAULT_ARGS, f, Some(Path::new("x")));
        assert_eq!(
            a,
            ["/tmp/a b.d64"],
            "VICE-Vorgabe und Wechselliste nicht an Denise"
        );
        let (_, a) = command_line_with("/opt/denise/denise", "", "-sid-8580", f, None);
        assert_eq!(a, ["-sid-8580", "/tmp/a b.d64"]);
    }

    #[test]
    fn aufrufzeile() {
        let f = Path::new("/tmp/a b.d64");
        let (p, a) = command_line("/usr/bin/x64sc", "", f, None);
        assert_eq!(p, "/usr/bin/x64sc");
        assert_eq!(a, ["-autostart", "/tmp/a b.d64"]);

        let (_, a) = command_line_with("/usr/bin/x64sc", "", "-ntsc -reu", f, None);
        assert_eq!(
            a,
            ["-ntsc", "-reu", "-autostart", "/tmp/a b.d64"],
            "Optionen des Spiels vor den allgemeinen"
        );
        let (_, a) = command_line("/usr/bin/x64sc", "-warp", f, None);
        assert_eq!(
            a,
            ["-warp", "/tmp/a b.d64"],
            "ohne {{file}} hinten angehängt"
        );

        let (_, a) = command_line(
            "/usr/bin/x64sc",
            "-default -autostart {file}",
            f,
            Some(Path::new("/tmp/l.vfl")),
        );
        assert_eq!(
            a,
            [
                "-flipname",
                "/tmp/l.vfl",
                "-default",
                "-autostart",
                "/tmp/a b.d64"
            ]
        );

        let (_, a) = command_line(
            "/opt/other",
            "--image=\"{file}\" --fast",
            f,
            Some(Path::new("x")),
        );
        assert_eq!(
            a,
            ["--image=/tmp/a b.d64", "--fast"],
            "Wechselliste nur für VICE"
        );
    }

    #[test]
    #[cfg(target_os = "macos")]
    fn app_ueber_open() {
        let (p, a) = command_line("/Applications/V/x64sc.app", "", Path::new("/t.prg"), None);
        assert_eq!(p, "open");
        assert_eq!(
            a,
            [
                "-n",
                "-a",
                "/Applications/V/x64sc.app",
                "--args",
                "-autostart",
                "/t.prg"
            ]
        );
    }

    #[test]
    fn suche_in_benutzerordnern() {
        let h = tempfile::tempdir().unwrap();
        let exe = if cfg!(windows) { "x64sc.exe" } else { "x64sc" };
        let mk = |rel: &str| {
            let p = h.path().join(rel);
            std::fs::create_dir_all(p.parent().unwrap()).unwrap();
            std::fs::write(&p, b"").unwrap();
            p
        };
        // ZIP in „Downloads“ doppelt ausgepackt, Sammelordner im Benutzerordner, Fremdes
        let a = mk(&format!(
            "Downloads/GTK3VICE-3.9-win64/GTK3VICE-3.9-win64/bin/{exe}"
        ));
        let b = mk(&format!("Emulatoren/WinVICE-3.1-x64/{exe}"));
        let c = mk(&format!("Desktop/vice-3.8/{exe}"));
        let dexe = if cfg!(windows) {
            "Denise.exe"
        } else {
            "denise"
        };
        let d = mk(&format!("Emulatoren/Denise_2.9/{dexe}"));
        mk(&format!("Desktop/andere/{exe}"));
        mk(&format!("Projekte/vice/{exe}"));
        let got = search(Some(h.path()));
        for p in [&a, &b, &c, &d] {
            // Als Pfad vergleichen: unter Windows mischt der Test „/“ und „\“.
            assert!(
                got.iter().any(|g| Path::new(g) == p.as_path()),
                "{p:?} fehlt in {got:?}"
            );
        }
        assert!(
            !got.iter()
                .any(|g| g.contains("andere") || g.contains("Projekte")),
            "{got:?}"
        );
    }

    #[test]
    fn liste_speichern() {
        let conn = db::open_in_memory().unwrap();
        let e = |p: &str, a: &str| Emulator {
            path: p.into(),
            args: a.into(),
        };
        save_list(
            &conn,
            &[
                e("/usr/bin/x64sc", DEFAULT_ARGS),
                e("", "x"),
                e("/opt/denise/denise", "{file}"),
                e("/opt/x/emu", "--go {file}"),
            ],
        )
        .unwrap();
        let l = list(&conn);
        assert_eq!(
            l,
            [
                e("/usr/bin/x64sc", ""),
                e("/opt/denise/denise", ""),
                e("/opt/x/emu", "--go {file}")
            ]
        );
        assert_eq!(
            db::get_setting(&conn, "emulator_path_2")
                .unwrap()
                .as_deref(),
            Some("/opt/denise/denise")
        );
        save_list(&conn, &[e("/opt/denise/denise", "")]).unwrap();
        assert_eq!(list(&conn).len(), 1);
        assert_eq!(db::get_setting(&conn, "emulator_path_3").unwrap(), None);
        save_list(&conn, &[]).unwrap();
        assert!(list(&conn).is_empty());
        assert_eq!(display_name("/Applications/denise.app/"), "denise");
        assert_eq!(display_name("C:\\V\\x64sc.exe"), "x64sc");
        assert_eq!(family("/snap/bin/vice-jz.x64sc"), "vice");
        assert_eq!(family("D:\\Denise\\Denise.exe"), "denise");
    }

    #[test]
    fn argumente_zerlegen() {
        assert_eq!(split_args("  a \"b c\"  d"), ["a", "b c", "d"]);
        assert_eq!(split_args("\"\""), [""]);
        assert!(split_args("   ").is_empty());
    }

    #[test]
    fn schwesterprogramm_je_plattform() {
        let dir = tempfile::tempdir().unwrap();
        let p = |n: &str| dir.path().join(n).to_string_lossy().into_owned();
        for n in [
            "x64sc",
            "x64sc.exe",
            "xplus4.exe",
            "vice-jz.x64sc",
            "vice-jz.xplus4",
            "Denise",
        ] {
            std::fs::write(p(n), "").unwrap();
        }
        let (c64, c16) = (db::platform("c64"), db::platform("c16"));
        assert_eq!(program_for(&p("x64sc"), c64).unwrap(), p("x64sc"));
        assert_eq!(program_for(&p("x64sc.exe"), c16).unwrap(), p("xplus4.exe"));
        assert_eq!(program_for(&p("xplus4.exe"), c16).unwrap(), p("xplus4.exe"));
        assert_eq!(program_for(&p("xplus4.exe"), c64).unwrap(), p("x64sc.exe"));
        assert_eq!(
            program_for(&p("vice-jz.x64sc"), c16).unwrap(),
            p("vice-jz.xplus4")
        );
        let fehlt = program_for(&p("x64sc"), c16).unwrap_err().to_string();
        assert!(fehlt.contains("xplus4"), "{fehlt}");
        let nur_c64 = program_for(&p("Denise"), c16).unwrap_err().to_string();
        assert!(
            nur_c64.contains("Denise") && nur_c64.contains("C16/Plus4"),
            "{nur_c64}"
        );
        assert_eq!(program_for(&p("Denise"), c64).unwrap(), p("Denise"));
        assert_eq!(model_args(c16, ""), ["-model", "plus4"]);
        assert_eq!(model_args(c16, "c16"), ["-model", "c16"]);
        assert!(model_args(c64, "c16").is_empty());
    }

    #[test]
    fn vc20_speicher_und_modulteile() {
        let dir = tempfile::tempdir().unwrap();
        let src = dir.path().join("spiele");
        std::fs::create_dir_all(&src).unwrap();
        let conn = db::open(&dir.path().join("db.sqlite")).unwrap();
        let mut start = vec![0xEAu8; 0x2000];
        start[4..9].copy_from_slice(b"A0\xC3\xC2\xCD");
        std::fs::write(src.join("Spiel (1982)(X)[A000].crt"), &start).unwrap();
        std::fs::write(src.join("Spiel (1982)(X)[6000].crt"), vec![7u8; 0x2000]).unwrap();
        std::fs::write(src.join("Allein (1982)(X)[6000].crt"), vec![9u8; 0x2000]).unwrap();
        let mut prg = vec![0x01, 0x12];
        prg.resize(3000, 0xEA);
        std::fs::write(src.join("Gross (1983)(Y).prg"), &prg).unwrap();
        prg[5] = 1;
        std::fs::write(src.join("Riese (1983)(Y)[24k].prg"), &prg).unwrap();
        std::fs::write(src.join("Alt.60"), vec![3u8; 0x1000]).unwrap();
        std::fs::create_dir_all(src.join("Teile, die (1982)(Z)")).unwrap();
        let teile = src.join("Teile, die (1982)(Z)");
        std::fs::write(
            teile.join("Teile, die (1982)(Z).prg"),
            b"\x01\x10\x0F\x10\x0A\0\x93\"ZZ1\",8\0\0\0",
        )
        .unwrap();
        std::fs::write(teile.join("zz1"), b"\x00\x10nachgeladen").unwrap();
        let id = db::add_local_source(&conn, &src).unwrap();
        db::set_source_platform(&conn, id, "vc20").unwrap();
        let no = std::sync::atomic::AtomicBool::new(false);
        crate::scan::scan_local(&conn, id, &no, &mut |_| {}).unwrap();

        let emu = dir.path().join("emu");
        let pw = |_: &str| String::new();
        let run = |titel: &str| {
            let sha1: String = conn
                .query_row(
                    "SELECT sha1 FROM files WHERE path LIKE ?",
                    [format!("{titel}%")],
                    |r| r.get(0),
                )
                .unwrap();
            let d = db::details(&conn, &sha1).unwrap();
            assert_eq!(d.row.platform, "vc20");
            let file = place(&conn, &sha1, &emu, &pw).unwrap();
            (d.clone(), vc20_start(&conn, &d, &file, &emu, &pw))
        };
        let (d, s) = run("Spiel (1982)(X)[A000]");
        assert_eq!(d.row.detail.as_deref(), Some("Modul $A000, 8 KB"));
        let s = s.unwrap();
        assert!(s.module);
        assert_eq!(&s.pre[..3], ["-memory", "none", "-cartA"]);
        assert_eq!(s.pre[4], "-cart6");
        assert_eq!(std::fs::read(&s.pre[5]).unwrap()[..3], [0x00, 0x60, 7]);
        // Der zweite Teil startet dasselbe Spiel, ein einzelner nicht.
        assert_eq!(run("Spiel (1982)(X)[6000]").1.unwrap().pre.len(), 6);
        assert!(run("Allein").1.is_err());
        assert_eq!(run("Alt").0.row.format, "CRT");

        // Nachgeladene Teile kommen mit auf eine Diskette; Kommas (VICE bricht daran ab) stehen nie im Namen der Kopie.
        let file = run("Teile, die").1.unwrap().file.unwrap();
        assert!(!file.file_name().unwrap().to_string_lossy().contains(','));
        let disk = crate::formats::analyze("D64", &std::fs::read(&file).unwrap());
        let names: Vec<&str> = disk.entries.iter().map(|e| e.name.as_str()).collect();
        assert_eq!((names.len(), names[1]), (2, "ZZ1"));
        assert!(run("Gross").1.unwrap().file.is_none());

        let (d, s) = run("Gross");
        assert_eq!(
            (d.model_auto, s.unwrap().pre[1].as_str()),
            (Some("8k"), "8k")
        );
        assert_eq!(run("Riese").1.unwrap().pre[1], "24k");
        db::set_platform_choice(&conn, &[d.row.sha1], None, Some("35k")).unwrap();
        assert_eq!(run("Gross").1.unwrap().pre[1], "all");
        assert_eq!(
            args_without_file("-VICfull -autostart {file}"),
            ["-VICfull"]
        );
    }
}
