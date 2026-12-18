//! Ergebnis einer Aktion: Meldungen, Tabelle oder ein Plan mit Dateioperationen.

use crate::manifest::Text;
use crate::panel::Panel;
use serde::{Deserialize, Serialize};

/// Antwort auf `action.run`.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct ActionResult {
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub messages: Vec<Text>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub table: Option<Table>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub plan: Option<Plan>,
    /// Fenster, das offen bleibt (z. B. eine Fernbedienung); braucht `device.control`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub panel: Option<Panel>,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Table {
    pub columns: Vec<Text>,
    pub rows: Vec<Vec<String>>,
}

/// Vorgeschlagene Änderungen. Breadbin prüft, zeigt und führt sie aus.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Plan {
    pub title: Text,
    /// „list“ (Vorgabe) oder „tree“ (Zielbaum, etwa für Sortier-Plugins).
    #[serde(default = "list_view")]
    pub view: String,
    /// Ordner, unter denen der Plan schreiben darf: `{"device": id, "path": "/USB0/Spiele"}`
    /// oder `{"local": "/Users/…/Neu"}`. Breadbin lehnt Ziele außerhalb ab.
    pub roots: Vec<Loc>,
    pub ops: Vec<Op>,
    /// Hinweise ohne Operation, z. B. „auf dem Gerät verändert“.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub notes: Vec<Note>,
    /// Knöpfe an einzelnen Zeilen der Vorschau, z. B. „In Zukunft ignorieren“. Ein Klick ruft die
    /// Aktion `id` (Kontext `internal`) mit dem ursprünglichen Kontext plus `"op": <Operation>` auf.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub row_actions: Vec<RowAction>,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct RowAction {
    pub id: String,
    pub label: Text,
    /// Nur an Zeilen mit diesen Gründen.
    pub reasons: Vec<String>,
}

fn list_view() -> String {
    "list".into()
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum OpKind {
    /// Neue Datei aufs Gerät (Quelle lokal oder `sha1` aus der Bibliothek).
    Upload,
    /// Vorhandene Gerätedatei ersetzen (Breadbin sichert sie vorher).
    Overwrite,
    /// Gerätedatei löschen (Breadbin sichert sie vorher).
    Delete,
    /// Ordner auf dem Gerät anlegen.
    Mkdir,
    /// Lokal kopieren, nur in eine neue Datei.
    CopyLocal,
    /// Vom Gerät nach lokal holen, nur in eine neue Datei.
    Download,
}

impl OpKind {
    pub fn changes_device(self) -> bool {
        matches!(
            self,
            OpKind::Upload | OpKind::Overwrite | OpKind::Delete | OpKind::Mkdir
        )
    }
}

/// Ort einer Datei: lokal, auf einem Gerät oder ein Inhalt der Bibliothek.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Loc {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub local: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub device: Option<i64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub path: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sha1: Option<String>,
}

impl Loc {
    pub fn local(p: &str) -> Loc {
        Loc {
            local: Some(p.into()),
            ..Loc::default()
        }
    }
    pub fn device(id: i64, path: &str) -> Loc {
        Loc {
            device: Some(id),
            path: Some(path.into()),
            ..Loc::default()
        }
    }
    pub fn sha1(s: &str) -> Loc {
        Loc {
            sha1: Some(s.into()),
            ..Loc::default()
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Op {
    pub id: String,
    pub op: OpKind,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub src: Option<Loc>,
    pub dst: Loc,
    #[serde(default)]
    pub size: u64,
    /// Fester Grund, den Breadbin übersetzt: new, changed, in_list, device_only, not_in_list, …
    pub reason: String,
    /// Freier Zusatztext.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub text: Option<Text>,
    /// In der Vorschau vorangehakt?
    #[serde(default)]
    pub checked: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Note {
    pub path: String,
    pub reason: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub text: Option<Text>,
}

/// Ergebnis einer ausgeführten Operation (`plan.applied`, `journal.results`).
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct OpResult {
    pub op_id: String,
    pub ok: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
    /// Nicht angehakt, also nicht ausgeführt.
    #[serde(default)]
    pub skipped: bool,
    #[serde(default)]
    pub dst_size: u64,
    #[serde(default)]
    pub dst_modify: i64,
}

/// Bekannte Gründe (für Übersetzung und Gruppierung in der Vorschau).
pub const REASONS: [&str; 9] = [
    "new",
    "changed",
    "in_list",
    "device_only",
    "not_in_list",
    "changed_on_device",
    "empty_file",
    "excluded",
    "identical",
];
