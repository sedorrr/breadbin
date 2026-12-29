// Unter Windows kein Konsolenfenster neben der App öffnen.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

//! Desktop-Oberfläche von Breadbin (Tauri). Die eigentliche Arbeit
//! erledigt `breadbin-core`; hier stehen nur die Befehle für die Oberfläche.

mod devices;
mod music;
mod plugins;
mod scraper;

use breadbin_core::tr;
use breadbin_core::{db, scan, share};
use rusqlite::Connection;
use serde::Serialize;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use tauri::{AppHandle, Emitter, Manager, State};

struct AppState {
    db_path: PathBuf,
    /// Bilder von ScreenScraper.
    media_dir: PathBuf,
    conn: Mutex<Connection>,
    /// Eigene Verbindung nur für die Suche (WAL erlaubt paralleles Lesen): Eine laufende Suche hält so
    /// weder die Oberfläche noch andere Befehle auf und lässt sich abbrechen. Wird beim ersten Suchen
    /// geöffnet und beim Zurückspielen einer Sicherung geschlossen.
    search_conn: Mutex<Option<Connection>>,
    search_interrupt: Mutex<Option<rusqlite::InterruptHandle>>,
    /// Nummer der jüngsten Suche; ältere brechen ab bzw. liefern nichts.
    search_gen: AtomicU64,
    /// Abbruch-Merker des laufenden Scans, `None` wenn keiner läuft.
    scan_cancel: Mutex<Option<Arc<AtomicBool>>>,
    /// Abbruch-Merker des laufenden Abrufs von Beschreibungen.
    scrape_cancel: Mutex<Option<Arc<AtomicBool>>>,
}

type CmdResult<T> = Result<T, String>;

fn err(e: impl std::fmt::Display) -> String {
    format!("{e:#}")
}

#[tauri::command]
fn list_sources(state: State<AppState>) -> CmdResult<Vec<db::Source>> {
    db::list_sources(&state.conn.lock().unwrap()).map_err(err)
}

#[tauri::command]
fn add_folder(state: State<AppState>, path: String) -> CmdResult<i64> {
    db::add_local_source(&state.conn.lock().unwrap(), Path::new(&path)).map_err(err)
}

/// Sprache der Meldungen aus dem Rust-Teil (von der Oberfläche beim Start gesetzt).
#[tauri::command]
fn set_language(lang: String) {
    breadbin_core::i18n::set_language(&lang);
}

#[tauri::command]
fn set_source_quick(state: State<AppState>, id: i64, quick: bool) -> CmdResult<()> {
    db::set_source_quick(&state.conn.lock().unwrap(), id, quick).map_err(err)
}

#[tauri::command]
fn set_source_games(state: State<AppState>, id: i64, on: bool) -> CmdResult<()> {
    db::set_source_games(&state.conn.lock().unwrap(), id, on).map_err(err)
}

/// Rechner, für den die Spiele einer Quelle sind.
#[tauri::command]
fn set_source_platform(state: State<AppState>, id: i64, platform: String) -> CmdResult<()> {
    if state.scan_cancel.lock().unwrap().is_some() {
        return Err(tr!(
            "Während eines Scans lässt sich das System einer Quelle nicht ändern.",
            "The system of a source cannot be changed while a scan is running."
        ));
    }
    db::set_source_platform(&state.conn.lock().unwrap(), id, &platform).map_err(err)
}

/// Alle Rechner, die diese Fassung kennt.
#[tauri::command]
fn platforms() -> &'static [db::Platform] {
    db::PLATFORMS
}

/// Angabe des Nutzers zu Rechner und Modell; `None` = unverändert, leer = automatisch.
#[tauri::command]
fn set_platform_choice(
    state: State<AppState>,
    sha1s: Vec<String>,
    platform: Option<String>,
    model: Option<String>,
) -> CmdResult<()> {
    db::set_platform_choice(
        &state.conn.lock().unwrap(),
        &sha1s,
        platform.as_deref(),
        model.as_deref(),
    )
    .map_err(err)
}

#[tauri::command]
fn remove_source(state: State<AppState>, id: i64) -> CmdResult<()> {
    if state.scan_cancel.lock().unwrap().is_some() {
        return Err(tr!(
            "Während eines Scans können keine Quellen entfernt werden.",
            "Sources cannot be removed while a scan is running."
        ));
    }
    db::remove_source(&state.conn.lock().unwrap(), id).map_err(err)
}

/// Sucht im Hintergrund. Eine neuere Suche bricht die laufende ab; abgebrochene bzw. überholte
/// Suchen liefern `None` (die Oberfläche zeigt nur das Ergebnis der jüngsten).
#[tauri::command]
async fn search(app: AppHandle, options: db::Search) -> CmdResult<Option<Vec<db::GameRow>>> {
    let nr = {
        let state = app.state::<AppState>();
        let nr = state.search_gen.fetch_add(1, Ordering::SeqCst) + 1;
        if let Some(h) = state.search_interrupt.lock().unwrap().as_ref() {
            h.interrupt();
        }
        nr
    };
    tauri::async_runtime::spawn_blocking(move || {
        let state = app.state::<AppState>();
        let current = || state.search_gen.load(Ordering::SeqCst) == nr;
        let mut guard = state.search_conn.lock().unwrap();
        if !current() {
            return Ok(None);
        }
        if guard.is_none() {
            let c = Connection::open(&state.db_path).map_err(err)?;
            c.execute_batch("PRAGMA busy_timeout=10000; PRAGMA query_only=1;")
                .map_err(err)?;
            *state.search_interrupt.lock().unwrap() = Some(c.get_interrupt_handle());
            *guard = Some(c);
        }
        let result = db::search_with(guard.as_ref().expect("eben geöffnet"), &options);
        if !current() {
            return Ok(None);
        }
        result.map(Some).map_err(err)
    })
    .await
    .map_err(err)?
}

// ---------------------------------------------------------------- Eigene Listen und Notizen

#[tauri::command]
fn lists(state: State<AppState>) -> CmdResult<Vec<db::GameList>> {
    db::lists(&state.conn.lock().unwrap()).map_err(err)
}

#[tauri::command]
fn create_list(state: State<AppState>, name: String) -> CmdResult<i64> {
    db::create_list(&state.conn.lock().unwrap(), &name).map_err(err)
}

#[tauri::command]
fn rename_list(state: State<AppState>, id: i64, name: String) -> CmdResult<()> {
    db::rename_list(&state.conn.lock().unwrap(), id, &name).map_err(err)
}

#[tauri::command]
fn delete_list(state: State<AppState>, id: i64) -> CmdResult<()> {
    db::delete_list(&state.conn.lock().unwrap(), id).map_err(err)
}

#[tauri::command]
fn set_in_list(state: State<AppState>, id: i64, sha1s: Vec<String>, on: bool) -> CmdResult<()> {
    db::set_in_list(&state.conn.lock().unwrap(), id, &sha1s, on).map_err(err)
}

/// Notiz und Listen eines Spiels (alle Fassungen, die gezeigte zuerst).
#[derive(Serialize)]
struct GameNote {
    note: db::Note,
    lists: Vec<i64>,
}

#[tauri::command]
fn game_note(state: State<AppState>, sha1s: Vec<String>) -> CmdResult<GameNote> {
    let conn = state.conn.lock().unwrap();
    Ok(GameNote {
        note: db::note_of(&conn, &sha1s).map_err(err)?,
        lists: db::lists_of(&conn, &sha1s).map_err(err)?,
    })
}

#[tauri::command]
fn save_note(state: State<AppState>, sha1s: Vec<String>, note: db::Note) -> CmdResult<()> {
    db::save_note(&state.conn.lock().unwrap(), &sha1s, &note).map_err(err)
}

/// Zusätzliche Emulator-Optionen eines Spiels (die erste vorhandene unter den Fassungen).
#[tauri::command]
fn emu_options(state: State<AppState>, sha1s: Vec<String>, family: String) -> CmdResult<String> {
    db::emu_options_of(&state.conn.lock().unwrap(), &sha1s, &family).map_err(err)
}

/// Emulator-Optionen für alle Fassungen eines Spiels speichern; leer = keine.
#[tauri::command]
fn save_emu_options(
    state: State<AppState>,
    sha1s: Vec<String>,
    family: String,
    args: String,
) -> CmdResult<()> {
    db::save_emu_options(&state.conn.lock().unwrap(), &sha1s, &family, &args).map_err(err)
}

/// Schreibt alle Treffer der aktuellen Suche als CSV-Datei. Gibt die Zahl der Zeilen zurück.
#[tauri::command]
fn export_csv(state: State<AppState>, options: db::Search, path: String) -> CmdResult<usize> {
    let (csv, n) = db::export_csv(&state.conn.lock().unwrap(), &options).map_err(err)?;
    std::fs::write(&path, csv).map_err(err)?;
    Ok(n)
}

/// Zahl der teilbaren Spiele, die noch nicht (oder in anderer Fassung) eingesandt wurden.
#[tauri::command]
fn submit_pending_count(state: State<AppState>) -> CmdResult<usize> {
    share::submittable(&state.conn.lock().unwrap(), false)
        .map(|g| g.len())
        .map_err(err)
}

/// Lücken der einzusendenden Einträge (fehlende Beschreibung, fehlendes Bild, vermutlich falsche Art).
#[tauri::command]
fn submission_gaps(state: State<AppState>, all: Option<bool>) -> CmdResult<share::GapReport> {
    let conn = state.conn.lock().unwrap();
    let games = share::submittable(&conn, all.unwrap_or(false)).map_err(err)?;
    Ok(share::submission_gaps(&games))
}

/// Zahl der teilbaren Spiele (selbst geschrieben).
#[tauri::command]
fn share_count(state: State<AppState>) -> CmdResult<usize> {
    share::shareable(&state.conn.lock().unwrap())
        .map(|g| g.len())
        .map_err(err)
}

/// Eigene Angaben als Austauschdatei speichern. Gibt die Zahl der Spiele zurück.
#[tauri::command]
async fn export_share(state: State<'_, AppState>, path: String) -> CmdResult<usize> {
    let app = concat!("Breadbin ", env!("CARGO_PKG_VERSION"));
    share::export(
        &state.conn.lock().unwrap(),
        &state.media_dir,
        Path::new(&path),
        app,
    )
    .map_err(err)
}

/// Gemeinschaftsdaten von der eingestellten Adresse laden und einlesen.
#[tauri::command]
async fn community_update(
    app: AppHandle,
    state: State<'_, AppState>,
) -> CmdResult<share::ImportReport> {
    community_load(&app, &state, true)
        .await
        .map(Option::unwrap_or_default)
}

/// Gemeinschaftsdaten der gewählten Systeme laden, je System eine Datei. Ohne `force` nur, was laut `stand.json` neuer
/// ist als der gemerkte Stand; `None` = nichts Neues.
async fn community_load(
    app: &AppHandle,
    state: &AppState,
    force: bool,
) -> CmdResult<Option<share::ImportReport>> {
    let base = scraper::community_url(state);
    let agent = concat!("Breadbin/", env!("CARGO_PKG_VERSION"));
    let systems = share::community_systems(&state.conn.lock().unwrap());
    if systems.is_empty() && force {
        return Err(tr!(
            "In den Einstellungen ist kein System für die Gemeinschaftsdaten gewählt.",
            "No system is selected for the community data in Settings."
        ));
    }
    let mut total: Option<share::ImportReport> = None;
    for id in systems {
        let name = db::platform(id).name;
        let key = share::community_created_key(id);
        let Some(url) = share::community_url_for(&base, id) else {
            // Eigener Server mit anderem Dateinamen: Dort gibt es nur die eine Datei.
            if force {
                total.get_or_insert_default().notes.push(tr!(
                    "{name}: Auf dem eingestellten Server heißt die Datei nicht breadbin-db.zip – dort lassen sich nur C64-Daten laden.",
                    "{name}: the file on the configured server is not called breadbin-db.zip – only C64 data can be loaded from there."
                ));
            }
            continue;
        };
        if !force {
            let known = db::get_setting(&state.conn.lock().unwrap(), &key)
                .ok()
                .flatten()
                .and_then(|v| v.parse::<i64>().ok());
            let stand = match share::stand_url(&url) {
                Some(su) => tauri::async_runtime::spawn_blocking(move || {
                    share::fetch_json::<share::Stand>(&su, agent)
                })
                .await
                .map_err(err)?
                .ok(),
                None => None,
            };
            if let (Some(stand), Some(known)) = (&stand, known)
                && stand.created <= known
            {
                continue;
            }
        }
        match community_fetch_import(app, state, url).await? {
            Some(report) => {
                db::set_setting(
                    &state.conn.lock().unwrap(),
                    &key,
                    &report.created.to_string(),
                )
                .map_err(err)?;
                total.get_or_insert_default().add(report);
            }
            // Für den C64 bleibt ein fehlender Stand ein Fehler; ein eigener Server hat vielleicht nicht jedes System.
            None if id == db::DEFAULT_PLATFORM => {
                return Err(tr!(
                    "Gemeinschaftsdaten nicht gefunden (Fehler 404). Bitte die Adresse in den Einstellungen prüfen.",
                    "Community data not found (error 404). Please check the address in Settings."
                ));
            }
            None if force => total.get_or_insert_default().notes.push(tr!(
                "Für {name} gibt es noch keine Gemeinschaftsdaten.",
                "There is no community data for {name} yet."
            )),
            // Merken, dass gefragt wurde (siehe `share::community_system_new`); nächster Versuch wie üblich in einer Woche.
            None => {
                let conn = state.conn.lock().unwrap();
                if db::get_setting(&conn, &key).map_err(err)?.is_none() {
                    db::set_setting(&conn, &key, "0").map_err(err)?;
                }
            }
        }
    }
    // Merken, damit die selbsttätige Aktualisierung erst in einer Woche wieder nachsieht.
    db::set_setting(
        &state.conn.lock().unwrap(),
        "community_checked",
        &unix_now().to_string(),
    )
    .map_err(err)?;
    Ok(total)
}

/// Zwischenstand beim Laden der Gemeinschaftsdaten (Ereignis `community-progress`).
#[derive(Clone, serde::Serialize)]
struct CommunityProgress {
    /// `download` oder `import`.
    phase: &'static str,
    done: u64,
    total: Option<u64>,
}

/// Eine Datei der Gemeinschaftsdaten laden (Datenbank frei) und einlesen; meldet unterwegs den Stand. `None`, wenn es
/// sie auf dem Server nicht gibt.
async fn community_fetch_import(
    app: &AppHandle,
    state: &AppState,
    url: String,
) -> CmdResult<Option<share::ImportReport>> {
    let agent = concat!("Breadbin/", env!("CARGO_PKG_VERSION"));
    let a = app.clone();
    let file = tauri::async_runtime::spawn_blocking(move || {
        share::download_with(&url, agent, &mut |done, total| {
            let _ = a.emit(
                "community-progress",
                CommunityProgress {
                    phase: "download",
                    done,
                    total,
                },
            );
        })
    })
    .await
    .map_err(err)?;
    let file = match file {
        Ok(f) => f,
        Err(e) if e.is::<share::NotPublished>() => return Ok(None),
        Err(e) => return Err(err(e)),
    };
    let result = share::import_with(
        &mut state.conn.lock().unwrap(),
        &state.media_dir,
        &file,
        &mut |done, total| {
            let _ = app.emit(
                "community-progress",
                CommunityProgress {
                    phase: "import",
                    done: done as u64,
                    total: Some(total as u64),
                },
            );
        },
    )
    .map_err(err);
    let _ = std::fs::remove_file(&file);
    result.map(Some)
}

fn unix_now() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0)
}

/// Fällig, wenn der letzte Lauf (Einstellung `key`, Unix-Zeit) länger als `secs` her ist.
fn due(conn: &Connection, key: &str, secs: i64) -> bool {
    let last = db::get_setting(conn, key)
        .ok()
        .flatten()
        .and_then(|v| v.parse::<i64>().ok())
        .unwrap_or(0);
    unix_now() - last >= secs
}

/// Beim Start und nach einem Scan: Gemeinschaftsdaten selbst aktualisieren, wenn eingeschaltet und die letzte Prüfung
/// eine Woche her oder ein System neu dazugekommen ist. Erst `stand.json` (klein) vergleichen, nur bei neuem Stand die Datei laden.
/// `None` = nichts zu tun.
#[tauri::command]
async fn community_auto_update(
    app: AppHandle,
    state: State<'_, AppState>,
) -> CmdResult<Option<share::ImportReport>> {
    {
        let conn = state.conn.lock().unwrap();
        if !scraper::flag_on(&conn, "community_auto")
            || !(due(&conn, "community_checked", 7 * 86400) || share::community_system_new(&conn))
        {
            return Ok(None);
        }
    }
    community_load(&app, &state, false).await
}

/// Beim Start höchstens so oft (Sekunden) nach einer neuen Fassung fragen; der Knopf im Über-Dialog
/// fragt immer.
const UPDATE_INTERVAL: i64 = 6 * 3600;

/// Neue Breadbin-Fassung? Beim Start höchstens einmal am Tag (mit `force` immer), nur wenn
/// eingeschaltet. `None` = keine neuere Fassung.
#[tauri::command]
async fn check_update(
    state: State<'_, AppState>,
    force: bool,
) -> CmdResult<Option<breadbin_core::update::VersionInfo>> {
    {
        let conn = state.conn.lock().unwrap();
        if !force
            && (!scraper::flag_on(&conn, "update_check")
                || !due(&conn, "update_checked", UPDATE_INTERVAL))
        {
            // Eben erst nachgesehen: die gemerkte Fassung weiter anzeigen.
            let seen = db::get_setting(&conn, "update_seen")
                .ok()
                .flatten()
                .and_then(|v| serde_json::from_str(&v).ok());
            return Ok(seen.filter(|v: &breadbin_core::update::VersionInfo| {
                scraper::flag_on(&conn, "update_check")
                    && breadbin_core::update::is_newer(&v.version, env!("CARGO_PKG_VERSION"))
            }));
        }
    }
    let agent = concat!("Breadbin/", env!("CARGO_PKG_VERSION"));
    let info = tauri::async_runtime::spawn_blocking(move || {
        breadbin_core::update::fetch(breadbin_core::update::VERSION_URL, agent)
    })
    .await
    .map_err(err)?
    .map_err(err)?;
    let conn = state.conn.lock().unwrap();
    db::set_setting(&conn, "update_checked", &unix_now().to_string()).map_err(err)?;
    db::set_setting(
        &conn,
        "update_seen",
        &serde_json::to_string(&info).map_err(err)?,
    )
    .map_err(err)?;
    Ok(Some(info)
        .filter(|v| breadbin_core::update::is_newer(&v.version, env!("CARGO_PKG_VERSION"))))
}

/// „Beitrag vorbereiten“: eigene Angaben im Aufbau der Gemeinschaftsdatenbank in einen Ordner schreiben.
#[tauri::command]
async fn community_contribute(state: State<'_, AppState>, dir: String) -> CmdResult<usize> {
    let app = concat!("Breadbin ", env!("CARGO_PKG_VERSION"));
    share::export_dir(
        &state.conn.lock().unwrap(),
        &state.media_dir,
        Path::new(&dir),
        app,
    )
    .map_err(err)
}

/// Beitrag an den Server der Gemeinschaftsdatenbank schicken (Adresse in den Einstellungen).
#[tauri::command]
async fn community_submit(
    state: State<'_, AppState>,
    name: String,
    hinweis: String,
    all: Option<bool>,
    skip: Option<Vec<String>>,
) -> CmdResult<share::SubmitResult> {
    let url = scraper::submit_url(&state);
    if url.is_empty() {
        return Err(tr!(
            "Keine Adresse für Beiträge eingestellt (Einstellungen).",
            "No address for contributions set (Settings)."
        ));
    }
    let agent = concat!("Breadbin/", env!("CARGO_PKG_VERSION"));
    // Standard: nur Neues und Geändertes. Große Mengen gehen in mehreren Beiträgen hinaus (Grenzen des Servers);
    // jeder angenommene Teil gilt sofort als eingesandt, ein späterer Fehler schickt beim nächsten Mal nur den Rest.
    let chunks = {
        let conn = state.conn.lock().unwrap();
        let games = share::submittable(&conn, all.unwrap_or(false)).map_err(err)?;
        // „Ohne diese senden“: Einträge mit Lücken bleiben offen und gehen beim nächsten Mal mit.
        let skip: std::collections::HashSet<String> =
            skip.unwrap_or_default().into_iter().collect();
        let games: Vec<_> = games
            .into_iter()
            .filter(|g| !skip.contains(&g.0.sha1))
            .collect();
        if games.is_empty() {
            return Err(share::nothing_new().to_string());
        }
        share::submission_chunks(games, &state.media_dir)
    };
    let total = chunks.len();
    let mut done = share::SubmitResult {
        ok: true,
        ..Default::default()
    };
    for (i, chunk) in chunks.into_iter().enumerate() {
        let tmp =
            std::env::temp_dir().join(format!("breadbin-beitrag-{}-{i}.zip", std::process::id()));
        let prints: Vec<(String, String)> = chunk
            .iter()
            .map(|s| (s.0.sha1.clone(), share::fingerprint(s)))
            .collect();
        // Unter der Sperre nur die Datei schreiben, hochladen ohne Sperre.
        share::export_games(chunk, &state.media_dir, &tmp, agent).map_err(err)?;
        let hint = if total > 1 {
            format!("{} (Teil {}/{total})", hinweis.trim(), i + 1)
                .trim()
                .to_string()
        } else {
            hinweis.clone()
        };
        let result = tauri::async_runtime::spawn_blocking({
            let (tmp, url, name) = (tmp.clone(), url.clone(), name.clone());
            move || share::submit_file(&tmp, &url, &name, &hint, agent)
        })
        .await
        .map_err(err)?;
        let _ = std::fs::remove_file(&tmp);
        let (n, g) = (done.teile, done.spiele);
        let schon = if n > 0 {
            tr!(
                "{n} Beiträge mit {g} Spielen sind schon angekommen; der Rest kommt beim nächsten Einsenden. ",
                "{n} contributions with {g} games have already arrived; the rest goes out next time. "
            )
        } else {
            String::new()
        };
        let mut result = result.map_err(|e| format!("{schon}{}", err(e)))?;
        if !result.ok {
            result.fehler = format!("{schon}{}", result.fehler);
            return Ok(result);
        }
        {
            let conn = state.conn.lock().unwrap();
            share::mark_submitted(&conn, &prints).map_err(err)?;
            share::record_submission(&conn, &url, result.id, &result.schluessel, result.spiele)
                .map_err(err)?;
        }
        done.id = result.id;
        done.ids.push(result.id);
        done.spiele += result.spiele;
        done.teile += 1;
    }
    Ok(done)
}

/// Stand der eingesandten Beiträge. Ohne `force` fragt der Server höchstens einmal am Tag (je Beitrag); Fehler beim
/// Abfragen (etwa ohne Netz) lassen den gemerkten Stand stehen.
#[tauri::command]
async fn submission_status(
    state: State<'_, AppState>,
    force: Option<bool>,
) -> CmdResult<Vec<share::Submission>> {
    let todo = share::submissions_to_check(&state.conn.lock().unwrap(), force.unwrap_or(false))
        .map_err(err)?;
    let agent = concat!("Breadbin/", env!("CARGO_PKG_VERSION"));
    let mut fehler = None;
    for (url, items) in todo {
        let r = tauri::async_runtime::spawn_blocking({
            let url = url.clone();
            move || share::fetch_status(&url, &items, agent)
        })
        .await
        .map_err(err)?;
        match r {
            Ok(list) => {
                share::store_status(&state.conn.lock().unwrap(), &url, &list).map_err(err)?
            }
            Err(e) => fehler = Some(err(e)),
        }
    }
    if let (Some(e), true) = (fehler, force.unwrap_or(false)) {
        return Err(e);
    }
    share::submissions(&state.conn.lock().unwrap()).map_err(err)
}

/// Gemeldete Entscheidungen nicht noch einmal melden.
#[tauri::command]
fn submissions_seen(state: State<AppState>) -> CmdResult<()> {
    share::submissions_seen(&state.conn.lock().unwrap()).map_err(err)
}

/// Austauschdatei eines anderen einlesen.
#[tauri::command]
async fn import_share(state: State<'_, AppState>, path: String) -> CmdResult<share::ImportReport> {
    share::import(
        &mut state.conn.lock().unwrap(),
        &state.media_dir,
        Path::new(&path),
    )
    .map_err(err)
}

/// Ganze Bibliothek (Datenbank und Bilder) als ZIP sichern.
#[tauri::command]
async fn backup_library(
    state: State<'_, AppState>,
    path: String,
) -> CmdResult<breadbin_core::backup::BackupInfo> {
    let app = concat!("Breadbin ", env!("CARGO_PKG_VERSION"));
    breadbin_core::backup::backup(
        &state.conn.lock().unwrap(),
        &state.media_dir,
        Path::new(&path),
        app,
    )
    .map_err(err)
}

/// Sicherung zurückspielen: ersetzt die Datenbank und die SID-Datei (die bisherigen bleiben als
/// `spiele.vor-wiederherstellung.sqlite` und `….sids.sqlite` liegen) und ergänzt die Bilder.
/// `keep_devices`: Geräte dieses Rechners behalten statt der aus der Sicherung.
#[tauri::command]
async fn restore_library(
    state: State<'_, AppState>,
    path: String,
    keep_devices: bool,
) -> CmdResult<usize> {
    use breadbin_core::backup;
    let src = PathBuf::from(&path);
    let staged = state.db_path.with_extension("wiederherstellung.sqlite");
    let clean = || {
        backup::remove_db(&staged);
        backup::remove_db(&breadbin_core::sid::db_path_for(&staged));
    };
    clean();
    // Erst prüfen und auspacken, dann tauschen – eine kaputte Sicherung lässt alles, wie es ist.
    {
        let (src, out) = (src.clone(), staged.clone());
        let unpacked = tauri::async_runtime::spawn_blocking(move || backup::unpack_db(&src, &out))
            .await
            .map_err(err)?;
        if let Err(e) = unpacked {
            clean();
            return Err(err(e));
        }
    }
    // Tausch in einem eigenen Block: die Sperre darf nicht über ein await reichen.
    {
        let mut conn = state.conn.lock().unwrap();
        // Suchverbindung schließen; die nächste Suche öffnet die neue Datenbank.
        *state.search_interrupt.lock().unwrap() = None;
        *state.search_conn.lock().unwrap() = None;
        // Alte Verbindung schließen, damit die Datei frei ist.
        drop(std::mem::replace(
            &mut *conn,
            Connection::open_in_memory().map_err(err)?,
        ));
        match backup::swap_in(&state.db_path, &staged, keep_devices) {
            Ok(c) => *conn = c,
            Err(e) => {
                // swap_in hat die bisherige Bibliothek zurückgelegt.
                *conn = db::open(&state.db_path).map_err(err)?;
                return Err(err(e));
            }
        }
    }
    let media = state.media_dir.clone();
    tauri::async_runtime::spawn_blocking(move || backup::restore_media(&src, &media))
        .await
        .map_err(err)?
        .map_err(err)
}

/// Pfad der Datenbank (für „Datenordner zeigen“).
#[tauri::command]
fn data_path(state: State<AppState>) -> String {
    state.db_path.display().to_string()
}

/// Fassung beim Zusammenfassen allein stehen lassen oder wieder einordnen.
#[tauri::command]
fn set_ungrouped(state: State<AppState>, sha1: String, on: bool) -> CmdResult<()> {
    db::set_ungrouped(&state.conn.lock().unwrap(), &sha1, on).map_err(err)
}

#[tauri::command]
fn toggle_favorite(state: State<AppState>, sha1: String) -> CmdResult<bool> {
    db::toggle_favorite(&state.conn.lock().unwrap(), &sha1).map_err(err)
}

#[tauri::command]
fn details(state: State<AppState>, sha1: String) -> CmdResult<db::Details> {
    db::details(&state.conn.lock().unwrap(), &sha1).map_err(err)
}

/// Die Fassungen eines zusammengefassten Spiels.
#[tauri::command]
fn game_variants(state: State<AppState>, sha1s: Vec<String>) -> CmdResult<Vec<db::GameRow>> {
    db::rows_for(&state.conn.lock().unwrap(), &sha1s).map_err(err)
}

#[tauri::command]
fn cleanup(state: State<AppState>) -> CmdResult<db::Cleanup> {
    db::cleanup(&state.conn.lock().unwrap()).map_err(err)
}

#[tauri::command]
fn collection_stats(state: State<AppState>) -> CmdResult<db::CollectionStats> {
    db::collection_stats(&state.conn.lock().unwrap()).map_err(err)
}

#[tauri::command]
fn stats(state: State<AppState>) -> CmdResult<db::Stats> {
    db::stats(&state.conn.lock().unwrap()).map_err(err)
}

#[derive(Clone, Serialize)]
struct ScanEvent {
    source_id: i64,
    source_label: String,
    progress: scan::Progress,
    finished: bool,
    error: Option<String>,
}

/// Scannt die angegebenen Quellen (alle, wenn leer) nacheinander in einem eigenen Thread.
/// Fortschritt kommt als Ereignis `scan-progress`, das Ende als `scan-finished`.
#[tauri::command]
fn start_scan(app: AppHandle, state: State<AppState>, ids: Vec<i64>) -> CmdResult<()> {
    let mut running = state.scan_cancel.lock().unwrap();
    if running.is_some() {
        return Err(tr!(
            "Es läuft bereits ein Scan.",
            "A scan is already running."
        ));
    }
    let sources: Vec<db::Source> = db::list_sources(&state.conn.lock().unwrap())
        .map_err(err)?
        .into_iter()
        .filter(|s| ids.is_empty() || ids.contains(&s.id))
        .collect();
    let cancel = Arc::new(AtomicBool::new(false));
    *running = Some(cancel.clone());
    let db_path = state.db_path.clone();
    let awake = scraper::keep_awake(&state.conn.lock().unwrap());

    std::thread::spawn(move || {
        let _awake = awake.then(|| breadbin_core::awake::KeepAwake::start("Scan"));
        // Eigene Verbindung, damit Suche und Anzeige während des Scans weiterlaufen.
        let result = db::open(&db_path).map(|conn| {
            for s in &sources {
                if cancel.load(Ordering::Relaxed) {
                    break;
                }
                let mut last = Instant::now() - Duration::from_secs(1);
                let emit = |p: &scan::Progress, finished: bool, error: Option<String>| {
                    let _ = app.emit(
                        "scan-progress",
                        ScanEvent {
                            source_id: s.id,
                            source_label: s.label.clone(),
                            progress: p.clone(),
                            finished,
                            error,
                        },
                    );
                };
                let password = ftp_host(&s.location)
                    .map(devices::device_password)
                    .unwrap_or_default();
                let outcome = scan::scan_source(&conn, s.id, &password, &cancel, &mut |p| {
                    if last.elapsed() >= Duration::from_millis(150) {
                        last = Instant::now();
                        emit(p, false, None);
                    }
                });
                match outcome {
                    Ok(p) => emit(&p, true, None),
                    Err(e) => emit(&scan::Progress::default(), true, Some(err(e))),
                }
            }
        });
        if let Err(e) = result {
            let _ = app.emit("scan-error", err(e));
        }
        *app.state::<AppState>().scan_cancel.lock().unwrap() = None;
        let _ = app.emit("scan-finished", ());
    });
    Ok(())
}

#[tauri::command]
fn cancel_scan(state: State<AppState>) {
    if let Some(c) = state.scan_cancel.lock().unwrap().as_ref() {
        c.store(true, Ordering::Relaxed);
    }
}

fn ftp_host(location: &str) -> Option<&str> {
    breadbin_core::ftp::split_location(location).map(|(h, _)| h)
}

/// Voller Pfad eines Fundorts auf diesem Rechner (für „Im Ordner zeigen“).
#[tauri::command]
fn local_path(state: State<AppState>, source_id: i64, path: String) -> CmdResult<String> {
    let source = db::get_source(&state.conn.lock().unwrap(), source_id).map_err(err)?;
    Ok(Path::new(&source.location)
        .join(path)
        .to_string_lossy()
        .to_string())
}

/// Ordner, der neben dem Programm die tragbare Fassung einschaltet.
const PORTABLE_DIR: &str = "BreadbinData";

/// Tragbare Fassung: Liegt neben dem Programm ein Ordner `BreadbinData`, kommen Datenbank, Bilder,
/// Einstellungen und die Daten der Oberfläche dorthin statt in den Benutzerordner des Rechners.
fn portable_dir() -> Option<PathBuf> {
    let exe = std::env::current_exe().ok()?;
    let dir = exe.parent()?.join(PORTABLE_DIR);
    dir.is_dir().then_some(dir)
}

/// Laufwerksbuchstabe eines Pfads („E:“), nur unter Windows.
fn drive_of(path: &Path) -> Option<String> {
    match path.components().next()? {
        std::path::Component::Prefix(p) => match p.kind() {
            std::path::Prefix::Disk(l) | std::path::Prefix::VerbatimDisk(l) => {
                Some(format!("{}:", (l as char).to_ascii_uppercase()))
            }
            _ => None,
        },
        _ => None,
    }
}

fn main() {
    let portable = portable_dir();
    let mut builder = tauri::Builder::default()
        .plugin(tauri_plugin_dialog::init())
        .plugin(tauri_plugin_opener::init());
    // Fenstergröße und -lage beim nächsten Start wiederherstellen – nicht in der tragbaren
    // Fassung, das Modul schreibt fest in den Benutzerordner des Rechners.
    if portable.is_none() {
        builder = builder.plugin(tauri_plugin_window_state::Builder::default().build());
    }
    builder
        .setup(move |app| {
            let dir = match &portable {
                Some(d) => d.clone(),
                None => app.path().app_data_dir()?,
            };
            std::fs::create_dir_all(&dir)?;
            let db_path = dir.join("spiele.sqlite");
            let conn = match db::open(&db_path) {
                Ok(c) => c,
                Err(e) => {
                    // Etwa eine Bibliothek aus einer neueren Fassung: Grund zeigen statt still zu enden.
                    use tauri_plugin_dialog::{DialogExt, MessageDialogKind};
                    let handle = app.handle().clone();
                    app.dialog()
                        .message(format!("{e:#}"))
                        .title("Breadbin")
                        .kind(MessageDialogKind::Error)
                        .show(move |_| handle.exit(1));
                    return Ok(());
                }
            };
            if portable.is_some() {
                // Anderer Rechner, anderer Buchstabe: Ordner auf dem Stick wieder finden.
                if let Some(now) = drive_of(&dir) {
                    match db::get_setting(&conn, "portable_drive")? {
                        Some(old) if old != now => {
                            db::rewrite_drive(&conn, &old, &now)?;
                        }
                        Some(_) => {}
                        None => db::set_setting(&conn, "portable_drive", &now)?,
                    }
                }
            }
            // Fenster selbst anlegen: in der tragbaren Fassung mit eigenem Ordner für die Daten
            // der Oberfläche (WebView2 schreibt sonst nach %LOCALAPPDATA%).
            if let Some(cfg) = app.config().app.windows.first() {
                let mut win = tauri::WebviewWindowBuilder::from_config(app.handle(), cfg)?;
                if portable.is_some() && cfg!(windows) {
                    win = win.data_directory(dir.join("webview"));
                }
                win.build()?;
            }
            app.manage(AppState {
                db_path,
                media_dir: dir.join("media"),
                conn: Mutex::new(conn),
                search_conn: Mutex::new(None),
                search_interrupt: Mutex::new(None),
                search_gen: AtomicU64::new(0),
                scan_cancel: Mutex::new(None),
                scrape_cancel: Mutex::new(None),
            });
            app.manage(plugins::PluginState::default());
            plugins::start_scheduler(app.handle().clone());
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            plugins::plugins_list,
            plugins::plugin_set_enabled,
            plugins::plugin_save_settings,
            plugins::plugin_run,
            plugins::plugin_cancel,
            plugins::plan_execute,
            plugins::plan_discard,
            plugins::plugin_row_action,
            plugins::panel_targets,
            plugins::panel_screen,
            plugins::panel_input,
            plugins::panel_text,
            plugins::panel_button,
            plugins::panel_view,
            plugins::plugin_help_text,
            plugins::plugin_help_open,
            plugins::plugin_help_page,
            plugins::plugin_ui,
            plugins::plugin_styles,
            plugins::plugin_query,
            plugins::journal_runs,
            plugins::journal_restore_preview,
            plugins::journal_restore,
            plugins::jobs_list,
            plugins::job_save,
            plugins::job_delete,
            plugins::job_run_now,
            list_sources,
            add_folder,
            remove_source,
            set_source_quick,
            set_source_games,
            music::sid_search,
            music::sid_details,
            music::sid_favorite,
            music::set_source_sids,
            music::sid_docs_state,
            music::sid_docs_set,
            music::sid_docs_reload,
            music::sid_play,
            music::sid_stop,
            set_language,
            search,
            details,
            game_variants,
            stats,
            start_scan,
            cancel_scan,
            local_path,
            export_csv,
            share_count,
            submit_pending_count,
            submission_gaps,
            export_share,
            import_share,
            set_source_platform,
            platforms,
            set_platform_choice,
            community_update,
            community_auto_update,
            check_update,
            community_contribute,
            community_submit,
            submission_status,
            submissions_seen,
            toggle_favorite,
            cleanup,
            collection_stats,
            backup_library,
            restore_library,
            lists,
            create_list,
            rename_list,
            delete_list,
            set_in_list,
            game_note,
            save_note,
            emu_options,
            save_emu_options,
            set_ungrouped,
            data_path,
            scraper::get_scraper_settings,
            scraper::save_scraper_settings,
            scraper::test_scraper,
            scraper::start_scrape,
            scraper::cancel_scrape,
            scraper::media_data,
            scraper::search_games,
            scraper::assign_game,
            scraper::reject_metadata,
            scraper::save_own_meta,
            scraper::clear_meta,
            scraper::set_own_image,
            scraper::move_image,
            scraper::search_library,
            scraper::copy_meta,
            scraper::game_now,
            scraper::proposal_choices,
            scraper::propose,
            scraper::proposals,
            devices::list_devices,
            devices::probe_device,
            devices::save_device,
            devices::remove_device,
            devices::add_device_folder,
            devices::launch_game,
            devices::capture_screen,
            devices::device_status,
            devices::wake_device,
            devices::power_off_device,
            devices::stop_game,
            devices::discover_devices,
            devices::relocate_device,
            devices::list_device_dirs,
            devices::clean_upload_dir,
            devices::copy_to_device,
            devices::fetch_saves,
            devices::find_emulators,
            devices::launch_emulator,
            devices::emu_insert,
            devices::emu_capture,
        ])
        .build(tauri::generate_context!())
        .expect("Fehler beim Start der App")
        .run(|app, event| {
            // Hauptfenster zu: offene Plugin-Fenster (Fernbedienung) mit schließen.
            if let tauri::RunEvent::WindowEvent {
                label,
                event: tauri::WindowEvent::Destroyed,
                ..
            } = &event
                && label == "main"
            {
                plugins::close_all_panels(app);
            }
            // Laufendes VICE nicht mit Breadbin abstürzen lassen (Monitor-Verbindung übergeben).
            if let tauri::RunEvent::Exit = event {
                breadbin_core::vicemon::hand_over_on_exit();
            }
        });
}
