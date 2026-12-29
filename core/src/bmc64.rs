//! BMC64 (Bare-Metal-VICE für den Raspberry Pi) über die HTTP-Schnittstelle seiner Weboberfläche.
//!
//! Geprüft mit BMC64 5.5.0/5.5.2 auf einem Raspberry Pi 3B+ (Ethernet und WLAN):
//! - `GET /api/status` (Version, Maschine, startbare Endungen), `GET /api/volumes`,
//!   `GET /api/fs/list|download`, `POST /api/fs/upload|autostart|delete|mkdir`.
//! - Pfade schreibt Breadbin wie beim Ultimate mit dem Laufwerk vorne: `/SD/breadbin/x.d64`
//!   wird zu `vol=SD&path=/breadbin/x.d64`.
//! - PIN (optional) als HTTP Basic Auth, Benutzername egal.
//! - Struktur-Aufrufe (`mkdir`, rekursives Löschen) brauchen die Kopfzeile `X-BMC64-Web: 1`.
//! - Der Server bedient eine Verbindung zur Zeit: alles nacheinander.
//! - `POST /api/reset` (Hard Reset, für „Spiel beenden“) am Pi 3B+ geprüft (2026-11-24): PRG endet beim
//!   Startbildschirm, ein per Autostart gestartetes Modul startet danach wieder.
//! - Autostart setzt die Maschine immer zurück. Diskwechsel ohne Neustart und Modul-Auswerfen gibt
//!   es ab 5.5.4, das Bildschirmfoto (`POST /api/screen-capture`) ab 5.6.1 – am Pi 3B+ geprüft
//!   (2026-12-05: 384 × 240, Zuschnitt auf 320 × 200 passt, Datei auf der Karte wieder gelöscht).
//! - 5.5.0 bricht größere Uploads oft mit 400 „upload truncated“ ab (behoben ab 5.5.1): wiederholen.
//! - Dateinamen nur ASCII (Breadbin legt ohnehin `Titel_1234abcd.ext` an).

pub mod plus4;

use crate::ftp::RemoteEntry;
use crate::tr;
use crate::vc20::{Block, Memory};
use anyhow::{Context, Result, anyhow, bail};
use base64::Engine;
use serde::Serialize;
use serde_json::Value;
use std::io::Read;
use std::time::Duration;

/// Älteste Fassung, mit der Uploads zuverlässig klappen.
const MIN_GOOD_VERSION: (u32, u32, u32) = (5, 5, 1);

/// API-Fassung, für die Breadbin geschrieben ist (`api_version` in `/api/status`, siehe `docs/API.md` im
/// BMC64-Repository). Höhere Fassungen dürfen inkompatibel sein.
pub const API_VERSION: u32 = 1;

/// Profil, mit dem Breadbin VC20-Spiele startet (Ordner unter `/profiles`).
const VIC20_PROFILE: &str = "breadbin-vc20";

#[derive(Debug, Clone, Serialize, Default, PartialEq)]
pub struct Status {
    pub version: String,
    /// Laufende Maschine: C64, C128, VIC20, Plus4, Plus4Emu, Pet.
    pub machine: String,
    /// Raspberry-Pi-Modell, z. B. „Raspberry Pi 3 Model B+“.
    pub model: String,
    /// Endungen, die diese Maschine per Autostart starten kann (klein geschrieben).
    pub run: Vec<String>,
    /// `api_version` aus `/api/status`; `None` bei BMC64 bis 5.5.3 (= Fassung 1 ohne die Neuerungen von 5.5.4).
    pub api_version: Option<u32>,
    /// `caps.cart_detach`: Modul lässt sich über `POST /api/cart/detach` abziehen (ab 5.5.4).
    pub cart_detach: bool,
    /// Pfad des Disk-Abbilds in Laufwerk 8 als `/VOL/pfad`, leer ohne Diskette (ab 5.5.4).
    pub drive8: String,
    /// Pfad des eingelegten Moduls als `/VOL/pfad`, leer ohne Modul (ab 5.5.4).
    pub cart: String,
}

/// `{"vol":"SD","path":"/a/b.d64"}` → `/SD/a/b.d64`; leer, wenn nichts eingelegt ist.
fn media_path(v: &Value) -> String {
    let vol = v["vol"].as_str().unwrap_or("");
    let path = v["path"].as_str().unwrap_or("");
    if path.is_empty() {
        String::new()
    } else if vol.is_empty() {
        path.to_string()
    } else {
        format!("/{vol}/{}", path.trim_start_matches('/'))
    }
}

impl Status {
    fn from_json(v: &Value) -> Option<Status> {
        if v["hostname"].as_str() != Some("bmc64") {
            return None;
        }
        let s = |k: &str| v[k].as_str().unwrap_or("").to_string();
        Some(Status {
            version: s("version"),
            machine: s("machine"),
            model: s("model"),
            run: v["caps"]["run"]
                .as_array()
                .map(|a| {
                    a.iter()
                        .filter_map(|x| x.as_str().map(str::to_ascii_lowercase))
                        .collect()
                })
                .unwrap_or_default(),
            api_version: v["api_version"].as_u64().map(|n| n as u32),
            cart_detach: v["caps"]["cart_detach"].as_bool().unwrap_or(false),
            drive8: v["drives"]
                .as_array()
                .and_then(|a| a.iter().find(|d| d["unit"].as_u64() == Some(8)))
                .map(media_path)
                .unwrap_or_default(),
            cart: media_path(&v["cart"]),
        })
    }

    /// Kann Disketten ohne Neustart einlegen (`POST /api/drive/attach`, ab BMC64 5.5.4).
    pub fn can_attach(&self) -> bool {
        self.api_version.is_some()
    }

    /// Produktname für die Geräteliste.
    pub fn product(&self) -> String {
        if self.model.is_empty() {
            "BMC64".into()
        } else {
            format!("BMC64 ({})", self.model)
        }
    }
}

/// Hinweise zu einem BMC64: was damit nicht geht.
pub fn hints(st: &Status) -> Vec<String> {
    let mut out = Vec::new();
    if version_tuple(&st.version).is_some_and(|v| v < MIN_GOOD_VERSION) {
        out.push(tr!(
            "BMC64 {} bricht größere Uploads oft ab (behoben ab 5.5.1) – bitte BMC64 aktualisieren.",
            "BMC64 {} often aborts larger uploads (fixed in 5.5.1) – please update BMC64.",
            st.version
        ));
    }
    if !st.machine.is_empty() && st.machine != "C64" {
        out.push(tr!(
            "BMC64 läuft gerade als {}. Für ein C64-Spiel wechselt Breadbin zurück, wenn BMC64 nach dem Einschalten als C64 startet.",
            "BMC64 is currently running as {}. For a C64 game Breadbin switches back if BMC64 starts as a C64 after power-on.",
            st.machine
        ));
    }
    if st.api_version.is_some_and(|v| v > API_VERSION) {
        out.push(tr!(
            "BMC64 {} hat eine neuere Schnittstelle, als Breadbin kennt – falls etwas nicht klappt, bitte Breadbin aktualisieren.",
            "BMC64 {} has a newer interface than Breadbin knows – if something does not work, please update Breadbin.",
            st.version
        ));
    }
    if st.can_attach() {
        if version_tuple(&st.version).is_some_and(|v| v < (5, 6, 1)) {
            out.push(tr!(
                "BMC64 {} liefert keine Bildschirmfotos (ab 5.6.1).",
                "BMC64 {} provides no screenshots (5.6.1 or later can).",
                st.version
            ));
        }
    } else {
        out.push(tr!(
            "BMC64 {} kann keine Diskette ohne Neustart wechseln (ab 5.5.4) und liefert keine Bildschirmfotos. Ein eingelegtes Modul bleibt beim nächsten Start stecken – im BMC64-Menü entfernen.",
            "BMC64 {} cannot swap disks without a restart (5.5.4 or later can) and provides no screenshots. An inserted cartridge stays in for the next launch – remove it in the BMC64 menu.",
            st.version
        ));
    }
    out
}

fn version_tuple(v: &str) -> Option<(u32, u32, u32)> {
    let mut it = v
        .split(|c: char| !c.is_ascii_digit())
        .filter(|p| !p.is_empty())
        .map(|p| p.parse::<u32>().ok());
    Some((it.next()??, it.next()??, it.next().flatten().unwrap_or(0)))
}

/// `/SD/ordner/datei` → (`SD`, `/ordner/datei`); `/SD` → (`SD`, `/`).
fn split_vol(path: &str) -> Result<(&str, String)> {
    let p = path.trim_start_matches('/');
    let (vol, rest) = p.split_once('/').unwrap_or((p, ""));
    if vol.is_empty() {
        bail!(tr!(
            "Pfad {path} nennt kein Laufwerk (z. B. /SD/…)",
            "Path {path} names no drive (e.g. /SD/…)"
        ));
    }
    Ok((vol, format!("/{}", rest.trim_end_matches('/'))))
}

/// `2026-11-20T18:10:30` → 20261120181030 (wie die MLSD-Zeit beim Ultimate).
fn parse_mtime(s: &str) -> i64 {
    let digits: String = s.chars().filter(|c| c.is_ascii_digit()).take(14).collect();
    if digits.len() == 14 {
        digits.parse().unwrap_or(0)
    } else {
        0
    }
}

pub struct Bmc64 {
    agent: ureq::Agent,
    host: String,
    base: String,
    auth: Option<String>,
}

enum Body<'a> {
    None,
    Bytes(&'a [u8]),
}

impl Bmc64 {
    pub fn new(host: &str, pin: &str) -> Bmc64 {
        Self::with_timeout(host, pin, Duration::from_secs(90))
    }

    fn with_timeout(host: &str, pin: &str, timeout: Duration) -> Bmc64 {
        let agent: ureq::Agent = ureq::Agent::config_builder()
            .http_status_as_error(false)
            .timeout_global(Some(timeout))
            .timeout_connect(Some(Duration::from_secs(4).min(timeout)))
            .build()
            .into();
        let host = host.trim().to_string();
        Bmc64 {
            agent,
            base: format!("http://{host}"),
            host,
            auth: (!pin.is_empty()).then(|| {
                format!(
                    "Basic {}",
                    base64::engine::general_purpose::STANDARD.encode(format!("breadbin:{pin}"))
                )
            }),
        }
    }

    /// Ein Aufruf; gibt Status und Antwort zurück. Nicht erreichbar → verständlicher Fehler.
    fn request(
        &self,
        method: &str,
        path: &str,
        query: &[(&str, &str)],
        body: Body,
        web_header: bool,
        limit: u64,
    ) -> Result<(u16, Vec<u8>, String)> {
        let url = format!("{}{path}", self.base);
        let result = if method == "POST" {
            let mut req = self.agent.post(&url);
            for (k, v) in query {
                req = req.query(*k, *v);
            }
            if let Some(a) = &self.auth {
                req = req.header("Authorization", a);
            }
            if web_header {
                req = req.header("X-BMC64-Web", "1");
            }
            match body {
                Body::None => req.send_empty(),
                Body::Bytes(b) => req
                    .header("Content-Type", "application/octet-stream")
                    .send(b),
            }
        } else {
            let mut req = self.agent.get(&url);
            for (k, v) in query {
                req = req.query(*k, *v);
            }
            if let Some(a) = &self.auth {
                req = req.header("Authorization", a);
            }
            req.call()
        };
        let mut resp = match result {
            Ok(r) => r,
            Err(ureq::Error::Io(e)) => {
                return Err(crate::ftp::unreachable_error(&self.host, &e, "Web UI"));
            }
            Err(ureq::Error::Timeout(_)) | Err(ureq::Error::HostNotFound) => {
                return Err(anyhow!(tr!(
                    "Gerät {} ist nicht erreichbar – ist es eingeschaltet und im selben Netz?",
                    "Device {} is not reachable – is it switched on and on the same network?",
                    self.host
                )));
            }
            Err(e) => {
                return Err(anyhow!(tr!(
                    "Gerät {} antwortet nicht: {e}",
                    "Device {} does not answer: {e}",
                    self.host
                )));
            }
        };
        let status = resp.status().as_u16();
        let realm = resp
            .headers()
            .get("www-authenticate")
            .and_then(|v| v.to_str().ok())
            .unwrap_or("")
            .to_string();
        let mut data = Vec::new();
        resp.body_mut()
            .with_config()
            .limit(limit + 1)
            .reader()
            .take(limit + 1)
            .read_to_end(&mut data)?;
        if data.len() as u64 > limit {
            bail!(tr!(
                "Datei ist zu groß (über {} MB)",
                "File is too large (over {} MB)",
                limit / (1024 * 1024)
            ));
        }
        Ok((status, data, realm))
    }

    /// Wie `request`, aber nur 2xx gilt; sonst Fehler mit dem Text des Geräts.
    fn call(
        &self,
        method: &str,
        path: &str,
        query: &[(&str, &str)],
        body: Body,
        web_header: bool,
        limit: u64,
    ) -> Result<Vec<u8>> {
        let (status, data, _) = self.request(method, path, query, body, web_header, limit)?;
        if (200..300).contains(&status) {
            return Ok(data);
        }
        Err(status_error(status, &data))
    }

    fn json(&self, path: &str, query: &[(&str, &str)]) -> Result<Value> {
        let data = self.call("GET", path, query, Body::None, false, 16 * 1024 * 1024)?;
        serde_json::from_slice(&data).map_err(|e| {
            anyhow!(tr!(
                "Unerwartete Antwort von BMC64: {e}",
                "Unexpected answer from BMC64: {e}"
            ))
        })
    }

    pub fn status(&self) -> Result<Status> {
        Status::from_json(&self.json("/api/status", &[])?)
            .ok_or_else(|| anyhow!(tr!("{} ist kein BMC64.", "{} is not a BMC64.", self.host)))
    }

    /// Laufwerke: `SD`, dazu eingesteckte USB-Sticks (`USB`, …).
    pub fn volumes(&self) -> Result<Vec<String>> {
        let v = self.json("/api/volumes", &[])?;
        Ok(v["volumes"]
            .as_array()
            .map(|a| {
                a.iter()
                    .filter_map(|x| x["id"].as_str().map(str::to_string))
                    .collect()
            })
            .unwrap_or_default())
    }

    /// Einträge eines Ordners; `/` liefert die Laufwerke als Ordner.
    pub fn list(&self, path: &str) -> Result<Vec<RemoteEntry>> {
        if path.trim_matches('/').is_empty() {
            return Ok(self
                .volumes()?
                .into_iter()
                .map(|name| RemoteEntry {
                    name,
                    is_dir: true,
                    size: 0,
                    modify: 0,
                })
                .collect());
        }
        let (vol, p) = split_vol(path)?;
        let v = self.json("/api/fs/list", &[("vol", vol), ("path", &p)])?;
        if v["truncated"].as_bool() == Some(true) {
            bail!(tr!(
                "Ordner {path} hat zu viele Einträge für BMC64 – bitte auf Unterordner verteilen.",
                "Folder {path} has too many entries for BMC64 – please split it into subfolders."
            ));
        }
        Ok(v["entries"]
            .as_array()
            .map(|a| {
                a.iter()
                    .filter_map(|e| {
                        Some(RemoteEntry {
                            name: e["name"].as_str()?.to_string(),
                            is_dir: e["dir"].as_bool().unwrap_or(false),
                            size: e["size"].as_u64().unwrap_or(0),
                            modify: parse_mtime(e["mtime"].as_str().unwrap_or("")),
                        })
                    })
                    .filter(|e| e.name != "." && e.name != "..")
                    .collect()
            })
            .unwrap_or_default())
    }

    pub fn download(&self, path: &str, limit: u64) -> Result<Vec<u8>> {
        let (vol, p) = split_vol(path)?;
        self.call(
            "GET",
            "/api/fs/download",
            &[("vol", vol), ("path", &p)],
            Body::None,
            false,
            limit,
        )
    }

    /// Lädt eine Datei hoch (überschreibt). Abgebrochene Uploads (BMC64 5.5.0) werden wiederholt.
    pub fn upload(&self, path: &str, data: &[u8]) -> Result<()> {
        let (vol, p) = split_vol(path)?;
        let mut last = None;
        for attempt in 0..3 {
            if attempt > 0 {
                std::thread::sleep(Duration::from_millis(500 * attempt));
            }
            let (status, body, _) = self.request(
                "POST",
                "/api/fs/upload",
                &[("vol", vol), ("path", &p), ("overwrite", "1")],
                Body::Bytes(data),
                false,
                64 * 1024,
            )?;
            if (200..300).contains(&status) {
                return Ok(());
            }
            let err = status_error(status, &body);
            if !(status == 400 && String::from_utf8_lossy(&body).contains("truncated")) {
                return Err(err);
            }
            last = Some(err);
        }
        Err(last.unwrap())
    }

    /// Startet eine Datei wie der Menüpunkt „Autostart“ – setzt die Maschine zurück.
    pub fn autostart(&self, path: &str) -> Result<()> {
        let (vol, p) = split_vol(path)?;
        self.call(
            "POST",
            "/api/fs/autostart",
            &[("vol", vol), ("path", &p)],
            Body::None,
            false,
            64 * 1024,
        )
        .map(|_| ())
    }

    /// Hard Reset der Emulation (`POST /api/reset`). Ein per Autostart eingelegtes Modul bleibt
    /// stecken; abziehen geht erst ab 5.5.4 (`detach_cartridge`).
    pub fn reset(&self) -> Result<()> {
        self.call("POST", "/api/reset", &[], Body::None, false, 64 * 1024)
            .map(|_| ())
    }

    /// Legt ein Disk-Abbild in Laufwerk 8 ein, ohne Reset (`POST /api/drive/attach`, ab 5.5.4).
    /// BMC64 nimmt den Auftrag nur an (202); danach prüft Breadbin über `/api/status`, ob die
    /// Diskette wirklich in Laufwerk 8 liegt.
    pub fn attach_disk(&self, path: &str) -> Result<()> {
        let (vol, p) = split_vol(path)?;
        let mut tries = 0;
        loop {
            let (status, data, _) = self.request(
                "POST",
                "/api/drive/attach",
                &[("unit", "8"), ("vol", vol), ("path", &p)],
                Body::None,
                true,
                64 * 1024,
            )?;
            // 503: schon vier Laufwerks-/Modulaufträge in der Warteschlange – kurz warten.
            if status == 503 && tries < 5 {
                tries += 1;
                std::thread::sleep(Duration::from_millis(400));
                continue;
            }
            if !(200..300).contains(&status) {
                return Err(status_error(status, &data));
            }
            break;
        }
        let want = format!("/{vol}/{}", p.trim_start_matches('/'));
        for _ in 0..20 {
            std::thread::sleep(Duration::from_millis(250));
            if let Ok(st) = self.status()
                && st.drive8.eq_ignore_ascii_case(&want)
            {
                return Ok(());
            }
        }
        bail!(tr!(
            "BMC64 hat die Diskette nicht in Laufwerk 8 übernommen – ist Laufwerk 8 im BMC64-Menü eingeschaltet?",
            "BMC64 did not take the disk into drive 8 – is drive 8 enabled in the BMC64 menu?"
        ))
    }

    /// Liegen die ROMs des VC20 auf der Karte? BMC64 liefert sie nicht mit. Ohne sie bleibt der Pi nach dem Umschalten mit
    /// „Emulator failed to start“ stehen, ist nicht mehr im Netz und startet auch danach wieder so (am Pi 3B+ passiert).
    pub fn check_vic20_roms(&self) -> Result<()> {
        let files = self.list("/SD/VIC20").unwrap_or_default();
        let missing: Vec<&str> = ["basic", "kernal", "chargen"]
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
            "Auf der BMC64-Karte fehlen die ROMs des VC20 ({missing}) im Ordner VIC20. Ohne sie startet BMC64 nicht als VC20. Bitte zuerst dort ablegen.",
            "The VIC-20 ROMs ({missing}) are missing from the VIC20 folder on the BMC64 card. BMC64 cannot start as a VIC-20 without them. Please put them there first."
        ))
    }

    /// Startet eine Datei mit einer Speicherstufe des VC20. Die lässt sich nur in den Einstellungen wählen, darum
    /// legt Breadbin ein eigenes Profil `breadbin-vc20` aus den Einstellungen des Nutzers an und startet BMC64 einmalig
    /// damit; nach dem Ausschalten gilt wieder das bisherige. Am Pi 3B+ mit 5.6.1 geprüft, auch der Wechsel
    /// vom C64 (2026-12-27). Vorher [`Self::check_vic20_roms`].
    ///
    /// `parts`: Teile eines Moduls als Dateien auf dem Gerät. Fern einlegen kann BMC64 beim VC20 nichts, liest aus der
    /// `vice.ini` aber ein festes Modul. `path` ist die Datei, die danach geladen wird (bei Modulen meist keine).
    pub fn start_vic20(
        &self,
        memory: Memory,
        path: Option<&str>,
        parts: &[(Block, String)],
    ) -> Result<()> {
        let raw = self.json("/api/status", &[])?;
        let active = raw["profile_id"].as_str().unwrap_or("");
        if active.is_empty() {
            bail!(tr!(
                "Dafür braucht BMC64 Profile – bitte BMC64 aktualisieren.",
                "This needs BMC64 profiles – please update BMC64."
            ));
        }
        let running = active == VIC20_PROFILE;
        let on_card = |path: &str| split_vol(path).map(|(vol, p)| format!("{vol}:{p}"));
        let autostart = path.map(on_card).transpose()?;
        let parts = parts
            .iter()
            .map(|(b, p)| Ok((*b, on_card(p)?)))
            .collect::<Result<Vec<_>>>()?;
        let dir = format!("/SD/profiles/{VIC20_PROFILE}");
        // Vorlage: das laufende Profil des Nutzers, sonst seine Dateien im Hauptordner der Karte.
        let base = if active == "main" || running {
            "/SD".to_string()
        } else {
            format!("/SD/profiles/{active}")
        };
        let read = |name: &str| -> Result<String> {
            Ok(match self.download(&format!("{base}/{name}"), 1 << 20) {
                Ok(d) => String::from_utf8_lossy(&d).into_owned(),
                Err(_) if base == "/SD" => String::new(),
                Err(_) => self
                    .download(&format!("/SD/{name}"), 1 << 20)
                    .map(|d| String::from_utf8_lossy(&d).into_owned())
                    .unwrap_or_default(),
            })
        };
        let ini = vic20_ini(&read("vice.ini")?, memory, &parts);
        // Das Netzwerk stellt BMC64 je Maschine ein, ab Werk ist es aus: von der laufenden Maschine übernehmen, sonst
        // wäre der Pi nach dem Wechsel nicht mehr erreichbar.
        let current = raw["caps"]["settings"]
            .as_str()
            .unwrap_or("/settings.txt")
            .trim_start_matches('/');
        let current = match self.download(&format!("/SD/profiles/{active}/{current}"), 1 << 20) {
            Ok(d) if active != "main" => String::from_utf8_lossy(&d).into_owned(),
            _ => self
                .download(&format!("/SD/{current}"), 1 << 20)
                .map(|d| String::from_utf8_lossy(&d).into_owned())
                .unwrap_or_default(),
        };
        let settings = vic20_settings(&read("settings-vic20.txt")?, &current);
        // Bildnorm und Ausgang wie bisher: Mit „VIC20“ allein nähme BMC64 den ersten Eintrag aus `machines.txt` (NTSC).
        let cmdline = self
            .download("/SD/cmdline.txt", 64 * 1024)
            .unwrap_or_default();
        let cmdline = String::from_utf8_lossy(&cmdline);
        let machine = vic20_machine(&cmdline);
        let mut profile = format!("name=Breadbin VC20\nmachine={machine}\nstart=once\n");
        if let Some(a) = autostart {
            profile.push_str(&format!("autostart={a}\n"));
        }
        self.mkdir("/SD/profiles")?;
        self.mkdir(&dir)?;
        self.save(&format!("{dir}/profile.txt"), profile.as_bytes())?;
        self.save(&format!("{dir}/vice.ini"), ini.as_bytes())?;
        self.save(&format!("{dir}/settings-vic20.txt"), settings.as_bytes())?;
        if running && !logs_to_file(&cmdline) {
            // „Already running“: das laufende Profil liest ein Neustart neu ein.
            return self.restart("/api/reboot", &[], VIC20_PROFILE);
        }
        if running {
            // Mit Protokoll in eine Datei bleibt BMC64 5.6.1 bei `/api/reboot` hängen (am Pi 3B+ zweimal, 2026-12-27), beim
            // Profilwechsel nicht: erst zurück ins übliche Profil (meist das Hauptprofil), von dort neu starten.
            let active = self
                .download("/SD/profiles/active.txt", 64 * 1024)
                .unwrap_or_default();
            let active = String::from_utf8_lossy(&active);
            let usual = value(&active, "profile")
                .filter(|p| *p != VIC20_PROFILE)
                .unwrap_or("main");
            self.start_profile(usual, false)?;
            self.wait_for_profile(usual, Duration::from_secs(90))?;
        }
        self.start_profile(VIC20_PROFILE, true)
    }

    /// Wechselt für ein C64-Spiel zurück, wenn gerade eine andere Maschine läuft: in das Profil, mit dem BMC64 nach dem
    /// Einschalten startet (Breadbin startet seine eigenen Profile nur einmalig). Ist das kein C64, bleibt alles, wie es
    /// ist, und es kommt eine Meldung. Gibt den Status nach dem Wechsel zurück. Rückweg vom VC20 am Pi 3B+ mit 5.6.1 geprüft.
    pub fn back_to_c64(&self, st: Status) -> Result<Status> {
        if runs_c64_games(&st.machine) {
            return Ok(st);
        }
        let usual = self.usual_c64_profile().with_context(|| {
            tr!(
                "BMC64 läuft gerade als {}, dieses Spiel ist für den C64. Bitte im BMC64-Menü die Maschine wechseln.",
                "BMC64 is currently running as {}, but this game is for the C64. Please switch the machine in the BMC64 menu.",
                st.machine
            )
        })?;
        self.start_profile(&usual, false)?;
        self.wait_for_profile(&usual, Duration::from_secs(90))?;
        let st = self.status()?;
        if !runs_c64_games(&st.machine) {
            bail!(tr!(
                "BMC64 ist nach dem Wechsel nicht als C64 gestartet, sondern als {}. Bitte im BMC64-Menü die Maschine wechseln.",
                "After switching, BMC64 did not start as a C64 but as {}. Please switch the machine in the BMC64 menu.",
                st.machine
            ));
        }
        Ok(st)
    }

    /// Profil, mit dem BMC64 nach dem Einschalten startet, falls es ein C64 ist und nicht schon läuft.
    fn usual_c64_profile(&self) -> Option<String> {
        let raw = self.json("/api/status", &[]).ok()?;
        let running = raw["profile_id"].as_str()?;
        let text = |path: &str| {
            self.download(path, 64 * 1024)
                .map(|d| String::from_utf8_lossy(&d).into_owned())
                .ok()
        };
        let active = text("/SD/profiles/active.txt")?;
        let usual = value(&active, "profile").unwrap_or("main");
        let machine = if usual == "main" {
            value(&active, "main_machine")?.to_string()
        } else {
            value(
                &text(&format!("/SD/profiles/{usual}/profile.txt"))?,
                "machine",
            )?
            .to_string()
        };
        let c64 = machine
            .split('/')
            .next()
            .is_some_and(|m| m.trim().eq_ignore_ascii_case("C64"));
        (c64 && usual != running).then(|| usual.to_string())
    }

    fn start_profile(&self, id: &str, once: bool) -> Result<()> {
        let mut q = vec![("id", id)];
        if once {
            q.push(("once", "1"));
        }
        self.restart("/api/profiles/start", &q, id)
    }

    /// Schickt einen Befehl, der BMC64 neu startet. Seine Antwort geht dabei manchmal verloren (am Pi 3B+ passiert,
    /// 2026-12-28): dann nicht lange darauf warten, sondern nachsehen, ob das erwartete Profil hochkommt.
    fn restart(&self, path: &str, query: &[(&str, &str)], profile: &str) -> Result<()> {
        let mut quick = Self::with_timeout(&self.host, "", Duration::from_secs(10));
        quick.auth.clone_from(&self.auth);
        match quick.request("POST", path, query, Body::None, true, 64 * 1024) {
            Ok((200..=299, ..)) => Ok(()),
            Ok((status, data, _)) => Err(status_error(status, &data)),
            Err(_) => self.wait_for_profile(profile, Duration::from_secs(90)),
        }
    }

    /// Wartet, bis BMC64 nach einem Neustart mit diesem Profil wieder antwortet.
    fn wait_for_profile(&self, id: &str, timeout: Duration) -> Result<()> {
        let mut quick = Self::with_timeout(&self.host, "", Duration::from_secs(3));
        quick.auth.clone_from(&self.auth);
        let start = std::time::Instant::now();
        while start.elapsed() < timeout {
            std::thread::sleep(Duration::from_millis(1000));
            let back = quick.json("/api/status", &[]);
            if back.is_ok_and(|v| v["profile_id"].as_str() == Some(id)) {
                return Ok(());
            }
        }
        bail!(tr!(
            "BMC64 hat sich nach dem Neustart nicht wieder gemeldet. Bitte das Gerät aus- und wieder einschalten.",
            "BMC64 did not come back after restarting. Please turn the device off and on again."
        ))
    }

    /// Schreibt eine Einstellungsdatei (`POST /api/fs/save`; legt sie auch neu an).
    fn save(&self, path: &str, data: &[u8]) -> Result<()> {
        let (vol, p) = split_vol(path)?;
        let q = [("vol", vol), ("path", p.as_str())];
        self.call(
            "POST",
            "/api/fs/save",
            &q,
            Body::Bytes(data),
            true,
            64 * 1024,
        )
        .map(|_| ())
    }

    /// Zieht das Modul ab (`POST /api/cart/detach`, ab 5.5.4). VICE setzt dabei meist zurück.
    pub fn detach_cartridge(&self) -> Result<()> {
        self.call("POST", "/api/cart/detach", &[], Body::None, true, 64 * 1024)
            .map(|_| ())
    }

    /// Bildschirmfoto als PNG (`POST /api/screen-capture`, ab 5.6.1). BMC64 speichert das Bild
    /// ungeskaliert auf der Karte; Breadbin holt es ab, löscht es dort wieder und schneidet bei
    /// `crop` den Rahmen ab (320 × 200), sonst bleibt das Bild samt Rahmen, wie BMC64 es zeigt.
    pub fn screenshot_png(&self, crop: bool) -> Result<Vec<u8>> {
        let (status, data, _) = self.request(
            "POST",
            "/api/screen-capture",
            &[],
            Body::None,
            true,
            64 * 1024,
        )?;
        match status {
            200..=299 => {}
            404 => bail!(tr!(
                "Bildschirmfotos kann BMC64 erst ab Fassung 5.6.1.",
                "BMC64 can take screenshots only from version 5.6.1."
            )),
            409 => bail!(tr!(
                "BMC64 nimmt gerade schon ein Bildschirmfoto auf – bitte gleich noch einmal versuchen.",
                "BMC64 is already taking a screenshot – please try again in a moment."
            )),
            504 => bail!(tr!(
                "BMC64 hat das Bildschirmfoto nicht rechtzeitig aufgenommen (ist das BMC64-Menü offen?).",
                "BMC64 did not take the screenshot in time (is the BMC64 menu open?)."
            )),
            _ => return Err(status_error(status, &data)),
        }
        let v: Value = serde_json::from_slice(&data).map_err(|e| {
            anyhow!(tr!(
                "Unerwartete Antwort von BMC64: {e}",
                "Unexpected answer from BMC64: {e}"
            ))
        })?;
        let path = v["path"].as_str().unwrap_or("");
        if path.is_empty() {
            bail!(tr!(
                "BMC64 nennt keinen Ort für das Bildschirmfoto.",
                "BMC64 names no location for the screenshot."
            ));
        }
        let full = format!(
            "/{}/{}",
            v["vol"].as_str().filter(|s| !s.is_empty()).unwrap_or("SD"),
            path.trim_start_matches('/')
        );
        let png = self.download(&full, 16 << 20);
        // Auf der Karte nicht sammeln lassen – auch wenn das Holen scheiterte.
        let _ = self.delete(&full);
        let img = image::load_from_memory_with_format(&png?, image::ImageFormat::Png)?.to_rgb8();
        capture_to_png(&img, crop, plus4::first_line(path))
    }

    pub fn delete(&self, path: &str) -> Result<()> {
        let (vol, p) = split_vol(path)?;
        self.call(
            "POST",
            "/api/fs/delete",
            &[("vol", vol), ("path", &p)],
            Body::None,
            false,
            64 * 1024,
        )
        .map(|_| ())
    }

    /// Legt einen Ordner an; ein schon vorhandener Ordner ist kein Fehler.
    pub fn mkdir(&self, path: &str) -> Result<()> {
        let (vol, p) = split_vol(path)?;
        let (status, body, _) = self.request(
            "POST",
            "/api/fs/mkdir",
            &[("vol", vol), ("path", &p)],
            Body::None,
            true,
            64 * 1024,
        )?;
        if (200..300).contains(&status) || self.is_dir(path)? {
            return Ok(());
        }
        Err(status_error(status, &body))
    }

    /// Gibt es diesen Ordner? (über den Elternordner bzw. die Laufwerksliste)
    pub fn is_dir(&self, path: &str) -> Result<bool> {
        let path = path.trim_end_matches('/');
        if path.is_empty() {
            return Ok(true);
        }
        let (parent, name) = path.rsplit_once('/').unwrap_or(("", path));
        let parent = if parent.is_empty() { "/" } else { parent };
        Ok(self
            .list(parent)?
            .iter()
            .any(|e| e.is_dir && e.name.eq_ignore_ascii_case(name)))
    }
}

/// Startet diese Maschine C64-Spiele? Beim C128 entscheidet BMC64 selbst; ohne Angabe wird nicht umgeschaltet.
fn runs_c64_games(machine: &str) -> bool {
    ["", "C64", "C128"]
        .iter()
        .any(|m| machine.eq_ignore_ascii_case(m))
}

/// Wert einer Zeile `name=wert` aus einer Profildatei; `None`, wenn sie fehlt oder leer ist.
fn value<'a>(text: &'a str, name: &str) -> Option<&'a str> {
    text.lines()
        .filter_map(|l| l.split_once('='))
        .find(|(k, _)| k.trim() == name)
        .map(|(_, v)| v.trim())
        .filter(|v| !v.is_empty())
}

/// Maschine für das Profil („VIC20/PAL/HDMI“) mit Bildnorm und Ausgang aus `machine_timing` in `cmdline.txt`.
fn vic20_machine(cmdline: &str) -> String {
    let timing = cmdline
        .split_whitespace()
        .find_map(|w| w.strip_prefix("machine_timing="))
        .unwrap_or("")
        .to_ascii_lowercase();
    let (norm, output) = timing.split_once('-').unwrap_or((timing.as_str(), ""));
    let norm = if norm == "ntsc" { "NTSC" } else { "PAL" };
    match output {
        "hdmi" => format!("VIC20/{norm}/HDMI"),
        "composite" => format!("VIC20/{norm}/Composite"),
        _ => format!("VIC20/{norm}"),
    }
}

/// Schreibt BMC64 sein Protokoll in eine Datei? (`cmdline.txt`; `enable_file_logging` ist die ältere Schreibweise)
fn logs_to_file(cmdline: &str) -> bool {
    cmdline.split_whitespace().any(|w| {
        matches!(
            w,
            "enable_logging=file" | "enable_file_logging=true" | "enable_file_logging=1"
        )
    })
}

/// `vice.ini` des Nutzers mit Speicherstufe, Laufwerk 8 und Autostart über `LOAD"…",8` im Abschnitt `[VIC20]`
/// (mit `,8,1` lädt BMC64 5.6.1 zwar, schickt aber kein `RUN`). Ein festes Modul des Nutzers fällt weg, die Teile aus
/// `parts` kommen hinein. VICE legt das Modul erst ein, wenn es alle acht Einstellungen gelesen hat.
fn vic20_ini(ini: &str, memory: Memory, parts: &[(Block, String)]) -> String {
    let mut set: Vec<(String, String)> = [0u8, 1, 2, 3, 5]
        .iter()
        .map(|b| {
            let on = memory.blocks().contains(b);
            (format!("RAMBlock{b}"), u8::from(on).to_string())
        })
        .collect();
    set.push(("AutostartBasicLoad".into(), "1".into()));
    if !parts.is_empty() {
        set.push(("CartridgeFile".into(), "\"\"".into()));
        set.push(("CartridgeType".into(), "1".into()));
        set.push(("CartridgeReset".into(), "1".into()));
        for b in Block::ALL {
            let file = parts.iter().find(|p| p.0 == b).map_or("", |p| p.1.as_str());
            let key = format!("GenericCartridgeFile{:04X}", b.address());
            set.push((key, format!("\"{file}\"")));
        }
    }
    let cart = |k: &str| k.starts_with("Cartridge") || k.starts_with("GenericCartridge");
    let mut out = String::new();
    let mut inside = false;
    let mut found = false;
    for line in ini.lines() {
        let l = line.trim();
        if l.starts_with('[') {
            inside = l.eq_ignore_ascii_case("[VIC20]");
            out.push_str(line);
            out.push('\n');
            if inside && !found {
                found = true;
                for (k, v) in &set {
                    out.push_str(&format!("{k}={v}\n"));
                }
            }
            continue;
        }
        let key = l.split('=').next().unwrap_or("").trim();
        if inside && (cart(key) || set.iter().any(|(k, _)| k == key)) {
            continue;
        }
        if inside && matches!(l, "Drive8Type=0" | "FileSystemDevice8=1") {
            out.push_str(if key == "Drive8Type" {
                "Drive8Type=1542\n"
            } else {
                "FileSystemDevice8=0\n"
            });
            continue;
        }
        out.push_str(line);
        out.push('\n');
    }
    if !found {
        out.push_str("\n[VIC20]\nDrive8Type=1542\n");
        for (k, v) in &set {
            out.push_str(&format!("{k}={v}\n"));
        }
    }
    out
}

/// BMC64s eigene Einstellungen für den VC20: Laufwerk 8 an (ab Werk ist es beim VC20 aus), Netzwerk und Web UI wie bei der
/// laufenden Maschine (`current`). Gibt es noch keine VC20-Einstellungen, kommen auch Eingabegeräte und Lautstärke von dort.
fn vic20_settings(s: &str, current: &str) -> String {
    let key = |l: &str| l.split('=').next().unwrap_or("").trim().to_string();
    let net = |k: &str| matches!(k, "network_device" | "webui_enabled" | "webui_pin");
    let have: Vec<&str> = current.lines().filter(|l| net(&key(l))).collect();
    let mut out: Vec<String> = Vec::new();
    if s.trim().is_empty() {
        let devices =
            |k: &str| k.starts_with("usb_") || k.starts_with("keyboard_layout") || k == "volume";
        out.extend(
            current
                .lines()
                .filter(|l| devices(&key(l)))
                .map(String::from),
        );
        // Der VC20 hat nur einen Joystickport: das Gerät aus Port 2, sonst das aus Port 1.
        let port = |n: &str| {
            current
                .lines()
                .find_map(|l| l.trim().strip_prefix(n))
                .filter(|v| *v != "0")
        };
        if let Some(v) = port("port_2=").or_else(|| port("port_1=")) {
            out.push(format!("port_1={v}"));
        }
    }
    for l in s.lines() {
        let k = key(l);
        if have.iter().any(|h| key(h) == k) {
            continue;
        }
        out.push(if l.trim() == "drive_type_8=0" {
            "drive_type_8=1542".into()
        } else {
            l.into()
        });
    }
    out.extend(have.iter().map(|l| l.to_string()));
    if !out.iter().any(|l| l.starts_with("drive_type_8=")) {
        out.push("drive_type_8=1542".into());
    }
    out.join("\n") + "\n"
}

/// Bildschirm (320 × 200) im BMC64-Foto. Das Foto ist das angezeigte Bild nach `scaling_params` in
/// `cmdline.txt`: ein mittiger Ausschnitt des PAL-Rahmens 384 × 272 (Bildschirm dort ab 32/`top`, C64: 35), 1:1.
/// Am Pi 3B+ mit 5.6.1 in der Grundeinstellung 384 × 240 → Bildschirm ab 32/19 (gemessen).
fn screen_rect(w: u32, h: u32, top: i64) -> Option<(u32, u32)> {
    // Breiter als der PAL-Rahmen des C64: VIC20 (414 × 240). Dort verschieben Spiele den Bildschirm – ganz lassen.
    if w < 320 || h < 200 || w > 384 {
        return None;
    }
    let x = (32 - (384 - w as i64) / 2).clamp(0, w as i64 - 320);
    let y = (top - (272 - h as i64) / 2).clamp(0, h as i64 - 200);
    Some((x as u32, y as u32))
}

fn capture_to_png(img: &image::RgbImage, crop: bool, top: i64) -> Result<Vec<u8>> {
    let (w, h) = img.dimensions();
    let out = match screen_rect(w, h, top) {
        Some((x, y)) if crop => image::imageops::crop_imm(img, x, y, 320, 200).to_image(),
        _ => img.clone(),
    };
    let mut buf = std::io::Cursor::new(Vec::new());
    out.write_to(&mut buf, image::ImageFormat::Png)?;
    Ok(buf.into_inner())
}

fn status_error(status: u16, body: &[u8]) -> anyhow::Error {
    let text = String::from_utf8_lossy(body);
    let msg = serde_json::from_str::<Value>(&text)
        .ok()
        .and_then(|v| v["error"].as_str().map(str::to_string))
        .unwrap_or_else(|| text.trim().chars().take(200).collect());
    if status == 401 {
        return anyhow!(tr!(
            "BMC64 verlangt eine PIN (oder sie ist falsch) – unter „Bearbeiten“ als Passwort eintragen.",
            "BMC64 requires a PIN (or it is wrong) – enter it as the password under “Edit”."
        ));
    }
    anyhow!(tr!(
        "BMC64 meldet {status}: {msg}",
        "BMC64 reports {status}: {msg}"
    ))
}

/// Ist unter `host` ein BMC64? `Ok(None)`: antwortet, ist aber keiner.
/// Mit gesetzter PIN und ohne (richtige) PIN: Fehler mit Hinweis auf die PIN.
pub fn detect(host: &str, pin: &str) -> Result<Option<Status>> {
    let c = Bmc64::with_timeout(host, pin, Duration::from_secs(6));
    let (status, data, realm) = c.request("GET", "/api/status", &[], Body::None, false, 1 << 20)?;
    if status == 401 && realm.contains("BMC64") {
        return Err(status_error(401, &data));
    }
    if !(200..300).contains(&status) {
        return Ok(None);
    }
    Ok(serde_json::from_slice::<Value>(&data)
        .ok()
        .as_ref()
        .and_then(Status::from_json))
}

/// Kurze Abfrage für Statusanzeige und Netzsuche: `Some` nur bei einem BMC64, der antwortet
/// (auch mit PIN-Sperre – dann ohne Angaben).
pub fn quick_status(host: &str, pin: &str) -> Option<Status> {
    let c = Bmc64::with_timeout(host, pin, Duration::from_millis(1500));
    let (status, data, realm) = c
        .request("GET", "/api/status", &[], Body::None, false, 1 << 20)
        .ok()?;
    if status == 401 && realm.contains("BMC64") {
        return Some(Status::default());
    }
    serde_json::from_slice::<Value>(&data)
        .ok()
        .as_ref()
        .and_then(Status::from_json)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pfade_und_zeiten() {
        assert_eq!(
            split_vol("/SD/breadbin/x.d64").unwrap(),
            ("SD", "/breadbin/x.d64".into())
        );
        assert_eq!(split_vol("/USB").unwrap(), ("USB", "/".into()));
        assert_eq!(split_vol("/SD/a/").unwrap(), ("SD", "/a".into()));
        assert!(split_vol("/").is_err());
        assert_eq!(parse_mtime("2026-11-20T18:10:30"), 20261120181030);
        assert_eq!(parse_mtime(""), 0);
    }

    #[test]
    fn status_lesen() {
        let v: Value = serde_json::from_str(
            r#"{"hostname":"bmc64","version":"5.5.2","machine":"C64","model":"Raspberry Pi 3 Model B+",
                "caps":{"run":["d64","PRG","crt"]}}"#,
        )
        .unwrap();
        let st = Status::from_json(&v).unwrap();
        assert_eq!(st.run, ["d64", "prg", "crt"]);
        assert_eq!(st.product(), "BMC64 (Raspberry Pi 3 Model B+)");
        assert_eq!(hints(&st).len(), 1, "nur der allgemeine Hinweis");
        assert!(!st.can_attach());
        assert!(st.drive8.is_empty() && st.cart.is_empty());
        let alt = Status {
            version: "5.5.0".into(),
            machine: "C128".into(),
            ..st
        };
        assert_eq!(hints(&alt).len(), 3);
        assert!(Status::from_json(&serde_json::json!({"hostname":"router"})).is_none());
        assert_eq!(version_tuple("5.5"), Some((5, 5, 0)));
        assert_eq!(version_tuple("v5.5.2-beta"), Some((5, 5, 2)));
    }

    #[test]
    fn status_ab_554() {
        let v: Value = serde_json::from_str(
            r#"{"api_version":1,"hostname":"bmc64","version":"5.5.4","machine":"C64","model":"Pi",
                "caps":{"run":["d64"],"cart_detach":true},
                "drives":[{"unit":8,"vol":"SD","path":"/games/elite.d64"},{"unit":9,"vol":"","path":""}],
                "cart":{"vol":"USB","path":"/carts/ar.crt"}}"#,
        )
        .unwrap();
        let st = Status::from_json(&v).unwrap();
        assert!(st.can_attach() && st.cart_detach);
        assert_eq!(st.drive8, "/SD/games/elite.d64");
        assert_eq!(st.cart, "/USB/carts/ar.crt");
        assert_eq!(hints(&st).len(), 1);
        let neu = Status {
            api_version: Some(2),
            ..st
        };
        assert_eq!(hints(&neu).len(), 2, "Hinweis auf neuere Schnittstelle");
    }

    /// Schein-BMC64 nach `docs/API.md`: Status, Einlegen, Modul abziehen, Bildschirmfoto (nur mit `shots`).
    /// (`drive8`, `cart`, Laufwerk 8 eingeschaltet, Aufrufe)
    type MockState = std::sync::Arc<std::sync::Mutex<(String, String, bool, Vec<String>)>>;

    struct Mock {
        addr: String,
        state: MockState,
    }

    /// Bild wie von BMC64 5.6.1 (am Pi 3B+ gemessen): 384 × 240, hellblauer Rahmen, schwarzer
    /// Bildschirm ab 32/19.
    fn capture_png() -> Vec<u8> {
        let img = image::RgbImage::from_fn(384, 240, |x, y| {
            if (32..352).contains(&x) && (19..219).contains(&y) {
                image::Rgb([0, 0, 0])
            } else {
                image::Rgb([0x6c, 0x5e, 0xb5])
            }
        });
        let mut buf = std::io::Cursor::new(Vec::new());
        img.write_to(&mut buf, image::ImageFormat::Png).unwrap();
        buf.into_inner()
    }

    fn mock(drive_on: bool) -> Mock {
        mock_with(drive_on, true)
    }

    fn mock_with(drive_on: bool, shots: bool) -> Mock {
        use std::io::{BufRead, BufReader, Write};
        let l = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = l.local_addr().unwrap().to_string();
        let state = std::sync::Arc::new(std::sync::Mutex::new((
            String::new(),
            "/carts/ar.crt".to_string(),
            drive_on,
            Vec::new(),
        )));
        let st = state.clone();
        std::thread::spawn(move || {
            for mut s in l.incoming().flatten() {
                let mut r = BufReader::new(s.try_clone().unwrap());
                let mut line = String::new();
                r.read_line(&mut line).unwrap();
                let mut web = false;
                loop {
                    let mut h = String::new();
                    r.read_line(&mut h).unwrap();
                    if h.trim().is_empty() {
                        break;
                    }
                    web |= h.to_ascii_lowercase().starts_with("x-bmc64-web: 1");
                }
                let target = line.split(' ').nth(1).unwrap_or("").to_string();
                let (path, query) = target.split_once('?').unwrap_or((&target, ""));
                let q = |k: &str| {
                    query
                        .split('&')
                        .find_map(|kv| kv.strip_prefix(&format!("{k}=")))
                        .unwrap_or("")
                        .replace("%2F", "/")
                };
                let mut g = st.lock().unwrap();
                g.3.push(path.to_string());
                let (code, body): (u16, Vec<u8>) = match path {
                    "/api/status" => (
                        200,
                        serde_json::json!({"api_version":1,"hostname":"bmc64","version":"5.5.4",
                            "machine":"C64","caps":{"run":["d64"],"cart_detach":true},
                            "drives":[{"unit":8,"vol": if g.0.is_empty() {""} else {"SD"},"path":g.0}],
                            "cart":{"vol": if g.1.is_empty() {""} else {"SD"},"path":g.1}})
                        .to_string()
                        .into_bytes(),
                    ),
                    "/api/drive/attach" | "/api/cart/detach" | "/api/screen-capture" if !web => {
                        (403, b"header".to_vec())
                    }
                    "/api/screen-capture" if shots => (
                        200,
                        br#"{"ok":true,"vol":"SD","path":"/screencaptures/C64/000001-c64.png","name":"000001-c64.png"}"#
                            .to_vec(),
                    ),
                    "/api/fs/download" if q("path") == "/screencaptures/C64/000001-c64.png" => {
                        assert_eq!(q("vol"), "SD");
                        (200, capture_png())
                    }
                    // Mit `drive_on` samt ROMs, sonst nur, was BMC64 mitliefert.
                    "/api/fs/list" if q("path") == "/VIC20" => {
                        let roms: &[&str] = if g.2 { &["KERNAL", "basic", "chargen"] } else { &[] };
                        let e: Vec<Value> = roms
                            .iter()
                            .chain(&["PUT_ROMS_HERE"])
                            .map(|n| serde_json::json!({"name":n,"size":1,"dir":false}))
                            .collect();
                        let v = serde_json::json!({"entries":e,"truncated":false});
                        (200, v.to_string().into_bytes())
                    }
                    "/api/fs/delete" => {
                        assert_eq!(q("path"), "/screencaptures/C64/000001-c64.png");
                        (200, b"{}".to_vec())
                    }
                    "/api/drive/attach" => {
                        assert_eq!(q("unit"), "8");
                        assert_eq!(q("vol"), "SD");
                        if g.2 {
                            g.0 = q("path");
                        }
                        (202, Vec::new())
                    }
                    "/api/cart/detach" => {
                        g.1.clear();
                        (202, Vec::new())
                    }
                    _ => (404, b"no such file".to_vec()),
                };
                drop(g);
                let _ = write!(
                    s,
                    "HTTP/1.1 {code} X\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                    body.len()
                );
                let _ = s.write_all(&body);
            }
        });
        Mock { addr, state }
    }

    #[test]
    fn einlegen_und_modul_abziehen() {
        let m = mock(true);
        let c = Bmc64::new(&m.addr, "");
        let st = c.status().unwrap();
        assert!(st.can_attach());
        assert_eq!(st.cart, "/SD/carts/ar.crt");
        c.attach_disk("/SD/breadbin/Spiel_1234abcd.d64").unwrap();
        assert_eq!(
            c.status().unwrap().drive8,
            "/SD/breadbin/Spiel_1234abcd.d64"
        );
        c.detach_cartridge().unwrap();
        assert!(c.status().unwrap().cart.is_empty());

        // Laufwerk 8 im Menü aus: BMC64 nimmt den Auftrag an, die Diskette landet aber nicht im Laufwerk.
        let aus = mock(false);
        let err = Bmc64::new(&aus.addr, "")
            .attach_disk("/SD/x.d64")
            .unwrap_err()
            .to_string();
        assert!(
            err.contains("Laufwerk 8") || err.contains("drive 8"),
            "{err}"
        );
        assert!(
            aus.state
                .lock()
                .unwrap()
                .3
                .iter()
                .filter(|p| *p == "/api/status")
                .count()
                >= 10
        );
    }

    #[test]
    fn bildschirm_im_bmc64_bild() {
        assert_eq!(screen_rect(384, 240, 35), Some((32, 19)));
        assert_eq!(screen_rect(384, 272, 35), Some((32, 35)));
        assert_eq!(screen_rect(320, 200, 35), Some((0, 0)));
        assert_eq!(screen_rect(352, 232, 35), Some((16, 15)));
        assert_eq!(screen_rect(160, 100, 35), None);
        assert_eq!(screen_rect(414, 240, 35), None);
    }

    #[test]
    fn vic20_profil() {
        let ini = "[C64]\nDrive8Type=0\n\n[VIC20]\nRAMBlock0=1\nDrive8Type=0\nSidModel=0\n";
        let neu = vic20_ini(ini, Memory::K16, &[]);
        assert_eq!(
            neu,
            "[C64]\nDrive8Type=0\n\n[VIC20]\nRAMBlock0=0\nRAMBlock1=1\nRAMBlock2=1\nRAMBlock3=0\nRAMBlock5=0\n\
             AutostartBasicLoad=1\nDrive8Type=1542\nSidModel=0\n"
        );
        assert_eq!(vic20_ini(&neu, Memory::K16, &[]), neu, "mehrfach gleich");
        assert!(vic20_ini("", Memory::K35, &[]).contains("[VIC20]\nDrive8Type=1542\nRAMBlock0=1"));
        // Festes Modul: alle acht Einstellungen, beim nächsten Spiel ohne Modul wieder weg.
        let teile = [
            (Block::BA000, "SD:/B/a.prg".to_string()),
            (Block::B6000, "SD:/B/6.prg".to_string()),
        ];
        let modul = vic20_ini(&neu, Memory::K16, &teile);
        assert_eq!(modul.matches("Cartridge").count(), 8);
        assert!(modul.contains(
            "CartridgeFile=\"\"\nCartridgeType=1\nCartridgeReset=1\nGenericCartridgeFile2000=\"\"\n\
             GenericCartridgeFile4000=\"\"\nGenericCartridgeFile6000=\"SD:/B/6.prg\"\n\
             GenericCartridgeFileA000=\"SD:/B/a.prg\"\nGenericCartridgeFileB000=\"\"\n"
        ));
        assert_eq!(vic20_ini(&modul, Memory::K16, &teile), modul);
        assert_eq!(vic20_ini(&modul, Memory::K16, &[]), neu);
        assert_eq!(
            vic20_settings("a=1\ndrive_type_8=0\nb=2\n", ""),
            "a=1\ndrive_type_8=1542\nb=2\n"
        );
        assert_eq!(
            vic20_settings("drive_type_8=1541\n", ""),
            "drive_type_8=1541\n"
        );
    }

    /// Ohne das Netzwerk der laufenden Maschine war der Pi nach dem Wechsel vom C64 nicht mehr erreichbar (2026-12-27).
    #[test]
    fn vic20_uebernimmt_das_netzwerk() {
        let c64 = "port_1=0\nport_2=1\nusb_0=3\nnetwork_device=1\nwebui_enabled=1\nwebui_pin=\npalette=4\nvolume=80\n";
        assert_eq!(
            vic20_settings("", c64),
            "usb_0=3\nvolume=80\nport_1=1\nnetwork_device=1\nwebui_enabled=1\nwebui_pin=\ndrive_type_8=1542\n"
        );
        let neu = vic20_settings(
            "port_1=0\nnetwork_device=0\nwebui_enabled=0\nvolume=50\n",
            c64,
        );
        assert_eq!(
            neu,
            "port_1=0\nvolume=50\nnetwork_device=1\nwebui_enabled=1\nwebui_pin=\ndrive_type_8=1542\n"
        );
        assert_eq!(
            vic20_settings(&neu, &neu).lines().count(),
            6,
            "mehrfach gleich"
        );
    }

    #[test]
    fn vic20_roms_vor_dem_umschalten_pruefen() {
        assert!(Bmc64::new(&mock(true).addr, "").check_vic20_roms().is_ok());
        let m = mock(false);
        let e = Bmc64::new(&m.addr, "").check_vic20_roms().unwrap_err();
        assert!(e.to_string().contains("basic, kernal, chargen"), "{e}");
    }

    #[test]
    fn vic20_bildnorm() {
        let m = |t: &str| vic20_machine(&format!("fast=true machine_timing={t} enable_wifi=1\n"));
        assert_eq!(m("pal-hdmi"), "VIC20/PAL/HDMI");
        assert_eq!(m("ntsc-composite"), "VIC20/NTSC/Composite");
        assert_eq!(m("pal-custom"), "VIC20/PAL");
        assert_eq!(vic20_machine(""), "VIC20/PAL");
    }

    /// Reihenfolge wie am Pi: erst Dateien, dann einmaliger Start; läuft das Profil schon, ein Neustart.
    /// Mit Protokoll in eine Datei hängt BMC64 bei `/api/reboot`, dann geht es über das Hauptprofil.
    #[test]
    fn vic20_start() {
        use std::io::{BufRead, BufReader, Write};
        let einmal = format!("/api/profiles/start?id={VIC20_PROFILE}&once=1");
        for (profil, log, ende) in [
            ("main", "file", vec![einmal.as_str()]),
            (VIC20_PROFILE, "none", vec!["/api/reboot"]),
            (
                VIC20_PROFILE,
                "file",
                vec!["/api/profiles/start?id=main", einmal.as_str()],
            ),
        ] {
            let l = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
            let addr = l.local_addr().unwrap().to_string();
            let (tx, rx) = std::sync::mpsc::channel();
            std::thread::spawn(move || {
                // Beim Umweg über das Hauptprofil gehen die Antworten auf die Starts verloren, wie am echten Pi.
                let stumm = profil == VIC20_PROFILE;
                let mut profil = profil;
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
                    let answer = if target == "/api/status" {
                        format!(
                            r#"{{"hostname":"bmc64","machine":"VIC20","profile_id":"{profil}"}}"#
                        )
                    } else if target.contains("download") && target.contains("vice.ini") {
                        "[VIC20]\nDrive8Type=0\n".into()
                    } else if target.contains("download") && target.contains("/settings.txt") {
                        "network_device=1\n".into()
                    } else if target.contains("cmdline.txt") {
                        format!("fast=true machine_timing=pal-hdmi enable_logging={log}\n")
                    } else {
                        String::new()
                    };
                    if line.starts_with("POST") {
                        assert!(web, "{target}");
                        let start = target.contains("/api/profiles/start");
                        if start {
                            profil = if target.ends_with("id=main") {
                                "main"
                            } else {
                                VIC20_PROFILE
                            };
                        }
                        tx.send((target, String::from_utf8(body).unwrap())).unwrap();
                        if start && stumm {
                            continue;
                        }
                    }
                    let _ = write!(
                        s,
                        "HTTP/1.1 200 X\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{answer}",
                        answer.len()
                    );
                }
            });
            Bmc64::new(&addr, "")
                .start_vic20(Memory::K8, Some("/SD/Breadbin/Spiel.prg"), &[])
                .unwrap();
            let calls: Vec<(String, String)> = rx.try_iter().collect();
            assert_eq!(calls.len(), 5 + ende.len(), "{calls:?}");
            assert!(calls[2].0.ends_with("/profiles/breadbin-vc20/profile.txt"));
            assert!(calls[2].1.contains("autostart=SD:/Breadbin/Spiel.prg\n"));
            assert!(calls[2].1.contains("machine=VIC20/PAL/HDMI\n"));
            assert!(calls[3].1.contains("RAMBlock1=1\n") && calls[3].1.contains("Drive8Type=1542"));
            assert!(calls[4].1.contains("network_device=1\n"), "{calls:?}");
            let starts: Vec<&str> = calls[5..].iter().map(|c| c.0.as_str()).collect();
            assert_eq!(starts, ende);
        }
    }

    /// Schein-BMC64 mit laufendem Profil, `active.txt` und einem eigenen C64-Profil `mein`; gibt Ergebnis und Starts zurück.
    fn zurueck(
        maschine: &'static str,
        laeuft: &'static str,
        active: &'static str,
    ) -> (Result<Status>, Vec<String>) {
        use std::io::{BufRead, BufReader, Write};
        let l = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = l.local_addr().unwrap().to_string();
        let (tx, rx) = std::sync::mpsc::channel();
        std::thread::spawn(move || {
            let (mut maschine, mut laeuft) = (maschine, laeuft);
            for mut s in l.incoming().flatten() {
                let mut r = BufReader::new(s.try_clone().unwrap());
                let mut line = String::new();
                r.read_line(&mut line).unwrap();
                loop {
                    let mut h = String::new();
                    r.read_line(&mut h).unwrap();
                    if h.trim().is_empty() {
                        break;
                    }
                }
                let target = line.split(' ').nth(1).unwrap().replace("%2F", "/");
                let mut code = 200;
                let mut answer = String::new();
                if line.starts_with("POST") {
                    laeuft = if target.ends_with("id=main") {
                        "main"
                    } else {
                        "mein"
                    };
                    maschine = "C64";
                    tx.send(target).unwrap();
                } else if target == "/api/status" {
                    answer = format!(
                        r#"{{"hostname":"bmc64","machine":"{maschine}","profile_id":"{laeuft}"}}"#
                    );
                } else if target.contains("active.txt") && !active.is_empty() {
                    answer = active.into();
                } else if target.contains("/mein/profile.txt") {
                    answer = "name=Mein\nmachine=C64/PAL/HDMI\n".into();
                } else {
                    code = 404;
                }
                let _ = write!(
                    s,
                    "HTTP/1.1 {code} X\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{answer}",
                    answer.len()
                );
            }
        });
        let client = Bmc64::new(&addr, "");
        let st = client.status().unwrap();
        (client.back_to_c64(st), rx.try_iter().collect())
    }

    #[test]
    fn zurueck_zum_c64() {
        const MAIN: &str = "profile=main\nmain_machine=C64/PAL/HDMI\n";
        for (maschine, laeuft, active, ziel) in [
            ("VIC20", VIC20_PROFILE, MAIN, "main"),
            ("Plus4", "breadbin-plus4", MAIN, "main"),
            // Der Nutzer startet sonst mit einem eigenen C64-Profil.
            (
                "VIC20",
                VIC20_PROFILE,
                "profile=mein\nmain_machine=VIC20/PAL\n",
                "mein",
            ),
        ] {
            let (r, starts) = zurueck(maschine, laeuft, active);
            assert_eq!(r.unwrap().machine, "C64");
            assert_eq!(starts, [format!("/api/profiles/start?id={ziel}")]);
        }
        // Läuft schon der C64, bleibt alles, wie es ist.
        let (r, starts) = zurueck("C64", "main", MAIN);
        assert!(r.is_ok() && starts.is_empty());
        // Kein C64 als übliche Maschine, selbst umgeschaltet oder keine Profile: Meldung, kein Neustart.
        for (laeuft, active) in [
            (VIC20_PROFILE, "profile=main\nmain_machine=VIC20/PAL/HDMI\n"),
            ("main", "profile=main\nmain_machine=VIC20/PAL/HDMI\n"),
            ("main", ""),
        ] {
            let (r, starts) = zurueck("VIC20", laeuft, active);
            assert!(r.unwrap_err().to_string().contains("VIC20"));
            assert!(starts.is_empty());
        }
    }

    #[test]
    fn bildschirmfoto_holen_und_loeschen() {
        let m = mock(true);
        let c = Bmc64::new(&m.addr, "");
        let decode = |png: &[u8]| image::load_from_memory(png).unwrap().to_rgb8();
        let innen = decode(&c.screenshot_png(true).unwrap());
        assert_eq!(innen.dimensions(), (320, 200));
        assert_eq!(
            innen.get_pixel(160, 100).0,
            [0, 0, 0],
            "nur der Bildschirm, ohne Rahmen"
        );
        assert_eq!(innen.get_pixel(0, 0).0, [0, 0, 0]);
        assert_eq!(innen.get_pixel(319, 199).0, [0, 0, 0]);
        let voll = decode(&c.screenshot_png(false).unwrap());
        assert_eq!(voll.dimensions(), (384, 240));
        assert_eq!(
            voll.get_pixel(2, 2).0,
            [0x6c, 0x5e, 0xb5],
            "schwarzer Bildschirm bleibt mit Rahmen"
        );
        let calls = m.state.lock().unwrap().3.clone();
        assert_eq!(
            calls.iter().filter(|p| *p == "/api/fs/delete").count(),
            2,
            "{calls:?}"
        );

        // Ältere Fassung ohne `/api/screen-capture` (404): verständlicher Hinweis, nichts geholt.
        let alt = mock_with(true, false);
        let err = Bmc64::new(&alt.addr, "")
            .screenshot_png(true)
            .unwrap_err()
            .to_string();
        assert!(err.contains("5.6.1"), "{err}");
        assert!(
            !alt.state
                .lock()
                .unwrap()
                .3
                .iter()
                .any(|p| p.starts_with("/api/fs/"))
        );
    }
}
