//! JSON-RPC 2.0 über eine Zeile je Nachricht, in beide Richtungen.
//!
//! [`Peer::call`] schickt eine Anfrage und wartet auf ihre Antwort. Kommt in der Zwischenzeit
//! eine Anfrage der Gegenseite (das Plugin fragt den Host während `action.run`), beantwortet
//! sie der [`Handler`] sofort. So reicht ein einziger Faden auf jeder Seite.

use anyhow::{Context, Result, anyhow, bail};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::io::{BufRead, Read, Write};

/// Fehler, den eine Methode zurückgibt.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct RpcError {
    pub code: i64,
    pub message: String,
}

impl RpcError {
    pub const METHOD_NOT_FOUND: i64 = -32601;
    pub const INVALID_PARAMS: i64 = -32602;
    pub const INTERNAL: i64 = -32603;
    /// Recht fehlt im Manifest.
    pub const FORBIDDEN: i64 = -32001;
    /// Vom Nutzer abgebrochen.
    pub const CANCELLED: i64 = -32002;

    pub fn new(code: i64, message: impl Into<String>) -> RpcError {
        RpcError {
            code,
            message: message.into(),
        }
    }
    pub fn not_found(method: &str) -> RpcError {
        RpcError::new(Self::METHOD_NOT_FOUND, format!("unknown method '{method}'"))
    }
    pub fn internal(e: impl std::fmt::Display) -> RpcError {
        RpcError::new(Self::INTERNAL, e.to_string())
    }
}

impl std::fmt::Display for RpcError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{} ({})", self.message, self.code)
    }
}

impl std::error::Error for RpcError {}

/// Beantwortet Anfragen und Benachrichtigungen der Gegenseite.
pub trait Handler {
    fn request(&mut self, method: &str, params: Value) -> Result<Value, RpcError>;
    fn notification(&mut self, _method: &str, _params: Value) {}
}

/// Handler, der alles ablehnt (für Seiten ohne eigene Methoden).
pub struct NoHandler;

impl Handler for NoHandler {
    fn request(&mut self, method: &str, _: Value) -> Result<Value, RpcError> {
        Err(RpcError::not_found(method))
    }
}

/// Eingehende Nachricht.
#[derive(Debug)]
pub enum Incoming {
    Request {
        id: Value,
        method: String,
        params: Value,
    },
    Notification {
        method: String,
        params: Value,
    },
    Response {
        id: Value,
        result: Result<Value, RpcError>,
    },
}

/// Eine Seite der Verbindung.
pub struct Peer<R: BufRead, W: Write> {
    reader: R,
    writer: W,
    next_id: u64,
    /// Vorsilbe der eigenen Kennungen („h“ Host, „p“ Plugin), damit sich Antworten nie verwechseln.
    prefix: &'static str,
    /// Längste erlaubte Zeile (Schutz gegen Speicherfresser).
    pub max_line: usize,
}

impl<R: BufRead, W: Write> Peer<R, W> {
    pub fn new(reader: R, writer: W, prefix: &'static str) -> Self {
        Peer {
            reader,
            writer,
            next_id: 1,
            prefix,
            max_line: 64 * 1024 * 1024,
        }
    }

    fn send(&mut self, v: &Value) -> Result<()> {
        let mut line = serde_json::to_string(v)?;
        line.push('\n');
        self.writer.write_all(line.as_bytes())?;
        self.writer.flush()?;
        Ok(())
    }

    pub fn notify(&mut self, method: &str, params: Value) -> Result<()> {
        self.send(&json!({"jsonrpc": "2.0", "method": method, "params": params}))
    }

    pub fn respond(&mut self, id: Value, result: Result<Value, RpcError>) -> Result<()> {
        match result {
            Ok(r) => self.send(&json!({"jsonrpc": "2.0", "id": id, "result": r})),
            Err(e) => self.send(&json!({"jsonrpc": "2.0", "id": id, "error": e})),
        }
    }

    /// Nächste Nachricht; `None` am Ende der Verbindung.
    pub fn read(&mut self) -> Result<Option<Incoming>> {
        loop {
            let mut line = String::new();
            let n = Read::take(self.reader.by_ref(), self.max_line as u64 + 1)
                .read_line(&mut line)
                .context("read")?;
            if n == 0 {
                return Ok(None);
            }
            if n > self.max_line {
                bail!("message longer than {} bytes", self.max_line);
            }
            let line = line.trim();
            if line.is_empty() {
                continue;
            }
            let v: Value = serde_json::from_str(line).with_context(|| {
                format!("not JSON: {}", line.chars().take(200).collect::<String>())
            })?;
            return parse(v).map(Some);
        }
    }

    /// Anfrage schicken und auf die Antwort warten; Anfragen der Gegenseite beantwortet `handler`.
    pub fn call(
        &mut self,
        method: &str,
        params: Value,
        handler: &mut dyn Handler,
    ) -> Result<Value> {
        let id = format!("{}{}", self.prefix, self.next_id);
        self.next_id += 1;
        self.send(&json!({"jsonrpc": "2.0", "id": id, "method": method, "params": params}))?;
        loop {
            match self.read()? {
                None => bail!("connection closed while waiting for '{method}'"),
                Some(Incoming::Response { id: rid, result }) => {
                    if rid.as_str() == Some(id.as_str()) {
                        return result.map_err(|e| anyhow!(e));
                    }
                    // Fremde Antwort: verwerfen.
                }
                Some(Incoming::Request {
                    id: rid,
                    method: m,
                    params: p,
                }) => {
                    let r = handler.request(&m, p);
                    self.respond(rid, r)?;
                }
                Some(Incoming::Notification {
                    method: m,
                    params: p,
                }) => handler.notification(&m, p),
            }
        }
    }

    pub fn into_inner(self) -> (R, W) {
        (self.reader, self.writer)
    }
}

fn parse(v: Value) -> Result<Incoming> {
    let obj = v
        .as_object()
        .ok_or_else(|| anyhow!("message is not an object"))?;
    let id = obj.get("id").cloned();
    if let Some(m) = obj.get("method").and_then(Value::as_str) {
        let params = obj.get("params").cloned().unwrap_or(Value::Null);
        return Ok(match id {
            Some(id) if !id.is_null() => Incoming::Request {
                id,
                method: m.into(),
                params,
            },
            _ => Incoming::Notification {
                method: m.into(),
                params,
            },
        });
    }
    let id = id.ok_or_else(|| anyhow!("message without method and id"))?;
    let result = if let Some(e) = obj.get("error") {
        Err(serde_json::from_value(e.clone()).unwrap_or_else(|_| RpcError::internal(e.to_string())))
    } else {
        Ok(obj.get("result").cloned().unwrap_or(Value::Null))
    };
    Ok(Incoming::Response { id, result })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Cursor;

    struct Echo;
    impl Handler for Echo {
        fn request(&mut self, method: &str, params: Value) -> Result<Value, RpcError> {
            if method == "echo" {
                Ok(params)
            } else {
                Err(RpcError::not_found(method))
            }
        }
    }

    #[test]
    fn antwort_mit_zwischenanfrage() {
        // Die Gegenseite fragt zuerst selbst („echo“), dann kommt die Antwort auf h1.
        let input = concat!(
            r#"{"jsonrpc":"2.0","id":"p1","method":"echo","params":{"x":1}}"#,
            "\n",
            r#"{"jsonrpc":"2.0","method":"progress","params":{}}"#,
            "\n",
            r#"{"jsonrpc":"2.0","id":"h1","result":42}"#,
            "\n",
        );
        let mut out = Vec::new();
        let mut p = Peer::new(Cursor::new(input), &mut out, "h");
        let r = p.call("action.run", json!({}), &mut Echo).unwrap();
        assert_eq!(r, json!(42));
        let text = String::from_utf8(out).unwrap();
        let lines: Vec<&str> = text.lines().collect();
        assert!(lines[0].contains(r#""method":"action.run""#));
        assert!(lines[1].contains(r#""id":"p1""#) && lines[1].contains(r#""x":1"#));
    }

    #[test]
    fn fehler_kommt_an() {
        let input = r#"{"jsonrpc":"2.0","id":"h1","error":{"code":-32001,"message":"nein"}}"#;
        let mut out = Vec::new();
        let mut p = Peer::new(Cursor::new(input), &mut out, "h");
        let e = p.call("x", json!(null), &mut NoHandler).unwrap_err();
        assert!(e.to_string().contains("nein"));
    }

    #[test]
    fn ende_der_verbindung() {
        let mut out = Vec::new();
        let mut p = Peer::new(Cursor::new(""), &mut out, "h");
        assert!(p.call("x", json!(null), &mut NoHandler).is_err());
    }

    #[test]
    fn zu_lange_zeile() {
        let big = format!("{}\n", "x".repeat(100));
        let mut out = Vec::new();
        let mut p = Peer::new(Cursor::new(big), &mut out, "h");
        p.max_line = 50;
        assert!(p.read().is_err());
    }
}
