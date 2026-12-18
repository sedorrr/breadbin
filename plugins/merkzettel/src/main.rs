//! Breadbin-Plugin „Merkzettel“ – Beispiel für Erweiterungen der Oberfläche (`ui.extend`).
//!
//! - Aktionen mit Kontext `selection` („Merken“, „Nicht mehr merken“) erscheinen als Knöpfe in der
//!   Detailansicht, bei markierten Spielen und im Rechtsklick-Menü der Liste.
//! - Die Spalte `pin` zeigt das Datum; die Werte setzt das Plugin mit `ui.set_values`, Breadbin
//!   speichert sie und zeichnet die Liste ohne laufendes Plugin.
//! - Der Abschnitt `info` der Detailansicht ruft beim Aufklappen die Aktion `info` (Kontext `internal`).
//! - Die Karte `stand` in der Seitenleiste zeigt einen Text (`ui.set_card`) und den Knopf „Leeren“.
//!
//! Gemerkt wird in `merkzettel.json` im Datenordner des Plugins: je Eintrag die Fassungen eines
//! Spiels und der Zeitpunkt.

use anyhow::{Result, bail};
use breadbin_plugin_sdk::*;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
struct Pin {
    sha1s: Vec<String>,
    /// Sekunden seit 1970
    added: u64,
}

#[derive(Debug, Default, Serialize, Deserialize)]
struct Store {
    pins: Vec<Pin>,
}

#[derive(Default)]
struct Merkzettel {
    file: PathBuf,
    lang: String,
}

fn load(path: &Path) -> Store {
    std::fs::read_to_string(path)
        .ok()
        .and_then(|s| serde_json::from_str(&s).ok())
        .unwrap_or_default()
}

fn save(path: &Path, s: &Store) -> Result<()> {
    let tmp = path.with_extension("tmp");
    std::fs::write(&tmp, serde_json::to_vec_pretty(s)?)?;
    std::fs::rename(&tmp, path)?;
    Ok(())
}

fn now() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

/// Sekunden seit 1970 → (Jahr, Monat, Tag), UTC.
fn ymd(secs: u64) -> (i64, i64, i64) {
    let z = (secs / 86_400) as i64 + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = yoe + era * 400 + i64::from(m <= 2);
    (y, m, d)
}

fn date(secs: u64, lang: &str) -> String {
    let (y, m, d) = ymd(secs);
    if lang == "de" {
        format!("{d:02}.{m:02}.{y}")
    } else {
        format!("{y}-{m:02}-{d:02}")
    }
}

/// SHA-1-Liste aus dem Kontext (`sha1s`, sonst `sha1`), klein geschrieben, ohne Doppelte.
fn sha1s_of(ctx: &Value) -> Vec<String> {
    let mut out: Vec<String> = ctx["sha1s"]
        .as_array()
        .map(|a| {
            a.iter()
                .filter_map(Value::as_str)
                .map(str::to_lowercase)
                .collect()
        })
        .unwrap_or_default();
    if out.is_empty()
        && let Some(s) = ctx["sha1"].as_str()
    {
        out.push(s.to_lowercase());
    }
    let mut seen = HashSet::new();
    out.retain(|s| seen.insert(s.clone()));
    out
}

impl Merkzettel {
    fn t(&self, de: &str, en: &str) -> String {
        if self.lang == "de" {
            de.into()
        } else {
            en.into()
        }
    }

    /// Spalte und Karte auf den Stand der Datei bringen.
    fn publish(&self, store: &Store, removed: &[String], host: &mut Host) -> Result<()> {
        let mut values: HashMap<String, Option<CellValue>> =
            removed.iter().map(|s| (s.clone(), None)).collect();
        for p in &store.pins {
            for s in &p.sha1s {
                // Angezeigt wird das Datum, sortiert nach dem genauen Zeitpunkt.
                values.insert(
                    s.clone(),
                    Some(CellValue::sorted(
                        &format!("📌 {}", date(p.added, &self.lang)),
                        &format!("{:012}", p.added),
                    )),
                );
            }
        }
        if !values.is_empty() {
            host.set_cells("pin", &values)?;
        }
        let (text, games) = card(store, &self.lang);
        host.set_card_games("stand", &text, &games)
    }

    fn pin(&self, ctx: &Value, host: &mut Host) -> Result<ActionResult> {
        let sha1s = sha1s_of(ctx);
        if sha1s.is_empty() {
            bail!(self.t("Kein Spiel gewählt.", "No game selected."));
        }
        let mut store = load(&self.file);
        let known: HashSet<&String> = store.pins.iter().flat_map(|p| &p.sha1s).collect();
        let fresh: Vec<String> = sha1s
            .iter()
            .filter(|s| !known.contains(s))
            .cloned()
            .collect();
        if fresh.is_empty() {
            return Ok(msg(self.t("Schon gemerkt.", "Already pinned.")));
        }
        store.pins.push(Pin {
            sha1s: fresh,
            added: now(),
        });
        save(&self.file, &store)?;
        self.publish(&store, &[], host)?;
        Ok(msg(self.t("Gemerkt.", "Pinned.")))
    }

    fn unpin(&self, ctx: &Value, host: &mut Host) -> Result<ActionResult> {
        let sha1s: HashSet<String> = sha1s_of(ctx).into_iter().collect();
        let mut store = load(&self.file);
        let mut removed = Vec::new();
        store.pins.retain(|p| {
            let hit = p.sha1s.iter().any(|s| sha1s.contains(s));
            if hit {
                removed.extend(p.sha1s.iter().cloned());
            }
            !hit
        });
        if removed.is_empty() {
            return Ok(msg(self.t("War nicht gemerkt.", "Was not pinned.")));
        }
        save(&self.file, &store)?;
        self.publish(&store, &removed, host)?;
        Ok(msg(self.t("Vom Merkzettel genommen.", "Unpinned.")))
    }

    fn clear(&self, host: &mut Host) -> Result<ActionResult> {
        let store = Store::default();
        save(&self.file, &store)?;
        host.clear_values("pin")?;
        self.publish(&store, &[], host)?;
        Ok(msg(self.t("Merkzettel geleert.", "Pin list cleared.")))
    }

    /// Inhalt des Abschnitts in der Detailansicht.
    fn info(&self, ctx: &Value) -> Result<ActionResult> {
        let sha1s: HashSet<String> = sha1s_of(ctx).into_iter().collect();
        let store = load(&self.file);
        let mine = store
            .pins
            .iter()
            .find(|p| p.sha1s.iter().any(|s| sha1s.contains(s)));
        let text = match mine {
            Some(p) => Text::new(
                &format!(
                    "Gemerkt am {} ({} Fassung(en)).",
                    date(p.added, "de"),
                    p.sha1s.len()
                ),
                &format!(
                    "Pinned on {} ({} version(s)).",
                    date(p.added, "en"),
                    p.sha1s.len()
                ),
            ),
            None => Text::new(
                "Nicht auf dem Merkzettel. Merken per Knopf oben oder Rechtsklick in der Liste.",
                "Not pinned. Pin it with the button above or by right-clicking in the list.",
            ),
        };
        Ok(ActionResult {
            messages: vec![text],
            ..Default::default()
        })
    }
}

/// Karte: Anzahl und die zuletzt gemerkten Spiele (je Eintrag die erste Fassung), neueste zuerst.
fn card(store: &Store, lang: &str) -> (Text, Vec<CardGame>) {
    let n = store.pins.len();
    let mut pins: Vec<&Pin> = store.pins.iter().filter(|p| !p.sha1s.is_empty()).collect();
    pins.sort_by_key(|p| std::cmp::Reverse(p.added));
    let games: Vec<CardGame> = pins
        .iter()
        .take(manifest::UI_CARD_GAMES_MAX)
        .map(|p| CardGame {
            sha1: p.sha1s[0].clone(),
            note: date(p.added, lang),
        })
        .collect();
    let text = match n {
        0 => Text::new(
            "Noch nichts gemerkt. Merken per Rechtsklick in der Liste oder Knopf in den Details.",
            "Nothing pinned yet. Pin games by right-clicking in the list or with the button in the details.",
        ),
        1 => Text::new("1 Spiel gemerkt:", "1 game pinned:"),
        _ if n > games.len() => Text::new(
            &format!("{n} Spiele gemerkt, die neuesten {}:", games.len()),
            &format!("{n} games pinned, the latest {}:", games.len()),
        ),
        _ => Text::new(
            &format!("{n} Spiele gemerkt:"),
            &format!("{n} games pinned:"),
        ),
    };
    (text, games)
}

fn msg(s: String) -> ActionResult {
    ActionResult {
        messages: vec![Text::new(&s, &s)],
        ..Default::default()
    }
}

impl Plugin for Merkzettel {
    fn initialize(&mut self, init: &InitParams) -> Result<()> {
        self.file = PathBuf::from(&init.data_dir).join("merkzettel.json");
        self.lang = init.lang.clone();
        Ok(())
    }

    fn run(&mut self, p: RunParams, host: &mut Host) -> Result<ActionResult> {
        match p.action.as_str() {
            "pin" => self.pin(&p.context, host),
            "unpin" => self.unpin(&p.context, host),
            "clear" => self.clear(host),
            "info" => self.info(&p.context),
            a => bail!("unknown action {a}"),
        }
    }
}

fn main() -> Result<()> {
    serve(Merkzettel::default())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn karte_neueste_zuerst() {
        let store = Store {
            pins: vec![
                Pin {
                    sha1s: vec!["a".repeat(40)],
                    added: 1_000_000,
                },
                Pin {
                    sha1s: vec!["b".repeat(40), "c".repeat(40)],
                    added: 2_000_000,
                },
            ],
        };
        let (text, games) = card(&store, "de");
        assert_eq!(text.de, "2 Spiele gemerkt:");
        assert_eq!(games.len(), 2);
        assert_eq!(games[0].sha1, "b".repeat(40));
        assert_eq!(games[1].note, date(1_000_000, "de"));
        let (text, games) = card(&Store::default(), "en");
        assert!(games.is_empty());
        assert!(text.en.starts_with("Nothing pinned"));
    }

    #[test]
    fn manifest_gueltig() {
        let m = Manifest::parse(include_str!("../plugin.json")).unwrap();
        assert_eq!(m.ui.columns[0].id, "pin");
    }

    #[test]
    fn datum() {
        assert_eq!(date(0, "de"), "01.01.1970");
        assert_eq!(date(1_796_947_200, "en"), "2026-12-11");
    }

    #[test]
    fn kontext() {
        let v = serde_json::json!({"sha1s": ["AA", "aa", "bb"]});
        assert_eq!(sha1s_of(&v), vec!["aa", "bb"]);
        let v = serde_json::json!({"sha1": "CC"});
        assert_eq!(sha1s_of(&v), vec!["cc"]);
    }
}
