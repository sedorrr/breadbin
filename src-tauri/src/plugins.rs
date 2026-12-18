//! Befehle für Plugins: auflisten, ein-/ausschalten, Einstellungen, Aktionen mit Vorschau,
//! Verlauf (Journal) und automatische Läufe (Programmstart, Uhrzeit).
//!
//! Plugin-Läufe benutzen eine eigene Datenbankverbindung (WAL), damit die Oberfläche währenddessen
//! weiterarbeitet. Ein Plugin-Prozess bleibt offen, solange seine Vorschau offen ist, damit er
//! nach der Ausführung das Ergebnis bekommt (`plan.applied`).

use breadbin_core::control;
use breadbin_core::plugin::api::HostApi;
use breadbin_core::plugin::host::{Canceller, Options, Session};
use breadbin_core::plugin::jobs::{self, Job, JobEnv, JobReport};
use breadbin_core::plugin::plan::{
    self, ExecOptions, Mode, Rejected, RemoteStores, RestoreStep, RunReport, RunSummary,
};
use breadbin_core::plugin::sdk::rpc::NoHandler;
use breadbin_core::plugin::sdk::{
    AppliedParams, InputEvent, Panel, Plan, Table, TargetInfo, Text, permissions,
};
use breadbin_core::plugin::{self as plugin, Broken, Installed};
use breadbin_core::{db, launch, tr};
use serde::Serialize;
use serde_json::Value;
use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;
use tauri::{AppHandle, Emitter, Manager, State};

use crate::devices::device_password;
use crate::{AppState, CmdResult, err};

/// Vorschau, die auf Ausführen oder Verwerfen wartet.
pub struct Preview {
    inst: Installed,
    plan: Plan,
    context: Value,
    session: Option<Session>,
}

/// Offenes Fenster eines Plugins (z. B. Fernbedienung). Der Plugin-Prozess bleibt dafür offen.
pub struct OpenPanel {
    inst: Installed,
    panel: Panel,
    session: Arc<Mutex<Option<Session>>>,
    /// Ziele, die das Fenster schon benutzt hat (beim Schließen loslassen, Videostrom aus).
    used: Mutex<HashSet<String>>,
}

#[derive(Default)]
pub struct PluginState {
    previews: Mutex<HashMap<u64, Preview>>,
    panels: Mutex<HashMap<u64, OpenPanel>>,
    seq: AtomicU64,
    cancel: Mutex<Option<Canceller>>,
    exec_cancel: Mutex<Option<Arc<AtomicBool>>>,
    /// Ein automatischer oder manueller Lauf eines Auftrags ist im Gang.
    job_running: AtomicBool,
    /// Inhalt der Anleitungsfenster (Fensterkennung → HTML, gebaut vom Hauptfenster).
    help_pages: Mutex<HashMap<String, String>>,
}

fn bundled_dir(app: &AppHandle) -> Option<PathBuf> {
    if let Some(d) = std::env::var_os("BREADBIN_BUNDLED_PLUGINS") {
        return Some(PathBuf::from(d));
    }
    app.path()
        .resource_dir()
        .ok()
        .map(|r| r.join("plugins"))
        .filter(|p| p.is_dir())
}

fn data_dir(state: &AppState) -> PathBuf {
    state
        .db_path
        .parent()
        .map(PathBuf::from)
        .unwrap_or_default()
}

fn discover(app: &AppHandle, state: &AppState) -> anyhow::Result<(Vec<Installed>, Vec<Broken>)> {
    let conn = state.conn.lock().unwrap();
    plugin::discover(
        &conn,
        bundled_dir(app).as_deref(),
        &plugin::user_dir(&data_dir(state)),
    )
}

fn find(app: &AppHandle, state: &AppState, id: &str) -> CmdResult<Installed> {
    discover(app, state)
        .map_err(err)?
        .0
        .into_iter()
        .find(|p| p.manifest.id == id)
        .ok_or_else(|| tr!("Plugin „{id}“ nicht gefunden", "Plugin '{id}' not found"))
}

fn options(state: &AppState) -> Options {
    Options {
        lang: if breadbin_core::i18n::is_english() {
            "en".into()
        } else {
            "de".into()
        },
        breadbin: env!("CARGO_PKG_VERSION").into(),
        data_dir: data_dir(state),
    }
}

fn password_for(host: &str) -> String {
    device_password(host)
}

/// Sicherungsordner: Einstellung `backup_dir` des Plugins, sonst `<Datenordner>/sicherungen`.
fn backup_root(state: &AppState, inst: &Installed) -> PathBuf {
    plugin::effective_settings(inst)
        .get("backup_dir")
        .and_then(Value::as_str)
        .filter(|s| !s.trim().is_empty())
        .map(PathBuf::from)
        .unwrap_or_else(|| data_dir(state).join("sicherungen"))
}

fn verify_hash(inst: &Installed) -> bool {
    plugin::effective_settings(inst)
        .get("verify_hash")
        .and_then(Value::as_bool)
        .unwrap_or(false)
}

#[derive(Serialize)]
pub struct PluginList {
    plugins: Vec<Installed>,
    broken: Vec<Broken>,
    user_dir: String,
}

#[tauri::command]
pub fn plugins_list(app: AppHandle, state: State<AppState>) -> CmdResult<PluginList> {
    let (plugins, broken) = discover(&app, &state).map_err(err)?;
    Ok(PluginList {
        plugins,
        broken,
        user_dir: plugin::user_dir(&data_dir(&state))
            .to_string_lossy()
            .into_owned(),
    })
}

#[tauri::command]
pub fn plugin_set_enabled(state: State<AppState>, id: String, on: bool) -> CmdResult<()> {
    plugin::set_enabled(&state.conn.lock().unwrap(), &id, on).map_err(err)
}

#[tauri::command]
pub fn plugin_save_settings(state: State<AppState>, id: String, settings: Value) -> CmdResult<()> {
    plugin::save_settings(&state.conn.lock().unwrap(), &id, &settings).map_err(err)
}

#[derive(Serialize, Clone)]
struct Progress {
    done: u64,
    total: u64,
    text: String,
}

#[derive(Serialize)]
pub struct PreviewView {
    id: u64,
    plugin: String,
    plan: Plan,
    rejected: Vec<Rejected>,
}

#[derive(Serialize)]
pub struct PanelView {
    id: u64,
    plugin: String,
    panel: Panel,
    targets: Vec<TargetInfo>,
}

#[derive(Serialize)]
pub struct RunView {
    messages: Vec<Text>,
    table: Option<Table>,
    preview: Option<PreviewView>,
    /// Die Aktion hat ein eigenes Fenster geöffnet (oder ein offenes nach vorn geholt).
    window: bool,
}

fn drop_previews(ps: &PluginState) {
    let old: Vec<Preview> = ps
        .previews
        .lock()
        .unwrap()
        .drain()
        .map(|(_, p)| p)
        .collect();
    for p in old {
        if let Some(s) = p.session {
            s.shutdown(&mut NoHandler);
        }
    }
}

/// Führt eine Aktion aus. Liefert das Plugin einen Plan, wird er geprüft und als Vorschau gemerkt.
#[tauri::command]
pub async fn plugin_run(
    app: AppHandle,
    id: String,
    action: String,
    context: Value,
) -> CmdResult<RunView> {
    tauri::async_runtime::spawn_blocking(move || {
        let state = app.state::<AppState>();
        let ps = app.state::<PluginState>();
        drop_previews(&ps);
        let inst = find(&app, &state, &id)?;
        if !inst.manifest.actions.iter().any(|a| a.id == action) {
            return Err(tr!("Unbekannte Aktion {action}", "Unknown action {action}"));
        }
        let conn = db::open(&state.db_path).map_err(err)?;
        let devices = launch::list_devices(&conn).map_err(err)?;
        let opts = options(&state);
        let app2 = app.clone();
        let mut api = HostApi::new(&conn, &inst.manifest, &password_for);
        api.on_progress = Box::new(move |done, total, text| {
            let _ = app2.emit(
                "plugin-progress",
                Progress {
                    done,
                    total,
                    text: text.into(),
                },
            );
        });
        let mut session = Session::start(&inst, &opts, &mut api).map_err(err)?;
        *ps.cancel.lock().unwrap() = Some(session.canceller());
        let r = session.run(&action, context.clone(), &mut api);
        *ps.cancel.lock().unwrap() = None;
        let r = match r {
            Ok(r) => r,
            Err(e) => {
                session.shutdown(&mut api);
                return Err(err(e));
            }
        };
        if let Some(panel) = r.panel {
            let checked = if !inst.manifest.allows(permissions::DEVICE_CONTROL) {
                Err(tr!(
                    "Plugin „{id}“ liefert ein Fenster, hat aber das Recht device.control nicht angefordert",
                    "Plugin '{id}' returns a window but did not request the permission device.control"
                ))
            } else {
                panel.check(&inst.manifest.actions).map_err(err)
            };
            if let Err(e) = checked {
                session.shutdown(&mut api);
                return Err(e);
            }
            drop(api);
            let pid = ps.seq.fetch_add(1, Ordering::Relaxed) + 1;
            // Eigenes, frei verschiebbares Fenster je Plugin-Aktion; ist es schon offen, nach vorn holen.
            let label = panel_label(&id, &action);
            if let Some(w) = app.get_webview_window(&label) {
                session.shutdown(&mut NoHandler);
                let _ = w.unminimize();
                let _ = w.show();
                let _ = w.set_focus();
                return Ok(RunView {
                    messages: r.messages,
                    table: r.table,
                    preview: None,
                    window: true,
                });
            }
            let title = panel.title.get(if tr_en() { "en" } else { "de" }).to_string();
            ps.panels.lock().unwrap().insert(
                pid,
                OpenPanel {
                    inst,
                    panel,
                    session: Arc::new(Mutex::new(Some(session))),
                    used: Mutex::new(HashSet::new()),
                },
            );
            if let Err(e) = open_panel_window(&app, &label, pid, &title) {
                close_panel(&app, pid);
                return Err(e);
            }
            return Ok(RunView {
                messages: r.messages,
                table: r.table,
                preview: None,
                    window: true,
            });
        }
        let preview = match r.plan {
            Some(mut p) => {
                let rejected = plan::validate(&mut p, &inst.manifest, &devices, Mode::Interactive)
                    .map_err(err);
                let rejected = match rejected {
                    Ok(r) => r,
                    Err(e) => {
                        session.shutdown(&mut api);
                        return Err(e);
                    }
                };
                let pid = ps.seq.fetch_add(1, Ordering::Relaxed) + 1;
                let view = PreviewView {
                    id: pid,
                    plugin: id.clone(),
                    plan: p.clone(),
                    rejected,
                };
                drop(api);
                ps.previews.lock().unwrap().insert(
                    pid,
                    Preview {
                        inst,
                        plan: p,
                        context,
                        session: Some(session),
                    },
                );
                Some(view)
            }
            None => {
                session.shutdown(&mut api);
                None
            }
        };
        Ok(RunView {
            messages: r.messages,
            table: r.table,
            preview,
            window: false,
        })
    })
    .await
    .map_err(err)?
}

/// Laufende Aktion bzw. Ausführung abbrechen.
#[tauri::command]
pub fn plugin_cancel(ps: State<PluginState>) {
    if let Some(c) = ps.cancel.lock().unwrap().as_ref() {
        c.cancel(Duration::from_secs(5));
    }
    if let Some(c) = ps.exec_cancel.lock().unwrap().as_ref() {
        c.store(true, Ordering::Relaxed);
    }
}

/// Angehakte Operationen einer Vorschau ausführen.
#[tauri::command]
pub async fn plan_execute(
    app: AppHandle,
    preview: u64,
    selected: Vec<String>,
) -> CmdResult<RunReport> {
    tauri::async_runtime::spawn_blocking(move || {
        let state = app.state::<AppState>();
        let ps = app.state::<PluginState>();
        let mut pv = ps
            .previews
            .lock()
            .unwrap()
            .remove(&preview)
            .ok_or_else(|| tr!("Vorschau ist nicht mehr da", "Preview is gone"))?;
        let conn = db::open(&state.db_path).map_err(err)?;
        let devices = launch::list_devices(&conn).map_err(err)?;
        let cancel = Arc::new(AtomicBool::new(false));
        *ps.exec_cancel.lock().unwrap() = Some(cancel.clone());
        let read = |sha1: &str| launch::read_content(&conn, sha1, &password_for);
        let connect = || -> Box<dyn plan::Stores + Send + '_> {
            Box::new(RemoteStores::new(&devices, &password_for))
        };
        let opts = ExecOptions {
            plugin: pv.inst.manifest.id.clone(),
            backup_root: backup_root(&state, &pv.inst),
            verify_hash: verify_hash(&pv.inst),
            attempts: 3,
            mode: Mode::Interactive,
            job_id: None,
            cancel: &cancel,
            read_sha1: &read,
            parallel: plan::parallel_for(&pv.plan),
            connect: Some(&connect),
        };
        let selected: HashSet<String> = selected.into_iter().collect();
        let mut stores = RemoteStores::new(&devices, &password_for);
        let app2 = app.clone();
        let report = plan::execute(
            &conn,
            &pv.plan,
            &selected,
            &mut stores,
            &opts,
            &mut |done, total, text| {
                let _ = app2.emit(
                    "plan-progress",
                    Progress {
                        done: done as u64,
                        total: total as u64,
                        text: text.into(),
                    },
                );
            },
        );
        *ps.exec_cancel.lock().unwrap() = None;
        let report = report.map_err(err)?;
        if let Some(mut s) = pv.session.take() {
            let mut api = HostApi::new(&conn, &pv.inst.manifest, &password_for);
            let applied = AppliedParams {
                plan_id: report.run_id.to_string(),
                results: report.results.clone(),
            };
            let _ = s.applied(&applied, &mut api);
            s.shutdown(&mut api);
        }
        Ok(report)
    })
    .await
    .map_err(err)?
}

#[tauri::command]
pub fn plan_discard(ps: State<PluginState>, preview: u64) {
    if let Some(p) = ps.previews.lock().unwrap().remove(&preview)
        && let Some(s) = p.session
    {
        s.shutdown(&mut NoHandler);
    }
}

/// Knopf an einer Zeile der Vorschau (z. B. „In Zukunft ignorieren“): ruft die interne Aktion.
#[tauri::command]
pub async fn plugin_row_action(
    app: AppHandle,
    preview: u64,
    action: String,
    op_id: String,
) -> CmdResult<Vec<Text>> {
    tauri::async_runtime::spawn_blocking(move || {
        let state = app.state::<AppState>();
        let ps = app.state::<PluginState>();
        let (inst, mut context) = {
            let map = ps.previews.lock().unwrap();
            let p = map
                .get(&preview)
                .ok_or_else(|| tr!("Vorschau ist nicht mehr da", "Preview is gone"))?;
            if !p.plan.row_actions.iter().any(|r| r.id == action) {
                return Err(tr!("Unbekannte Aktion {action}", "Unknown action {action}"));
            }
            let op = p
                .plan
                .ops
                .iter()
                .find(|o| o.id == op_id)
                .cloned()
                .ok_or("op")?;
            let mut ctx = p.context.clone();
            if let Some(o) = ctx.as_object_mut() {
                o.insert("op".into(), serde_json::to_value(op).map_err(err)?);
            }
            (p.inst.clone(), ctx)
        };
        if !context.is_object() {
            context = serde_json::json!({});
        }
        let conn = db::open(&state.db_path).map_err(err)?;
        let mut api = HostApi::new(&conn, &inst.manifest, &password_for);
        let r = breadbin_core::plugin::host::run_once(
            &inst,
            &options(&state),
            &action,
            context,
            &mut api,
        )
        .map_err(err)?;
        Ok(r.messages)
    })
    .await
    .map_err(err)?
}

#[tauri::command]
pub fn journal_runs(state: State<AppState>, limit: Option<usize>) -> CmdResult<Vec<RunSummary>> {
    plan::runs(&state.conn.lock().unwrap(), limit.unwrap_or(200)).map_err(err)
}

#[tauri::command]
pub fn journal_restore_preview(state: State<AppState>, run: i64) -> CmdResult<Vec<RestoreStep>> {
    plan::restore_preview(&state.conn.lock().unwrap(), run).map_err(err)
}

#[derive(Serialize)]
pub struct RestoreResult {
    step: RestoreStep,
    error: Option<String>,
}

#[tauri::command]
pub async fn journal_restore(app: AppHandle, run: i64) -> CmdResult<Vec<RestoreResult>> {
    tauri::async_runtime::spawn_blocking(move || {
        let state = app.state::<AppState>();
        let conn = db::open(&state.db_path).map_err(err)?;
        let devices = launch::list_devices(&conn).map_err(err)?;
        let mut stores = RemoteStores::new(&devices, &password_for);
        let out = plan::restore(&conn, run, &mut stores).map_err(err)?;
        Ok(out
            .into_iter()
            .map(|(step, error)| RestoreResult { step, error })
            .collect())
    })
    .await
    .map_err(err)?
}

#[tauri::command]
pub fn jobs_list(state: State<AppState>) -> CmdResult<Vec<Job>> {
    jobs::list(&state.conn.lock().unwrap()).map_err(err)
}

#[tauri::command]
pub fn job_save(state: State<AppState>, job: Job) -> CmdResult<i64> {
    jobs::save(&state.conn.lock().unwrap(), &job).map_err(err)
}

#[tauri::command]
pub fn job_delete(state: State<AppState>, id: i64) -> CmdResult<()> {
    jobs::delete(&state.conn.lock().unwrap(), id).map_err(err)
}

#[derive(Serialize, Clone)]
struct JobFinished {
    job_id: i64,
    label: String,
    report: Option<JobReport>,
    error: Option<String>,
    trigger: String,
}

/// Einen Auftrag unbeaufsichtigt ausführen (Plan ohne Vorschau, nie löschen).
fn run_job(app: &AppHandle, job: &Job, slot: &str, trigger: &str) -> Result<JobReport, String> {
    let state = app.state::<AppState>();
    let ps = app.state::<PluginState>();
    if ps.job_running.swap(true, Ordering::SeqCst) {
        return Err(tr!(
            "Es läuft schon ein automatischer Abgleich",
            "An automatic run is already in progress"
        ));
    }
    let r = (|| -> Result<JobReport, String> {
        let conn = db::open(&state.db_path).map_err(err)?;
        jobs::mark(&conn, job.id, slot).map_err(err)?;
        let inst = find(app, &state, &job.plugin)?;
        let devices = launch::list_devices(&conn).map_err(err)?;
        let cancel = AtomicBool::new(false);
        let opts = options(&state);
        let env = JobEnv {
            conn: &conn,
            devices: &devices,
            password_for: &password_for,
            host_opts: &opts,
            backup_root: backup_root(&state, &inst),
            verify_hash: verify_hash(&inst),
            cancel: &cancel,
        };
        jobs::run(&env, &inst, job).map_err(err)
    })();
    ps.job_running.store(false, Ordering::SeqCst);
    let _ = app.emit(
        "job-finished",
        JobFinished {
            job_id: job.id,
            label: job.label.clone(),
            report: r.as_ref().ok().cloned(),
            error: r.as_ref().err().cloned(),
            trigger: trigger.into(),
        },
    );
    r
}

#[tauri::command]
pub async fn job_run_now(app: AppHandle, id: i64) -> CmdResult<JobReport> {
    tauri::async_runtime::spawn_blocking(move || {
        let job = {
            let state = app.state::<AppState>();
            jobs::get(&state.conn.lock().unwrap(), id).map_err(err)?
        };
        run_job(&app, &job, "", "manual")
    })
    .await
    .map_err(err)?
}

/// Takt für automatische Läufe: einmal die Startaufträge, dann alle 30 s fällige Termine.
/// Altes im Journal räumt er beim Start auf (Einstellung `journal_days`, Vorgabe 90 Tage).
pub fn start_scheduler(app: AppHandle) {
    std::thread::spawn(move || {
        std::thread::sleep(Duration::from_secs(15));
        {
            let state = app.state::<AppState>();
            if let Ok(conn) = db::open(&state.db_path) {
                let days = db::get_setting(&conn, "journal_days")
                    .ok()
                    .flatten()
                    .and_then(|v| v.parse().ok())
                    .unwrap_or(90);
                let _ = plan::prune(&conn, days);
            }
        }
        let start_jobs = {
            let state = app.state::<AppState>();
            db::open(&state.db_path)
                .and_then(|c| jobs::at_start(&c))
                .unwrap_or_default()
        };
        for job in start_jobs {
            let _ = run_job(&app, &job, "", "start");
        }
        loop {
            let due = {
                let state = app.state::<AppState>();
                db::open(&state.db_path)
                    .and_then(|c| jobs::due(&c, chrono::Local::now().naive_local()))
                    .unwrap_or_default()
            };
            for (job, slot) in due {
                let _ = run_job(&app, &job, &slot, "schedule");
            }
            std::thread::sleep(Duration::from_secs(30));
        }
    });
}

// ------------------------------------------------------------- Fenster (Fernsteuerung)

/// Ziele, die ein Fenster bedienen darf: die im Panel genannten, sonst alle.
fn panel_targets_of(conn: &rusqlite::Connection, panel: &Panel) -> anyhow::Result<Vec<TargetInfo>> {
    let all = control::targets(conn)?;
    Ok(if panel.targets.is_empty() {
        all
    } else {
        all.into_iter()
            .filter(|t| panel.targets.contains(&t.id))
            .collect()
    })
}

/// Ziel eines offenen Fensters auflösen (prüft, dass Fenster und Ziel zusammengehören).
fn panel_target(app: &AppHandle, panel: u64, target: &str) -> CmdResult<(control::Target, String)> {
    let ps = app.state::<PluginState>();
    {
        let map = ps.panels.lock().unwrap();
        let p = map
            .get(&panel)
            .ok_or_else(|| tr!("Fenster ist nicht mehr offen", "Window is no longer open"))?;
        if !p.panel.targets.is_empty() && !p.panel.targets.iter().any(|t| t == target) {
            return Err(tr!("Unbekanntes Ziel {target}", "Unknown target {target}"));
        }
        p.used.lock().unwrap().insert(target.to_string());
    }
    let state = app.state::<AppState>();
    let t = control::target(&state.conn.lock().unwrap(), target).map_err(err)?;
    let pw = match &t {
        control::Target::Device(d) => password_for(&d.host),
        control::Target::Vice => String::new(),
    };
    Ok((t, pw))
}

/// Ziele eines Fensters neu lesen (z. B. nachdem VICE gestartet wurde).
#[tauri::command]
pub fn panel_targets(app: AppHandle, panel: u64) -> CmdResult<Vec<TargetInfo>> {
    let ps = app.state::<PluginState>();
    let p = ps
        .panels
        .lock()
        .unwrap()
        .get(&panel)
        .map(|p| p.panel.clone())
        .ok_or_else(|| tr!("Fenster ist nicht mehr offen", "Window is no longer open"))?;
    let state = app.state::<AppState>();
    panel_targets_of(&state.conn.lock().unwrap(), &p).map_err(err)
}

/// Bild für das Fenster, als Daten-URL.
#[tauri::command]
pub async fn panel_screen(app: AppHandle, panel: u64, target: String) -> CmdResult<String> {
    tauri::async_runtime::spawn_blocking(move || {
        let (t, pw) = panel_target(&app, panel, &target)?;
        let png = control::screen(&t, &pw, false).map_err(err)?;
        Ok(format!(
            "data:image/png;base64,{}",
            breadbin_core::plugin::sdk::base64_encode(&png)
        ))
    })
    .await
    .map_err(err)?
}

/// Joystick und Tasten.
#[tauri::command]
pub async fn panel_input(
    app: AppHandle,
    panel: u64,
    target: String,
    events: Vec<InputEvent>,
) -> CmdResult<()> {
    tauri::async_runtime::spawn_blocking(move || {
        let (t, pw) = panel_target(&app, panel, &target)?;
        control::input(&t, &pw, &events).map_err(err)
    })
    .await
    .map_err(err)?
}

/// Text in den Tastaturpuffer.
#[tauri::command]
pub async fn panel_text(app: AppHandle, panel: u64, target: String, text: String) -> CmdResult<()> {
    tauri::async_runtime::spawn_blocking(move || {
        let (t, pw) = panel_target(&app, panel, &target)?;
        control::text(&t, &pw, &text).map_err(err)
    })
    .await
    .map_err(err)?
}

/// Knopf des Plugins: ruft dessen Aktion mit Ziel, Knopf-Argumenten und gewählten Spielen.
#[tauri::command]
pub async fn panel_button(
    app: AppHandle,
    panel: u64,
    target: String,
    element: usize,
    button: usize,
    selection: Vec<String>,
) -> CmdResult<Vec<Text>> {
    tauri::async_runtime::spawn_blocking(move || {
        panel_target(&app, panel, &target)?;
        let state = app.state::<AppState>();
        let ps = app.state::<PluginState>();
        let (inst, b, session) = {
            let map = ps.panels.lock().unwrap();
            let p = map
                .get(&panel)
                .ok_or_else(|| tr!("Fenster ist nicht mehr offen", "Window is no longer open"))?;
            let b = p
                .panel
                .elements
                .get(element)
                .and_then(|e| e.buttons.get(button))
                .cloned()
                .ok_or("button")?;
            (p.inst.clone(), b, p.session.clone())
        };
        let context = serde_json::json!({
            "target": target,
            "args": b.args,
            "selection": selection,
        });
        let conn = db::open(&state.db_path).map_err(err)?;
        let mut api = HostApi::new(&conn, &inst.manifest, &password_for);
        let mut guard = session.lock().unwrap();
        // Prozess beendet (z. B. abgestürzt)? Neu starten.
        if guard.is_none() {
            *guard = Some(Session::start(&inst, &options(&state), &mut api).map_err(err)?);
        }
        let r = guard
            .as_mut()
            .expect("eben gesetzt")
            .run(&b.id, context, &mut api);
        match r {
            Ok(r) => Ok(r.messages),
            Err(e) => {
                if let Some(s) = guard.take() {
                    s.shutdown(&mut api);
                }
                Err(err(e))
            }
        }
    })
    .await
    .map_err(err)?
}

/// Kennung des Fensters einer Plugin-Aktion (fest, damit Lage und Größe erhalten bleiben).
fn panel_label(plugin: &str, action: &str) -> String {
    let clean = |s: &str| {
        s.chars()
            .map(|c| if c.is_ascii_alphanumeric() { c } else { '_' })
            .collect::<String>()
    };
    format!("panel-{}-{}", clean(plugin), clean(action))
}

fn tr_en() -> bool {
    breadbin_core::i18n::is_english()
}

/// Öffnet das Fenster als eigenes Programmfenster (frei verschieb- und skalierbar).
fn open_panel_window(app: &AppHandle, label: &str, pid: u64, title: &str) -> CmdResult<()> {
    let url = tauri::WebviewUrl::App(format!("panel.html?id={pid}").into());
    let mut b = tauri::WebviewWindowBuilder::new(app, label, url)
        .title(format!("{title} – Breadbin"))
        .inner_size(560.0, 860.0)
        .min_inner_size(320.0, 260.0)
        .resizable(true);
    if cfg!(windows)
        && let Some(dir) = crate::portable_dir()
    {
        b = b.data_directory(dir.join("webview"));
    }
    let w = b.build().map_err(err)?;
    let app2 = app.clone();
    w.on_window_event(move |e| {
        if let tauri::WindowEvent::Destroyed = e {
            let app3 = app2.clone();
            tauri::async_runtime::spawn_blocking(move || close_panel(&app3, pid));
        }
    });
    Ok(())
}

/// Fenster aufräumen: gehaltene Eingaben loslassen, Videoströme abschalten, Plugin beenden.
fn close_panel(app: &AppHandle, panel: u64) {
    let ps = app.state::<PluginState>();
    let used: Vec<String> = match ps.panels.lock().unwrap().get(&panel) {
        Some(p) => p.used.lock().unwrap().iter().cloned().collect(),
        None => return,
    };
    for target in &used {
        if let Ok((t, pw)) = panel_target(app, panel, target) {
            if control::caps(&t).joystick {
                let _ = control::input(&t, &pw, &[InputEvent::ReleaseAll]);
            }
            control::screen_done(&t);
        }
    }
    let p = ps.panels.lock().unwrap().remove(&panel);
    if let Some(p) = p
        && let Some(s) = p.session.lock().unwrap().take()
    {
        s.shutdown(&mut NoHandler);
    }
}

/// Alle Plugin-Fenster schließen (wenn das Hauptfenster geht).
pub fn close_all_panels(app: &AppHandle) {
    for (label, w) in app.webview_windows() {
        if label.starts_with("panel-") || label.starts_with("help-") {
            let _ = w.close();
        }
    }
}

/// Anleitungsdatei eines Plugins (Feld `help`) in der Oberflächensprache; `None` ohne Anleitung.
#[tauri::command]
pub fn plugin_help_text(
    app: AppHandle,
    state: State<AppState>,
    id: String,
) -> CmdResult<Option<String>> {
    let inst = find(&app, &state, &id)?;
    plugin::ui::help(&inst, if tr_en() { "en" } else { "de" }).map_err(err)
}

fn help_label(plugin: &str) -> String {
    let clean: String = plugin
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() { c } else { '_' })
        .collect();
    format!("help-{clean}")
}

/// Anleitung eines Plugins in einem eigenen Fenster zeigen. Den Inhalt (HTML) baut das
/// Hauptfenster; ist das Fenster schon offen, bekommt es den neuen Inhalt und kommt nach vorn.
#[tauri::command]
pub fn plugin_help_open(app: AppHandle, id: String, title: String, html: String) -> CmdResult<()> {
    let label = help_label(&id);
    app.state::<PluginState>()
        .help_pages
        .lock()
        .unwrap()
        .insert(label.clone(), html);
    if let Some(w) = app.get_webview_window(&label) {
        let _ = w.eval("location.reload()");
        let _ = w.unminimize();
        let _ = w.show();
        let _ = w.set_focus();
        return Ok(());
    }
    let url = tauri::WebviewUrl::App(format!("pluginhelp.html?w={label}").into());
    let mut b = tauri::WebviewWindowBuilder::new(&app, &label, url)
        .title(format!("{title} – Breadbin"))
        .inner_size(620.0, 720.0)
        .min_inner_size(320.0, 240.0)
        .resizable(true);
    if cfg!(windows)
        && let Some(dir) = crate::portable_dir()
    {
        b = b.data_directory(dir.join("webview"));
    }
    let w = b.build().map_err(err)?;
    let app2 = app.clone();
    w.on_window_event(move |e| {
        if let tauri::WindowEvent::Destroyed = e {
            app2.state::<PluginState>()
                .help_pages
                .lock()
                .unwrap()
                .remove(&label);
        }
    });
    Ok(())
}

/// Inhalt eines Anleitungsfensters (das Fenster fragt ihn beim Laden ab).
#[tauri::command]
pub fn plugin_help_page(app: AppHandle, window: tauri::WebviewWindow) -> CmdResult<String> {
    app.state::<PluginState>()
        .help_pages
        .lock()
        .unwrap()
        .get(window.label())
        .cloned()
        .ok_or_else(|| tr!("Fenster ist nicht mehr offen", "Window is no longer open"))
}

/// Angaben für das Fenster (das Fenster fragt sie beim Laden ab).
#[tauri::command]
pub fn panel_view(app: AppHandle, panel: u64) -> CmdResult<PanelView> {
    let ps = app.state::<PluginState>();
    let (plugin, p) = ps
        .panels
        .lock()
        .unwrap()
        .get(&panel)
        .map(|p| (p.inst.manifest.id.clone(), p.panel.clone()))
        .ok_or_else(|| tr!("Fenster ist nicht mehr offen", "Window is no longer open"))?;
    let state = app.state::<AppState>();
    let targets = panel_targets_of(&state.conn.lock().unwrap(), &p).map_err(err)?;
    Ok(PanelView {
        id: panel,
        plugin,
        panel: p,
        targets,
    })
}

// ------------------------------------------------------------- Oberfläche (ui.extend)

#[derive(Serialize)]
pub struct UiColumnView {
    plugin: String,
    id: String,
    label: Text,
    title: Option<Text>,
    align: String,
    /// SHA-1 → Wert
    values: HashMap<String, String>,
}

#[derive(Serialize)]
pub struct UiSectionView {
    plugin: String,
    id: String,
    label: Text,
    action: String,
}

#[derive(Serialize)]
pub struct UiCardView {
    plugin: String,
    id: String,
    label: Text,
    text: Option<Text>,
    /// Anklickbare Spiele: (SHA-1, Titel, Notiz des Plugins); nicht mehr vorhandene fallen weg.
    games: Vec<(String, String, String)>,
    /// Knöpfe: (Aktion, Beschriftung)
    actions: Vec<(String, Text)>,
}

#[derive(Serialize)]
pub struct UiStyleView {
    plugin: String,
    css: String,
    /// Einstellungen als (Schlüssel, Wert) für Merkmale und CSS-Variablen.
    settings: Vec<(String, String)>,
}

/// Alles, was eingeschaltete Plugins in der Oberfläche ergänzen.
#[derive(Serialize, Default)]
pub struct UiView {
    columns: Vec<UiColumnView>,
    sections: Vec<UiSectionView>,
    cards: Vec<UiCardView>,
    /// Aktionen mit Kontext `selection`: Knöpfe bei Spielen (Detailansicht, Markierte, Rechtsklick).
    game_actions: Vec<(String, String, Text)>,
    /// Aktionen mit Kontext `list`: Knöpfe an jeder Liste im Dialog „Listen verwalten“.
    list_actions: Vec<(String, String, Text)>,
    /// Aktionen mit Kontext `device`: Einträge im ⋯-Menü jeder Gerätezeile.
    device_actions: Vec<(String, String, Text)>,
}

fn ui_plugins(app: &AppHandle, state: &AppState) -> CmdResult<Vec<Installed>> {
    Ok(discover(app, state)
        .map_err(err)?
        .0
        .into_iter()
        .filter(|p| p.enabled)
        .collect())
}

/// Spalten, Abschnitte, Karten und Spiel-Aktionen der eingeschalteten Plugins.
#[tauri::command]
pub async fn plugin_ui(app: AppHandle) -> CmdResult<UiView> {
    tauri::async_runtime::spawn_blocking(move || {
        let state = app.state::<AppState>();
        let plugins = ui_plugins(&app, &state)?;
        let conn = db::open(&state.db_path).map_err(err)?;
        let mut v = UiView::default();
        for p in &plugins {
            let m = &p.manifest;
            for a in &m.actions {
                let target = match a.context.as_str() {
                    "selection" => &mut v.game_actions,
                    "list" => &mut v.list_actions,
                    "device" => &mut v.device_actions,
                    _ => continue,
                };
                target.push((m.id.clone(), a.id.clone(), a.label.clone()));
            }
            if !m.allows(permissions::UI_EXTEND) {
                continue;
            }
            for c in &m.ui.columns {
                v.columns.push(UiColumnView {
                    plugin: m.id.clone(),
                    id: c.id.clone(),
                    label: c.label.clone(),
                    title: c.title.clone(),
                    align: c.align.clone().unwrap_or_else(|| "left".into()),
                    values: plugin::ui::values(&conn, &m.id, &c.id).map_err(err)?,
                });
            }
            for s in &m.ui.sections {
                v.sections.push(UiSectionView {
                    plugin: m.id.clone(),
                    id: s.id.clone(),
                    label: s.label.clone(),
                    action: s.action.clone(),
                });
            }
            for c in &m.ui.cards {
                let card = plugin::ui::card(&conn, &m.id, &c.id).map_err(err)?;
                let mut games = Vec::new();
                for g in card.games {
                    if let Some(title) = plugin::ui::game_title(&conn, &g.sha1).map_err(err)? {
                        games.push((g.sha1, title, g.note));
                    }
                }
                v.cards.push(UiCardView {
                    plugin: m.id.clone(),
                    id: c.id.clone(),
                    label: c.label.clone(),
                    text: card.text,
                    games,
                    actions: c
                        .actions
                        .iter()
                        .filter_map(|id| {
                            m.actions
                                .iter()
                                .find(|a| &a.id == id)
                                .map(|a| (a.id.clone(), a.label.clone()))
                        })
                        .collect(),
                });
            }
        }
        Ok(v)
    })
    .await
    .map_err(err)?
}

/// Stylesheets der eingeschalteten Plugins (auch für die Plugin-Fenster).
#[tauri::command]
pub fn plugin_styles(app: AppHandle, state: State<AppState>) -> CmdResult<StylesView> {
    let mut styles = Vec::new();
    let mut errors = Vec::new();
    for p in ui_plugins(&app, &state)? {
        if !p.manifest.allows(permissions::UI_EXTEND) {
            continue;
        }
        match plugin::ui::style(&p) {
            Ok(Some(css)) => styles.push(UiStyleView {
                plugin: p.manifest.id.clone(),
                css,
                settings: plugin::ui::style_settings(&p),
            }),
            Ok(None) => {}
            Err(e) => errors.push((p.manifest.id.clone(), format!("{e:#}"))),
        }
    }
    Ok(StylesView { styles, errors })
}

#[derive(Serialize)]
pub struct StylesView {
    styles: Vec<UiStyleView>,
    /// Stylesheets, die sich nicht lesen ließen: (Plugin, Fehler)
    errors: Vec<(String, String)>,
}

#[derive(Serialize)]
pub struct QueryView {
    messages: Vec<Text>,
    table: Option<Table>,
}

/// Inhalt eines Abschnitts: ruft die Aktion des Plugins, nimmt nur Texte und Tabelle an
/// (kein Plan, kein Fenster). Offene Vorschauen bleiben unberührt.
#[tauri::command]
pub async fn plugin_query(
    app: AppHandle,
    id: String,
    action: String,
    context: Value,
) -> CmdResult<QueryView> {
    tauri::async_runtime::spawn_blocking(move || {
        let state = app.state::<AppState>();
        let inst = find(&app, &state, &id)?;
        if !inst.enabled {
            return Err(tr!(
                "Plugin „{id}“ ist ausgeschaltet",
                "Plugin '{id}' is switched off"
            ));
        }
        if !inst.manifest.ui.sections.iter().any(|s| s.action == action) {
            return Err(tr!("Unbekannte Aktion {action}", "Unknown action {action}"));
        }
        let conn = db::open(&state.db_path).map_err(err)?;
        let mut api = HostApi::new(&conn, &inst.manifest, &password_for);
        let mut session = Session::start(&inst, &options(&state), &mut api).map_err(err)?;
        let r = session.run(&action, context, &mut api);
        session.shutdown(&mut api);
        let r = r.map_err(err)?;
        if r.plan.is_some() || r.panel.is_some() {
            return Err(tr!(
                "Ein Abschnitt darf nur Text und Tabellen liefern",
                "A section may only return text and tables"
            ));
        }
        Ok(QueryView {
            messages: r.messages,
            table: r.table,
        })
    })
    .await
    .map_err(err)?
}
