//! Host-Methoden, die ein Plugin aufrufen darf – jeweils nur mit dem passenden Recht.
//!
//! Gerätezugriff läuft immer über Breadbin: Das Plugin bekommt keine Passwörter und kann
//! hier nur lesen. Schreiben geht ausschließlich über einen Plan (siehe `plan`).

use super::sdk::rpc::{Handler, RpcError};
use super::sdk::{DeviceInfo, DirEntry, HashInfo, Manifest, methods, permissions as perm};
use crate::db;
use crate::launch::{self, Device};
use crate::remote::{self, Remote};
use rusqlite::Connection;
use serde::Deserialize;
use serde_json::{Value, json};
use sha1::{Digest, Sha1};
use std::collections::HashMap;

/// Größte Datei, die `device.hash` herunterlädt.
const MAX_HASH: u64 = 16 * 1024 * 1024;
/// Höchstens so viele Einträge liefert `device.list_dir` rekursiv.
const MAX_ENTRIES: usize = 200_000;

/// Rückmeldung zum Fortschritt: erledigt, gesamt, Text.
pub type ProgressFn<'a> = Box<dyn FnMut(u64, u64, &str) + 'a>;
/// Protokollzeile: Stufe, Text.
pub type LogFn<'a> = Box<dyn FnMut(&str, &str) + 'a>;

pub struct HostApi<'a> {
    conn: &'a Connection,
    manifest: &'a Manifest,
    password_for: &'a dyn Fn(&str) -> String,
    /// Offene Verbindungen je Gerät, für die Dauer eines Laufs.
    remotes: HashMap<i64, Remote>,
    pub on_progress: ProgressFn<'a>,
    pub on_log: LogFn<'a>,
}

impl<'a> HostApi<'a> {
    pub fn new(
        conn: &'a Connection,
        manifest: &'a Manifest,
        password_for: &'a dyn Fn(&str) -> String,
    ) -> Self {
        HostApi {
            conn,
            manifest,
            password_for,
            remotes: HashMap::new(),
            on_progress: Box::new(|_, _, _| {}),
            on_log: Box::new(|_, _| {}),
        }
    }

    fn need(&self, permission: &str) -> Result<(), RpcError> {
        if self.manifest.allows(permission) {
            Ok(())
        } else {
            Err(RpcError::new(
                RpcError::FORBIDDEN,
                format!("permission '{permission}' not requested in plugin.json"),
            ))
        }
    }

    /// Spalte muss im Manifest stehen.
    fn ui_column(&self, column: &str) -> Result<(), RpcError> {
        if self.manifest.ui.columns.iter().any(|c| c.id == column) {
            Ok(())
        } else {
            Err(RpcError::new(
                RpcError::INVALID_PARAMS,
                format!("column '{column}' not declared in plugin.json"),
            ))
        }
    }

    fn device(&self, id: i64) -> Result<Device, RpcError> {
        launch::get_device(self.conn, id)
            .map_err(|_| RpcError::new(RpcError::INVALID_PARAMS, format!("unknown device {id}")))
    }

    fn remote(&mut self, id: i64) -> Result<&mut Remote, RpcError> {
        if !self.remotes.contains_key(&id) {
            let d = self.device(id)?;
            let r =
                launch::connect(&d, &(self.password_for)(&d.host)).map_err(RpcError::internal)?;
            self.remotes.insert(id, r);
        }
        Ok(self.remotes.get_mut(&id).expect("eben eingefügt"))
    }

    fn dispatch(&mut self, method: &str, params: Value) -> Result<Value, RpcError> {
        match method {
            methods::DEVICES_LIST => {
                self.need(perm::DEVICES_READ)?;
                let list = launch::list_devices(self.conn).map_err(RpcError::internal)?;
                to_value(list.into_iter().map(device_info).collect::<Vec<_>>())
            }
            methods::DEVICE_LIST_DIR => {
                self.need(perm::DEVICE_READ)?;
                #[derive(Deserialize)]
                struct P {
                    device_id: i64,
                    path: String,
                    #[serde(default)]
                    recursive: bool,
                }
                let p: P = params_of(params)?;
                let path = clean_device_path(&p.path)?;
                let r = self.remote(p.device_id)?;
                to_value(list_dir(r, &path, p.recursive).map_err(RpcError::internal)?)
            }
            methods::DEVICE_HASH => {
                self.need(perm::DEVICE_READ)?;
                #[derive(Deserialize)]
                struct P {
                    device_id: i64,
                    path: String,
                }
                let p: P = params_of(params)?;
                let path = clean_device_path(&p.path)?;
                let data = self
                    .remote(p.device_id)?
                    .retrieve(&path, MAX_HASH)
                    .map_err(RpcError::internal)?;
                to_value(HashInfo {
                    sha1: hex::encode(Sha1::digest(&data)),
                    size: data.len() as u64,
                })
            }
            methods::LIBRARY_SEARCH => {
                self.need(perm::LIBRARY_READ)?;
                #[derive(Deserialize)]
                struct P {
                    #[serde(default)]
                    query: String,
                    #[serde(default)]
                    limit: Option<usize>,
                }
                let p: P = params_of(params)?;
                let s = db::Search {
                    query: p.query,
                    ..Default::default()
                };
                let mut rows = db::search_with(self.conn, &s).map_err(RpcError::internal)?;
                rows.truncate(p.limit.unwrap_or(100).min(5000));
                to_value(rows)
            }
            methods::LIBRARY_DETAILS => {
                self.need(perm::LIBRARY_READ)?;
                #[derive(Deserialize)]
                struct P {
                    sha1: String,
                }
                let p: P = params_of(params)?;
                to_value(db::details(self.conn, &p.sha1).map_err(RpcError::internal)?)
            }
            methods::LISTS_ALL => {
                self.need(perm::LIBRARY_READ)?;
                to_value(db::lists(self.conn).map_err(RpcError::internal)?)
            }
            methods::LISTS_ITEMS => {
                self.need(perm::LIBRARY_READ)?;
                #[derive(Deserialize)]
                struct P {
                    list_id: i64,
                }
                let p: P = params_of(params)?;
                let s = db::Search {
                    list_id: Some(p.list_id),
                    ..Default::default()
                };
                let rows = db::search_with(self.conn, &s).map_err(RpcError::internal)?;
                to_value(
                    rows.into_iter()
                        .map(|r| json!({"sha1": r.sha1, "title": r.title, "format": r.format, "size": r.size}))
                        .collect::<Vec<_>>(),
                )
            }
            methods::SOURCE_FILES => {
                self.need(perm::LIBRARY_READ)?;
                #[derive(Deserialize)]
                struct P {
                    location: String,
                }
                let p: P = params_of(params)?;
                to_value(source_files(self.conn, &p.location).map_err(RpcError::internal)?)
            }
            methods::JOURNAL_RESULTS => {
                #[derive(Deserialize)]
                struct P {
                    plan_id: String,
                }
                let p: P = params_of(params)?;
                let id: i64 = p
                    .plan_id
                    .parse()
                    .map_err(|_| RpcError::new(RpcError::INVALID_PARAMS, "plan_id"))?;
                to_value(
                    super::plan::results(self.conn, &self.manifest.id, id)
                        .map_err(RpcError::internal)?,
                )
            }
            methods::LIBRARY_KNOWN => {
                self.need(perm::LIBRARY_READ)?;
                #[derive(Deserialize)]
                struct P {
                    sha1s: Vec<String>,
                }
                let p: P = params_of(params)?;
                if p.sha1s.len() > 100_000 {
                    return Err(RpcError::new(RpcError::INVALID_PARAMS, "too many sha1s"));
                }
                let mut st = self
                    .conn
                    .prepare_cached("SELECT 1 FROM contents WHERE sha1 = ?")
                    .map_err(RpcError::internal)?;
                let mut known = Vec::new();
                for s in p.sha1s {
                    let s = s.to_lowercase();
                    if st.exists([&s]).map_err(RpcError::internal)? {
                        known.push(s);
                    }
                }
                to_value(known)
            }
            methods::UI_SET_VALUES => {
                self.need(perm::UI_EXTEND)?;
                #[derive(Deserialize)]
                struct P {
                    column: String,
                    values: HashMap<String, Option<super::sdk::CellValue>>,
                }
                let p: P = params_of(params)?;
                self.ui_column(&p.column)?;
                let n = super::ui::set_values(self.conn, &self.manifest.id, &p.column, &p.values)
                    .map_err(|e| RpcError::new(RpcError::INVALID_PARAMS, format!("{e:#}")))?;
                to_value(json!({"count": n}))
            }
            methods::UI_CLEAR_VALUES => {
                self.need(perm::UI_EXTEND)?;
                #[derive(Deserialize)]
                struct P {
                    column: String,
                }
                let p: P = params_of(params)?;
                self.ui_column(&p.column)?;
                super::ui::clear_values(self.conn, &self.manifest.id, &p.column)
                    .map_err(RpcError::internal)?;
                Ok(Value::Null)
            }
            methods::UI_SET_CARD => {
                self.need(perm::UI_EXTEND)?;
                #[derive(Deserialize)]
                struct P {
                    card: String,
                    text: super::sdk::Text,
                    #[serde(default)]
                    games: Vec<super::sdk::CardGame>,
                }
                let p: P = params_of(params)?;
                if !self.manifest.ui.cards.iter().any(|c| c.id == p.card) {
                    return Err(RpcError::new(
                        RpcError::INVALID_PARAMS,
                        format!("card '{}' not declared in plugin.json", p.card),
                    ));
                }
                super::ui::set_card(self.conn, &self.manifest.id, &p.card, &p.text, &p.games)
                    .map_err(|e| RpcError::new(RpcError::INVALID_PARAMS, format!("{e:#}")))?;
                Ok(Value::Null)
            }
            m if m.starts_with("control.") => {
                self.need(perm::DEVICE_CONTROL)?;
                self.control(m, params)
            }
            m => Err(RpcError::not_found(m)),
        }
    }

    /// `control.*`: Fernsteuerung von Geräten und dem von Breadbin gestarteten VICE.
    fn control(&mut self, method: &str, params: Value) -> Result<Value, RpcError> {
        use crate::control;
        if method == methods::CONTROL_TARGETS {
            return to_value(control::targets(self.conn).map_err(RpcError::internal)?);
        }
        #[derive(Deserialize)]
        struct P {
            target: String,
            #[serde(default)]
            crop: bool,
            #[serde(default)]
            events: Vec<super::sdk::InputEvent>,
            #[serde(default)]
            text: String,
            #[serde(default)]
            on: bool,
            #[serde(default)]
            sha1: String,
        }
        let p: P = params_of(params)?;
        let t = control::target(self.conn, &p.target)
            .map_err(|e| RpcError::new(RpcError::INVALID_PARAMS, format!("{e:#}")))?;
        let pw = match &t {
            control::Target::Device(d) => (self.password_for)(&d.host),
            control::Target::Vice => String::new(),
        };
        let done = |r: anyhow::Result<()>| r.map(|_| Value::Null).map_err(RpcError::internal);
        match method {
            methods::CONTROL_SCREEN => {
                let png = control::screen(&t, &pw, p.crop).map_err(RpcError::internal)?;
                Ok(json!({"png": super::sdk::base64_encode(&png)}))
            }
            methods::CONTROL_INPUT => {
                for e in &p.events {
                    e.check()
                        .map_err(|m| RpcError::new(RpcError::INVALID_PARAMS, m))?;
                }
                done(control::input(&t, &pw, &p.events))
            }
            methods::CONTROL_TEXT => done(control::text(&t, &pw, &p.text)),
            methods::CONTROL_RESET => done(control::reset(&t, &pw)),
            methods::CONTROL_STOP => done(control::stop(&t, &pw)),
            methods::CONTROL_PAUSE => done(control::pause(&t, &pw, p.on)),
            methods::CONTROL_POWER_OFF => done(control::power_off(&t, &pw)),
            methods::CONTROL_LAUNCH => {
                if p.sha1.len() != 40 || !p.sha1.chars().all(|c| c.is_ascii_hexdigit()) {
                    return Err(RpcError::new(RpcError::INVALID_PARAMS, "sha1"));
                }
                let msg = control::launch(self.conn, &t, &p.sha1.to_lowercase(), self.password_for)
                    .map_err(RpcError::internal)?;
                Ok(json!({"message": msg}))
            }
            m => Err(RpcError::not_found(m)),
        }
    }
}

impl Handler for HostApi<'_> {
    fn request(&mut self, method: &str, params: Value) -> Result<Value, RpcError> {
        self.dispatch(method, params)
    }

    fn notification(&mut self, method: &str, params: Value) {
        match method {
            methods::PROGRESS => {
                let n = |k: &str| params.get(k).and_then(Value::as_u64).unwrap_or(0);
                let text = params.get("text").and_then(Value::as_str).unwrap_or("");
                (self.on_progress)(n("done"), n("total"), text);
            }
            methods::LOG => {
                let level = params
                    .get("level")
                    .and_then(Value::as_str)
                    .unwrap_or("info");
                let text = params.get("text").and_then(Value::as_str).unwrap_or("");
                (self.on_log)(level, text);
            }
            _ => {}
        }
    }
}

fn params_of<T: serde::de::DeserializeOwned>(v: Value) -> Result<T, RpcError> {
    serde_json::from_value(v).map_err(|e| RpcError::new(RpcError::INVALID_PARAMS, e.to_string()))
}

fn to_value<T: serde::Serialize>(v: T) -> Result<Value, RpcError> {
    serde_json::to_value(v).map_err(RpcError::internal)
}

pub fn device_info(d: Device) -> DeviceInfo {
    let has_mtime = remote::kind_of(&d.kind) == remote::ULTIMATE;
    DeviceInfo {
        id: d.id,
        name: d.name,
        kind: d.kind,
        host: d.host,
        upload_dir: format!("/{}", d.upload_dir.trim().trim_matches('/')),
        has_mtime,
    }
}

/// Gerätepfad prüfen: absolut, ohne `..`, ohne Steuerzeichen; Ergebnis ohne Schrägstrich am Ende.
pub fn clean_device_path(p: &str) -> Result<String, RpcError> {
    let bad = |m: &str| RpcError::new(RpcError::INVALID_PARAMS, format!("path '{p}': {m}"));
    if !p.starts_with('/') {
        return Err(bad("must start with '/'"));
    }
    if p.chars().any(|c| c.is_control() || c == '\\') {
        return Err(bad("invalid character"));
    }
    let parts: Vec<&str> = p.split('/').filter(|s| !s.is_empty()).collect();
    if parts.iter().any(|s| *s == ".." || *s == ".") {
        return Err(bad("'.' and '..' are not allowed"));
    }
    Ok(format!("/{}", parts.join("/")))
}

fn list_dir(r: &mut Remote, path: &str, recursive: bool) -> anyhow::Result<Vec<DirEntry>> {
    let mut out = Vec::new();
    let mut todo = vec![path.to_string()];
    while let Some(dir) = todo.pop() {
        for e in r.list(&dir)? {
            if e.name == "." || e.name == ".." {
                continue;
            }
            let full = if dir == "/" {
                format!("/{}", e.name)
            } else {
                format!("{dir}/{}", e.name)
            };
            if e.is_dir && recursive {
                todo.push(full.clone());
            }
            out.push(DirEntry {
                path: full,
                is_dir: e.is_dir,
                size: e.size,
                modify: e.modify,
            });
            if out.len() >= MAX_ENTRIES {
                anyhow::bail!("more than {MAX_ENTRIES} entries below {path}");
            }
        }
    }
    out.sort_by(|a, b| a.path.cmp(&b.path));
    Ok(out)
}

#[derive(serde::Serialize, Debug, PartialEq)]
pub struct SourceFile {
    pub path: String,
    pub member: String,
    pub size: i64,
    pub sha1: String,
}

/// Gescannte Dateien einer Quelle (Ort wie `ftp://host/USB0/Spiele` oder lokaler Ordner).
fn source_files(conn: &Connection, location: &str) -> anyhow::Result<Vec<SourceFile>> {
    let mut st = conn.prepare(
        "SELECT f.path, f.member, f.fsize, f.sha1 FROM files f JOIN sources s ON s.id = f.source_id
         WHERE s.location = ? ORDER BY f.path, f.member",
    )?;
    let rows = st.query_map([location], |r| {
        Ok(SourceFile {
            path: r.get(0)?,
            member: r.get(1)?,
            size: r.get(2)?,
            sha1: r.get(3)?,
        })
    })?;
    Ok(rows.collect::<rusqlite::Result<_>>()?)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn manifest(perms: &[&str]) -> Manifest {
        let p: Vec<String> = perms.iter().map(|s| format!("\"{s}\"")).collect();
        Manifest::parse(&format!(
            r#"{{"protocol":1,"id":"t","version":"1","name":"T","run":{{"linux":"p","macos":"p","windows":"p"}},"permissions":[{}]}}"#,
            p.join(",")
        ))
        .unwrap()
    }

    #[test]
    fn pfade() {
        assert_eq!(clean_device_path("/USB0/Spiele/").unwrap(), "/USB0/Spiele");
        assert_eq!(clean_device_path("//USB0//a").unwrap(), "/USB0/a");
        assert!(clean_device_path("USB0").is_err());
        assert!(clean_device_path("/USB0/../etc").is_err());
        assert!(clean_device_path("/USB0/a\nb").is_err());
    }

    #[test]
    fn rechte_und_geraete() {
        let conn = db::open_in_memory().unwrap();
        let d = Device {
            id: 0,
            name: "Elite".into(),
            host: "192.0.2.1".into(),
            product: "Ultimate 64 Elite".into(),
            upload_dir: "USB0/Breadbin/".into(),
            wifi_mac: String::new(),
            kind: "ultimate".into(),
            unique_id: String::new(),
            mac: String::new(),
        };
        launch::save_device(&conn, &d).unwrap();
        let pw = |_: &str| String::new();

        let ohne = manifest(&[]);
        let mut api = HostApi::new(&conn, &ohne, &pw);
        let e = api.request(methods::DEVICES_LIST, json!({})).unwrap_err();
        assert_eq!(e.code, RpcError::FORBIDDEN);

        let mit = manifest(&["devices.read", "library.read"]);
        let mut api = HostApi::new(&conn, &mit, &pw);
        let v = api.request(methods::DEVICES_LIST, json!({})).unwrap();
        let list: Vec<DeviceInfo> = serde_json::from_value(v).unwrap();
        assert_eq!(list.len(), 1);
        assert_eq!(list[0].upload_dir, "/USB0/Breadbin");
        assert!(list[0].has_mtime);
        assert!(!serde_json::to_string(&list).unwrap().contains("password"));

        assert_eq!(
            api.request(methods::LISTS_ALL, json!({})).unwrap(),
            json!([])
        );
        assert_eq!(
            api.request("gibt.es.nicht", json!({})).unwrap_err().code,
            RpcError::METHOD_NOT_FOUND
        );
        // device.read fehlt
        let e = api
            .request(
                methods::DEVICE_LIST_DIR,
                json!({"device_id": 1, "path": "/USB0"}),
            )
            .unwrap_err();
        assert_eq!(e.code, RpcError::FORBIDDEN);

        // library.known
        conn.execute(
            "INSERT INTO contents(sha1, md5, crc32, size, format) VALUES(?1, '', '', 1, 'prg')",
            [&"a".repeat(40)],
        )
        .unwrap();
        let v = api
            .request(
                methods::LIBRARY_KNOWN,
                json!({"sha1s": ["A".repeat(40), "b".repeat(40)]}),
            )
            .unwrap();
        assert_eq!(v, json!(["a".repeat(40)]));

        // control.* nur mit device.control
        let e = api
            .request(methods::CONTROL_TARGETS, json!({}))
            .unwrap_err();
        assert_eq!(e.code, RpcError::FORBIDDEN);
        let steuer = manifest(&["device.control"]);
        let mut api = HostApi::new(&conn, &steuer, &pw);
        let v = api.request(methods::CONTROL_TARGETS, json!({})).unwrap();
        assert_eq!(v[0]["id"], "device:1");
        assert_eq!(v[0]["caps"]["joystick"], true);
        let e = api
            .request(methods::CONTROL_RESET, json!({"target": "device:99"}))
            .unwrap_err();
        assert_eq!(e.code, RpcError::INVALID_PARAMS);
        let e = api
            .request(
                methods::CONTROL_INPUT,
                json!({"target": "device:1", "events": [{"kind": "keyboard", "transition": "tap", "inputs": ["escape"]}]}),
            )
            .unwrap_err();
        assert_eq!(e.code, RpcError::INVALID_PARAMS);
        let e = api
            .request(
                methods::CONTROL_LAUNCH,
                json!({"target": "device:1", "sha1": "kein"}),
            )
            .unwrap_err();
        assert_eq!(e.code, RpcError::INVALID_PARAMS);
    }

    #[test]
    fn oberflaeche() {
        let conn = db::open_in_memory().unwrap();
        let pw = |_: &str| String::new();
        let mut m = manifest(&["ui.extend"]);
        m.ui.columns.push(super::super::sdk::UiColumn {
            id: "pin".into(),
            label: super::super::sdk::Text::new("Pin", "Pin"),
            title: None,
            align: None,
        });
        m.ui.cards.push(super::super::sdk::UiCard {
            id: "stand".into(),
            label: super::super::sdk::Text::new("Stand", "State"),
            actions: vec![],
        });
        let mut api = HostApi::new(&conn, &m, &pw);
        let a = "a".repeat(40);
        let v = api
            .request(
                methods::UI_SET_VALUES,
                json!({"column": "pin", "values": {&a: "ja"}}),
            )
            .unwrap();
        assert_eq!(v["count"], 1);
        let b = "b".repeat(40);
        api.request(
            methods::UI_SET_VALUES,
            json!({"column": "pin", "values": {&b: {"text": "11.12.2026", "sort": "2026-12-11"}, &a: null}}),
        )
        .unwrap();
        let keys = super::super::ui::sort_keys(&conn, &m.id, "pin").unwrap();
        assert_eq!(keys.len(), 1);
        assert_eq!(keys[&b], "2026-12-11");
        let e = api
            .request(
                methods::UI_SET_VALUES,
                json!({"column": "fremd", "values": {}}),
            )
            .unwrap_err();
        assert_eq!(e.code, RpcError::INVALID_PARAMS);
        api.request(
            methods::UI_SET_CARD,
            json!({"card": "stand", "text": "1 gemerkt"}),
        )
        .unwrap();
        assert!(
            api.request(methods::UI_SET_CARD, json!({"card": "x", "text": "y"}))
                .is_err()
        );
        api.request(
            methods::UI_SET_CARD,
            json!({"card": "stand", "text": "1 gemerkt", "games": [{"sha1": &b, "note": "heute"}]}),
        )
        .unwrap();
        let c = super::super::ui::card(&conn, &m.id, "stand").unwrap();
        assert_eq!(c.games[0].note, "heute");
        let e = api
            .request(
                methods::UI_SET_CARD,
                json!({"card": "stand", "text": "x", "games": [{"sha1": "kaputt"}]}),
            )
            .unwrap_err();
        assert_eq!(e.code, RpcError::INVALID_PARAMS);
        api.request(methods::UI_CLEAR_VALUES, json!({"column": "pin"}))
            .unwrap();
        // ohne Recht
        let ohne = manifest(&[]);
        let mut api = HostApi::new(&conn, &ohne, &pw);
        let e = api
            .request(
                methods::UI_SET_VALUES,
                json!({"column": "pin", "values": {}}),
            )
            .unwrap_err();
        assert_eq!(e.code, RpcError::FORBIDDEN);
    }
}
