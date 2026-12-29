//! C16/Plus4-Spiele auf BMC64: Umschalten auf den Plus/4 über ein eigenes Profil.
//!
//! Speicher, Laufwerk 8 und Ladeart lassen sich nicht per API einstellen, die Maschine nur über ein Profil. Breadbin legt
//! darum `/SD/profiles/breadbin-plus4` aus den Einstellungen des Nutzers an und startet es einmalig; nach dem Ausschalten
//! gilt wieder das bisherige. Am Pi 3B+ mit 5.6.1 geprüft (2026-12-28).

use super::{Bmc64, Body, logs_to_file, split_vol};
use crate::tr;
use anyhow::{Result, bail};
use std::time::Duration;

const FAST_LOAD: &str = "AutostartHandleTrueDriveEmulation";
const PROFILE: &str = "breadbin-plus4";
const SETTINGS: &str = "settings-plus4.txt";

/// Was ein Spiel vom Plus/4 braucht.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Setup {
    /// Speicher in KB: 16 (C16) oder 64 (Plus/4).
    pub ram: u32,
    /// `LOAD"*",8` (true) oder `LOAD"*",8,1` (false); `None`, wenn es keine Rolle spielt (Band).
    /// Mit `,8,1` schickte BMC64 5.6.1 beim VC20 kein `RUN`.
    pub basic_load: Option<bool>,
    /// Beim Autostart ohne das echte Laufwerk laden (`AutostartHandleTrueDriveEmulation`); `None` bei Bändern.
    ///
    /// VICE 3.3 hält den ROM-Bereich `$C000–$CFFF` des Plus/4 für RAM (`machine_addr_in_ram`). Dauert das Laden länger, trifft es den
    /// Prozessor irgendwann im Interrupt an, hält das Programm für schon gestartet und schickt kein `RUN` (am Pi 3B+ mit 5.6.1,
    /// 2026-12-28). Schnelllader auf Disketten brauchen das echte Laufwerk dagegen von Anfang an (Pets Rescue blieb sonst schwarz).
    pub fast_load: Option<bool>,
    /// Format in Großbuchstaben, für die Wahl des Laufwerks.
    pub disk: &'static str,
}

/// Erste Bildschirmzeile im PAL-Rahmen eines BMC64-Fotos: beim Plus/4 eine Zeile tiefer als beim C64 (am Pi gemessen: 32/20 bei
/// 384 × 240). BMC64 legt die Fotos je Maschine in einen eigenen Ordner.
pub(super) fn first_line(capture: &str) -> i64 {
    if capture.contains("/PLUS4/") { 36 } else { 35 }
}

/// Läuft BMC64 gerade als Plus/4 (VICE oder Plus4Emu)?
pub fn is_plus4(machine: &str) -> bool {
    machine.eq_ignore_ascii_case("Plus4") || machine.eq_ignore_ascii_case("Plus4Emu")
}

impl Bmc64 {
    /// Startet eine Datei auf dem Plus/4. Läuft er schon passend, genügt der normale Autostart (`false`);
    /// sonst startet BMC64 mit dem Profil neu (`true`, etwa eine halbe Minute).
    pub fn start_plus4(&self, setup: Setup, path: &str) -> Result<bool> {
        let raw = self.json("/api/status", &[])?;
        let machine = raw["machine"].as_str().unwrap_or("");
        let active = raw["profile_id"].as_str().unwrap_or("");
        let vice = machine.eq_ignore_ascii_case("Plus4");
        if active.is_empty() {
            if vice {
                self.autostart(path)?;
                return Ok(false);
            }
            bail!(tr!(
                "Dafür braucht BMC64 Profile – bitte BMC64 aktualisieren oder im BMC64-Menü auf Plus/4 wechseln.",
                "This needs BMC64 profiles – please update BMC64 or switch to Plus/4 in the BMC64 menu."
            ));
        }
        if vice
            && fits(
                &self.card_file(active, "vice.ini"),
                &self.card_file(active, SETTINGS),
                setup,
            )
        {
            self.autostart(path)?;
            return Ok(false);
        }

        let running = active == PROFILE;
        // Vorlage: das laufende Profil des Nutzers, sonst seine Dateien im Hauptordner der Karte.
        let base = if running { "main" } else { active };
        let own = self.card_file(base, SETTINGS);
        let drive = drive_for(setup.disk, value(&own, "drive_type_8"));
        let cmdline = self.card_file("main", "cmdline.txt");
        let machine = machine_entry(&cmdline);
        self.check_plus4_roms(machine.contains("/NTSC"), drive)?;
        let current = raw["caps"]["settings"].as_str().unwrap_or("/settings.txt");
        let current = self.card_file(active, current.trim_start_matches('/'));
        let settings = settings(&own, &current, drive);
        let on = |key: &str| value(&settings, key).is_some_and(|n| n != 0);
        if !on("network_device") || !on("webui_enabled") {
            // Lieber gar nicht umschalten: Danach wäre der Pi nicht mehr im Netz.
            bail!(tr!(
                "Breadbin konnte die Netzwerk-Einstellungen von BMC64 nicht lesen und schaltet deshalb nicht auf den Plus/4 um – der Pi wäre danach nicht mehr erreichbar.",
                "Breadbin could not read the BMC64 network settings and therefore does not switch to the Plus/4 – the Pi would no longer be reachable."
            ));
        }
        let ini = ini(&self.card_file(base, "vice.ini"), setup, drive);
        let (vol, p) = split_vol(path)?;
        let profile =
            format!("name=Breadbin Plus4\nmachine={machine}\nstart=once\nautostart={vol}:{p}\n");

        let dir = format!("/SD/profiles/{PROFILE}");
        self.mkdir("/SD/profiles")?;
        self.mkdir(&dir)?;
        for (name, text) in [
            ("profile.txt", &profile),
            ("vice.ini", &ini),
            (SETTINGS, &settings),
        ] {
            let file = format!("{dir}/{name}");
            let (vol, p) = split_vol(&file)?;
            let q = [("vol", vol), ("path", p.as_str())];
            self.command("/api/fs/save", &q, Body::Bytes(text.as_bytes()))?;
        }
        if running && !logs_to_file(&cmdline) {
            // „Already running“: Das laufende Profil liest nur ein Neustart neu ein.
            self.restart("/api/reboot", &[], PROFILE)?;
            return Ok(true);
        }
        if running {
            // Mit Protokoll in eine Datei blieb BMC64 5.6.1 beim VC20 nach `/api/reboot` zweimal hängen (Pi 3B+, 2026-12-27),
            // beim Profilwechsel nicht (dort am Pi geprüft): erst ins Hauptprofil, von dort neu starten.
            self.restart("/api/profiles/start", &[("id", "main")], "main")?;
            self.wait_for_profile("main", Duration::from_secs(90))?;
        }
        let q = [("id", PROFILE), ("once", "1")];
        self.restart("/api/profiles/start", &q, PROFILE)?;
        Ok(true)
    }

    fn command(&self, path: &str, query: &[(&str, &str)], body: Body) -> Result<()> {
        self.call("POST", path, query, body, true, 64 * 1024)
            .map(|_| ())
    }

    /// Einstellungsdatei des Profils, sonst die im Hauptordner der Karte; leer, wenn es keine gibt.
    fn card_file(&self, profile: &str, name: &str) -> String {
        let read = |path: String| self.download(&path, 1 << 20).ok();
        (profile != "main")
            .then(|| read(format!("/SD/profiles/{profile}/{name}")))
            .flatten()
            .or_else(|| read(format!("/SD/{name}")))
            .map(|d| String::from_utf8_lossy(&d).into_owned())
            .unwrap_or_default()
    }

    /// Liegen die ROMs des Plus/4 und des Laufwerks auf der Karte? BMC64 liefert sie nicht mit. Fehlt eines der ersten
    /// vier, bleibt der Pi nach dem Umschalten mit „Emulator failed to start“ stehen und ist nicht mehr im Netz.
    fn check_plus4_roms(&self, ntsc: bool, drive: u32) -> Result<()> {
        let mut files = self.list("/SD/PLUS4").unwrap_or_default();
        files.extend(self.list("/SD/DRIVES").unwrap_or_default());
        let kernal = if ntsc { "kernal.005" } else { "kernal" };
        let missing: Vec<&str> = [kernal, "basic", "3plus1lo", "3plus1hi", drive_rom(drive)]
            .into_iter()
            .filter(|rom| {
                !files
                    .iter()
                    .any(|f| !f.is_dir && f.name.eq_ignore_ascii_case(rom))
            })
            .collect();
        if missing.is_empty() {
            return Ok(());
        }
        let missing = missing.join(", ");
        bail!(tr!(
            "Auf der BMC64-Karte fehlen ROMs für den Plus/4 ({missing}) im Ordner PLUS4. Ohne sie startet BMC64 dieses Spiel nicht. Bitte zuerst dort ablegen.",
            "ROMs for the Plus/4 ({missing}) are missing from the PLUS4 folder on the BMC64 card. BMC64 cannot launch this game without them. Please put them there first."
        ))
    }
}

fn key(line: &str) -> &str {
    line.split('=').next().unwrap_or("").trim()
}

fn value(text: &str, name: &str) -> Option<u32> {
    text.lines()
        .find(|l| key(l) == name)
        .and_then(|l| l.split_once('=')?.1.trim().parse().ok())
}

/// Laufwerk 8 für dieses Format: das eingestellte, wenn es die Diskette lesen kann. 1542 steht für die 1541-II.
fn drive_for(format: &str, have: Option<u32>) -> u32 {
    match (format, have) {
        ("D81", _) => 1581,
        ("D71", Some(d @ (1571 | 1573))) => d,
        ("D71", _) => 1571,
        (_, Some(d @ (1540 | 1541 | 1542 | 1551 | 1570 | 1571 | 1573))) => d,
        _ => 1542,
    }
}

fn drive_rom(drive: u32) -> &'static str {
    match drive {
        1540 => "dos1540",
        1541 => "dos1541",
        1551 => "dos1551",
        1570 => "dos1570",
        1571 => "dos1571",
        1573 => "d1571cr",
        1581 => "dos1581",
        _ => "d1541II",
    }
}

/// Maschine für das Profil („Plus4/PAL/HDMI“) mit Bildnorm und Ausgang aus `machine_timing` in `cmdline.txt`. Mit
/// „Plus4“ allein nähme BMC64 den ersten Eintrag aus `machines.txt`, und der ist NTSC.
fn machine_entry(cmdline: &str) -> String {
    let timing = cmdline
        .split_whitespace()
        .find_map(|w| w.strip_prefix("machine_timing="))
        .unwrap_or("")
        .to_ascii_lowercase();
    let norm = if timing.starts_with("ntsc") {
        "NTSC"
    } else {
        "PAL"
    };
    match timing.split_once('-').map(|t| t.1) {
        Some("hdmi") => format!("Plus4/{norm}/HDMI"),
        Some("composite") => format!("Plus4/{norm}/Composite"),
        _ => format!("Plus4/{norm}"),
    }
}

/// Zeilen im Abschnitt `[PLUS4]` einer `vice.ini`.
fn section(ini: &str) -> String {
    ini.lines()
        .skip_while(|l| !l.trim().eq_ignore_ascii_case("[PLUS4]"))
        .skip(1)
        .take_while(|l| !l.trim().starts_with('['))
        .flat_map(|l| [l, "\n"])
        .collect()
}

/// Passt der laufende Plus/4 schon? Fehlende Angaben sind die Vorgaben von VICE (64 KB, `,8,1`).
fn fits(ini: &str, settings: &str, setup: Setup) -> bool {
    let s = section(ini);
    let have = value(settings, "drive_type_8");
    // Bänder brauchen kein Laufwerk.
    let drive = matches!(setup.disk, "TAP" | "T64") || have == Some(drive_for(setup.disk, have));
    drive
        && setup
            .fast_load
            .is_none_or(|b| (value(&s, FAST_LOAD) == Some(1)) == b)
        && value(&s, "RamSize").unwrap_or(64) == setup.ram
        && setup
            .basic_load
            .is_none_or(|b| (value(&s, "AutostartBasicLoad") == Some(1)) == b)
}

/// `vice.ini` des Nutzers mit Speicher, Laufwerk 8 und Ladeart im Abschnitt `[PLUS4]`; andere Abschnitte bleiben gleich.
fn ini(ini: &str, setup: Setup, drive: u32) -> String {
    let mut set = vec![
        ("RamSize", setup.ram),
        ("Drive8Type", drive),
        ("FileSystemDevice8", 0),
    ];
    if let Some(b) = setup.fast_load {
        set.extend([("VirtualDevices", 1), (FAST_LOAD, b.into())]);
    }
    if let Some(b) = setup.basic_load {
        set.push(("AutostartBasicLoad", b.into()));
    }
    let set_lines: String = set.iter().map(|(k, v)| format!("{k}={v}\n")).collect();
    let mut out = String::new();
    let (mut inside, mut found) = (false, false);
    for line in ini.lines() {
        if line.trim().starts_with('[') {
            inside = line.trim().eq_ignore_ascii_case("[PLUS4]");
        } else if inside && set.iter().any(|(k, _)| *k == key(line)) {
            continue;
        }
        out.push_str(line);
        out.push('\n');
        if inside && !found {
            found = true;
            out.push_str(&set_lines);
        }
    }
    if !found {
        out.push_str("\n[PLUS4]\n");
        out.push_str(&set_lines);
    }
    out
}

/// BMC64s eigene Einstellungen für den Plus/4: Laufwerk 8, dazu Netzwerk und Web UI der laufenden Maschine (`current`) –
/// beides gilt je Maschine und ist ab Werk aus. Gibt es noch keine Plus/4-Einstellungen (`own`), kommen auch
/// Joystickports, Eingabegeräte und Lautstärke von dort.
fn settings(own: &str, current: &str, drive: u32) -> String {
    let net = |k: &str| matches!(k, "network_device" | "webui_enabled" | "webui_pin");
    let devices = |k: &str| {
        k.starts_with("usb_")
            || k.starts_with("keyboard_layout")
            || matches!(k, "port_1" | "port_2" | "volume")
    };
    let fresh = own.trim().is_empty();
    let source = if fresh { current } else { own };
    let has_net = |k: &str| current.lines().any(|l| key(l) == k);
    let mut out: Vec<String> = source
        .lines()
        .filter(|l| {
            let k = key(l);
            k != "drive_type_8" && !(net(k) && has_net(k)) && (!fresh || devices(k))
        })
        .chain(current.lines().filter(|l| net(key(l))))
        .map(String::from)
        .collect();
    out.push(format!("drive_type_8={drive}"));
    out.join("\n") + "\n"
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::{BufRead, BufReader, Read, Write};
    use std::sync::{Arc, Mutex};

    const PRG: Setup = Setup {
        ram: 64,
        basic_load: Some(true),
        fast_load: Some(true),
        disk: "PRG",
    };
    const C64_SETTINGS: &str = "port_1=0\nport_2=1\nusb_0=3\nusb_btn_0=1\nusb_btn_0=17\nnetwork_device=1\nwebui_enabled=1\nwebui_pin=\npalette=4\nvolume=80\ndrive_type_8=1581\n";

    #[test]
    fn vice_ini_nur_im_plus4_abschnitt() {
        let user = "[C64]\nDrive8Type=1541\n\n[PLUS4]\nRamSize=64\nSidModel=0\nFileSystemDevice8=1\n[VIC20]\nRamSize=9\n";
        let neu = ini(user, Setup { ram: 16, ..PRG }, 1551);
        assert_eq!(
            neu,
            "[C64]\nDrive8Type=1541\n\n[PLUS4]\nRamSize=16\nDrive8Type=1551\nFileSystemDevice8=0\nVirtualDevices=1\nAutostartHandleTrueDriveEmulation=1\nAutostartBasicLoad=1\n\
             SidModel=0\n[VIC20]\nRamSize=9\n"
        );
        assert_eq!(ini(&neu, Setup { ram: 16, ..PRG }, 1551), neu);
        assert!(ini("[C64]\nA=1\n", PRG, 1542).ends_with(
            "\n[PLUS4]\nRamSize=64\nDrive8Type=1542\nFileSystemDevice8=0\nVirtualDevices=1\nAutostartHandleTrueDriveEmulation=1\nAutostartBasicLoad=1\n"
        ));
    }

    #[test]
    fn netzwerk_kommt_von_der_laufenden_maschine() {
        assert_eq!(
            settings("", C64_SETTINGS, 1542),
            "port_1=0\nport_2=1\nusb_0=3\nusb_btn_0=1\nusb_btn_0=17\nvolume=80\nnetwork_device=1\nwebui_enabled=1\nwebui_pin=\ndrive_type_8=1542\n"
        );
        let own = "port_1=2\nnetwork_device=0\nwebui_enabled=0\ndrive_type_8=1551\n";
        let neu = settings(own, C64_SETTINGS, 1551);
        assert_eq!(
            neu,
            "port_1=2\nnetwork_device=1\nwebui_enabled=1\nwebui_pin=\ndrive_type_8=1551\n"
        );
        assert_eq!(settings(&neu, &neu, 1551), neu, "mehrfach gleich");
    }

    #[test]
    fn laufwerk_und_bildnorm() {
        assert_eq!(drive_for("PRG", None), 1542);
        assert_eq!(drive_for("D64", Some(0)), 1542);
        assert_eq!(drive_for("D64", Some(1551)), 1551);
        assert_eq!(drive_for("D64", Some(1581)), 1542);
        assert_eq!(drive_for("D71", Some(1551)), 1571);
        assert_eq!(drive_for("D81", Some(1551)), 1581);
        let m = |t: &str| machine_entry(&format!("fast=true machine_timing={t} enable_wifi=1\n"));
        assert_eq!(m("pal-hdmi"), "Plus4/PAL/HDMI");
        assert_eq!(m("ntsc-composite"), "Plus4/NTSC/Composite");
        assert_eq!(m("pal-custom"), "Plus4/PAL");
        assert_eq!(machine_entry(""), "Plus4/PAL");
    }

    #[test]
    fn foto_eine_zeile_tiefer() {
        let y = |p: &str| super::super::screen_rect(384, 240, first_line(p));
        assert_eq!(y("/screencaptures/PLUS4/000001-x.png"), Some((32, 20)));
        assert_eq!(y("/screencaptures/C64/000001-x.png"), Some((32, 19)));
    }

    #[test]
    fn passt_der_laufende_plus4() {
        let ini = "[PLUS4]\nRamSize=64\nAutostartHandleTrueDriveEmulation=1\nAutostartBasicLoad=1\n[C64]\nRamSize=16\n";
        let s = "drive_type_8=1551\n";
        assert!(fits(ini, s, PRG));
        assert!(!fits(ini, s, Setup { ram: 16, ..PRG }));
        assert!(!fits(ini, s, Setup { disk: "D81", ..PRG }));
        assert!(!fits(ini, "drive_type_8=0\n", PRG));
        let disk = Setup {
            disk: "D64",
            fast_load: Some(false),
            ..PRG
        };
        assert!(!fits(ini, s, disk), "Disketten mit echtem Laufwerk");
        assert!(fits(&ini.replace("Emulation=1", "Emulation=0"), s, disk));
        assert!(!fits("", s, PRG), "Vorgabe lädt mit ,8,1");
        let band = Setup {
            basic_load: None,
            fast_load: None,
            disk: "TAP",
            ..PRG
        };
        assert!(fits("", "", band));
    }

    /// Adresse und Rumpf aller POSTs.
    type Calls = Arc<Mutex<Vec<(String, String)>>>;

    /// Schein-BMC64: Statusantwort, Dateien der Karte (Pfad → Inhalt), ROMs in `/PLUS4`; merkt sich alle POSTs.
    fn mock(
        status: &'static str,
        files: &'static [(&'static str, &'static str)],
        roms: &'static [&'static str],
    ) -> (String, Calls) {
        let l = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = l.local_addr().unwrap().to_string();
        let calls = Arc::new(Mutex::new(Vec::new()));
        let log = calls.clone();
        std::thread::spawn(move || {
            let mut status = status.to_string();
            // Aus dem laufenden Profil heraus gehen die Antworten auf die Starts verloren, wie es am Pi vorkam.
            let lost = status.contains(PROFILE);
            for mut s in l.incoming().flatten() {
                let mut r = BufReader::new(s.try_clone().unwrap());
                let mut line = String::new();
                r.read_line(&mut line).unwrap();
                let (mut len, mut web) = (0usize, false);
                loop {
                    let mut h = String::new();
                    r.read_line(&mut h).unwrap();
                    let h = h.trim().to_ascii_lowercase();
                    if h.is_empty() {
                        break;
                    }
                    if let Some(n) = h.strip_prefix("content-length:") {
                        len = n.trim().parse().unwrap();
                    }
                    web |= h == "x-bmc64-web: 1";
                }
                let mut body = vec![0; len];
                r.read_exact(&mut body).unwrap();
                let target = line.split(' ').nth(1).unwrap().replace("%2F", "/");
                let path = target.split("path=").nth(1).unwrap_or("").to_string();
                let answer = if target == "/api/status" {
                    Some(status.clone())
                } else if target.starts_with("/api/fs/list") {
                    let e: Vec<_> = if path == "/PLUS4" { roms } else { &[] }
                        .iter()
                        .map(|n| serde_json::json!({"name":n,"size":1,"dir":false}))
                        .collect();
                    Some(serde_json::json!({ "entries": e }).to_string())
                } else if target.starts_with("/api/fs/download") {
                    files.iter().find(|f| f.0 == path).map(|f| f.1.to_string())
                } else {
                    Some(String::new())
                };
                if line.starts_with("POST") {
                    assert!(web || target.starts_with("/api/fs/autostart"), "{target}");
                    let start = target.contains("/api/profiles/start");
                    if target.ends_with("start?id=main") {
                        status = status.replace(PROFILE, "main");
                    } else if start {
                        status = status.replace("\"main\"", &format!("\"{PROFILE}\""));
                    }
                    log.lock()
                        .unwrap()
                        .push((target, String::from_utf8(body).unwrap()));
                    if start && lost {
                        continue;
                    }
                }
                let (code, answer) = answer.map_or((404, String::new()), |a| (200, a));
                let _ = write!(
                    s,
                    "HTTP/1.1 {code} X\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{answer}",
                    answer.len()
                );
            }
        });
        (addr, calls)
    }

    const ROMS: &[&str] = &["KERNAL", "basic", "3plus1lo", "3plus1hi", "d1541II"];
    const C64_CARD: &[(&str, &str)] = &[
        ("/settings.txt", C64_SETTINGS),
        ("/cmdline.txt", "fast=true machine_timing=pal-hdmi\n"),
        ("/vice.ini", "[C64]\nSidModel=1\n"),
    ];
    const AS_C64: &str = r#"{"hostname":"bmc64","machine":"C64","profile_id":"main","caps":{"settings":"/settings.txt"}}"#;

    #[test]
    fn umschalten_vom_c64() {
        let (addr, calls) = mock(AS_C64, C64_CARD, ROMS);
        assert!(
            Bmc64::new(&addr, "")
                .start_plus4(PRG, "/SD/Breadbin/Spiel.prg")
                .unwrap()
        );
        let c = calls.lock().unwrap().clone();
        assert_eq!(c.len(), 6, "{c:?}");
        assert!(c[2].0.ends_with("/profiles/breadbin-plus4/profile.txt"));
        assert!(c[2].1.contains("autostart=SD:/Breadbin/Spiel.prg\n"));
        assert!(c[2].1.contains("machine=Plus4/PAL/HDMI\nstart=once\n"));
        assert!(c[3].1.contains("[PLUS4]\nRamSize=64\nDrive8Type=1542\n"));
        assert!(c[4].0.ends_with("/settings-plus4.txt"));
        assert!(c[4].1.contains("network_device=1\nwebui_enabled=1\n"));
        assert_eq!(c[5].0, "/api/profiles/start?id=breadbin-plus4&once=1");
    }

    #[test]
    fn ohne_roms_oder_netzwerk_bleibt_alles_wie_es_ist() {
        let try_it = |files, roms, setup| {
            let (addr, calls) = mock(AS_C64, files, roms);
            let e = Bmc64::new(&addr, "")
                .start_plus4(setup, "/SD/x.prg")
                .unwrap_err()
                .to_string();
            assert!(calls.lock().unwrap().is_empty(), "nichts geschrieben");
            e
        };
        let e = try_it(C64_CARD, &["PUT_ROMS_HERE"], PRG);
        assert!(
            e.contains("kernal, basic, 3plus1lo, 3plus1hi, d1541II"),
            "{e}"
        );
        let e = try_it(C64_CARD, ROMS, Setup { disk: "D81", ..PRG });
        assert!(e.contains("(dos1581)"), "{e}");
        let e = try_it(&C64_CARD[1..], ROMS, PRG);
        assert!(e.contains("Netz") || e.contains("network"), "{e}");
    }

    #[test]
    fn laufender_plus4_startet_direkt_oder_neu() {
        const RUNNING: &str = r#"{"hostname":"bmc64","machine":"Plus4","profile_id":"breadbin-plus4","caps":{"settings":"/settings-plus4.txt"}}"#;
        const CARD: &[(&str, &str)] = &[
            (
                "/profiles/breadbin-plus4/vice.ini",
                "[PLUS4]\nRamSize=64\nAutostartHandleTrueDriveEmulation=1\nAutostartBasicLoad=1\n",
            ),
            (
                "/profiles/breadbin-plus4/settings-plus4.txt",
                "network_device=1\nwebui_enabled=1\ndrive_type_8=1542\n",
            ),
        ];
        let (addr, calls) = mock(RUNNING, CARD, ROMS);
        let c = Bmc64::new(&addr, "");
        assert!(!c.start_plus4(PRG, "/SD/x.prg").unwrap());
        assert!(calls.lock().unwrap()[0].0.starts_with("/api/fs/autostart"));
        assert!(
            c.start_plus4(Setup { ram: 16, ..PRG }, "/SD/x.prg")
                .unwrap()
        );
        let c = calls.lock().unwrap().clone();
        assert_eq!(c.last().unwrap().0, "/api/reboot");
        assert!(!c.iter().any(|x| x.0.contains("profiles/start")));

        // Mit Protokoll in eine Datei: kein `/api/reboot`, sondern über das Hauptprofil.
        const LOGGING: &[(&str, &str)] = &[
            CARD[0],
            CARD[1],
            (
                "/cmdline.txt",
                "machine_timing=pal-hdmi enable_logging=file\n",
            ),
        ];
        let (addr, calls) = mock(RUNNING, LOGGING, ROMS);
        Bmc64::new(&addr, "")
            .start_plus4(Setup { ram: 16, ..PRG }, "/SD/x.prg")
            .unwrap();
        let c = calls.lock().unwrap().clone();
        let starts: Vec<&str> = c[5..].iter().map(|x| x.0.as_str()).collect();
        assert_eq!(
            starts,
            [
                "/api/profiles/start?id=main",
                "/api/profiles/start?id=breadbin-plus4&once=1"
            ]
        );
    }
}
