//! Plugin-Seite: Schleife, die Breadbins Anfragen an ein [`Plugin`] weitergibt.
//!
//! ```no_run
//! use breadbin_plugin_sdk::*;
//! struct Mein;
//! impl Plugin for Mein {
//!     fn run(&mut self, p: RunParams, host: &mut Host) -> anyhow::Result<ActionResult> {
//!         let geraete = host.devices()?;
//!         Ok(ActionResult { messages: vec![Text::new(&format!("{} Geräte", geraete.len()),
//!             &format!("{} devices", geraete.len()))], ..Default::default() })
//!     }
//! }
//! fn main() -> anyhow::Result<()> { serve(Mein) }
//! ```

use crate::rpc::{Handler, Incoming, Peer, RpcError};
use crate::{
    ActionResult, AppliedParams, DeviceInfo, DirEntry, HashInfo, InitParams, InputEvent, OpResult,
    RunParams, TargetInfo, methods,
};
use anyhow::{Result, bail};
use serde_json::{Value, json};
use std::io::{BufRead, Write};

pub trait Plugin {
    fn initialize(&mut self, _init: &InitParams) -> Result<()> {
        Ok(())
    }
    fn run(&mut self, params: RunParams, host: &mut Host) -> Result<ActionResult>;
    fn plan_applied(&mut self, _params: AppliedParams, _host: &mut Host) -> Result<()> {
        Ok(())
    }
}

/// Merkt sich `$/cancel`, das während einer eigenen Anfrage eintrifft.
struct CancelWatch<'a>(&'a mut bool);

impl Handler for CancelWatch<'_> {
    fn request(&mut self, method: &str, _: Value) -> Result<Value, RpcError> {
        Err(RpcError::not_found(method))
    }
    fn notification(&mut self, method: &str, _: Value) {
        if method == methods::CANCEL {
            *self.0 = true;
        }
    }
}

/// Zugang zu Breadbin während einer Aktion.
pub struct Host {
    peer: Peer<Box<dyn BufRead>, Box<dyn Write>>,
    cancelled: bool,
    pub init: InitParams,
}

impl Host {
    /// Beliebige Host-Methode aufrufen.
    pub fn call(&mut self, method: &str, params: Value) -> Result<Value> {
        let mut w = CancelWatch(&mut self.cancelled);
        self.peer.call(method, params, &mut w)
    }

    fn typed<T: serde::de::DeserializeOwned>(&mut self, method: &str, params: Value) -> Result<T> {
        Ok(serde_json::from_value(self.call(method, params)?)?)
    }

    /// Hat der Nutzer abgebrochen? Lange Schleifen sollten das regelmäßig prüfen.
    pub fn cancelled(&self) -> bool {
        self.cancelled
    }

    pub fn lang(&self) -> &str {
        &self.init.lang
    }

    pub fn devices(&mut self) -> Result<Vec<DeviceInfo>> {
        self.typed(methods::DEVICES_LIST, json!({}))
    }

    pub fn list_dir(
        &mut self,
        device_id: i64,
        path: &str,
        recursive: bool,
    ) -> Result<Vec<DirEntry>> {
        self.typed(
            methods::DEVICE_LIST_DIR,
            json!({"device_id": device_id, "path": path, "recursive": recursive}),
        )
    }

    pub fn hash(&mut self, device_id: i64, path: &str) -> Result<HashInfo> {
        self.typed(
            methods::DEVICE_HASH,
            json!({"device_id": device_id, "path": path}),
        )
    }

    pub fn journal_results(&mut self, plan_id: &str) -> Result<Vec<OpResult>> {
        self.typed(methods::JOURNAL_RESULTS, json!({"plan_id": plan_id}))
    }

    /// Die Prüfsummen aus `sha1s`, die in der Bibliothek vorkommen (`library.read`).
    pub fn known(&mut self, sha1s: &[String]) -> Result<Vec<String>> {
        self.typed(methods::LIBRARY_KNOWN, json!({"sha1s": sha1s}))
    }

    /// Steuerbare Ziele (`device.control`).
    pub fn control_targets(&mut self) -> Result<Vec<TargetInfo>> {
        self.typed(methods::CONTROL_TARGETS, json!({}))
    }

    /// Bildschirmfoto als PNG (`crop`: nur 320 × 200 ohne Rahmen).
    pub fn control_screen(&mut self, target: &str, crop: bool) -> Result<Vec<u8>> {
        let v = self.call(
            methods::CONTROL_SCREEN,
            json!({"target": target, "crop": crop}),
        )?;
        let b64 = v["png"].as_str().unwrap_or_default();
        crate::base64_decode(b64)
    }

    pub fn control_input(&mut self, target: &str, events: &[InputEvent]) -> Result<()> {
        self.call(
            methods::CONTROL_INPUT,
            json!({"target": target, "events": events}),
        )?;
        Ok(())
    }

    /// Text in den Tastaturpuffer tippen; `\n` = RETURN.
    pub fn control_text(&mut self, target: &str, text: &str) -> Result<()> {
        self.call(
            methods::CONTROL_TEXT,
            json!({"target": target, "text": text}),
        )?;
        Ok(())
    }

    /// `control.reset`, `control.stop`, `control.power_off` (nur Ziel als Parameter).
    pub fn control(&mut self, method: &str, target: &str) -> Result<()> {
        self.call(method, json!({"target": target}))?;
        Ok(())
    }

    pub fn control_pause(&mut self, target: &str, on: bool) -> Result<()> {
        self.call(methods::CONTROL_PAUSE, json!({"target": target, "on": on}))?;
        Ok(())
    }

    /// Inhalt aus der Bibliothek starten; Antwort ist Breadbins Meldung.
    pub fn control_launch(&mut self, target: &str, sha1: &str) -> Result<String> {
        let v = self.call(
            methods::CONTROL_LAUNCH,
            json!({"target": target, "sha1": sha1}),
        )?;
        Ok(v["message"].as_str().unwrap_or_default().to_string())
    }

    /// Werte einer eigenen Spalte setzen (`ui.extend`); `None` löscht den Wert eines Spiels.
    pub fn set_values(
        &mut self,
        column: &str,
        values: &std::collections::HashMap<String, Option<String>>,
    ) -> Result<()> {
        self.call(
            methods::UI_SET_VALUES,
            json!({"column": column, "values": values}),
        )?;
        Ok(())
    }

    /// Wie [`Host::set_values`], aber mit Sortierschlüssel je Wert ([`crate::CellValue`]).
    pub fn set_cells(
        &mut self,
        column: &str,
        values: &std::collections::HashMap<String, Option<crate::CellValue>>,
    ) -> Result<()> {
        self.call(
            methods::UI_SET_VALUES,
            json!({"column": column, "values": values}),
        )?;
        Ok(())
    }

    /// Alle Werte einer eigenen Spalte löschen.
    pub fn clear_values(&mut self, column: &str) -> Result<()> {
        self.call(methods::UI_CLEAR_VALUES, json!({"column": column}))?;
        Ok(())
    }

    /// Text einer eigenen Karte in der Seitenleiste setzen.
    pub fn set_card(&mut self, card: &str, text: &crate::Text) -> Result<()> {
        self.call(methods::UI_SET_CARD, json!({"card": card, "text": text}))?;
        Ok(())
    }

    /// Text und anklickbare Spiele einer eigenen Karte setzen (höchstens
    /// [`crate::manifest::UI_CARD_GAMES_MAX`]; ein Klick öffnet das Spiel in Breadbin).
    pub fn set_card_games(
        &mut self,
        card: &str,
        text: &crate::Text,
        games: &[crate::CardGame],
    ) -> Result<()> {
        self.call(
            methods::UI_SET_CARD,
            json!({"card": card, "text": text, "games": games}),
        )?;
        Ok(())
    }

    pub fn progress(&mut self, done: u64, total: u64, text: &str) -> Result<()> {
        self.peer.notify(
            methods::PROGRESS,
            json!({"done": done, "total": total, "text": text}),
        )
    }

    pub fn log(&mut self, level: &str, text: &str) -> Result<()> {
        self.peer
            .notify(methods::LOG, json!({"level": level, "text": text}))
    }
}

/// Plugin über stdin/stdout bedienen, bis Breadbin `shutdown` schickt.
pub fn serve(plugin: impl Plugin) -> Result<()> {
    let stdin = std::io::stdin();
    serve_with(
        plugin,
        Box::new(std::io::BufReader::new(stdin)),
        Box::new(std::io::stdout()),
    )
}

/// Wie [`serve`], mit eigenen Strömen (für Tests).
pub fn serve_with(
    mut plugin: impl Plugin,
    reader: Box<dyn BufRead>,
    writer: Box<dyn Write>,
) -> Result<()> {
    let mut host = Host {
        peer: Peer::new(reader, writer, "p"),
        cancelled: false,
        init: InitParams::default(),
    };
    loop {
        let Some(msg) = host.peer.read()? else {
            return Ok(());
        };
        match msg {
            Incoming::Request { id, method, params } => {
                let result: Result<Value, RpcError> = match method.as_str() {
                    methods::INITIALIZE => match serde_json::from_value::<InitParams>(params) {
                        Ok(init) if init.protocol != crate::PROTOCOL => Err(RpcError::new(
                            RpcError::INVALID_PARAMS,
                            format!("protocol {} not supported", init.protocol),
                        )),
                        Ok(init) => {
                            let r = plugin.initialize(&init);
                            host.init = init;
                            r.map(|_| json!({"protocol": crate::PROTOCOL}))
                                .map_err(RpcError::internal)
                        }
                        Err(e) => Err(RpcError::new(RpcError::INVALID_PARAMS, e.to_string())),
                    },
                    methods::ACTION_RUN => match serde_json::from_value::<RunParams>(params) {
                        Ok(p) => {
                            host.cancelled = false;
                            match plugin.run(p, &mut host) {
                                Ok(r) => serde_json::to_value(r).map_err(RpcError::internal),
                                Err(e) if host.cancelled => {
                                    Err(RpcError::new(RpcError::CANCELLED, e.to_string()))
                                }
                                Err(e) => Err(RpcError::internal(format!("{e:#}"))),
                            }
                        }
                        Err(e) => Err(RpcError::new(RpcError::INVALID_PARAMS, e.to_string())),
                    },
                    methods::PLAN_APPLIED => {
                        match serde_json::from_value::<AppliedParams>(params) {
                            Ok(p) => plugin
                                .plan_applied(p, &mut host)
                                .map(|_| Value::Null)
                                .map_err(|e| RpcError::internal(format!("{e:#}"))),
                            Err(e) => Err(RpcError::new(RpcError::INVALID_PARAMS, e.to_string())),
                        }
                    }
                    methods::SHUTDOWN => {
                        host.peer.respond(id, Ok(Value::Null))?;
                        return Ok(());
                    }
                    m => Err(RpcError::not_found(m)),
                };
                host.peer.respond(id, result)?;
            }
            Incoming::Notification { method, .. } => {
                if method == methods::CANCEL {
                    host.cancelled = true;
                }
            }
            Incoming::Response { .. } => bail!("unexpected response"),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Text;
    use std::io::Cursor;
    use std::sync::{Arc, Mutex};

    struct Zaehler;
    impl Plugin for Zaehler {
        fn run(&mut self, p: RunParams, host: &mut Host) -> Result<ActionResult> {
            let n = host.devices()?.len();
            Ok(ActionResult {
                messages: vec![Text::new(&format!("{} {n}", p.action), "")],
                ..Default::default()
            })
        }
    }

    #[derive(Clone)]
    struct Sammler(Arc<Mutex<Vec<u8>>>);
    impl Write for Sammler {
        fn write(&mut self, b: &[u8]) -> std::io::Result<usize> {
            self.0.lock().unwrap().extend_from_slice(b);
            Ok(b.len())
        }
        fn flush(&mut self) -> std::io::Result<()> {
            Ok(())
        }
    }

    #[test]
    fn ablauf() {
        let input = concat!(
            r#"{"jsonrpc":"2.0","id":"h1","method":"initialize","params":{"protocol":1,"breadbin":"0.9.9","lang":"de","data_dir":"/tmp","os":"macos"}}"#,
            "\n",
            r#"{"jsonrpc":"2.0","id":"h2","method":"action.run","params":{"action":"zaehle"}}"#,
            "\n",
            // Antwort des Hosts auf devices.list (Kennung p1)
            r#"{"jsonrpc":"2.0","id":"p1","result":[{"id":1,"name":"Elite","kind":"ultimate","host":"192.0.2.1","upload_dir":"/USB0/B","has_mtime":true}]}"#,
            "\n",
            r#"{"jsonrpc":"2.0","id":"h3","method":"shutdown"}"#,
            "\n",
        );
        let out = Sammler(Arc::new(Mutex::new(Vec::new())));
        serve_with(Zaehler, Box::new(Cursor::new(input)), Box::new(out.clone())).unwrap();
        let text = String::from_utf8(out.0.lock().unwrap().clone()).unwrap();
        let lines: Vec<&str> = text.lines().collect();
        assert!(lines[0].contains(r#""id":"h1""#) && lines[0].contains(r#""protocol":1"#));
        assert!(lines[1].contains(r#""method":"devices.list""#));
        assert!(lines[2].contains(r#""id":"h2""#) && lines[2].contains("zaehle 1"));
        assert!(lines[3].contains(r#""id":"h3""#));
    }
}
