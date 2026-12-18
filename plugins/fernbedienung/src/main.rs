//! Breadbin-Plugin „Fernbedienung“: ein Fenster, das Geräte und das von Breadbin gestartete VICE
//! fernsteuert.
//!
//! Bild, Joystick, Tasten und Textzeile bedient Breadbin selbst (schnell, ohne Umweg). Das Plugin
//! legt fest, wie das Fenster aussieht, und erledigt die Knöpfe: Spiel starten, Reset, Pause,
//! Spiel beenden, Ausschalten, Foto speichern und eigene Textknöpfe (z. B. `LOAD"*",8,1`).

use anyhow::{Context, Result, bail};
use breadbin_plugin_sdk::*;
use serde::Deserialize;
use serde_json::{Value, json};
use std::collections::HashMap;
use std::path::PathBuf;

#[derive(Debug, Clone, Deserialize, Default)]
#[serde(default)]
struct Settings {
    interval_ms: String,
    photo_dir: String,
    macros: Vec<Macro>,
}

#[derive(Debug, Clone, Deserialize, Default)]
#[serde(default)]
struct Macro {
    name: String,
    text: String,
}

#[derive(Default)]
struct Fernbedienung {
    data_dir: PathBuf,
    settings: Settings,
    lang: String,
    /// Angehaltene Ziele (der Prozess lebt, solange das Fenster offen ist).
    paused: HashMap<String, bool>,
}

fn button(what: &str, de: &str, en: &str, needs: &str) -> PanelButton {
    PanelButton {
        id: "button".into(),
        label: Text::new(de, en),
        args: json!({"do": what}),
        needs: needs.into(),
        confirm: None,
    }
}

/// Textknopf: `\n` im eingegebenen Text steht für RETURN.
pub fn macro_text(raw: &str) -> String {
    raw.replace("\\n", "\n")
}

/// Sekunden seit 1970 → `JJJJ-MM-TT_hhmmss` (UTC), für Dateinamen.
pub fn stamp(secs: u64) -> String {
    let days = (secs / 86_400) as i64;
    let rem = secs % 86_400;
    // Kalender aus Tagen (Howard Hinnant, civil_from_days).
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = if m <= 2 { y + 1 } else { y };
    format!(
        "{y:04}-{m:02}-{d:02}_{:02}{:02}{:02}",
        rem / 3600,
        rem / 60 % 60,
        rem % 60
    )
}

impl Fernbedienung {
    fn t(&self, de: &str, en: &str) -> String {
        if self.lang == "de" {
            de.into()
        } else {
            en.into()
        }
    }

    fn panel(&self, host: &mut Host) -> Result<ActionResult> {
        let targets = host.control_targets()?;
        Ok(self.build_panel(&targets))
    }

    fn build_panel(&self, targets: &[TargetInfo]) -> ActionResult {
        if targets.is_empty() {
            return ActionResult {
                messages: vec![Text::new(
                    "Kein Gerät eingerichtet und kein VICE gestartet.",
                    "No device set up and no VICE started.",
                )],
                ..Default::default()
            };
        }
        // Vorgewählt: das erste Gerät mit Bild, sonst das erste überhaupt.
        let target = targets
            .iter()
            .find(|t| t.caps.screen)
            .or(targets.first())
            .map(|t| t.id.clone());
        let interval = self.settings.interval_ms.parse::<u64>().unwrap_or(500);
        let buttons = vec![
            button(
                "launch",
                "Gewähltes Spiel starten",
                "Start selected game",
                "launch",
            ),
            PanelButton {
                confirm: Some(Text::new(
                    "Den C64 zurücksetzen? Das laufende Programm geht verloren.",
                    "Reset the C64? The running program is lost.",
                )),
                ..button("reset", "Reset", "Reset", "reset")
            },
            button("stop", "Spiel beenden", "Quit game", "stop"),
            button("pause", "Pause / weiter", "Pause / resume", "pause"),
            button("photo", "Foto speichern", "Save picture", "screen"),
            PanelButton {
                confirm: Some(Text::new(
                    "Das Gerät ausschalten?",
                    "Switch the device off?",
                )),
                ..button("power_off", "Ausschalten", "Power off", "power_off")
            },
        ];
        let mut macros = Vec::new();
        for (i, m) in self.settings.macros.iter().enumerate() {
            if m.name.trim().is_empty() || m.text.is_empty() {
                continue;
            }
            macros.push(PanelButton {
                id: "button".into(),
                label: Text::new(&m.name, &m.name),
                args: json!({"do": "macro", "index": i}),
                needs: "text".into(),
                confirm: None,
            });
        }
        let mut elements = vec![
            PanelElement {
                kind: "screen".into(),
                interval_ms: interval.max(200),
                ..Default::default()
            },
            PanelElement {
                kind: "buttons".into(),
                buttons,
                ..Default::default()
            },
            PanelElement {
                kind: "joystick".into(),
                ..Default::default()
            },
            PanelElement {
                kind: "keyboard".into(),
                ..Default::default()
            },
            PanelElement {
                kind: "text".into(),
                ..Default::default()
            },
        ];
        if !macros.is_empty() {
            elements.push(PanelElement {
                kind: "buttons".into(),
                label: Some(Text::new("Textknöpfe", "Text buttons")),
                buttons: macros,
                ..Default::default()
            });
        }
        ActionResult {
            panel: Some(Panel {
                title: Text::new("Fernbedienung", "Remote control"),
                targets: vec![],
                target,
                elements,
            }),
            ..Default::default()
        }
    }

    fn photo_dir(&self) -> PathBuf {
        let s = self.settings.photo_dir.trim();
        if s.is_empty() {
            self.data_dir.join(self.t("Fotos", "Pictures"))
        } else {
            PathBuf::from(s)
        }
    }

    fn press(&mut self, ctx: &Value, host: &mut Host) -> Result<ActionResult> {
        let target = ctx["target"]
            .as_str()
            .filter(|s| !s.is_empty())
            .context("target")?
            .to_string();
        let what = ctx["args"]["do"].as_str().unwrap_or_default();
        let msg = |de: &str, en: &str| ActionResult {
            messages: vec![Text::new(de, en)],
            ..Default::default()
        };
        match what {
            "launch" => {
                let Some(sha1) = ctx["selection"]
                    .as_array()
                    .and_then(|a| a.first())
                    .and_then(Value::as_str)
                else {
                    bail!(self.t(
                        "Bitte zuerst in der Liste ein Spiel wählen.",
                        "Please choose a game in the list first."
                    ));
                };
                let m = host.control_launch(&target, sha1)?;
                Ok(msg(&m, &m))
            }
            "reset" => {
                host.control(methods::CONTROL_RESET, &target)?;
                self.paused.remove(&target);
                Ok(msg("Zurückgesetzt.", "Reset done."))
            }
            "stop" => {
                host.control(methods::CONTROL_STOP, &target)?;
                self.paused.remove(&target);
                Ok(msg("Spiel beendet.", "Game quit."))
            }
            "pause" => {
                let on = !self.paused.get(&target).copied().unwrap_or(false);
                host.control_pause(&target, on)?;
                self.paused.insert(target.clone(), on);
                Ok(if on {
                    msg("Angehalten.", "Paused.")
                } else {
                    msg("Läuft weiter.", "Running again.")
                })
            }
            "power_off" => {
                host.control(methods::CONTROL_POWER_OFF, &target)?;
                Ok(msg("Ausgeschaltet.", "Switched off."))
            }
            "photo" => {
                let png = host.control_screen(&target, false)?;
                let dir = self.photo_dir();
                std::fs::create_dir_all(&dir).with_context(|| dir.display().to_string())?;
                let secs = std::time::SystemTime::now()
                    .duration_since(std::time::UNIX_EPOCH)
                    .map(|d| d.as_secs())
                    .unwrap_or(0);
                let name = format!("{}_{}.png", target.replace(':', "-"), stamp(secs));
                let file = dir.join(name);
                // Nie überschreiben.
                use std::io::Write;
                std::fs::OpenOptions::new()
                    .write(true)
                    .create_new(true)
                    .open(&file)
                    .and_then(|mut f| f.write_all(&png))
                    .with_context(|| file.display().to_string())?;
                let p = file.display().to_string();
                Ok(msg(
                    &format!("Foto gespeichert: {p}"),
                    &format!("Picture saved: {p}"),
                ))
            }
            "macro" => {
                let i = ctx["args"]["index"].as_u64().unwrap_or(u64::MAX) as usize;
                let m = self.settings.macros.get(i).context("macro")?.clone();
                host.control_text(&target, &macro_text(&m.text))?;
                Ok(msg(
                    &format!("Getippt: {}", m.name),
                    &format!("Typed: {}", m.name),
                ))
            }
            w => bail!("unknown button {w}"),
        }
    }
}

impl Plugin for Fernbedienung {
    fn initialize(&mut self, init: &InitParams) -> Result<()> {
        self.data_dir = PathBuf::from(&init.data_dir);
        self.settings = serde_json::from_value(init.settings.clone()).unwrap_or_default();
        self.lang = init.lang.clone();
        Ok(())
    }

    fn run(&mut self, p: RunParams, host: &mut Host) -> Result<ActionResult> {
        match p.action.as_str() {
            "open" => self.panel(host),
            "button" => self.press(&p.context, host),
            a => bail!("unknown action {a}"),
        }
    }
}

fn main() -> Result<()> {
    serve(Fernbedienung::default())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn manifest_und_panel() {
        let m = Manifest::parse(include_str!("../plugin.json")).unwrap();
        assert_eq!(m.id, "fernbedienung");
        let fb = Fernbedienung {
            settings: Settings {
                macros: vec![Macro {
                    name: "Dir".into(),
                    text: "load\"$\",8\\n".into(),
                }],
                ..Default::default()
            },
            ..Default::default()
        };
        let targets = vec![
            TargetInfo {
                id: "device:1".into(),
                name: "TeensyROM".into(),
                kind: "teensyrom".into(),
                caps: Caps::default(),
            },
            TargetInfo {
                id: "device:2".into(),
                name: "Elite".into(),
                kind: "ultimate".into(),
                caps: Caps {
                    screen: true,
                    ..Default::default()
                },
            },
        ];
        let r = fb.build_panel(&targets);
        let panel = r.panel.expect("Fenster");
        assert_eq!(panel.target.as_deref(), Some("device:2"));
        panel.check(&m.actions).unwrap();
        assert_eq!(panel.elements.last().unwrap().buttons.len(), 1);
        assert!(fb.build_panel(&[]).panel.is_none());
        assert_eq!(macro_text("load\"$\",8\\nlist\\n"), "load\"$\",8\nlist\n");
    }

    #[test]
    fn zeitstempel() {
        assert_eq!(stamp(0), "1970-01-01_000000");
        assert_eq!(stamp(1_796_000_000), "2026-11-30_005320");
        assert_eq!(stamp(951_782_400), "2000-02-29_000000");
    }
}
