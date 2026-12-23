//! Befehle für SID-Musik (eigene Datei, siehe `breadbin_core::sid`): Liste, Details, Favoriten, Abspielen,
//! HVSC-Begleitdateien (Songlängen, STIL).

use breadbin_core::sid::{self, DocsState, SidDetails, SidRow, SidSearch};
use breadbin_core::{db, emulator, launch, tr};
use serde::Serialize;
use std::path::PathBuf;
use tauri::{AppHandle, Manager, State};

use crate::devices::device_password;
use crate::{AppState, CmdResult, err};

#[derive(Serialize)]
pub struct SidList {
    rows: Vec<SidRow>,
    total: i64,
}

#[tauri::command]
pub fn sid_search(state: State<AppState>, options: SidSearch) -> CmdResult<SidList> {
    let (rows, total) = sid::search(&state.conn.lock().unwrap(), &options).map_err(err)?;
    Ok(SidList { rows, total })
}

#[tauri::command]
pub fn sid_details(state: State<AppState>, md5: String) -> CmdResult<SidDetails> {
    sid::details(&state.conn.lock().unwrap(), &md5).map_err(err)
}

#[tauri::command]
pub fn sid_favorite(state: State<AppState>, md5: String, on: bool) -> CmdResult<()> {
    sid::set_favorite(&state.conn.lock().unwrap(), &md5, on).map_err(err)
}

#[tauri::command]
pub fn set_source_sids(state: State<AppState>, id: i64, on: bool) -> CmdResult<()> {
    db::set_source_sids(&state.conn.lock().unwrap(), id, on).map_err(err)
}

#[tauri::command]
pub fn sid_docs_state(state: State<AppState>) -> CmdResult<DocsState> {
    sid::docs_state(&state.conn.lock().unwrap()).map_err(err)
}

/// Erste lokale Quelle mit SID-Häkchen, in der Begleitdateien liegen (für „Neu einlesen“ ohne gewählte Pfade).
fn auto_root(conn: &rusqlite::Connection) -> Option<PathBuf> {
    db::list_sources(conn)
        .ok()?
        .into_iter()
        .filter(|s| s.sids && s.kind == "local")
        .map(|s| PathBuf::from(s.location))
        .find(|p| {
            let (l, s) = sid::find_docs(p);
            l.is_some() || s.is_some()
        })
}

/// Pfad einer Begleitdatei setzen (`kind` = `lengths` | `stil`) und gleich einlesen; leer = Wahl aufheben
/// (die eingelesenen Angaben fallen dann weg). Gibt Meldungen und den neuen Stand zurück.
#[tauri::command]
pub async fn sid_docs_set(
    app: AppHandle,
    kind: String,
    path: String,
) -> CmdResult<(Vec<String>, DocsState)> {
    let db_path = app.state::<AppState>().db_path.clone();
    tauri::async_runtime::spawn_blocking(move || {
        let conn = db::open(&db_path).map_err(err)?;
        let (setting, table, meta) = match kind.as_str() {
            "lengths" => (sid::SETTING_LENGTHS, "sid_lengths", "lengths"),
            "stil" => (sid::SETTING_STIL, "sid_stil", "stil"),
            _ => return Err(err("unbekannte Art")),
        };
        db::set_setting(&conn, setting, path.trim()).map_err(err)?;
        let notes = if path.trim().is_empty() {
            conn.execute_batch(&format!(
                "DELETE FROM sid.{table}; DELETE FROM sid.sid_meta WHERE key = '{meta}';"
            ))
            .map_err(err)?;
            Vec::new()
        } else {
            sid::refresh_docs(&conn, None, true)
        };
        Ok((notes, sid::docs_state(&conn).map_err(err)?))
    })
    .await
    .map_err(err)?
}

/// Begleitdateien neu einlesen (gewählte Pfade, sonst aus einer gescannten HVSC).
#[tauri::command]
pub async fn sid_docs_reload(app: AppHandle) -> CmdResult<(Vec<String>, DocsState)> {
    let db_path = app.state::<AppState>().db_path.clone();
    tauri::async_runtime::spawn_blocking(move || {
        let conn = db::open(&db_path).map_err(err)?;
        let root = auto_root(&conn);
        let notes = sid::refresh_docs(&conn, root.as_deref(), true);
        Ok((notes, sid::docs_state(&conn).map_err(err)?))
    })
    .await
    .map_err(err)?
}

/// Spielt Stück `song` (1-basiert) ab: `target` = Geräte-Nummer oder `emu:<n>` (VICE, über vsid).
#[tauri::command]
pub async fn sid_play(app: AppHandle, md5: String, song: u16, target: String) -> CmdResult<String> {
    let db_path = app.state::<AppState>().db_path.clone();
    let dir = db_path
        .parent()
        .map(|p| p.join("emulator"))
        .ok_or_else(|| err("Datenordner unbekannt"))?;
    tauri::async_runtime::spawn_blocking(move || {
        let conn = db::open(&db_path).map_err(err)?;
        if let Some(i) = target.strip_prefix("emu:") {
            let emu = emulator::list(&conn)
                .into_iter()
                .nth(i.parse().unwrap_or(0))
                .unwrap_or_default();
            return sid::play_in_vice(&conn, &md5, song, &emu.path, &emu.args, &dir, &|h| {
                device_password(h)
            })
            .map_err(err);
        }
        let id: i64 = target.parse().map_err(err)?;
        let dev = launch::get_device(&conn, id).map_err(err)?;
        sid::play_on_device(&conn, &md5, song, &dev, &device_password(&dev.host), &|h| {
            device_password(h)
        })
        .map_err(err)
    })
    .await
    .map_err(err)?
}

/// Hält die Musik an: VICE = das von Breadbin gestartete vsid beenden, Ultimate = wie „Spiel beenden“.
#[tauri::command]
pub async fn sid_stop(app: AppHandle, target: String) -> CmdResult<String> {
    let db_path = app.state::<AppState>().db_path.clone();
    tauri::async_runtime::spawn_blocking(move || {
        if target.starts_with("emu:") {
            return Ok(if sid::stop_vice() {
                tr!("Abspielen in VICE beendet.", "Playback in VICE stopped.")
            } else {
                tr!(
                    "Kein von Breadbin gestartetes Abspielen in VICE gefunden.",
                    "No playback started by Breadbin found in VICE."
                )
            });
        }
        let conn = db::open(&db_path).map_err(err)?;
        let id: i64 = target.parse().map_err(err)?;
        let dev = launch::get_device(&conn, id).map_err(err)?;
        launch::stop_game(&dev, &device_password(&dev.host)).map_err(err)?;
        Ok(tr!(
            "Musik auf {} angehalten.",
            "Music stopped on {}.",
            dev.name
        ))
    })
    .await
    .map_err(err)?
}
