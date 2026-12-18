//! `plugin.json`: wer das Plugin ist, wie es gestartet wird, was es darf und anbietet.

use anyhow::{Context, Result, bail};
use serde::{Deserialize, Serialize};

/// Größte Anleitungsdatei (`help`) in Bytes.
pub const HELP_MAX: u64 = 256 * 1024;

/// Text in zwei Sprachen. Im JSON als `"text"` (gilt für beide) oder `{"de": …, "en": …}`.
#[derive(Debug, Clone, Default, PartialEq, Serialize)]
pub struct Text {
    pub de: String,
    pub en: String,
}

impl Text {
    pub fn new(de: &str, en: &str) -> Text {
        Text {
            de: de.into(),
            en: en.into(),
        }
    }

    /// Text in der Sprache `lang` („de“/„en“); fehlt er, die andere.
    pub fn get(&self, lang: &str) -> &str {
        let (first, second) = if lang.eq_ignore_ascii_case("de") {
            (&self.de, &self.en)
        } else {
            (&self.en, &self.de)
        };
        if first.is_empty() { second } else { first }
    }
}

impl<'de> Deserialize<'de> for Text {
    fn deserialize<D: serde::Deserializer<'de>>(d: D) -> Result<Text, D::Error> {
        #[derive(Deserialize)]
        #[serde(untagged)]
        enum Raw {
            One(String),
            Two {
                #[serde(default)]
                de: String,
                #[serde(default)]
                en: String,
            },
        }
        Ok(match Raw::deserialize(d)? {
            Raw::One(s) => Text {
                de: s.clone(),
                en: s,
            },
            Raw::Two { de, en } => Text { de, en },
        })
    }
}

/// Wie das Plugin gestartet wird; Pfade relativ zum Plugin-Ordner.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum Run {
    /// Skript mit Interpreter, z. B. `{"interpreter": "python3", "script": "main.py"}`.
    Interpreter { interpreter: String, script: String },
    /// Eigenes Programm je System.
    Native {
        #[serde(default)]
        windows: Option<String>,
        #[serde(default)]
        macos: Option<String>,
        #[serde(default)]
        linux: Option<String>,
    },
}

/// Eine Aktion, die Breadbin im Menü anbietet.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Action {
    pub id: String,
    /// global | selection | list | device | internal (nicht im Menü; für Zeilenaktionen der Vorschau)
    pub context: String,
    pub label: Text,
    /// Vor dem Start einen Eintrag aus einer `group_list`-Einstellung wählen lassen,
    /// z. B. das Profil: `{"key": "profile", "setting": "profiles", "field": "name"}`.
    /// Der gewählte Wert kommt als `context[key]`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub choose: Option<Choose>,
    /// Darf als automatischer Lauf (Programmstart, Uhrzeit) eingerichtet werden.
    #[serde(default)]
    pub automatic: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Choose {
    pub key: String,
    pub setting: String,
    pub field: String,
}

pub const CONTEXTS: [&str; 5] = ["global", "selection", "list", "device", "internal"];

/// Ein Feld im Einstellungsformular des Plugins.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Setting {
    pub key: String,
    #[serde(rename = "type")]
    pub kind: String,
    #[serde(default)]
    pub label: Option<Text>,
    #[serde(default)]
    pub default: Option<serde_json::Value>,
    /// Für `choice`.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub choices: Vec<String>,
    /// Für `choice`: angezeigte Namen der Werte, z. B. `{"c128": {"de": "C128", "en": "C128"}}`.
    #[serde(default, skip_serializing_if = "std::collections::BTreeMap::is_empty")]
    pub choice_labels: std::collections::BTreeMap<String, Text>,
    /// Für `group_list`: die Felder eines Eintrags.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub fields: Vec<Setting>,
}

/// Feldarten. Werte: `string`/`choice`/`folder` = Text, `bool`, `device` = Gerätenummer,
/// `device_folder` = Gerätepfad, `folder_or_list` = `"/lokaler/ordner"` oder `"list:<nummer>"`,
/// `patterns` = Liste von Mustern, `formats` = Liste von Breadbin-Formaten (prg, d64, …),
/// `device_folders` = Liste von `{"device": n, "path": "/USB0/…"}`, `group_list` = Liste von Objekten,
/// `color` = Farbe `"#rrggbb"` (Farbwähler).
pub const SETTING_TYPES: [&str; 12] = [
    "string",
    "bool",
    "color",
    "choice",
    "folder",
    "device",
    "device_folder",
    "folder_or_list",
    "patterns",
    "formats",
    "device_folders",
    "group_list",
];

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Manifest {
    pub protocol: u32,
    pub id: String,
    pub version: String,
    pub name: Text,
    #[serde(default)]
    pub description: Text,
    #[serde(default)]
    pub author: String,
    #[serde(default)]
    pub license: String,
    /// Anleitung im Plugin-Ordner je Sprache (Markdown oder Text, höchstens
    /// [`HELP_MAX`] Bytes), z. B. `{"de": "LIESMICH.md", "en": "README.md"}`. Breadbin zeigt sie
    /// mit Beschreibung, Rechten und Aktionen in einem eigenen Fenster.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub help: Option<Text>,
    /// Programm des Plugins. Fehlt nur bei reinen Gestaltungs-Plugins (nur `ui.style`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub run: Option<Run>,
    #[serde(default)]
    pub permissions: Vec<String>,
    #[serde(default)]
    pub actions: Vec<Action>,
    #[serde(default)]
    pub settings: Vec<Setting>,
    /// Erweiterungen der Oberfläche (Recht `ui.extend`).
    #[serde(default, skip_serializing_if = "Ui::is_empty")]
    pub ui: Ui,
}

/// Was ein Plugin in der Oberfläche ergänzt. Breadbin zeichnet alles selbst.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Ui {
    /// Spalten in der Spieleliste; Werte setzt das Plugin mit `ui.set_values`.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub columns: Vec<UiColumn>,
    /// Abschnitte in der Detailansicht; Inhalt liefert die genannte Aktion (Kontext `internal`)
    /// beim Aufklappen, mit `{"sha1": …, "sha1s": [alle Fassungen]}`.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub sections: Vec<UiSection>,
    /// Karten in der Seitenleiste: Text setzt das Plugin mit `ui.set_card`, Knöpfe = globale Aktionen.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub cards: Vec<UiCard>,
    /// Stylesheet im Plugin-Ordner (CSS), z. B. `"theme.css"`. Ändert nur die Gestaltung.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub style: Option<String>,
}

impl Ui {
    pub fn is_empty(&self) -> bool {
        self.columns.is_empty()
            && self.sections.is_empty()
            && self.cards.is_empty()
            && self.style.is_none()
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct UiColumn {
    pub id: String,
    pub label: Text,
    /// Kurzer Hinweis beim Überfahren der Spaltenüberschrift.
    #[serde(default)]
    pub title: Option<Text>,
    /// `left` (Standard) oder `right` (Zahlen).
    #[serde(default)]
    pub align: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct UiSection {
    pub id: String,
    pub label: Text,
    pub action: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct UiCard {
    pub id: String,
    pub label: Text,
    /// Globale Aktionen als Knöpfe auf der Karte.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub actions: Vec<String>,
}

/// Höchstlängen für Werte aus `ui.set_values` / `ui.set_card` (Zeichen).
pub const UI_VALUE_MAX: usize = 120;
pub const UI_CARD_MAX: usize = 600;
/// Höchstzahl der Spiele auf einer Karte.
pub const UI_CARD_GAMES_MAX: usize = 100;

/// Wert einer Plugin-Spalte: angezeigter Text und optional ein Sortierschlüssel (z. B. ein Datum
/// als `2026-12-11`, während `text` `11.12.2026` zeigt). Ohne Schlüssel sortiert Breadbin nach `text`.
/// Auf der Leitung geht auch ein bloßer Text.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum CellValue {
    Text(String),
    Sorted {
        text: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        sort: Option<String>,
    },
}

impl CellValue {
    pub fn sorted(text: &str, sort: &str) -> Self {
        CellValue::Sorted {
            text: text.into(),
            sort: Some(sort.into()),
        }
    }
    pub fn text(&self) -> &str {
        match self {
            CellValue::Text(t) | CellValue::Sorted { text: t, .. } => t,
        }
    }
    pub fn sort_key(&self) -> Option<&str> {
        match self {
            CellValue::Sorted { sort: Some(s), .. } => Some(s),
            _ => None,
        }
    }
}

impl From<String> for CellValue {
    fn from(s: String) -> Self {
        CellValue::Text(s)
    }
}

/// Ein Spiel auf einer Karte: Breadbin zeigt den Titel (aus der Bibliothek) und `note` dahinter;
/// ein Klick öffnet das Spiel.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct CardGame {
    pub sha1: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub note: String,
}

impl Manifest {
    /// Liest und prüft ein Manifest.
    pub fn parse(json: &str) -> Result<Manifest> {
        let m: Manifest = serde_json::from_str(json).context("plugin.json")?;
        m.validate()?;
        Ok(m)
    }

    pub fn validate(&self) -> Result<()> {
        if self.protocol != crate::PROTOCOL {
            bail!("protocol {} (expected {})", self.protocol, crate::PROTOCOL);
        }
        if self.id.is_empty()
            || self.id.len() > 64
            || !self
                .id
                .chars()
                .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-' || c == '_')
        {
            bail!("id '{}': only a-z, 0-9, '-' and '_' (max. 64)", self.id);
        }
        if self.name.de.is_empty() && self.name.en.is_empty() {
            bail!("name missing");
        }
        if let Some(h) = &self.help {
            if h.de.is_empty() && h.en.is_empty() {
                bail!("help: file name missing");
            }
            for f in [&h.de, &h.en] {
                if f.is_empty() {
                    continue;
                }
                let low = f.to_ascii_lowercase();
                if !(low.ends_with(".md") || low.ends_with(".txt")) {
                    bail!("help '{f}': a .md or .txt file");
                }
                check_relative(f)?;
            }
        }
        for p in &self.permissions {
            if !crate::permissions::ALL.contains(&p.as_str()) {
                bail!("unknown permission '{p}'");
            }
        }
        let mut ids = std::collections::HashSet::new();
        for a in &self.actions {
            if !CONTEXTS.contains(&a.context.as_str()) {
                bail!("action '{}': unknown context '{}'", a.id, a.context);
            }
            if a.id.is_empty() || !ids.insert(a.id.as_str()) {
                bail!("action id '{}' empty or twice", a.id);
            }
            if let Some(c) = &a.choose {
                let ok = self
                    .settings
                    .iter()
                    .find(|s| s.key == c.setting && s.kind == "group_list")
                    .is_some_and(|s| s.fields.iter().any(|f| f.key == c.field));
                if !ok || c.key.is_empty() {
                    bail!(
                        "action '{}': choose needs a group_list setting with field '{}'",
                        a.id,
                        c.field
                    );
                }
            }
        }
        check_settings(&self.settings, true)?;
        self.check_ui()?;
        match &self.run {
            None => {
                if !self.actions.is_empty()
                    || !self.ui.columns.is_empty()
                    || !self.ui.sections.is_empty()
                    || !self.ui.cards.is_empty()
                {
                    bail!("run: no program, but actions or ui parts that need one");
                }
            }
            Some(Run::Interpreter {
                interpreter,
                script,
            }) => {
                if interpreter.is_empty() || script.is_empty() {
                    bail!("run: interpreter and script needed");
                }
                check_relative(script)?;
            }
            Some(Run::Native {
                windows,
                macos,
                linux,
            }) => {
                if windows.is_none() && macos.is_none() && linux.is_none() {
                    bail!("run: no program");
                }
                for p in [windows, macos, linux].into_iter().flatten() {
                    check_relative(p)?;
                }
            }
        }
        Ok(())
    }

    fn check_ui(&self) -> Result<()> {
        let ui = &self.ui;
        if ui.is_empty() {
            return Ok(());
        }
        if !self.allows(crate::permissions::UI_EXTEND) {
            bail!(
                "ui needs the permission '{}'",
                crate::permissions::UI_EXTEND
            );
        }
        let ok_id = |id: &str| {
            !id.is_empty()
                && id.len() <= 32
                && id
                    .chars()
                    .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-' || c == '_')
        };
        let action =
            |id: &str, ctx: &str| self.actions.iter().any(|a| a.id == id && a.context == ctx);
        let mut ids = std::collections::HashSet::new();
        for c in &ui.columns {
            if !ok_id(&c.id) || !ids.insert(("c", c.id.as_str())) {
                bail!("ui column '{}': id empty, invalid or twice", c.id);
            }
            if !matches!(c.align.as_deref(), None | Some("left") | Some("right")) {
                bail!("ui column '{}': align left or right", c.id);
            }
        }
        for x in &ui.sections {
            if !ok_id(&x.id) || !ids.insert(("s", x.id.as_str())) {
                bail!("ui section '{}': id empty, invalid or twice", x.id);
            }
            if !action(&x.action, "internal") {
                bail!(
                    "ui section '{}': action '{}' must exist with context internal",
                    x.id,
                    x.action
                );
            }
        }
        for c in &ui.cards {
            if !ok_id(&c.id) || !ids.insert(("k", c.id.as_str())) {
                bail!("ui card '{}': id empty, invalid or twice", c.id);
            }
            for a in &c.actions {
                if !action(a, "global") {
                    bail!(
                        "ui card '{}': action '{a}' must exist with context global",
                        c.id
                    );
                }
            }
        }
        if let Some(st) = &ui.style {
            if !st.ends_with(".css") {
                bail!("ui style '{st}': a .css file");
            }
            check_relative(st)?;
        }
        Ok(())
    }

    /// Hat das Plugin dieses Recht angefordert?
    pub fn allows(&self, permission: &str) -> bool {
        self.permissions.iter().any(|p| p == permission)
    }
}

fn check_settings(settings: &[Setting], top: bool) -> Result<()> {
    let mut keys = std::collections::HashSet::new();
    for s in settings {
        if s.key.is_empty() || !keys.insert(s.key.as_str()) {
            bail!("setting key '{}' empty or twice", s.key);
        }
        if !SETTING_TYPES.contains(&s.kind.as_str()) {
            bail!("setting '{}': unknown type '{}'", s.key, s.kind);
        }
        if s.kind == "choice" && s.choices.is_empty() {
            bail!("setting '{}': choice without choices", s.key);
        }
        if s.kind == "color"
            && let Some(d) = &s.default
            && !d.as_str().is_some_and(is_color)
        {
            bail!(
                "setting '{}': default must be a colour like \"#352879\"",
                s.key
            );
        }
        if let Some(k) = s.choice_labels.keys().find(|k| !s.choices.contains(k)) {
            bail!("setting '{}': label for unknown choice '{k}'", s.key);
        }
        if s.kind == "group_list" {
            if !top {
                bail!("setting '{}': group_list only at top level", s.key);
            }
            check_settings(&s.fields, false)?;
        }
    }
    Ok(())
}

/// Farbe in der Form `#rrggbb`.
pub fn is_color(s: &str) -> bool {
    s.len() == 7 && s.starts_with('#') && s[1..].chars().all(|c| c.is_ascii_hexdigit())
}

/// Programm-/Skriptpfad darf den Plugin-Ordner nicht verlassen.
fn check_relative(p: &str) -> Result<()> {
    let path = std::path::Path::new(p);
    if p.is_empty()
        || path.is_absolute()
        || p.starts_with('/')
        || p.starts_with('\\')
        || path
            .components()
            .any(|c| matches!(c, std::path::Component::ParentDir))
    {
        bail!("run: '{p}' must be a path inside the plugin folder");
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    const BEISPIEL: &str = r#"{
      "protocol": 1, "id": "abgleich", "version": "0.1.0",
      "name": {"de": "Abgleich", "en": "Sync"},
      "run": {"macos": "breadbin-abgleich", "linux": "breadbin-abgleich", "windows": "breadbin-abgleich.exe"},
      "permissions": ["devices.read", "device.read", "plan.device"],
      "actions": [{"id": "sync", "context": "global", "label": "Sync"}],
      "settings": [
        {"key": "backup_dir", "type": "folder"},
        {"key": "profiles", "type": "group_list", "fields": [
          {"key": "overwrite", "type": "choice", "choices": ["changed", "never", "always"], "default": "changed"}
        ]}
      ]
    }"#;

    #[test]
    fn beispiel_liest_sich() {
        let m = Manifest::parse(BEISPIEL).unwrap();
        assert_eq!(m.name.get("de"), "Abgleich");
        assert_eq!(m.name.get("en"), "Sync");
        assert_eq!(m.actions[0].label.get("de"), "Sync");
        assert!(m.allows("plan.device"));
        assert!(!m.allows("plan.local"));
    }

    #[test]
    fn interpreter() {
        let j = BEISPIEL.replace(
            r#""run": {"macos": "breadbin-abgleich", "linux": "breadbin-abgleich", "windows": "breadbin-abgleich.exe"}"#,
            r#""run": {"interpreter": "python3", "script": "main.py"}"#,
        );
        let m = Manifest::parse(&j).unwrap();
        assert!(matches!(m.run, Some(Run::Interpreter { .. })));
    }

    const UI: &str = r#"{
      "protocol": 1, "id": "merkzettel", "version": "0.1.0", "name": "Merkzettel",
      "run": {"macos": "m", "linux": "m", "windows": "m.exe"},
      "permissions": ["ui.extend"],
      "actions": [
        {"id": "add", "context": "selection", "label": "Merken"},
        {"id": "clear", "context": "global", "label": "Leeren"},
        {"id": "info", "context": "internal", "label": "Info"}
      ],
      "ui": {
        "columns": [{"id": "pin", "label": "Merkzettel", "align": "right"}],
        "sections": [{"id": "info", "label": "Merkzettel", "action": "info"}],
        "cards": [{"id": "stand", "label": "Merkzettel", "actions": ["clear"]}],
        "style": "theme.css"
      }
    }"#;

    #[test]
    fn oberflaeche() {
        let m = Manifest::parse(UI).unwrap();
        assert_eq!(m.ui.columns[0].id, "pin");
        assert_eq!(m.ui.style.as_deref(), Some("theme.css"));
        let falsch = [
            UI.replace(r#""permissions": ["ui.extend"]"#, r#""permissions": []"#),
            UI.replace(r#""action": "info""#, r#""action": "add""#),
            UI.replace(r#""actions": ["clear"]"#, r#""actions": ["add"]"#),
            UI.replace(r#""align": "right""#, r#""align": "mitte""#),
            UI.replace(r#""theme.css""#, r#""../theme.css""#),
            UI.replace(r#""theme.css""#, r#""theme.js""#),
            UI.replace(r#""id": "pin""#, r#""id": "Pin Spalte""#),
        ];
        for j in falsch {
            assert!(Manifest::parse(&j).is_err(), "sollte scheitern: {j}");
        }
    }

    #[test]
    fn nur_gestaltung_ohne_programm() {
        let j = r#"{"protocol": 1, "id": "farben", "version": "1", "name": "Farben",
          "permissions": ["ui.extend"], "ui": {"style": "farben.css"}}"#;
        let m = Manifest::parse(j).unwrap();
        assert!(m.run.is_none());
        let mit_aktion = j.replace(
            r#""ui":"#,
            r#""actions": [{"id": "a", "context": "global", "label": "A"}], "ui":"#,
        );
        assert!(Manifest::parse(&mit_aktion).is_err());
    }

    #[test]
    fn fehler_werden_erkannt() {
        let falsch = [
            BEISPIEL.replace("\"protocol\": 1", "\"protocol\": 2"),
            BEISPIEL.replace("\"abgleich\"", "\"Ab Gleich\""),
            BEISPIEL.replace("\"plan.device\"", "\"alles\""),
            BEISPIEL.replace("\"global\"", "\"irgendwo\""),
            BEISPIEL.replace("\"folder\"", "\"farbe\""),
            BEISPIEL.replace("\"breadbin-abgleich.exe\"", "\"../böse.exe\""),
            BEISPIEL.replace(
                "\"linux\": \"breadbin-abgleich\"",
                "\"linux\": \"/usr/bin/rm\"",
            ),
        ];
        for j in falsch {
            assert!(Manifest::parse(&j).is_err(), "sollte scheitern: {j}");
        }
    }

    #[test]
    fn anleitung_und_auswahlnamen() {
        let j = r#"{"protocol": 1, "id": "farben", "version": "1", "name": "F",
          "help": {"de": "LIESMICH.md", "en": "README.md"},
          "permissions": ["ui.extend"], "ui": {"style": "f.css"},
          "settings": [{"key": "palette", "type": "choice", "choices": ["c64", "c128"],
            "choice_labels": {"c128": {"de": "C128", "en": "C128"}}}]}"#;
        let m = Manifest::parse(j).unwrap();
        assert_eq!(m.help.as_ref().unwrap().get("en"), "README.md");
        assert_eq!(m.settings[0].choice_labels["c128"].de, "C128");
        let falsch = [
            j.replace("LIESMICH.md", "../LIESMICH.md"),
            j.replace("README.md", "README.html"),
            j.replace(r#"{"de": "LIESMICH.md", "en": "README.md"}"#, r#""""#),
            j.replace(r#""c128": {"#, r#""vc20": {"#),
        ];
        for j in falsch {
            assert!(Manifest::parse(&j).is_err(), "sollte scheitern: {j}");
        }
    }

    /// Alle mitgelieferten Plugins (Ordner `plugins/`) lassen sich lesen; Anleitung und Stylesheet gibt es.
    #[test]
    fn mitgelieferte_plugins() {
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../plugins");
        let mut n = 0;
        // Dazu das Beispiel aus der Doku (docs/beispiel-plugin).
        let dirs = std::fs::read_dir(&root)
            .unwrap()
            .map(|e| e.unwrap().path())
            .chain([root.join("../docs/beispiel-plugin")]);
        for dir in dirs {
            let file = dir.join("plugin.json");
            if !file.exists() {
                continue;
            }
            let m = Manifest::parse(&std::fs::read_to_string(&file).unwrap())
                .unwrap_or_else(|e| panic!("{}: {e:#}", file.display()));
            for f in m.help.iter().flat_map(|h| [&h.de, &h.en]) {
                assert!(
                    f.is_empty() || dir.join(f).exists(),
                    "{}: {f} fehlt",
                    dir.display()
                );
            }
            if let Some(st) = &m.ui.style {
                assert!(dir.join(st).exists(), "{}: {st} fehlt", dir.display());
            }
            n += 1;
        }
        assert!(n >= 5, "nur {n} Plugins gefunden");
    }
}
