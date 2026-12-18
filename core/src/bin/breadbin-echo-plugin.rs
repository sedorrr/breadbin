//! Kleines Test- und Beispiel-Plugin für die Plugin-Schnittstelle.
//!
//! Aktionen: `hello` (Meldung mit Geräteanzahl), `plan` (Beispielplan), `fail` (Fehler),
//! `wait` (wartet, bis Breadbin abbricht), `ask` (ruft eine nicht erlaubte Methode auf).
//! Wird nicht mit der App ausgeliefert.

use anyhow::{Result, bail};
use breadbin_plugin_sdk::*;
use serde_json::json;

struct Echo;

impl Plugin for Echo {
    fn run(&mut self, p: RunParams, host: &mut Host) -> Result<ActionResult> {
        match p.action.as_str() {
            "hello" => {
                host.progress(1, 2, "zähle")?;
                host.log("info", "hallo aus dem Plugin")?;
                let n = host.devices()?.len();
                eprintln!("stderr-zeile");
                Ok(ActionResult {
                    messages: vec![Text::new(
                        &format!("Hallo ({}), {n} Geräte, Kontext {}", host.lang(), p.context),
                        &format!(
                            "Hello ({}), {n} devices, context {}",
                            host.lang(),
                            p.context
                        ),
                    )],
                    ..Default::default()
                })
            }
            "plan" => Ok(ActionResult {
                plan: Some(Plan {
                    title: Text::new("Beispiel", "Example"),
                    view: "list".into(),
                    roots: vec![Loc::device(1, "/USB0/Test")],
                    ops: vec![Op {
                        id: "1".into(),
                        op: OpKind::Upload,
                        src: Some(Loc::local("/tmp/a.prg")),
                        dst: Loc::device(1, "/USB0/Test/a.prg"),
                        size: 3,
                        reason: "new".into(),
                        text: None,
                        checked: true,
                    }],
                    notes: vec![],
                    row_actions: vec![],
                }),
                ..Default::default()
            }),
            "fail" => bail!("absichtlicher Fehler"),
            "wait" => {
                while !host.cancelled() {
                    // Eine Anfrage hält die Verbindung lebendig und liest dabei `$/cancel`.
                    let _ = host.call("progress.ping", json!({}));
                    std::thread::sleep(std::time::Duration::from_millis(50));
                }
                bail!("abgebrochen")
            }
            "ask" => {
                host.list_dir(1, "/USB0", false)?;
                Ok(ActionResult::default())
            }
            a => bail!("unbekannte Aktion {a}"),
        }
    }
}

fn main() -> Result<()> {
    serve(Echo)
}
