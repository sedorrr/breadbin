//! Fernsteuerung: Ziele (Geräte, von Breadbin gestartetes VICE), Eingaben und Fenster („Panel“).
//!
//! Ein Plugin mit dem Recht `device.control` darf die `control.*`-Methoden rufen und als Ergebnis einer
//! Aktion ein [`Panel`] liefern. Breadbin zeigt es als eigenes Fenster, das offen bleibt. Bild, Joystick,
//! Tastatur und Texteingabe bedient Breadbin selbst (ohne Umweg über das Plugin, damit es schnell geht);
//! Knöpfe (`buttons`) rufen eine Aktion des Plugins, das dann über `control.*` steuert.

use crate::manifest::Text;
use serde::{Deserialize, Serialize};

/// Ein steuerbares Ziel. Kennung: `device:<nummer>` oder `vice` (das zuletzt von Breadbin gestartete VICE).
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct TargetInfo {
    pub id: String,
    pub name: String,
    /// ultimate | bmc64 | bmx | teensyrom | vice
    pub kind: String,
    pub caps: Caps,
}

/// Was ein Ziel kann. Breadbin meldet nur, was es für diese Geräteart wirklich umsetzt.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Caps {
    /// Bildschirmfoto (`control.screen`).
    pub screen: bool,
    /// Joystick über `control.input`.
    pub joystick: bool,
    /// Einzelne Tasten über `control.input` (Tastaturmatrix, auch F-Tasten, RUN/STOP …).
    pub keyboard: bool,
    /// Text in den Tastaturpuffer (`control.text`).
    pub text: bool,
    pub reset: bool,
    /// Laufendes Spiel beenden (wie „Spiel beenden“ in Breadbin).
    pub stop: bool,
    /// Anhalten und weiterlaufen lassen.
    pub pause: bool,
    /// Inhalt aus der Bibliothek starten (`control.launch`).
    pub launch: bool,
    pub power_off: bool,
}

impl Caps {
    /// Fähigkeit über ihren Namen (für `PanelButton::needs`).
    pub fn has(&self, name: &str) -> bool {
        match name {
            "" => true,
            "screen" => self.screen,
            "joystick" => self.joystick,
            "keyboard" => self.keyboard,
            "text" => self.text,
            "reset" => self.reset,
            "stop" => self.stop,
            "pause" => self.pause,
            "launch" => self.launch,
            "power_off" => self.power_off,
            _ => false,
        }
    }
}

/// Eingabe-Ereignis im Format der Ultimate-REST-Schnittstelle (`machine:input`).
///
/// - Joystick: `{"kind": "joystick", "port": 2, "transition": "press", "inputs": ["up", "fire"]}`
/// - Tasten: `{"kind": "keyboard", "transition": "tap", "inputs": ["left_shift", "f1"]}`
/// - alles loslassen: `{"kind": "release_all"}`
///
/// `transition`: `press` (halten), `release` (loslassen), `tap` (kurz drücken). Tastennamen siehe [`KEYS`].
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum InputEvent {
    Joystick {
        port: u8,
        transition: String,
        inputs: Vec<String>,
    },
    Keyboard {
        transition: String,
        inputs: Vec<String>,
    },
    ReleaseAll,
}

pub const TRANSITIONS: [&str; 3] = ["press", "release", "tap"];
pub const JOYSTICK_INPUTS: [&str; 5] = ["up", "down", "left", "right", "fire"];

/// Tasten der C64-Tastatur (Namen wie beim Ultimate), dazu `restore` (nur mit `tap`).
pub const KEYS: &[&str] = &[
    "inst_del",
    "return",
    "cursor_left_right",
    "f7",
    "f1",
    "f3",
    "f5",
    "cursor_up_down",
    "3",
    "w",
    "a",
    "4",
    "z",
    "s",
    "e",
    "left_shift",
    "5",
    "r",
    "d",
    "6",
    "c",
    "f",
    "t",
    "x",
    "7",
    "y",
    "g",
    "8",
    "b",
    "h",
    "u",
    "v",
    "9",
    "i",
    "j",
    "0",
    "m",
    "k",
    "o",
    "n",
    "plus",
    "p",
    "l",
    "minus",
    "period",
    "colon",
    "at",
    "comma",
    "pound",
    "star",
    "semicolon",
    "clr_home",
    "right_shift",
    "equals",
    "arrow_up",
    "slash",
    "1",
    "arrow_left",
    "ctrl",
    "2",
    "space",
    "commodore",
    "q",
    "run_stop",
    "restore",
];

impl InputEvent {
    /// Prüft Namen und Werte; Fehlertext auf Englisch (geht an das Plugin zurück).
    pub fn check(&self) -> Result<(), String> {
        let tr = |t: &str| {
            if TRANSITIONS.contains(&t) {
                Ok(())
            } else {
                Err(format!("transition '{t}' must be press, release or tap"))
            }
        };
        match self {
            InputEvent::Joystick {
                port,
                transition,
                inputs,
            } => {
                if !matches!(port, 1 | 2) {
                    return Err(format!("joystick port {port} must be 1 or 2"));
                }
                tr(transition)?;
                if inputs.is_empty() {
                    return Err("joystick event without inputs".into());
                }
                if let Some(i) = inputs
                    .iter()
                    .find(|i| !JOYSTICK_INPUTS.contains(&i.as_str()))
                {
                    return Err(format!("'{i}' is not a joystick input"));
                }
                Ok(())
            }
            InputEvent::Keyboard { transition, inputs } => {
                tr(transition)?;
                if inputs.is_empty() || inputs.len() > 8 {
                    return Err("keyboard event needs 1 to 8 keys".into());
                }
                if let Some(k) = inputs.iter().find(|k| !KEYS.contains(&k.as_str())) {
                    return Err(format!("'{k}' is not a C64 key"));
                }
                if inputs.iter().any(|k| k == "restore")
                    && (inputs.len() > 1 || transition != "tap")
                {
                    return Err("restore must be tapped on its own".into());
                }
                Ok(())
            }
            InputEvent::ReleaseAll => Ok(()),
        }
    }
}

/// Fenster eines Plugins, das offen bleibt (z. B. eine Fernbedienung).
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Panel {
    pub title: Text,
    /// Ziele, zwischen denen das Fenster umschalten lässt (Kennungen aus `control.targets`); leer = alle.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub targets: Vec<String>,
    /// Vorgewähltes Ziel.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub target: Option<String>,
    pub elements: Vec<PanelElement>,
}

/// Baustein eines Fensters. `type`:
/// - `screen`: laufend aktualisiertes Bild (`interval_ms`, Vorgabe 500, mindestens 200)
/// - `joystick`: Steuerkreuz und Feuer; Pfeiltasten und Leertaste des Rechners auf Wunsch
/// - `keyboard`: Sondertasten (F1–F8, RUN/STOP, RETURN …) und auf Wunsch die Tastatur des Rechners
/// - `text`: Zeile, die in den Tastaturpuffer getippt wird
/// - `buttons`: Knöpfe des Plugins
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct PanelElement {
    #[serde(rename = "type")]
    pub kind: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub label: Option<Text>,
    #[serde(default, skip_serializing_if = "is_zero")]
    pub interval_ms: u64,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub buttons: Vec<PanelButton>,
}

fn is_zero(n: &u64) -> bool {
    *n == 0
}

pub const ELEMENTS: [&str; 5] = ["screen", "joystick", "keyboard", "text", "buttons"];

/// Knopf im Fenster. Ein Klick ruft die Aktion `id` (Kontext `internal`) mit
/// `{"target": "<ziel>", "args": <args>, "selection": ["<sha1>", …]}` auf; `selection` = in Breadbin
/// gewählte Spiele. Was die Aktion an Meldungen liefert, zeigt das Fenster an.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct PanelButton {
    pub id: String,
    pub label: Text,
    #[serde(default, skip_serializing_if = "serde_json::Value::is_null")]
    pub args: serde_json::Value,
    /// Nur aktiv, wenn das Ziel diese Fähigkeit hat (siehe [`Caps::has`]).
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub needs: String,
    /// Vorher nachfragen (Text der Rückfrage).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub confirm: Option<Text>,
}

impl Panel {
    /// Prüft Bausteine und Knöpfe; Fehlertext auf Englisch.
    pub fn check(&self, actions: &[crate::Action]) -> Result<(), String> {
        if self.elements.is_empty() {
            return Err("panel without elements".into());
        }
        for e in &self.elements {
            if !ELEMENTS.contains(&e.kind.as_str()) {
                return Err(format!("unknown panel element '{}'", e.kind));
            }
            for b in &e.buttons {
                if !actions.iter().any(|a| a.id == b.id) {
                    return Err(format!("button '{}' has no action in plugin.json", b.id));
                }
                if !b.needs.is_empty() && !CAP_NAMES.contains(&b.needs.as_str()) {
                    return Err(format!("unknown capability '{}'", b.needs));
                }
            }
        }
        Ok(())
    }
}

pub const CAP_NAMES: [&str; 9] = [
    "screen",
    "joystick",
    "keyboard",
    "text",
    "reset",
    "stop",
    "pause",
    "launch",
    "power_off",
];

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ereignisse() {
        let e: InputEvent = serde_json::from_str(
            r#"{"kind":"joystick","port":2,"transition":"press","inputs":["up","fire"]}"#,
        )
        .unwrap();
        assert!(e.check().is_ok());
        let e: InputEvent = serde_json::from_str(
            r#"{"kind":"keyboard","transition":"tap","inputs":["left_shift","f1"]}"#,
        )
        .unwrap();
        assert!(e.check().is_ok());
        let e: InputEvent = serde_json::from_str(r#"{"kind":"release_all"}"#).unwrap();
        assert!(e.check().is_ok());
        assert_eq!(
            serde_json::to_string(&InputEvent::ReleaseAll).unwrap(),
            r#"{"kind":"release_all"}"#
        );
        for bad in [
            r#"{"kind":"joystick","port":3,"transition":"press","inputs":["up"]}"#,
            r#"{"kind":"joystick","port":2,"transition":"hold","inputs":["up"]}"#,
            r#"{"kind":"keyboard","transition":"tap","inputs":["escape"]}"#,
            r#"{"kind":"keyboard","transition":"press","inputs":["restore"]}"#,
        ] {
            let e: InputEvent = serde_json::from_str(bad).unwrap();
            assert!(e.check().is_err(), "{bad}");
        }
    }

    #[test]
    fn faehigkeiten() {
        let c = Caps {
            screen: true,
            ..Default::default()
        };
        assert!(c.has("") && c.has("screen") && !c.has("launch") && !c.has("quatsch"));
    }
}
