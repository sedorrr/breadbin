//! Gemeinsame Grundlage für Breadbin und seine Plugins.
//!
//! Ein Plugin ist ein eigenes Programm. Breadbin startet es und spricht mit ihm über
//! stdin/stdout: JSON-RPC 2.0, eine Nachricht pro Zeile (UTF-8). Was das Plugin auf stderr
//! schreibt, landet im Protokoll. Beide Seiten dürfen Anfragen stellen: Breadbin ruft
//! `initialize`, `action.run`, `plan.applied`, `shutdown`; das Plugin ruft währenddessen
//! Host-Methoden wie `devices.list` oder `device.list_dir` (siehe [`methods`]).
//!
//! Grundsatz: Das Plugin liest und schlägt vor, Breadbin schreibt. Änderungen an Dateien
//! liefert ein Plugin als [`Plan`]; Breadbin zeigt ihn als Vorschau und führt ihn aus.

pub mod manifest;
pub mod panel;
pub mod plan;
pub mod rpc;
pub mod serve;

pub use manifest::{
    Action, CardGame, CellValue, Choose, Manifest, Run, Setting, Text, Ui, UiCard, UiColumn,
    UiSection,
};
pub use panel::{Caps, InputEvent, Panel, PanelButton, PanelElement, TargetInfo};
pub use plan::{ActionResult, Loc, Note, Op, OpKind, OpResult, Plan, RowAction, Table};
pub use rpc::{Handler, Peer, RpcError};
pub use serve::{Host, Plugin, serve};

/// Version des Protokolls. Breadbin startet nur Plugins mit gleicher Hauptversion.
pub const PROTOCOL: u32 = 1;

/// Namen der Methoden (Host = Breadbin).
pub mod methods {
    // Breadbin → Plugin
    pub const INITIALIZE: &str = "initialize";
    pub const ACTION_RUN: &str = "action.run";
    pub const PLAN_APPLIED: &str = "plan.applied";
    pub const SHUTDOWN: &str = "shutdown";
    pub const CANCEL: &str = "$/cancel";
    // Plugin → Breadbin
    pub const LIBRARY_SEARCH: &str = "library.search";
    pub const LIBRARY_DETAILS: &str = "library.details";
    pub const LISTS_ALL: &str = "lists.all";
    pub const LISTS_ITEMS: &str = "lists.items";
    pub const DEVICES_LIST: &str = "devices.list";
    pub const DEVICE_LIST_DIR: &str = "device.list_dir";
    pub const DEVICE_HASH: &str = "device.hash";
    pub const SOURCE_FILES: &str = "source.files";
    pub const JOURNAL_RESULTS: &str = "journal.results";
    /// Welche dieser Prüfsummen kennt die Bibliothek? (`library.read`)
    pub const LIBRARY_KNOWN: &str = "library.known";
    // Fernsteuerung (`device.control`)
    pub const CONTROL_TARGETS: &str = "control.targets";
    pub const CONTROL_SCREEN: &str = "control.screen";
    pub const CONTROL_INPUT: &str = "control.input";
    pub const CONTROL_TEXT: &str = "control.text";
    pub const CONTROL_RESET: &str = "control.reset";
    pub const CONTROL_STOP: &str = "control.stop";
    pub const CONTROL_PAUSE: &str = "control.pause";
    pub const CONTROL_LAUNCH: &str = "control.launch";
    pub const CONTROL_POWER_OFF: &str = "control.power_off";
    // Oberfläche (`ui.extend`)
    /// Werte einer eigenen Spalte setzen: `{"column": id, "values": {sha1: "Text" | null}}`.
    pub const UI_SET_VALUES: &str = "ui.set_values";
    /// Alle Werte einer Spalte löschen: `{"column": id}`.
    pub const UI_CLEAR_VALUES: &str = "ui.clear_values";
    /// Text einer Karte in der Seitenleiste: `{"card": id, "text": "…" | {"de","en"}}`.
    pub const UI_SET_CARD: &str = "ui.set_card";
    pub const PROGRESS: &str = "progress";
    pub const LOG: &str = "log";
}

/// Rechte, die ein Plugin im Manifest anfordern kann.
pub mod permissions {
    pub const LIBRARY_READ: &str = "library.read";
    pub const DEVICES_READ: &str = "devices.read";
    pub const DEVICE_READ: &str = "device.read";
    pub const PLAN_DEVICE: &str = "plan.device";
    pub const PLAN_LOCAL: &str = "plan.local";
    /// Geräte und von Breadbin gestartete Emulatoren fernsteuern: Bild, Eingaben, Reset, Spiele starten.
    pub const DEVICE_CONTROL: &str = "device.control";
    /// Eigene Spalten, Abschnitte, Karten und Gestaltung (Stylesheet) in der Oberfläche.
    pub const UI_EXTEND: &str = "ui.extend";
    pub const ALL: [&str; 7] = [
        LIBRARY_READ,
        DEVICES_READ,
        DEVICE_READ,
        PLAN_DEVICE,
        PLAN_LOCAL,
        DEVICE_CONTROL,
        UI_EXTEND,
    ];
}

use serde::{Deserialize, Serialize};

/// Parameter von `initialize`.
#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct InitParams {
    pub protocol: u32,
    /// Version von Breadbin, z. B. „0.9.9“.
    pub breadbin: String,
    /// Sprache der Oberfläche: „de“ oder „en“.
    pub lang: String,
    /// Eigener Datenordner des Plugins (existiert schon).
    pub data_dir: String,
    /// Einstellungen des Plugins, wie im Formular gespeichert.
    #[serde(default)]
    pub settings: serde_json::Value,
    /// „windows“, „macos“ oder „linux“.
    pub os: String,
}

/// Parameter von `action.run`.
#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct RunParams {
    pub action: String,
    /// Kontext je nach Aktion: `{}` (global), `{"sha1s": […]}`, `{"list_id": n}`, `{"device_id": n}`,
    /// dazu Werte, die Breadbin vorher abgefragt hat (z. B. `{"profile": "…"}`).
    #[serde(default)]
    pub context: serde_json::Value,
}

/// Parameter von `plan.applied`.
#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct AppliedParams {
    pub plan_id: String,
    pub results: Vec<OpResult>,
}

/// Gerät, wie es ein Plugin sieht (ohne Passwort).
#[derive(Debug, Clone, Serialize, Deserialize, Default, PartialEq)]
pub struct DeviceInfo {
    pub id: i64,
    pub name: String,
    /// ultimate | bmc64 | bmx | teensyrom
    pub kind: String,
    pub host: String,
    /// Startordner von Breadbin; dorthin darf kein Plan schreiben.
    pub upload_dir: String,
    /// Liefert das Gerät Änderungszeiten (`modify`)? Sonst 0.
    pub has_mtime: bool,
}

/// Eintrag aus `device.list_dir`.
#[derive(Debug, Clone, Serialize, Deserialize, Default, PartialEq)]
pub struct DirEntry {
    /// Voller Pfad auf dem Gerät, z. B. „/USB0/Spiele/Spiel.d64“.
    pub path: String,
    pub is_dir: bool,
    pub size: u64,
    /// `JJJJMMTThhmmss` (Uhr des Geräts) oder 0.
    pub modify: i64,
}

/// Antwort von `device.hash`.
#[derive(Debug, Clone, Serialize, Deserialize, Default, PartialEq)]
pub struct HashInfo {
    pub sha1: String,
    pub size: u64,
}

/// Base64 (Standard-Alphabet, mit Auffüllung) – für Bilder in `control.screen`.
pub fn base64_encode(data: &[u8]) -> String {
    const A: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity(data.len().div_ceil(3) * 4);
    for c in data.chunks(3) {
        let n = (u32::from(c[0]) << 16)
            | (u32::from(*c.get(1).unwrap_or(&0)) << 8)
            | u32::from(*c.get(2).unwrap_or(&0));
        out.push(A[(n >> 18) as usize & 63] as char);
        out.push(A[(n >> 12) as usize & 63] as char);
        out.push(if c.len() > 1 {
            A[(n >> 6) as usize & 63] as char
        } else {
            '='
        });
        out.push(if c.len() > 2 {
            A[n as usize & 63] as char
        } else {
            '='
        });
    }
    out
}

pub fn base64_decode(s: &str) -> anyhow::Result<Vec<u8>> {
    let val = |c: u8| -> anyhow::Result<u32> {
        Ok(match c {
            b'A'..=b'Z' => c - b'A',
            b'a'..=b'z' => c - b'a' + 26,
            b'0'..=b'9' => c - b'0' + 52,
            b'+' => 62,
            b'/' => 63,
            _ => anyhow::bail!("invalid base64"),
        } as u32)
    };
    let bytes: Vec<u8> = s.bytes().filter(|b| !b.is_ascii_whitespace()).collect();
    anyhow::ensure!(bytes.len().is_multiple_of(4), "invalid base64 length");
    let mut out = Vec::with_capacity(bytes.len() / 4 * 3);
    for q in bytes.chunks(4) {
        let pad = q.iter().rev().take_while(|&&b| b == b'=').count();
        anyhow::ensure!(pad <= 2, "invalid base64 padding");
        let mut n = 0u32;
        for &b in &q[..4 - pad] {
            n = (n << 6) | val(b)?;
        }
        n <<= 6 * pad as u32;
        out.push((n >> 16) as u8);
        if pad < 2 {
            out.push((n >> 8) as u8);
        }
        if pad < 1 {
            out.push(n as u8);
        }
    }
    Ok(out)
}

#[cfg(test)]
mod b64_tests {
    #[test]
    fn hin_und_zurueck() {
        for s in ["", "a", "ab", "abc", "abcd", "Breadbin!"] {
            let e = super::base64_encode(s.as_bytes());
            assert_eq!(super::base64_decode(&e).unwrap(), s.as_bytes());
        }
        assert_eq!(super::base64_encode(b"Man"), "TWFu");
        assert_eq!(super::base64_encode(b"Ma"), "TWE=");
    }
}
