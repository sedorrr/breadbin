//! Oberflächen-Erweiterungen der Plugins (Recht `ui.extend`): Werte eigener Spalten, Texte eigener
//! Karten und Stylesheets. Breadbin speichert die Werte selbst, damit die Liste sie ohne laufendes
//! Plugin zeigen kann; gezeichnet wird alles von Breadbin.

use super::Installed;
use super::sdk::Text;
use super::sdk::manifest::{UI_CARD_GAMES_MAX, UI_CARD_MAX, UI_VALUE_MAX};
use super::sdk::{CardGame, CellValue};
use anyhow::{Context, Result, bail};
use rusqlite::{Connection, params};
use std::collections::HashMap;

/// Größtes Stylesheet eines Plugins.
pub const STYLE_MAX: u64 = 256 * 1024;

fn col_key(column: &str) -> String {
    format!("col:{column}")
}

fn card_key(card: &str) -> String {
    format!("card:{card}")
}

/// Kürzt auf höchstens `max` Zeichen und entfernt Steuerzeichen (außer Zeilenumbruch).
fn clean(s: &str, max: usize) -> String {
    s.chars()
        .filter(|c| !c.is_control() || *c == '\n')
        .take(max)
        .collect::<String>()
        .trim()
        .to_string()
}

/// Werte einer Spalte setzen; `None` oder leer löscht den Wert.
pub fn set_values(
    conn: &Connection,
    plugin: &str,
    column: &str,
    values: &HashMap<String, Option<CellValue>>,
) -> Result<usize> {
    if values.len() > 200_000 {
        bail!("too many values");
    }
    let key = col_key(column);
    let tx = conn.unchecked_transaction()?;
    let mut n = 0;
    {
        let mut put = tx.prepare_cached(
            "INSERT INTO plugin_values(plugin, key, sha1, value, sort) VALUES(?1, ?2, ?3, ?4, ?5)
             ON CONFLICT(plugin, key, sha1) DO UPDATE SET value = excluded.value, sort = excluded.sort",
        )?;
        let mut del = tx.prepare_cached(
            "DELETE FROM plugin_values WHERE plugin = ?1 AND key = ?2 AND sha1 = ?3",
        )?;
        for (sha1, v) in values {
            let sha1 = sha1.to_ascii_lowercase();
            if sha1.len() != 40 || !sha1.bytes().all(|b| b.is_ascii_hexdigit()) {
                bail!("not a sha1: {sha1}");
            }
            let text = v.as_ref().map(|v| clean(v.text(), UI_VALUE_MAX));
            let sort = v
                .as_ref()
                .and_then(CellValue::sort_key)
                .map(|s| clean(s, UI_VALUE_MAX))
                .filter(|s| !s.is_empty());
            match text {
                Some(t) if !t.is_empty() => put.execute(params![plugin, key, sha1, t, sort])?,
                _ => del.execute(params![plugin, key, sha1])?,
            };
            n += 1;
        }
    }
    tx.commit()?;
    Ok(n)
}

pub fn clear_values(conn: &Connection, plugin: &str, column: &str) -> Result<()> {
    conn.execute(
        "DELETE FROM plugin_values WHERE plugin = ?1 AND key = ?2",
        params![plugin, col_key(column)],
    )?;
    Ok(())
}

/// Alle Werte einer Spalte: SHA-1 → Text.
pub fn values(conn: &Connection, plugin: &str, column: &str) -> Result<HashMap<String, String>> {
    let mut st = conn
        .prepare_cached("SELECT sha1, value FROM plugin_values WHERE plugin = ?1 AND key = ?2")?;
    let rows = st.query_map(params![plugin, col_key(column)], |r| {
        Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?))
    })?;
    Ok(rows.collect::<rusqlite::Result<_>>()?)
}

/// Sortierschlüssel einer Spalte je Inhalt (eigener Schlüssel, sonst der Text).
pub fn sort_keys(conn: &Connection, plugin: &str, column: &str) -> Result<HashMap<String, String>> {
    let mut st = conn.prepare_cached(
        "SELECT sha1, COALESCE(sort, value) FROM plugin_values WHERE plugin = ?1 AND key = ?2",
    )?;
    let rows = st.query_map(params![plugin, col_key(column)], |r| {
        Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?))
    })?;
    Ok(rows.collect::<rusqlite::Result<_>>()?)
}

/// Inhalt einer Karte: Text und anklickbare Spiele.
#[derive(Debug, Clone, Default, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct Card {
    pub text: Option<Text>,
    #[serde(default)]
    pub games: Vec<CardGame>,
}

pub fn set_card(
    conn: &Connection,
    plugin: &str,
    card: &str,
    text: &Text,
    games: &[CardGame],
) -> Result<()> {
    if games.len() > UI_CARD_GAMES_MAX {
        bail!("more than {UI_CARD_GAMES_MAX} games on a card");
    }
    let mut list = Vec::with_capacity(games.len());
    for g in games {
        let sha1 = g.sha1.to_ascii_lowercase();
        if sha1.len() != 40 || !sha1.bytes().all(|b| b.is_ascii_hexdigit()) {
            bail!("not a sha1: {}", g.sha1);
        }
        list.push(CardGame {
            sha1,
            note: clean(&g.note, UI_VALUE_MAX),
        });
    }
    let c = Card {
        text: Some(Text {
            de: clean(&text.de, UI_CARD_MAX),
            en: clean(&text.en, UI_CARD_MAX),
        }),
        games: list,
    };
    conn.execute(
        "INSERT INTO plugin_values(plugin, key, sha1, value) VALUES(?1, ?2, '', ?3)
         ON CONFLICT(plugin, key, sha1) DO UPDATE SET value = excluded.value",
        params![plugin, card_key(card), serde_json::to_string(&c)?],
    )?;
    Ok(())
}

pub fn card(conn: &Connection, plugin: &str, card: &str) -> Result<Card> {
    let v: Option<String> = conn
        .query_row(
            "SELECT value FROM plugin_values WHERE plugin = ?1 AND key = ?2 AND sha1 = ''",
            params![plugin, card_key(card)],
            |r| r.get(0),
        )
        .ok();
    let Some(v) = v else {
        return Ok(Card::default());
    };
    // Erste Fassung speicherte nur den Text.
    Ok(serde_json::from_str::<Card>(&v)
        .ok()
        .filter(|c| c.text.is_some() || !c.games.is_empty())
        .or_else(|| {
            serde_json::from_str::<Text>(&v).ok().map(|t| Card {
                text: Some(t),
                games: Vec::new(),
            })
        })
        .unwrap_or_default())
}

/// Titel eines Inhalts für die Anzeige (Angaben, sonst Dateititel); `None`, wenn er nicht mehr
/// in der Bibliothek liegt.
pub fn game_title(conn: &Connection, sha1: &str) -> Result<Option<String>> {
    let mut st = conn.prepare_cached(
        "SELECT COALESCE((SELECT m.title FROM metadata m WHERE m.sha1 = ?1 AND m.status = 'ok'),
                         (SELECT MIN(f.title) FROM files f WHERE f.sha1 = ?1))",
    )?;
    Ok(st.query_row([sha1], |r| r.get::<_, Option<String>>(0))?)
}

/// Alles löschen, was ein Plugin in der Oberfläche hinterlegt hat.
pub fn forget(conn: &Connection, plugin: &str) -> Result<()> {
    conn.execute("DELETE FROM plugin_values WHERE plugin = ?1", [plugin])?;
    Ok(())
}

/// Stylesheet eines Plugins lesen. `@import` fällt weg (keine fremden Dateien nachladen);
/// Adressen in `url()` blockt ohnehin die Inhaltsrichtlinie der Oberfläche.
pub fn style(inst: &Installed) -> Result<Option<String>> {
    let Some(rel) = &inst.manifest.ui.style else {
        return Ok(None);
    };
    let path = inst.dir.join(rel);
    let len = std::fs::metadata(&path)?.len();
    if len > STYLE_MAX {
        bail!("{}: larger than {} KB", path.display(), STYLE_MAX / 1024);
    }
    let css = std::fs::read_to_string(&path)?;
    Ok(Some(strip_imports(&css)))
}

/// Anleitung eines Plugins (Feld `help`) in der Sprache `lang` lesen, sonst in der anderen.
pub fn help(inst: &Installed, lang: &str) -> Result<Option<String>> {
    let Some(h) = &inst.manifest.help else {
        return Ok(None);
    };
    let rel = h.get(lang);
    if rel.is_empty() {
        return Ok(None);
    }
    let path = inst.dir.join(rel);
    let len = std::fs::metadata(&path)
        .with_context(|| path.display().to_string())?
        .len();
    if len > super::sdk::manifest::HELP_MAX {
        bail!(
            "{}: larger than {} KB",
            path.display(),
            super::sdk::manifest::HELP_MAX / 1024
        );
    }
    let bytes = std::fs::read(&path).with_context(|| path.display().to_string())?;
    Ok(Some(String::from_utf8_lossy(&bytes).into_owned()))
}

/// Einstellungen eines Gestaltungs-Plugins für die Oberfläche: Auswahl (nur erlaubte Werte) und
/// Ja/Nein (`on`/`off`) und Farben (`#rrggbb`) der obersten Ebene; Schlüssel nur aus a-z, 0-9, `-`, `_`.
pub fn style_settings(inst: &Installed) -> Vec<(String, String)> {
    let values = super::effective_settings(inst);
    let mut out = Vec::new();
    for f in &inst.manifest.settings {
        let key_ok = !f.key.is_empty()
            && f.key.len() <= 40
            && f.key
                .chars()
                .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-' || c == '_');
        if !key_ok {
            continue;
        }
        let v = values.get(&f.key);
        let value = match f.kind.as_str() {
            "choice" => v
                .and_then(|v| v.as_str())
                .filter(|v| f.choices.iter().any(|c| c == v))
                .unwrap_or(&f.choices[0])
                .to_string(),
            "bool" => {
                if v.and_then(|v| v.as_bool()).unwrap_or(false) {
                    "on".into()
                } else {
                    "off".into()
                }
            }
            "color" => {
                if let Some(c) = v
                    .and_then(|v| v.as_str())
                    .filter(|c| super::sdk::manifest::is_color(c))
                {
                    out.push((f.key.clone(), c.to_ascii_lowercase()));
                }
                continue;
            }
            _ => continue,
        };
        // Nur Werte, die als Merkmal und CSS-Wert sicher sind.
        if value.is_empty()
            || value.len() > 40
            || !value
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
        {
            continue;
        }
        out.push((f.key.clone(), value));
    }
    out
}

fn strip_imports(css: &str) -> String {
    let mut out = String::with_capacity(css.len());
    let mut rest = css;
    while let Some(i) = rest.to_ascii_lowercase().find("@import") {
        out.push_str(&rest[..i]);
        rest = &rest[i..];
        match rest.find(';') {
            Some(j) => rest = &rest[j + 1..],
            None => rest = "",
        }
    }
    out.push_str(rest);
    // Kein Ausbruch aus dem <style>-Element.
    out.replace("</", "<\\/")
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::db;

    #[test]
    fn werte_und_karten() {
        let conn = db::open_in_memory().unwrap();
        let a = "a".repeat(40);
        let b = "B".repeat(40);
        let mut v = HashMap::new();
        v.insert(a.clone(), Some(CellValue::sorted("📌 heute", "2026-12-11")));
        v.insert(b.clone(), Some(CellValue::Text("x".repeat(500))));
        assert_eq!(set_values(&conn, "p", "pin", &v).unwrap(), 2);
        let got = values(&conn, "p", "pin").unwrap();
        assert_eq!(got[&a], "📌 heute");
        assert_eq!(got[&"b".repeat(40)].chars().count(), UI_VALUE_MAX);
        // anderes Plugin, andere Spalte: getrennt
        assert!(values(&conn, "q", "pin").unwrap().is_empty());
        let keys = sort_keys(&conn, "p", "pin").unwrap();
        assert_eq!(keys[&a], "2026-12-11");
        assert_eq!(keys[&"b".repeat(40)].chars().count(), UI_VALUE_MAX);
        // löschen per None
        let mut v = HashMap::new();
        v.insert(a.clone(), None);
        set_values(&conn, "p", "pin", &v).unwrap();
        assert_eq!(values(&conn, "p", "pin").unwrap().len(), 1);
        let mut falsch = HashMap::new();
        falsch.insert("kein".into(), Some(CellValue::Text("x".into())));
        assert!(set_values(&conn, "p", "pin", &falsch).is_err());
        clear_values(&conn, "p", "pin").unwrap();
        assert!(values(&conn, "p", "pin").unwrap().is_empty());

        let games = vec![CardGame {
            sha1: a.to_uppercase(),
            note: "11.12.2026".into(),
        }];
        set_card(
            &conn,
            "p",
            "stand",
            &Text::new("3 gemerkt", "3 pinned"),
            &games,
        )
        .unwrap();
        let c = card(&conn, "p", "stand").unwrap();
        assert_eq!(c.text.unwrap().en, "3 pinned");
        assert_eq!(c.games[0].sha1, a);
        assert_eq!(card(&conn, "p", "anders").unwrap(), Card::default());
        let viele = vec![games[0].clone(); UI_CARD_GAMES_MAX + 1];
        assert!(set_card(&conn, "p", "stand", &Text::new("x", "x"), &viele).is_err());
        let falsch = vec![CardGame {
            sha1: "kein".into(),
            note: String::new(),
        }];
        assert!(set_card(&conn, "p", "stand", &Text::new("x", "x"), &falsch).is_err());
        // Altform (nur Text) bleibt lesbar
        conn.execute(
            "UPDATE plugin_values SET value = '{\"de\":\"alt\",\"en\":\"old\"}' WHERE key = 'card:stand'",
            [],
        )
        .unwrap();
        assert_eq!(card(&conn, "p", "stand").unwrap().text.unwrap().de, "alt");
        forget(&conn, "p").unwrap();
        assert_eq!(card(&conn, "p", "stand").unwrap(), Card::default());
    }

    #[test]
    fn imports_fallen_weg() {
        let css = "@import url(https://x/y.css);\nbody{color:red}\n@IMPORT 'z.css';a{b:c}</style><script>";
        let s = strip_imports(css);
        assert!(!s.to_lowercase().contains("@import"));
        assert!(s.contains("body{color:red}") && s.contains("a{b:c}"));
        assert!(!s.contains("</style>"));
    }

    #[test]
    fn gestaltung_einstellungen_und_anleitung() {
        let dir = std::env::temp_dir().join(format!("bb-hilfe-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("LIESMICH.md"), "# Hallo").unwrap();
        let manifest = super::super::sdk::Manifest::parse(
            r##"{"protocol": 1, "id": "farben", "version": "1", "name": "F",
              "help": {"de": "LIESMICH.md"},
              "permissions": ["ui.extend"], "ui": {"style": "f.css"},
              "settings": [
                {"key": "palette", "type": "choice", "choices": ["c64", "c128"], "default": "c64"},
                {"key": "rahmen", "type": "bool"},
                {"key": "grund", "type": "color", "default": "#352879"},
                {"key": "schrift", "type": "color"},
                {"key": "name", "type": "string", "default": "x"}]}"##,
        )
        .unwrap();
        let mut inst = Installed {
            dir: dir.clone(),
            manifest,
            enabled: true,
            settings: serde_json::json!({"rahmen": true}),
            bundled: false,
        };
        assert_eq!(
            style_settings(&inst),
            vec![
                ("palette".into(), "c64".into()),
                ("rahmen".into(), "on".into()),
                ("grund".into(), "#352879".into())
            ]
        );
        // Unbekannter Wert fällt auf die erste Wahl zurück, falsche Farben fallen weg.
        inst.settings = serde_json::json!({"palette": "\"><script>", "rahmen": false,
            "grund": "red;}", "schrift": "#A0B0C0"});
        assert_eq!(
            style_settings(&inst),
            vec![
                ("palette".into(), "c64".into()),
                ("rahmen".into(), "off".into()),
                ("schrift".into(), "#a0b0c0".into())
            ]
        );
        // Anleitung: fehlt Englisch, gilt Deutsch.
        assert_eq!(help(&inst, "en").unwrap().as_deref(), Some("# Hallo"));
        inst.manifest.help = None;
        assert_eq!(help(&inst, "de").unwrap(), None);
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
