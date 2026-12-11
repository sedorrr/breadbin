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

use crate::ftp::RemoteEntry;
use crate::tr;
use anyhow::{Result, anyhow, bail};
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
            "BMC64 läuft gerade als {}: Breadbin startet nur, was diese Maschine kann.",
            "BMC64 is currently running as {}: Breadbin only launches what that machine supports.",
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
        capture_to_png(&img, crop)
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

/// Bildschirm (320 × 200) im BMC64-Foto. Das Foto ist das angezeigte Bild nach `scaling_params` in
/// `cmdline.txt`: ein mittiger Ausschnitt des PAL-Rahmens 384 × 272 (Bildschirm dort ab 32/35), 1:1.
/// Am Pi 3B+ mit 5.6.1 in der Grundeinstellung 384 × 240 → Bildschirm ab 32/19 (gemessen).
fn screen_rect(w: u32, h: u32) -> Option<(u32, u32)> {
    if w < 320 || h < 200 {
        return None;
    }
    let x = (32 - (384 - w as i64) / 2).clamp(0, w as i64 - 320);
    let y = (35 - (272 - h as i64) / 2).clamp(0, h as i64 - 200);
    Some((x as u32, y as u32))
}

fn capture_to_png(img: &image::RgbImage, crop: bool) -> Result<Vec<u8>> {
    let (w, h) = img.dimensions();
    let out = match screen_rect(w, h) {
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
        assert_eq!(screen_rect(384, 240), Some((32, 19)));
        assert_eq!(screen_rect(384, 272), Some((32, 35)));
        assert_eq!(screen_rect(320, 200), Some((0, 0)));
        assert_eq!(screen_rect(352, 232), Some((16, 15)));
        assert_eq!(screen_rect(160, 100), None);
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
