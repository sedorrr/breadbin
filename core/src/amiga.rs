//! Alles, was nur den Amiga betrifft: Disketten eines Spiels anhand der Dateinamen ordnen, ADZ auspacken,
//! Kickstart-ROMs erkennen und die Aufrufe der Amiga-Emulatoren.
//!
//! ROMs liefert Breadbin nicht mit. Ohne Ordner nimmt der Emulator, was in ihm eingestellt ist.

use crate::tr;
use anyhow::{Context, Result, bail};
use std::io::Read;
use std::path::{Path, PathBuf};

/// Größtes ausgepacktes ADZ: erweitertes ADF einer HD-Diskette samt Reserve.
const MAX_ADF: u64 = 8 * 1024 * 1024;
/// Modell ohne eigene Angabe.
pub const DEFAULT_MODEL: &str = "a500";

// ---------------------------------------------------------------- Diskettennummern

/// Diskettennummer aus einem Dateinamen.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DiskNo {
    pub number: u32,
    /// Zahl der Disketten, wenn der Name sie nennt („Disk 1 of 3“).
    pub of: Option<u32>,
    /// Name bis zur Nummer, klein geschrieben: gleich für alle Disketten derselben Fassung.
    pub set: String,
    /// Kennzeichen in eckigen Klammern dahinter (`[a]`, `[h Eternal]`): unterscheidet Abarten einer Diskette.
    pub variant: String,
}

/// Liest „(Disk 1 of 2)“, „(Disk 01 of 12)“, „-Disk 02-Data“, „_Disk1“ oder „Disc A“ aus einem Dateinamen ohne
/// Endung. Eine bloße Zahl am Ende („Turrican 2“) ist keine Diskettennummer.
pub fn disk_no(stem: &str) -> Option<DiskNo> {
    find_disk_no(stem).map(|f| f.0)
}

/// Dateiname ohne die Diskettennummer, für Titel, Jahr und Herausgeber: „California Games-Disk 02-Data“ →
/// „California Games“. Klammern dahinter bleiben.
pub fn title_stem(stem: &str) -> String {
    let Some((_, start, end)) = find_disk_no(stem) else {
        return stem.to_string();
    };
    let before = stem[..start].trim_end_matches([' ', '_', '-', '(', '[', ',']);
    match stem[end..].find(['(', '[']) {
        Some(i) => format!("{before} {}", &stem[end + i..]),
        None => before.to_string(),
    }
}

/// Diskettennummer samt Anfang und Ende der Fundstelle.
fn find_disk_no(stem: &str) -> Option<(DiskNo, usize, usize)> {
    // Nur ASCII umwandeln, damit die Positionen auch für `stem` gelten.
    let lower = stem.to_ascii_lowercase();
    let mut from = 0;
    while let Some(i) = lower[from..].find("dis").map(|i| i + from) {
        from = i + 3;
        // Davor darf kein Buchstabe stehen („Paradisk“).
        if lower[..i].chars().last().is_some_and(char::is_alphabetic) {
            continue;
        }
        let rest = &lower[i + 3..];
        let Some(rest) = rest.strip_prefix(['k', 'c']) else {
            continue;
        };
        let rest = rest.strip_prefix("ette").unwrap_or(rest);
        let word = rest.trim_start_matches([' ', '_', '-', '#', '.']);
        let digits = word.chars().take_while(char::is_ascii_digit).count();
        let (number, after) = if (1..=2).contains(&digits) {
            (word[..digits].parse().ok()?, &word[digits..])
        } else {
            // Buchstabe nur als eigenes Wort: „Disk A)“, nicht „Disk Copy“.
            let mut c = word.chars();
            match (c.next(), c.next()) {
                (Some(l @ 'a'..='h'), None | Some(')' | ']' | '-' | '_')) if digits == 0 => {
                    (l as u32 - 'a' as u32 + 1, &word[1..])
                }
                _ => continue,
            }
        };
        let set = lower[..i]
            .trim_end_matches([' ', '_', '-', '(', '[', ','])
            .to_string();
        if number == 0 || set.is_empty() {
            continue;
        }
        let of = after
            .trim_start_matches([' ', '_'])
            .strip_prefix("of")
            .map(|r| r.trim_start_matches([' ', '_']))
            .and_then(|r| {
                let n = r.chars().take_while(char::is_ascii_digit).count();
                r[..n].parse().ok()
            })
            .filter(|n| *n >= number);
        let disk = DiskNo {
            number,
            of,
            set,
            variant: brackets(after),
        };
        return Some((disk, i, lower.len() - after.len()));
    }
    None
}

fn brackets(s: &str) -> String {
    let mut out = String::new();
    let mut inside = false;
    for c in s.chars() {
        inside |= c == '[';
        if inside {
            out.push(c);
        }
        inside &= c != ']';
    }
    out
}

/// Alle Disketten zur Datei `start` in der Reihenfolge ihrer Nummern, als Positionen in `names` (Dateinamen ohne
/// Endung, alle aus demselben Ordner). Gibt es eine Nummer mehrfach, gewinnt die Abart von `start`, sonst die ohne
/// Kennzeichen. Ohne Diskettennummer kommt nur `start` zurück.
pub fn disk_set(names: &[&str], start: usize) -> Vec<usize> {
    let Some(first) = names.get(start).and_then(|n| disk_no(n)) else {
        return vec![start];
    };
    let mut found: Vec<(u32, u8, usize)> = names
        .iter()
        .enumerate()
        .filter_map(|(i, n)| {
            let d = disk_no(n)?;
            if d.set != first.set || d.of != first.of {
                return None;
            }
            let rank = if i == start {
                0
            } else if d.variant == first.variant {
                1
            } else if d.variant.is_empty() {
                2
            } else {
                3
            };
            Some((d.number, rank, i))
        })
        .collect();
    found.sort_unstable();
    found.dedup_by_key(|f| f.0);
    found.into_iter().map(|f| f.2).collect()
}

/// Modell, das der Dateiname nahelegt: `a1200` bei „AGA“ und „A1200“, `cd32` bei „CD32“; sonst `None`.
pub fn model_from_name(name: &str) -> Option<&'static str> {
    name.split(|c: char| !c.is_ascii_alphanumeric())
        .find_map(|w| match w.to_ascii_uppercase().as_str() {
            "AGA" | "A1200" => Some("a1200"),
            "CD32" => Some("cd32"),
            "A4000" => Some("a4000"),
            _ => None,
        })
}

// ---------------------------------------------------------------- ADZ

/// Mit gzip gepackt? Auch manche `.adf` sind es.
pub fn is_gzip(data: &[u8]) -> bool {
    data.starts_with(&[0x1f, 0x8b, 8])
}

/// Packt ein ADZ aus. Prüfsummen gelten dem ausgepackten ADF, damit ADF und ADZ desselben Spiels gleich zählen.
pub fn unpack_adz(data: &[u8]) -> Result<Vec<u8>> {
    let mut out = Vec::new();
    flate2::read::MultiGzDecoder::new(data)
        .take(MAX_ADF + 1)
        .read_to_end(&mut out)
        .with_context(|| tr!("ADZ lässt sich nicht auspacken", "Cannot unpack the ADZ"))?;
    if out.len() as u64 > MAX_ADF {
        bail!(tr!(
            "ADZ ist ausgepackt größer als {} MB",
            "The unpacked ADZ is larger than {} MB",
            MAX_ADF / 1024 / 1024
        ));
    }
    Ok(out)
}

// ---------------------------------------------------------------- Kickstart

/// Ein erkanntes Kickstart-ROM.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Kickstart {
    pub major: u16,
    pub minor: u16,
    /// Für Modelle mit AGA-Grafik gebaut (A1200, A4000); `None`, wenn die Datei es nicht verrät.
    pub model: Option<&'static str>,
}

/// ROMs, deren Modell nur die Prüfsumme (CRC32) verrät.
const KNOWN_ROMS: &[(u32, &str)] = &[
    (0x6c9b_07d2, "a1200"), // 39.106
    (0x1483_a091, "a1200"), // 40.68
    (0xbd1f_f75e, "a1200"), // 47.96
    (0xb18d_3b67, "a1200"), // 47.115
    (0x9e6a_c152, "a4000"), // 39.106
    (0xd6ba_e334, "a4000"), // 40.68
    (0x9bb8_fc93, "a4000"), // 47.96
    (0xb6a4_698e, "a4000"), // 47.115
    (0x9188_a509, "a4000"), // 47.96 (Tower)
    (0x588a_5e6d, "a4000"), // 47.115 (Tower)
    (0xf3af_46cc, "a3000"), // 47.96
    (0x74c0_b23f, "a3000"), // 47.115
];

impl Kickstart {
    /// Erkennt ein ROM an Größe und Kopf. Gerätehälften zum Brennen (`-hi`/`-lo`), byteweise getauschte und
    /// verschlüsselte ROMs (Amiga Forever) sind keine.
    pub fn read(data: &[u8]) -> Option<Kickstart> {
        if !matches!(data.len(), 0x4_0000 | 0x8_0000) {
            return None;
        }
        let word = |o: usize| u16::from_be_bytes([data[o], data[o + 1]]);
        let (major, minor) = (word(12), word(14));
        // Kopf: $1111 (256 KB) oder $1114 (512 KB), danach ein Sprung ($4EF9).
        if !matches!(word(0), 0x1111 | 0x1114) || word(2) != 0x4ef9 || !(30..=60).contains(&major) {
            return None;
        }
        let crc = crc32fast::hash(data);
        Some(Kickstart {
            major,
            minor,
            model: KNOWN_ROMS.iter().find(|r| r.0 == crc).map(|r| r.1),
        })
    }

    /// Eignung für ein Modell, kleiner ist besser; `None` = passt nicht.
    fn rank(&self, model: &str) -> Option<u32> {
        let wanted: &[u16] = match model {
            "a500" | "a1000" | "a2000" => &[34, 33, 37, 40, 47],
            "a500plus" => &[37, 40, 47],
            "a600" => &[37, 40, 47],
            "a1200" | "a4000" => &[40, 39, 47],
            _ => return None,
        };
        let aga = matches!(model, "a1200" | "a4000");
        if aga && self.model != Some(model) || !aga && self.model.is_some() {
            return None;
        }
        wanted
            .iter()
            .position(|m| *m == self.major)
            .map(|p| p as u32)
    }
}

/// Bestes Kickstart für `model` in einem Ordner (ohne Unterordner). Ist keins dabei, sagt der Fehler, welches fehlt.
pub fn find_kickstart(dir: &Path, model: &str) -> Result<PathBuf> {
    let entries = std::fs::read_dir(dir).with_context(|| {
        tr!(
            "Kickstart-Ordner nicht lesbar: {}",
            "Cannot read the Kickstart folder: {}",
            dir.display()
        )
    })?;
    let mut best: Option<(u32, PathBuf)> = None;
    for path in entries.flatten().map(|e| e.path()) {
        let size = std::fs::metadata(&path).map(|m| m.len()).unwrap_or(0);
        if !matches!(size, 0x4_0000 | 0x8_0000) {
            continue;
        }
        let rank = std::fs::read(&path)
            .ok()
            .and_then(|d| Kickstart::read(&d))
            .and_then(|k| k.rank(model));
        if let Some(r) = rank {
            let cand = (r, path);
            if best.as_ref().is_none_or(|b| cand < *b) {
                best = Some(cand);
            }
        }
    }
    let wanted = match model {
        "a500" | "a1000" | "a2000" => "1.3",
        "a500plus" | "a600" => "2.0",
        _ => "3.1",
    };
    best.map(|b| b.1).with_context(|| {
        tr!(
            "Im Kickstart-Ordner liegt kein passendes ROM für {} (üblich ist Kickstart {wanted}).",
            "The Kickstart folder has no matching ROM for {} (usually Kickstart {wanted}).",
            model.to_uppercase()
        )
    })
}

// ---------------------------------------------------------------- Emulatoren

/// Amiga-Emulatoren, die Breadbin aufrufen kann.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Emu {
    Amiberry,
    WinUae,
    FsUae,
    /// Nur macOS; Modell und Kickstart stellt man im Programm selbst ein.
    VAmiga,
}

impl Emu {
    /// Erkennt das Programm am Dateinamen, auch mit Fassung oder Architektur im Namen.
    pub fn detect(path: &str) -> Option<Emu> {
        let name = path
            .trim_end_matches(['/', '\\'])
            .rsplit(['/', '\\'])
            .next()
            .unwrap_or_default()
            .to_ascii_lowercase();
        if name.contains("setup") || name.contains("install") {
            None
        } else if name.contains("amiberry") {
            Some(Emu::Amiberry)
        } else if name.starts_with("winuae") {
            Some(Emu::WinUae)
        } else if name.starts_with("vamiga") {
            Some(Emu::VAmiga)
        } else if (name.starts_with("fs-uae") || name.contains("fs_uae"))
            && !name.contains("launcher")
            && !name.contains("arcade")
        {
            Some(Emu::FsUae)
        } else {
            None
        }
    }

    /// Kennung für die Optionen je Spiel.
    pub fn family(self) -> &'static str {
        match self {
            Emu::Amiberry => "amiberry",
            Emu::WinUae => "winuae",
            Emu::FsUae => "fs-uae",
            Emu::VAmiga => "vamiga",
        }
    }

    /// Argumente für ein Spiel. `disks`: startende Diskette zuerst, dann die übrigen in ihrer Reihenfolge.
    pub fn args(self, model: &str, kickstart: Option<&Path>, disks: &[PathBuf]) -> Vec<String> {
        let s = |p: &Path| p.to_string_lossy().into_owned();
        let mut a: Vec<String> = Vec::new();
        match self {
            Emu::Amiberry | Emu::WinUae => {
                // Muss vorn stehen: Die Voreinstellung setzt alles andere zurück.
                a.push("-s".into());
                a.push(format!("quickstart={},0", quickstart(model)));
                if let Some(k) = kickstart {
                    a.push("-r".into());
                    a.push(s(k));
                }
                if let Some(d) = disks.first() {
                    a.push("-0".into());
                    a.push(s(d));
                }
                if disks.len() > 1 {
                    // Trennzeichen ist das Komma, siehe `safe_name`.
                    let list: Vec<String> = disks.iter().map(|d| s(d)).collect();
                    a.push(format!("-diskswapper={}", list.join(",")));
                }
                a.push("-G".into());
            }
            Emu::FsUae => {
                a.push(format!("--amiga-model={}", fs_uae_model(model)));
                if let Some(k) = kickstart {
                    a.push(format!("--kickstart-file={}", s(k)));
                }
                if let Some(d) = disks.first() {
                    a.push(format!("--floppy-drive-0={}", s(d)));
                }
                if disks.len() > 1 {
                    for (i, d) in disks.iter().enumerate() {
                        a.push(format!("--floppy-image-{i}={}", s(d)));
                    }
                }
            }
            Emu::VAmiga => a.extend(disks.first().map(|d| s(d))),
        }
        a
    }
}

/// Name der Voreinstellung in Amiberry und WinUAE. Einen A2000 kennt diese Liste nicht; für Spiele ist er ein A500.
fn quickstart(model: &str) -> &'static str {
    match model {
        "a500plus" => "A500+",
        "a600" => "A600",
        "a1000" => "A1000",
        "a1200" => "A1200",
        "a4000" => "A4000",
        "cd32" => "CD32",
        _ => "A500",
    }
}

fn fs_uae_model(model: &str) -> &'static str {
    match model {
        "a500plus" => "A500+",
        "a600" => "A600",
        "a1000" => "A1000",
        "a1200" => "A1200",
        "a2000" => "A2000",
        "a4000" => "A4000",
        "cd32" => "CD32",
        _ => "A500",
    }
}

/// Dateiname ohne Komma: Amiberry und WinUAE trennen ihre Diskettenliste daran.
pub fn safe_name(name: &str) -> String {
    name.replace(", ", " ").replace(',', " ")
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;

    fn no(s: &str) -> Option<(u32, Option<u32>)> {
        disk_no(s).map(|d| (d.number, d.of))
    }

    #[test]
    fn diskettennummern() {
        assert_eq!(
            no("Another World (1991)(U.S. Gold)[cr CSL](Disk 1 of 2)"),
            Some((1, Some(2)))
        );
        assert_eq!(
            no("BloodNet (1994)(MicroProse)(AGA)[h Midnight](Disk 10 of 12)"),
            Some((10, Some(12)))
        );
        assert_eq!(no("California Games-Disk 02-Data"), Some((2, None)));
        assert_eq!(no("Turrican2AGA_Disk3"), Some((3, None)));
        assert_eq!(no("Siedler, Die (Germany) (Disk 1)"), Some((1, None)));
        assert_eq!(no("Spiel (Disk B)"), Some((2, None)));
        assert_eq!(no("Spiel Diskette 2"), Some((2, None)));
        for s in [
            "Turrican 2",
            "Discover U.S. History and Geography",
            "Lotus Turbo Challenge 2",
            "Paradisk 1",
            "Disk 1",
            "Spiel (Disk Copy)",
            "Discovery 2",
            "Spiel (Disk 1990)",
            "",
        ] {
            assert_eq!(no(s), None, "{s}");
        }
        assert_eq!(no("Müller-Ägypten (Disk 2 of 2)"), Some((2, Some(2))));
    }

    #[test]
    fn titel_ohne_nummer() {
        for (a, b) in [
            ("California Games-Disk 02-Data", "California Games"),
            (
                "Another World (1991)(U.S. Gold)(Disk 1 of 2)[h X]",
                "Another World (1991)(U.S. Gold) [h X]",
            ),
            ("Pirates Disk 1", "Pirates"),
            ("Turrican 2", "Turrican 2"),
            (
                "Äpfel İ (Disk 1 of 2)(1990)(Firma)",
                "Äpfel İ (1990)(Firma)",
            ),
        ] {
            assert_eq!(title_stem(a), b);
        }
    }

    #[test]
    fn disketten_ordnen() {
        let names = [
            "California Games II (1992)(U.S. Gold)[cr CSL](Disk 2 of 2)",
            "California Games II (1992)(U.S. Gold)[cr CSL](Disk 1 of 2)[h Eternal]",
            "California Games II (1992)(U.S. Gold)[cr CSL](Disk 1 of 2)",
            "California Games (1988)(U.S. Gold)[cr QTX](Disk 1 of 2)(Program)",
            "California Games (1988)(U.S. Gold)[cr QTX](Disk 2 of 2)(Data)",
            "Turrican 2",
        ];
        assert_eq!(disk_set(&names, 2), [2, 0]);
        assert_eq!(disk_set(&names, 1), [1, 0], "eigene Abart gewinnt");
        assert_eq!(disk_set(&names, 0), [2, 0], "ohne Kennzeichen gewinnt");
        assert_eq!(disk_set(&names, 4), [3, 4]);
        assert_eq!(disk_set(&names, 5), [5]);
        let many: Vec<String> = (1..=12)
            .rev()
            .map(|i| format!("X (Disk {i} of 12)"))
            .collect();
        let many: Vec<&str> = many.iter().map(String::as_str).collect();
        assert_eq!(
            disk_set(&many, 0),
            (0..12).rev().collect::<Vec<_>>(),
            "10 nach 9"
        );
    }

    #[test]
    fn modell_aus_dem_namen() {
        assert_eq!(
            model_from_name("BloodNet (1994)(MicroProse)(AGA)"),
            Some("a1200")
        );
        assert_eq!(model_from_name("faster_amiga_aga_v0_99_1"), Some("a1200"));
        assert_eq!(model_from_name("Zool (CD32)"), Some("cd32"));
        assert_eq!(model_from_name("Sagan (1990)"), None);
    }

    #[test]
    fn adz_auspacken() {
        let data = vec![7u8; 901_120];
        let mut e = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::fast());
        e.write_all(&data).unwrap();
        let packed = e.finish().unwrap();
        assert!(is_gzip(&packed));
        assert_eq!(unpack_adz(&packed).unwrap(), data);
        assert!(unpack_adz(&packed[..packed.len() / 2]).is_err());
        assert!(unpack_adz(b"kein gzip").is_err());
        // Bombe: ausgepackt weit über der Grenze.
        let mut e = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::best());
        e.write_all(&vec![0u8; MAX_ADF as usize + 10]).unwrap();
        assert!(unpack_adz(&e.finish().unwrap()).is_err());
    }

    fn rom(size: usize, major: u16, minor: u16) -> Vec<u8> {
        let mut d = vec![0u8; size];
        d[..4].copy_from_slice(&[0x11, if size == 0x4_0000 { 0x11 } else { 0x14 }, 0x4e, 0xf9]);
        d[12..14].copy_from_slice(&major.to_be_bytes());
        d[14..16].copy_from_slice(&minor.to_be_bytes());
        d
    }

    #[test]
    fn kickstart_waehlen() {
        let t = tempfile::tempdir().unwrap();
        let put = |n: &str, d: Vec<u8>| std::fs::write(t.path().join(n), d).unwrap();
        assert!(find_kickstart(t.path(), "a500").is_err());
        put("kick20.rom", rom(0x8_0000, 37, 175));
        put("kick12.rom", rom(0x4_0000, 33, 180));
        put("kaputt.rom", vec![0; 0x4_0000]);
        put("liesmich.txt", b"x".to_vec());
        let name = |m: &str| {
            find_kickstart(t.path(), m)
                .map(|p| p.file_name().unwrap().to_string_lossy().into_owned())
                .ok()
        };
        assert_eq!(name("a500").as_deref(), Some("kick12.rom"));
        put("kick13.rom", rom(0x4_0000, 34, 5));
        assert_eq!(name("a500").as_deref(), Some("kick13.rom"));
        assert_eq!(name("a500plus").as_deref(), Some("kick20.rom"));
        assert_eq!(name("a1200"), None, "ROM ohne AGA-Kennung passt nicht");
        assert_eq!(name("cd32"), None);
    }

    #[test]
    fn emulatoren_erkennen() {
        for (p, e) in [
            ("/Applications/Amiberry.app/", Some(Emu::Amiberry)),
            ("/usr/bin/amiberry", Some(Emu::Amiberry)),
            ("C:\\Emu\\winuae64.exe", Some(Emu::WinUae)),
            ("/Applications/vAmiga.app", Some(Emu::VAmiga)),
            ("/usr/bin/fs-uae", Some(Emu::FsUae)),
            ("/usr/bin/fs-uae-launcher", None),
            ("C:\\Emu\\InstallWinUAE6000.exe", None),
            ("/usr/bin/x64sc", None),
        ] {
            assert_eq!(Emu::detect(p), e, "{p}");
        }
    }

    #[test]
    fn aufrufe() {
        let disks = [PathBuf::from("/t/a 1.adf"), PathBuf::from("/t/a 2.adf")];
        let kick = Path::new("/r/k.rom");
        for e in [Emu::Amiberry, Emu::WinUae] {
            assert_eq!(
                e.args("a1200", Some(kick), &disks),
                [
                    "-s",
                    "quickstart=A1200,0",
                    "-r",
                    "/r/k.rom",
                    "-0",
                    "/t/a 1.adf",
                    "-diskswapper=/t/a 1.adf,/t/a 2.adf",
                    "-G"
                ]
            );
        }
        assert_eq!(
            Emu::Amiberry.args("", None, &disks[..1]),
            ["-s", "quickstart=A500,0", "-0", "/t/a 1.adf", "-G"]
        );
        assert_eq!(
            Emu::FsUae.args("a500", None, &disks),
            [
                "--amiga-model=A500",
                "--floppy-drive-0=/t/a 1.adf",
                "--floppy-image-0=/t/a 1.adf",
                "--floppy-image-1=/t/a 2.adf"
            ]
        );
        assert_eq!(Emu::VAmiga.args("a500", Some(kick), &disks), ["/t/a 1.adf"]);
        assert_eq!(safe_name("Siedler, Die.adf"), "Siedler Die.adf");
    }
}
