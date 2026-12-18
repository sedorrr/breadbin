//! Pläne prüfen, ausführen, im Journal festhalten und zurückholen.
//!
//! Ein Plugin schlägt Dateioperationen vor; nur dieses Modul führt sie aus. Vor jedem Überschreiben
//! oder Löschen einer Gerätedatei wird sie in den Sicherungsordner geladen; scheitert das, unterbleibt
//! die Operation. Lokale Dateien werden nie überschrieben oder gelöscht (nur neue angelegt).

use super::api::clean_device_path;
use super::sdk::{Manifest, Op, OpKind, OpResult, Plan, Text, permissions as perm};
use crate::ftp::RemoteEntry;
use crate::launch::Device;
use crate::remote::Remote;
use crate::tr;
use anyhow::{Context, Result, anyhow, bail};
use rusqlite::{Connection, params};
use serde::Serialize;
use sha1::{Digest, Sha1};
use std::collections::{HashMap, HashSet, VecDeque};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Mutex, mpsc};

/// Größte Datei, die ein Plan überträgt.
const MAX_FILE: u64 = 64 * 1024 * 1024;
/// Höchstens so viele Geräte gleichzeitig je Lauf (je Gerät immer nur eine Verbindung: Der FTP-Server
/// des Ultimate arbeitet mehrere Verbindungen nur nacheinander ab und kommt ab vier durcheinander).
pub const MAX_PARALLEL: usize = 4;
/// Ab so vielen Löschungen fragt die Oberfläche eigens nach.
pub const DELETE_WARN: usize = 20;

/// Dateien auf einem Gerät (für Tests austauschbar).
pub trait Store {
    fn list(&mut self, path: &str) -> Result<Vec<RemoteEntry>>;
    fn retrieve(&mut self, path: &str, limit: u64) -> Result<Vec<u8>>;
    fn store(&mut self, path: &str, data: &[u8]) -> Result<()>;
    fn delete(&mut self, path: &str) -> Result<()>;
    fn mkdir(&mut self, path: &str) -> Result<()>;
}

impl Store for Remote {
    fn list(&mut self, path: &str) -> Result<Vec<RemoteEntry>> {
        Remote::list(self, path)
    }
    fn retrieve(&mut self, path: &str, limit: u64) -> Result<Vec<u8>> {
        Remote::retrieve(self, path, limit)
    }
    fn store(&mut self, path: &str, data: &[u8]) -> Result<()> {
        Remote::store(self, path, data)
    }
    fn delete(&mut self, path: &str) -> Result<()> {
        Remote::delete(self, path)
    }
    fn mkdir(&mut self, path: &str) -> Result<()> {
        Remote::mkdir(self, path)
    }
}

/// Liefert die Verbindung zu einem Gerät.
pub trait Stores {
    fn get(&mut self, device: i64) -> Result<&mut dyn Store>;
}

/// Echte Geräte, Verbindungen werden einmal je Lauf aufgebaut.
pub struct RemoteStores<'a> {
    pub devices: &'a [Device],
    pub password_for: &'a (dyn Fn(&str) -> String + Sync),
    open: HashMap<i64, Remote>,
}

impl<'a> RemoteStores<'a> {
    pub fn new(devices: &'a [Device], password_for: &'a (dyn Fn(&str) -> String + Sync)) -> Self {
        RemoteStores {
            devices,
            password_for,
            open: HashMap::new(),
        }
    }
}

impl Stores for RemoteStores<'_> {
    fn get(&mut self, device: i64) -> Result<&mut dyn Store> {
        if !self.open.contains_key(&device) {
            let d = self
                .devices
                .iter()
                .find(|d| d.id == device)
                .with_context(|| tr!("Gerät {device} unbekannt", "Unknown device {device}"))?;
            let r = crate::launch::connect(d, &(self.password_for)(&d.host))?;
            self.open.insert(device, r);
        }
        Ok(self.open.get_mut(&device).expect("eben eingefügt"))
    }
}

/// Mit oder ohne Vorschau.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Mode {
    /// Der Nutzer hat die Vorschau gesehen und angehakt.
    Interactive,
    /// Automatischer Lauf: nur angehakte Operationen, nie löschen.
    Unattended,
}

/// Abgelehnte Operation.
#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct Rejected {
    pub op_id: String,
    pub reason: String,
}

fn is_local_abs(p: &str) -> bool {
    let path = Path::new(p);
    path.is_absolute()
        && !path
            .components()
            .any(|c| matches!(c, std::path::Component::ParentDir))
}

/// Liegt `path` (bereinigt) in `root` (bereinigt) oder ist es selbst?
fn inside(path: &str, root: &str) -> bool {
    path == root || path.starts_with(&format!("{}/", root.trim_end_matches('/')))
}

/// Prüft einen Plan. Ungültige Operationen werden aus dem Plan entfernt und zurückgemeldet;
/// ein grundsätzlich ungültiger Plan (Wurzeln) ist ein Fehler.
pub fn validate(
    plan: &mut Plan,
    manifest: &Manifest,
    devices: &[Device],
    mode: Mode,
) -> Result<Vec<Rejected>> {
    // Wurzeln: Gerät + Ordner (mindestens Laufwerk und ein Ordner) oder lokaler Ordner.
    let mut dev_roots: Vec<(i64, String)> = Vec::new();
    let mut local_roots: Vec<PathBuf> = Vec::new();
    for r in &plan.roots {
        match (r.device, &r.path, &r.local) {
            (Some(d), Some(p), None) => {
                let dev = devices
                    .iter()
                    .find(|x| x.id == d)
                    .with_context(|| tr!("Gerät {d} unbekannt", "Unknown device {d}"))?;
                let p = clean_device_path(p).map_err(|e| anyhow!(e.message))?;
                if p.split('/').filter(|s| !s.is_empty()).count() < 2 {
                    bail!(tr!(
                        "Ziel {p} ist ein ganzes Laufwerk; bitte einen Ordner darin wählen",
                        "Target {p} is a whole drive; please choose a folder inside it"
                    ));
                }
                for l in dev.launch_dirs() {
                    let l = clean_device_path(&l).map_err(|e| anyhow!(e.message))?;
                    if inside(&p, &l) || inside(&l, &p) {
                        bail!(tr!(
                            "Ziel {p} überschneidet sich mit dem Startordner {l} von Breadbin",
                            "Target {p} overlaps Breadbin's launch folder {l}"
                        ));
                    }
                }
                dev_roots.push((d, p));
            }
            (None, None, Some(l)) if is_local_abs(l) => local_roots.push(PathBuf::from(l)),
            _ => bail!(tr!("Ungültige Wurzel im Plan", "Invalid root in plan")),
        }
    }
    let mut rejected = Vec::new();
    let mut ids = HashSet::new();
    plan.ops.retain(|op| {
        let r = check_op(op, manifest, &dev_roots, &local_roots, mode);
        let r = r.and_then(|()| {
            if ids.insert(op.id.clone()) {
                Ok(())
            } else {
                Err("id twice".into())
            }
        });
        match r {
            Ok(()) => true,
            Err(reason) => {
                rejected.push(Rejected {
                    op_id: op.id.clone(),
                    reason,
                });
                false
            }
        }
    });
    Ok(rejected)
}

fn check_op(
    op: &Op,
    manifest: &Manifest,
    dev_roots: &[(i64, String)],
    local_roots: &[PathBuf],
    mode: Mode,
) -> Result<(), String> {
    let device_dst = || -> Result<(), String> {
        let (Some(d), Some(p)) = (op.dst.device, &op.dst.path) else {
            return Err("destination must be a device path".into());
        };
        let p = clean_device_path(p).map_err(|e| e.message)?;
        if !dev_roots
            .iter()
            .any(|(rd, rp)| *rd == d && inside(&p, rp) && p != *rp)
        {
            return Err(format!("{p} is outside the plan's roots"));
        }
        Ok(())
    };
    let local_dst = || -> Result<(), String> {
        let Some(l) = &op.dst.local else {
            return Err("destination must be a local path".into());
        };
        if !is_local_abs(l) {
            return Err(format!("{l} must be an absolute path"));
        }
        if !local_roots
            .iter()
            .any(|r| Path::new(l).starts_with(r) && Path::new(l) != r)
        {
            return Err(format!("{l} is outside the plan's roots"));
        }
        Ok(())
    };
    let src_present = || -> Result<(), String> {
        match &op.src {
            Some(s) if s.local.as_deref().is_some_and(is_local_abs) || s.sha1.is_some() => Ok(()),
            _ => Err("source must be a local path or a sha1".into()),
        }
    };
    if op.op.changes_device() && !manifest.allows(perm::PLAN_DEVICE) {
        return Err("permission plan.device missing".into());
    }
    match op.op {
        OpKind::Upload | OpKind::Overwrite => {
            src_present()?;
            device_dst()
        }
        OpKind::Delete => {
            if mode == Mode::Unattended {
                return Err("no deletions in unattended runs".into());
            }
            device_dst()
        }
        OpKind::Mkdir => device_dst(),
        OpKind::CopyLocal | OpKind::Download => {
            if !manifest.allows(perm::PLAN_LOCAL) {
                return Err("permission plan.local missing".into());
            }
            match (&op.op, &op.src) {
                (OpKind::CopyLocal, Some(s)) if s.local.as_deref().is_some_and(is_local_abs) => {}
                (OpKind::Download, Some(s)) if s.device.is_some() && s.path.is_some() => {}
                _ => return Err("invalid source".into()),
            }
            local_dst()
        }
    }
}

/// Anzahl der angehakten Löschungen (Oberfläche fragt ab [`DELETE_WARN`] eigens nach).
pub fn deletions(plan: &Plan, selected: &HashSet<String>) -> usize {
    plan.ops
        .iter()
        .filter(|o| o.op == OpKind::Delete && selected.contains(&o.id))
        .count()
}

pub struct ExecOptions<'a> {
    pub plugin: String,
    /// Grundordner der Sicherungen; darin je Lauf ein Unterordner.
    pub backup_root: PathBuf,
    /// Nach dem Schreiben zusätzlich die Prüfsumme kontrollieren (Größe immer).
    pub verify_hash: bool,
    /// Versuche je Operation.
    pub attempts: u32,
    pub mode: Mode,
    pub job_id: Option<i64>,
    pub cancel: &'a AtomicBool,
    /// Inhalt zu einer Prüfsumme aus der Bibliothek.
    pub read_sha1: &'a dyn Fn(&str) -> Result<Vec<u8>>,
    /// Geräte, die gleichzeitig bedient werden (1 = alles nacheinander); siehe [`parallel_for`].
    pub parallel: usize,
    /// Öffnet für jedes weitere gleichzeitig bediente Gerät eigene Verbindungen.
    pub connect: Option<&'a (dyn Fn() -> Box<dyn Stores + Send + 'a> + Sync)>,
}

/// Gerät, das eine Operation anfasst (Ziel oder Quelle); `None` bei rein lokalen Operationen.
fn device_of(op: &Op) -> Option<i64> {
    op.dst.device.or(op.src.as_ref().and_then(|s| s.device))
}

/// Wie viele Geräte ein Plan gleichzeitig bedienen kann: eines je Thread, höchstens [`MAX_PARALLEL`].
pub fn parallel_for(plan: &Plan) -> usize {
    let ids: HashSet<i64> = plan.ops.iter().filter_map(device_of).collect();
    ids.len().clamp(1, MAX_PARALLEL)
}

/// Liest einen Inhalt der Bibliothek über seine SHA-1.
type ReadSha1<'b> = dyn Fn(&str) -> Result<Vec<u8>> + 'b;

/// Was eine Operation zum Ausführen braucht; ohne Datenbank, damit weitere Verbindungen in eigenen
/// Threads laufen können (die bekommen kein `read_sha1`).
struct OpCtx<'a> {
    verify_hash: bool,
    attempts: u32,
    cancel: &'a AtomicBool,
    read_sha1: Option<&'a ReadSha1<'a>>,
    run_backup: &'a Path,
    known_dirs: &'a Mutex<HashMap<i64, HashSet<String>>>,
}

/// Operation mit Wiederholungen ausführen.
fn run_attempts(op: &Op, stores: &mut dyn Stores, ctx: &OpCtx) -> Result<Done> {
    let mut last: Result<Done> = Err(anyhow!("not run"));
    for attempt in 0..ctx.attempts.max(1) {
        last = run_op(op, stores, ctx);
        if last.is_ok()
            || ctx.cancel.load(Ordering::Relaxed)
            || !retryable(&last)
            || attempt + 1 >= ctx.attempts
        {
            break;
        }
    }
    last
}

/// Ordner sicherstellen; schon bekannte überspringen (geteilt zwischen den Verbindungen).
fn ensure_dirs_shared(
    store: &mut dyn Store,
    device: i64,
    dir: &str,
    known: &Mutex<HashMap<i64, HashSet<String>>>,
) -> Result<()> {
    let mut set = known
        .lock()
        .unwrap()
        .get(&device)
        .cloned()
        .unwrap_or_default();
    let r = ensure_dirs_known(store, dir, &mut set);
    known.lock().unwrap().entry(device).or_default().extend(set);
    r
}

#[derive(Debug, Clone, Serialize, Default)]
pub struct RunReport {
    pub run_id: i64,
    pub results: Vec<OpResult>,
    pub ok: usize,
    pub failed: usize,
    pub skipped: usize,
    pub cancelled: bool,
}

/// Zeitstempel für Ordnernamen (Ortszeit).
fn stamp() -> String {
    chrono::Local::now().format("%Y-%m-%d_%H%M%S").to_string()
}

fn now_secs() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0)
}

fn parent_and_name(path: &str) -> (&str, &str) {
    match path.rsplit_once('/') {
        Some(("", n)) => ("/", n),
        Some((p, n)) => (p, n),
        None => ("/", path),
    }
}

/// Eintrag zu einem Gerätepfad (über das Listing des Elternordners).
fn stat(store: &mut dyn Store, path: &str) -> Result<Option<RemoteEntry>> {
    let (dir, name) = parent_and_name(path);
    match store.list(dir) {
        Ok(l) => Ok(l.into_iter().find(|e| e.name == name)),
        Err(e) => Err(e),
    }
}

/// Ordner Stufe für Stufe anlegen (die erste Stufe ist das Laufwerk und muss es geben).
fn ensure_dirs(store: &mut dyn Store, dir: &str) -> Result<()> {
    ensure_dirs_known(store, dir, &mut HashSet::new())
}

/// Wie [`ensure_dirs`], überspringt aber Ordner, die in diesem Lauf schon angelegt oder gefunden
/// wurden: Jeder FTP-Befehl kostet beim Ultimate ein bis drei Sekunden.
fn ensure_dirs_known(store: &mut dyn Store, dir: &str, known: &mut HashSet<String>) -> Result<()> {
    let mut path = String::new();
    for (i, part) in dir.split('/').filter(|p| !p.is_empty()).enumerate() {
        path.push('/');
        path.push_str(part);
        if i > 0 && !known.contains(&path) {
            store.mkdir(&path)?;
            known.insert(path.clone());
        }
    }
    Ok(())
}

fn read_local(p: &str) -> Result<Vec<u8>> {
    use std::io::Read;
    let mut data = Vec::new();
    std::fs::File::open(p)
        .with_context(|| tr!("Datei fehlt: {p}", "File missing: {p}"))?
        .take(MAX_FILE + 1)
        .read_to_end(&mut data)?;
    if data.len() as u64 > MAX_FILE {
        bail!(tr!("Datei zu groß: {p}", "File too large: {p}"));
    }
    Ok(data)
}

struct Done {
    existed: bool,
    backup: String,
    size: u64,
    modify: i64,
    /// SHA-1 des geschriebenen Inhalts (für „Zurückholen“: nur unveränderte Dateien anfassen).
    sha1: String,
}

/// Führt die angehakten Operationen eines geprüften Plans aus und schreibt das Journal.
pub fn execute(
    conn: &Connection,
    plan: &Plan,
    selected: &HashSet<String>,
    stores: &mut dyn Stores,
    opts: &ExecOptions,
    progress: &mut dyn FnMut(usize, usize, &str),
) -> Result<RunReport> {
    let run_backup = opts
        .backup_root
        .join(format!("{}-{}", stamp(), opts.plugin));
    conn.execute(
        "INSERT INTO plan_runs(plugin, title, at, unattended, job_id, backup_dir, plan) VALUES(?,?,?,?,?,?,?)",
        params![
            opts.plugin,
            serde_json::to_string(&plan.title)?,
            now_secs(),
            opts.mode == Mode::Unattended,
            opts.job_id,
            run_backup.to_string_lossy(),
            serde_json::to_string(plan)?
        ],
    )?;
    let run_id = conn.last_insert_rowid();
    let mut report = RunReport {
        run_id,
        ..Default::default()
    };
    let todo: Vec<&Op> = plan
        .ops
        .iter()
        .filter(|o| selected.contains(&o.id))
        .collect();
    let total = todo.len();
    for op in &plan.ops {
        if !selected.contains(&op.id) {
            record(conn, run_id, op, None, &Ok(()), true)?;
            report.results.push(OpResult {
                op_id: op.id.clone(),
                skipped: true,
                ..Default::default()
            });
            report.skipped += 1;
        }
    }
    // Je Gerät eine Gruppe, die immer nur ein Thread abarbeitet (eine Verbindung je Gerät).
    // Operationen mit Quelle aus der Bibliothek brauchen die Datenbank: nur im Hauptthread.
    let mut main_q: VecDeque<&Op> = VecDeque::new();
    let mut groups: Vec<(Option<i64>, VecDeque<&Op>)> = Vec::new();
    for op in todo.iter().copied() {
        if op.src.as_ref().is_some_and(|s| s.sha1.is_some()) {
            main_q.push_back(op);
            continue;
        }
        let dev = device_of(op);
        match groups.iter_mut().find(|(d, _)| *d == dev) {
            Some((_, g)) => g.push_back(op),
            None => groups.push((dev, VecDeque::from([op]))),
        }
    }
    // Geräte, deren Operationen der Hauptthread ohnehin hat, behält er (keine zweite Verbindung).
    let main_devs: HashSet<Option<i64>> = main_q.iter().map(|o| device_of(o)).collect();
    let (mine, others): (Vec<_>, Vec<_>) =
        groups.into_iter().partition(|(d, _)| main_devs.contains(d));
    for (_, g) in mine {
        main_q.extend(g);
    }
    let queue = Mutex::new(VecDeque::from(others));
    let known = Mutex::new(HashMap::<i64, HashSet<String>>::new());
    let workers = match opts.connect {
        Some(_) => opts.parallel.clamp(1, MAX_PARALLEL) - 1,
        None => 0,
    }
    .min(
        queue
            .lock()
            .unwrap()
            .len()
            .saturating_sub(usize::from(main_q.is_empty())),
    );
    let mut done = 0usize;
    progress(0, total, "");
    std::thread::scope(|scope| -> Result<()> {
        let (tx, rx) = mpsc::channel::<(&Op, Result<Done>)>();
        for _ in 0..workers {
            let tx = tx.clone();
            let (queue, known) = (&queue, &known);
            let connect = opts.connect.expect("geprüft");
            let (cancel, verify_hash, attempts) = (opts.cancel, opts.verify_hash, opts.attempts);
            let run_backup = run_backup.as_path();
            scope.spawn(move || {
                let mut stores = connect();
                let ctx = OpCtx {
                    verify_hash,
                    attempts,
                    cancel,
                    read_sha1: None,
                    run_backup,
                    known_dirs: known,
                };
                'groups: while let Some((_, group)) = queue.lock().unwrap().pop_front() {
                    for op in group {
                        if cancel.load(Ordering::Relaxed) {
                            break 'groups;
                        }
                        let r = run_attempts(op, stores.as_mut(), &ctx);
                        if tx.send((op, r)).is_err() {
                            break 'groups;
                        }
                    }
                }
            });
        }
        drop(tx);
        let ctx = OpCtx {
            verify_hash: opts.verify_hash,
            attempts: opts.attempts,
            cancel: opts.cancel,
            read_sha1: Some(opts.read_sha1),
            run_backup: &run_backup,
            known_dirs: &known,
        };
        let mut finish = |op: &Op, last: Result<Done>| -> Result<()> {
            done += 1;
            let label = op
                .dst
                .path
                .as_deref()
                .or(op.dst.local.as_deref())
                .unwrap_or("");
            progress(done, total, label);
            let r = last.as_ref().map(|_| ()).map_err(|e| format!("{e:#}"));
            record(conn, run_id, op, last.as_ref().ok(), &r, false)?;
            match last {
                Ok(d) => {
                    report.ok += 1;
                    report.results.push(OpResult {
                        op_id: op.id.clone(),
                        ok: true,
                        dst_size: d.size,
                        dst_modify: d.modify,
                        ..Default::default()
                    });
                }
                Err(e) => {
                    report.failed += 1;
                    report.results.push(OpResult {
                        op_id: op.id.clone(),
                        error: Some(format!("{e:#}")),
                        ..Default::default()
                    });
                }
            }
            Ok(())
        };
        loop {
            while let Ok((op, r)) = rx.try_recv() {
                finish(op, r)?;
            }
            if opts.cancel.load(Ordering::Relaxed) {
                break;
            }
            if main_q.is_empty()
                && let Some((_, g)) = queue.lock().unwrap().pop_front()
            {
                main_q = g;
            }
            let Some(op) = main_q.pop_front() else { break };
            let r = run_attempts(op, stores, &ctx);
            finish(op, r)?;
        }
        // Auf die übrigen Verbindungen warten.
        for (op, r) in rx {
            finish(op, r)?;
        }
        Ok(())
    })?;
    if opts.cancel.load(Ordering::Relaxed) && done < total {
        report.cancelled = true;
    }
    progress(done, total, "");
    Ok(report)
}

/// Lohnt ein neuer Versuch? Nicht bei Fehlern, die sich nicht von selbst geben.
fn retryable(r: &Result<Done>) -> bool {
    match r {
        Ok(_) => false,
        Err(e) => {
            let m = format!("{e:#}").to_lowercase();
            !(m.contains("fehlt")
                || m.contains("missing")
                || m.contains("zu groß")
                || m.contains("too large")
                || m.contains("existiert")
                || m.contains("exists")
                || m.contains("leer")
                || m.contains("empty")
                || m.contains("sicherung")
                || m.contains("backup"))
        }
    }
}

fn record(
    conn: &Connection,
    run_id: i64,
    op: &Op,
    done: Option<&Done>,
    r: &Result<(), String>,
    skipped: bool,
) -> Result<()> {
    let path = op
        .dst
        .path
        .clone()
        .or(op.dst.local.clone())
        .unwrap_or_default();
    conn.execute(
        "INSERT INTO plan_ops(run_id, op_id, op, device, path, ok, skipped, error, existed, backup, dst_size, dst_modify, dst_sha1)
         VALUES(?,?,?,?,?,?,?,?,?,?,?,?,?)",
        params![
            run_id,
            op.id,
            serde_json::to_value(op.op)?.as_str().unwrap_or(""),
            op.dst.device,
            path,
            r.is_ok() && !skipped,
            skipped,
            r.as_ref().err(),
            done.is_some_and(|d| d.existed),
            done.map(|d| d.backup.clone()).unwrap_or_default(),
            done.map(|d| d.size as i64).unwrap_or(0),
            done.map(|d| d.modify).unwrap_or(0),
            done.map(|d| d.sha1.clone()).unwrap_or_default(),
        ],
    )?;
    Ok(())
}

fn source_bytes(op: &Op, ctx: &OpCtx) -> Result<Vec<u8>> {
    let src = op.src.as_ref().context("source missing")?;
    if let Some(l) = &src.local {
        read_local(l)
    } else if let Some(s) = &src.sha1 {
        (ctx.read_sha1.context("read_sha1 missing")?)(s)
    } else {
        bail!("source missing")
    }
}

fn backup_path(run_backup: &Path, device: i64, path: &str) -> PathBuf {
    let mut p = run_backup.join(format!("device-{device}"));
    for part in path.split('/').filter(|s| !s.is_empty()) {
        p.push(part);
    }
    p
}

/// Gerätedatei vor einer Änderung lokal sichern.
fn backup(store: &mut dyn Store, run_backup: &Path, device: i64, path: &str) -> Result<String> {
    let data = store.retrieve(path, MAX_FILE).with_context(|| {
        tr!(
            "Sicherung von {path} gescheitert",
            "Backup of {path} failed"
        )
    })?;
    let target = backup_path(run_backup, device, path);
    if let Some(dir) = target.parent() {
        std::fs::create_dir_all(dir)?;
    }
    std::fs::write(&target, data).with_context(|| {
        tr!(
            "Sicherung von {path} gescheitert",
            "Backup of {path} failed"
        )
    })?;
    Ok(target.to_string_lossy().into_owned())
}

fn run_op(op: &Op, stores: &mut dyn Stores, ctx: &OpCtx) -> Result<Done> {
    let run_backup = ctx.run_backup;
    match op.op {
        OpKind::Upload | OpKind::Overwrite => {
            let data = source_bytes(op, ctx)?;
            if data.is_empty() {
                bail!(tr!(
                    "Leere Datei übersprungen (Geräte speichern keine 0-Byte-Dateien)",
                    "Empty file skipped (devices cannot store 0-byte files)"
                ));
            }
            let device = op.dst.device.expect("geprüft");
            let path = clean_device_path(op.dst.path.as_deref().unwrap_or(""))
                .map_err(|e| anyhow!(e.message))?;
            let store = stores.get(device)?;
            let (dir, _) = parent_and_name(&path);
            ensure_dirs_shared(store, device, dir, ctx.known_dirs)?;
            let before = stat(store, &path)?;
            let backup = match &before {
                Some(e) if !e.is_dir => backup(store, run_backup, device, &path)?,
                Some(_) => bail!(tr!("{path} ist ein Ordner", "{path} is a folder")),
                None => String::new(),
            };
            store.store(&path, &data)?;
            let after = stat(store, &path)?.with_context(|| {
                tr!(
                    "{path} fehlt nach dem Schreiben",
                    "{path} not found after writing"
                )
            })?;
            if after.size != data.len() as u64 {
                bail!(tr!(
                    "{path}: {} Byte auf dem Gerät statt {}",
                    "{path}: {} bytes on the device instead of {}",
                    after.size,
                    data.len()
                ));
            }
            if ctx.verify_hash {
                let back = store.retrieve(&path, MAX_FILE)?;
                if Sha1::digest(&back) != Sha1::digest(&data) {
                    bail!(tr!("{path}: Inhalt weicht ab", "{path}: content differs"));
                }
            }
            Ok(Done {
                existed: before.is_some(),
                backup,
                size: after.size,
                modify: after.modify,
                sha1: hex::encode(Sha1::digest(&data)),
            })
        }
        OpKind::Delete => {
            let device = op.dst.device.expect("geprüft");
            let path = clean_device_path(op.dst.path.as_deref().unwrap_or(""))
                .map_err(|e| anyhow!(e.message))?;
            let store = stores.get(device)?;
            match stat(store, &path)? {
                None => Ok(Done {
                    existed: false,
                    backup: String::new(),
                    size: 0,
                    modify: 0,
                    sha1: String::new(),
                }),
                Some(e) if e.is_dir => bail!(tr!(
                    "{path} ist ein Ordner; Ordner werden nicht gelöscht",
                    "{path} is a folder; folders are not deleted"
                )),
                Some(_) => {
                    let backup = backup(store, run_backup, device, &path)?;
                    store.delete(&path)?;
                    Ok(Done {
                        existed: true,
                        backup,
                        size: 0,
                        modify: 0,
                        sha1: String::new(),
                    })
                }
            }
        }
        OpKind::Mkdir => {
            let device = op.dst.device.expect("geprüft");
            let path = clean_device_path(op.dst.path.as_deref().unwrap_or(""))
                .map_err(|e| anyhow!(e.message))?;
            let store = stores.get(device)?;
            let existed = stat(store, &path)?.is_some();
            ensure_dirs_shared(store, device, &path, ctx.known_dirs)?;
            Ok(Done {
                existed,
                backup: String::new(),
                size: 0,
                modify: 0,
                sha1: String::new(),
            })
        }
        OpKind::CopyLocal | OpKind::Download => {
            let dst = PathBuf::from(op.dst.local.as_deref().expect("geprüft"));
            if dst.exists() {
                bail!(tr!(
                    "{} existiert schon; lokale Dateien werden nicht überschrieben",
                    "{} already exists; local files are never overwritten",
                    dst.display()
                ));
            }
            let src = op.src.as_ref().expect("geprüft");
            let data = if op.op == OpKind::CopyLocal {
                read_local(src.local.as_deref().unwrap_or(""))?
            } else {
                let path = clean_device_path(src.path.as_deref().unwrap_or(""))
                    .map_err(|e| anyhow!(e.message))?;
                stores
                    .get(src.device.unwrap_or(0))?
                    .retrieve(&path, MAX_FILE)?
            };
            if let Some(dir) = dst.parent() {
                std::fs::create_dir_all(dir)?;
            }
            // create_new: auch zwischen Prüfung und Schreiben entstandene Dateien bleiben unberührt.
            use std::io::Write;
            std::fs::OpenOptions::new()
                .write(true)
                .create_new(true)
                .open(&dst)
                .and_then(|mut f| f.write_all(&data))
                .with_context(|| dst.display().to_string())?;
            Ok(Done {
                existed: false,
                backup: String::new(),
                size: data.len() as u64,
                modify: 0,
                sha1: hex::encode(Sha1::digest(&data)),
            })
        }
    }
}

/// Ergebnisse eines früheren Laufs (für `journal.results`), nur für dasselbe Plugin.
pub fn results(conn: &Connection, plugin: &str, run_id: i64) -> Result<Vec<OpResult>> {
    let mut st = conn.prepare(
        "SELECT o.op_id, o.ok, o.skipped, o.error, o.dst_size, o.dst_modify FROM plan_ops o
         JOIN plan_runs r ON r.id = o.run_id WHERE o.run_id = ? AND r.plugin = ? ORDER BY o.rowid",
    )?;
    let rows = st.query_map(params![run_id, plugin], |r| {
        Ok(OpResult {
            op_id: r.get(0)?,
            ok: r.get(1)?,
            skipped: r.get(2)?,
            error: r.get(3)?,
            dst_size: r.get::<_, i64>(4)? as u64,
            dst_modify: r.get(5)?,
        })
    })?;
    Ok(rows.collect::<rusqlite::Result<_>>()?)
}

#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct RunSummary {
    pub id: i64,
    pub plugin: String,
    /// Titel in beiden Sprachen.
    pub title: Text,
    pub at: i64,
    pub unattended: bool,
    pub job_id: Option<i64>,
    pub ok: i64,
    pub failed: i64,
    pub skipped: i64,
    pub restored: bool,
}

/// Verlauf der Läufe, neueste zuerst.
pub fn runs(conn: &Connection, limit: usize) -> Result<Vec<RunSummary>> {
    let mut st = conn.prepare(
        "SELECT r.id, r.plugin, r.title, r.at, r.unattended, r.job_id, r.restored,
                (SELECT COUNT(*) FROM plan_ops o WHERE o.run_id = r.id AND o.ok = 1),
                (SELECT COUNT(*) FROM plan_ops o WHERE o.run_id = r.id AND o.ok = 0 AND o.skipped = 0),
                (SELECT COUNT(*) FROM plan_ops o WHERE o.run_id = r.id AND o.skipped = 1)
         FROM plan_runs r ORDER BY r.id DESC LIMIT ?",
    )?;
    let rows = st.query_map([limit as i64], |r| {
        Ok(RunSummary {
            id: r.get(0)?,
            plugin: r.get(1)?,
            title: {
                let raw: String = r.get(2)?;
                serde_json::from_str(&raw).unwrap_or(Text {
                    de: raw.clone(),
                    en: raw,
                })
            },
            at: r.get(3)?,
            unattended: r.get(4)?,
            job_id: r.get(5)?,
            restored: r.get(6)?,
            ok: r.get(7)?,
            failed: r.get(8)?,
            skipped: r.get(9)?,
        })
    })?;
    Ok(rows.collect::<rusqlite::Result<_>>()?)
}

/// Läufe löschen, die älter als `days` Tage sind (0 = alles behalten); Sicherungsordner ebenso.
pub fn prune(conn: &Connection, days: u32) -> Result<usize> {
    if days == 0 {
        return Ok(0);
    }
    let limit = now_secs() - i64::from(days) * 86_400;
    let dirs: Vec<String> = conn
        .prepare("SELECT backup_dir FROM plan_runs WHERE at < ?")?
        .query_map([limit], |r| r.get(0))?
        .collect::<rusqlite::Result<_>>()?;
    for d in &dirs {
        if !d.is_empty() {
            let _ = std::fs::remove_dir_all(d);
        }
    }
    Ok(conn.execute("DELETE FROM plan_runs WHERE at < ?", [limit])?)
}

/// Was „Zurückholen“ täte.
#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct RestoreStep {
    pub op_id: String,
    pub device: Option<i64>,
    pub path: String,
    /// restore_backup | delete_new | delete_local_new
    pub action: String,
    pub backup: String,
    /// Operation des Laufs (upload, overwrite, delete …).
    pub op: String,
    /// SHA-1 dessen, was der Lauf geschrieben hat; leer bei Löschungen.
    pub sha1: String,
}

pub fn restore_preview(conn: &Connection, run_id: i64) -> Result<Vec<RestoreStep>> {
    let mut st = conn.prepare(
        "SELECT op_id, op, device, path, existed, backup, dst_sha1 FROM plan_ops
         WHERE run_id = ? AND ok = 1 ORDER BY rowid DESC",
    )?;
    let rows = st.query_map([run_id], |r| {
        Ok((
            r.get::<_, String>(0)?,
            r.get::<_, String>(1)?,
            r.get::<_, Option<i64>>(2)?,
            r.get::<_, String>(3)?,
            r.get::<_, bool>(4)?,
            r.get::<_, String>(5)?,
            r.get::<_, String>(6)?,
        ))
    })?;
    let mut out = Vec::new();
    for row in rows {
        let (op_id, op, device, path, existed, backup, sha1) = row?;
        let action = match (op.as_str(), existed, backup.is_empty()) {
            (_, _, false) => "restore_backup",
            ("upload" | "overwrite", false, true) => "delete_new",
            ("copy_local" | "download", _, _) => "delete_local_new",
            _ => continue,
        };
        out.push(RestoreStep {
            op_id,
            device,
            path,
            action: action.into(),
            backup,
            op,
            sha1,
        });
    }
    Ok(out)
}

/// Ist das Ziel noch so, wie der Lauf es hinterlassen hat? Sonst fasst „Zurückholen“ es nicht an –
/// etwa ein inzwischen auf dem Gerät gespeicherter Spielstand oder eine neu angelegte Datei.
fn unchanged_since(step: &RestoreStep, stores: &mut dyn Stores) -> Result<bool> {
    let current: Option<Vec<u8>> = match step.action.as_str() {
        "delete_local_new" => match std::fs::read(&step.path) {
            Ok(d) => Some(d),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => None,
            Err(e) => return Err(e.into()),
        },
        _ => {
            let store = stores.get(step.device.context("device")?)?;
            match stat(store, &step.path)? {
                None => None,
                Some(e) if e.is_dir => return Ok(false),
                Some(_) => Some(store.retrieve(&step.path, MAX_FILE)?),
            }
        }
    };
    Ok(match (step.op.as_str(), current) {
        // Gelöscht: die Datei darf nicht wieder aufgetaucht sein.
        ("delete", cur) => cur.is_none(),
        // Geschrieben, aber schon wieder weg: nichts zu verlieren.
        (_, None) => true,
        (_, Some(d)) => step.sha1.is_empty() || hex::encode(Sha1::digest(&d)) == step.sha1,
    })
}

/// Lauf zurückholen: Sicherungen zurückschreiben, neu angelegte Dateien entfernen.
pub fn restore(
    conn: &Connection,
    run_id: i64,
    stores: &mut dyn Stores,
) -> Result<Vec<(RestoreStep, Option<String>)>> {
    let restored: bool = conn.query_row(
        "SELECT restored FROM plan_runs WHERE id = ?",
        [run_id],
        |r| r.get(0),
    )?;
    if restored {
        bail!(tr!(
            "Dieser Lauf wurde schon zurückgeholt",
            "This run was already restored"
        ));
    }
    let mut out = Vec::new();
    for step in restore_preview(conn, run_id)? {
        let r: Result<()> = (|| {
            if !unchanged_since(&step, stores)? {
                bail!(tr!(
                    "{} wurde seit dem Lauf verändert und bleibt, wie es ist",
                    "{} was changed since the run and is left as it is",
                    step.path
                ));
            }
            match step.action.as_str() {
                "restore_backup" => {
                    let data = std::fs::read(&step.backup)?;
                    let store = stores.get(step.device.context("device")?)?;
                    let (dir, _) = parent_and_name(&step.path);
                    ensure_dirs(store, dir)?;
                    store.store(&step.path, &data)
                }
                "delete_new" => {
                    let store = stores.get(step.device.context("device")?)?;
                    match stat(store, &step.path)? {
                        Some(_) => store.delete(&step.path),
                        None => Ok(()),
                    }
                }
                "delete_local_new" => match std::fs::remove_file(&step.path) {
                    Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err(e.into()),
                    _ => Ok(()),
                },
                _ => Ok(()),
            }
        })();
        out.push((step, r.err().map(|e| format!("{e:#}"))));
    }
    conn.execute("UPDATE plan_runs SET restored = 1 WHERE id = ?", [run_id])?;
    Ok(out)
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::plugin::sdk::Loc;

    /// Gerät im Speicher.
    #[derive(Default)]
    pub struct MemStore {
        pub files: HashMap<String, Vec<u8>>,
        pub dirs: HashSet<String>,
        /// So oft scheitert das nächste Schreiben.
        pub fail_store: u32,
    }

    impl MemStore {
        pub fn with_drive(drive: &str) -> MemStore {
            let mut m = MemStore::default();
            m.dirs.insert(drive.into());
            m
        }
    }

    impl Store for MemStore {
        fn list(&mut self, path: &str) -> Result<Vec<RemoteEntry>> {
            if path != "/" && !self.dirs.contains(path) {
                bail!("451 no such dir {path}");
            }
            let pre = if path == "/" {
                "/".to_string()
            } else {
                format!("{path}/")
            };
            let mut out = Vec::new();
            for (p, d) in &self.files {
                if let Some(n) = p.strip_prefix(&pre).filter(|n| !n.contains('/')) {
                    out.push(RemoteEntry {
                        name: n.into(),
                        is_dir: false,
                        size: d.len() as u64,
                        modify: 20261209120000,
                    });
                }
            }
            for p in &self.dirs {
                if let Some(n) = p
                    .strip_prefix(&pre)
                    .filter(|n| !n.contains('/') && !n.is_empty())
                {
                    out.push(RemoteEntry {
                        name: n.into(),
                        is_dir: true,
                        size: 0,
                        modify: 0,
                    });
                }
            }
            Ok(out)
        }
        fn retrieve(&mut self, path: &str, _: u64) -> Result<Vec<u8>> {
            self.files
                .get(path)
                .cloned()
                .with_context(|| format!("550 {path}"))
        }
        fn store(&mut self, path: &str, data: &[u8]) -> Result<()> {
            if self.fail_store > 0 {
                self.fail_store -= 1;
                bail!("timeout");
            }
            let (dir, _) = parent_and_name(path);
            if dir != "/" && !self.dirs.contains(dir) {
                bail!("451 no dir {dir}");
            }
            self.files.insert(path.into(), data.to_vec());
            Ok(())
        }
        fn delete(&mut self, path: &str) -> Result<()> {
            self.files
                .remove(path)
                .map(|_| ())
                .with_context(|| format!("550 {path}"))
        }
        fn mkdir(&mut self, path: &str) -> Result<()> {
            self.dirs.insert(path.into());
            Ok(())
        }
    }

    pub struct MemStores(pub HashMap<i64, MemStore>);
    impl Stores for MemStores {
        fn get(&mut self, device: i64) -> Result<&mut dyn Store> {
            Ok(self.0.get_mut(&device).context("no device")? as &mut dyn Store)
        }
    }

    pub fn device(id: i64) -> Device {
        Device {
            id,
            name: "Elite".into(),
            host: format!("192.0.2.{id}"),
            product: String::new(),
            upload_dir: "USB0/Breadbin".into(),
            wifi_mac: String::new(),
            kind: "ultimate".into(),
            unique_id: String::new(),
            mac: String::new(),
        }
    }

    pub fn manifest(perms: &str) -> Manifest {
        Manifest::parse(&format!(
            r#"{{"protocol":1,"id":"t","version":"1","name":"T","run":{{"linux":"p","macos":"p","windows":"p"}},"permissions":[{perms}]}}"#
        ))
        .unwrap()
    }

    fn op(id: &str, kind: OpKind, src: Option<Loc>, dst: Loc) -> Op {
        Op {
            id: id.into(),
            op: kind,
            src,
            dst,
            size: 0,
            reason: "new".into(),
            text: None,
            checked: true,
        }
    }

    fn plan(ops: Vec<Op>) -> Plan {
        Plan {
            title: Text::new("Test", "Test"),
            view: "list".into(),
            roots: vec![Loc::device(1, "/USB0/Spiele")],
            ops,
            notes: vec![],
            row_actions: vec![],
        }
    }

    #[test]
    fn pruefen() {
        let m = manifest(r#""plan.device""#);
        let devs = [device(1)];
        // Auf jedem System absolut („/tmp/…“ ist unter Windows relativ und würde abgelehnt).
        let abs = std::env::temp_dir().join("a.prg");
        let mut p = plan(vec![
            op(
                "1",
                OpKind::Upload,
                Some(Loc::local(&abs.to_string_lossy())),
                Loc::device(1, "/USB0/Spiele/a.prg"),
            ),
            op(
                "2",
                OpKind::Upload,
                Some(Loc::local("/tmp/a.prg")),
                Loc::device(1, "/USB0/Anders/a.prg"),
            ),
            op(
                "3",
                OpKind::Upload,
                Some(Loc::local("relativ.prg")),
                Loc::device(1, "/USB0/Spiele/b.prg"),
            ),
            op(
                "4",
                OpKind::Delete,
                None,
                Loc::device(1, "/USB0/Spiele/alt.prg"),
            ),
            op(
                "5",
                OpKind::Upload,
                Some(Loc::sha1("ab")),
                Loc::device(1, "/USB0/Spiele/../x"),
            ),
            op(
                "6",
                OpKind::CopyLocal,
                Some(Loc::local("/tmp/a")),
                Loc::local("/tmp/b"),
            ),
            op("1", OpKind::Mkdir, None, Loc::device(1, "/USB0/Spiele/neu")),
            op("8", OpKind::Delete, None, Loc::device(2, "/USB0/Spiele/x")),
        ]);
        let rej = validate(&mut p, &m, &devs, Mode::Interactive).unwrap();
        assert_eq!(
            p.ops.iter().map(|o| o.id.as_str()).collect::<Vec<_>>(),
            ["1", "4"]
        );
        assert_eq!(rej.len(), 6, "{rej:?}");

        // Unbeaufsichtigt: keine Löschung.
        let mut p2 = plan(vec![op(
            "4",
            OpKind::Delete,
            None,
            Loc::device(1, "/USB0/Spiele/alt.prg"),
        )]);
        let rej = validate(&mut p2, &m, &devs, Mode::Unattended).unwrap();
        assert!(p2.ops.is_empty() && rej.len() == 1);

        // Ohne Recht: nichts.
        let mut p3 = plan(vec![op(
            "1",
            OpKind::Mkdir,
            None,
            Loc::device(1, "/USB0/Spiele/x"),
        )]);
        validate(&mut p3, &manifest(""), &devs, Mode::Interactive).unwrap();
        assert!(p3.ops.is_empty());

        // Wurzeln: ganzes Laufwerk, Startordner.
        for root in ["/USB0", "/USB0/Breadbin", "/USB0/Breadbin/x", "/"] {
            let mut p = plan(vec![]);
            p.roots = vec![Loc::device(1, root)];
            assert!(
                validate(&mut p, &m, &devs, Mode::Interactive).is_err(),
                "{root}"
            );
        }
    }

    /// Gerät im Speicher, das notiert, aus welchen Threads geschrieben wird.
    #[derive(Clone)]
    struct Shared(
        std::sync::Arc<Mutex<MemStore>>,
        std::sync::Arc<Mutex<HashSet<std::thread::ThreadId>>>,
    );
    impl Shared {
        fn new() -> Shared {
            Shared(
                std::sync::Arc::new(Mutex::new(MemStore::with_drive("/USB0"))),
                std::sync::Arc::default(),
            )
        }
    }
    impl Store for Shared {
        fn list(&mut self, path: &str) -> Result<Vec<RemoteEntry>> {
            self.0.lock().unwrap().list(path)
        }
        fn retrieve(&mut self, path: &str, limit: u64) -> Result<Vec<u8>> {
            self.0.lock().unwrap().retrieve(path, limit)
        }
        fn store(&mut self, path: &str, data: &[u8]) -> Result<()> {
            self.1.lock().unwrap().insert(std::thread::current().id());
            std::thread::sleep(std::time::Duration::from_millis(5));
            self.0.lock().unwrap().store(path, data)
        }
        fn delete(&mut self, path: &str) -> Result<()> {
            self.0.lock().unwrap().delete(path)
        }
        fn mkdir(&mut self, path: &str) -> Result<()> {
            self.0.lock().unwrap().mkdir(path)
        }
    }
    struct SharedStores(HashMap<i64, Shared>);
    impl Stores for SharedStores {
        fn get(&mut self, device: i64) -> Result<&mut dyn Store> {
            Ok(self.0.get_mut(&device).context("no device")? as &mut dyn Store)
        }
    }

    #[test]
    fn mehrere_geraete_gleichzeitig() {
        let conn = crate::db::open_in_memory().unwrap();
        let tmp = tempfile::tempdir().unwrap();
        let mut ops = Vec::new();
        for i in 0..30 {
            let f = tmp.path().join(format!("{i}.prg"));
            std::fs::write(&f, format!("DATEI-{i}")).unwrap();
            let dev = 1 + (i % 3);
            ops.push(op(
                &i.to_string(),
                OpKind::Upload,
                Some(Loc::local(&f.to_string_lossy())),
                Loc::device(dev, &format!("/USB0/Spiele/Neu/{i}.prg")),
            ));
        }
        // Quelle aus der Bibliothek: nur der Hauptthread darf sie lesen.
        ops.push(op(
            "bib",
            OpKind::Upload,
            Some(Loc::sha1("abc")),
            Loc::device(1, "/USB0/Spiele/bib.prg"),
        ));
        let mut p = plan(ops);
        p.roots = (1..=3).map(|d| Loc::device(d, "/USB0/Spiele")).collect();
        let devs: HashMap<i64, Shared> = (1..=3).map(|d| (d, Shared::new())).collect();
        let mut main = SharedStores(devs.clone());
        let connects = std::sync::atomic::AtomicUsize::new(0);
        let connect = || -> Box<dyn Stores + Send> {
            connects.fetch_add(1, Ordering::Relaxed);
            Box::new(SharedStores(devs.clone()))
        };
        let cancel = AtomicBool::new(false);
        let read = |s: &str| -> Result<Vec<u8>> { Ok(format!("BIB-{s}").into_bytes()) };
        let opts = ExecOptions {
            plugin: "t".into(),
            backup_root: tmp.path().join("sich"),
            verify_hash: true,
            attempts: 2,
            mode: Mode::Interactive,
            job_id: None,
            cancel: &cancel,
            read_sha1: &read,
            parallel: parallel_for(&p),
            connect: Some(&connect),
        };
        assert_eq!(opts.parallel, 3);
        let selected: HashSet<String> = p.ops.iter().map(|o| o.id.clone()).collect();
        let mut last = (0, 0);
        let rep = execute(&conn, &p, &selected, &mut main, &opts, &mut |d, t, _| {
            last = (d, t)
        })
        .unwrap();
        assert_eq!((rep.ok, rep.failed), (31, 0), "{:?}", rep.results);
        assert_eq!(last, (31, 31));
        assert_eq!(
            connects.load(Ordering::Relaxed),
            2,
            "zwei weitere Geräte gleichzeitig"
        );
        let mut threads = HashSet::new();
        for (d, s) in &devs {
            let t = s.1.lock().unwrap();
            assert_eq!(t.len(), 1, "Gerät {d}: genau eine Verbindung");
            threads.extend(t.iter().copied());
        }
        // Mindestens zwei Threads; ein schneller Thread darf nach seinem Gerät das nächste übernehmen.
        assert!(threads.len() >= 2, "{threads:?}");
        for i in 0..30 {
            let m = devs[&(1 + (i % 3))].0.lock().unwrap();
            assert_eq!(
                m.files[&format!("/USB0/Spiele/Neu/{i}.prg")],
                format!("DATEI-{i}").as_bytes()
            );
        }
        assert_eq!(
            devs[&1].0.lock().unwrap().files["/USB0/Spiele/bib.prg"],
            b"BIB-abc"
        );
        assert_eq!(results(&conn, "t", rep.run_id).unwrap().len(), 31);

        // Ein Gerät: alles nacheinander in einer Verbindung.
        let one = plan(vec![op(
            "x",
            OpKind::Mkdir,
            None,
            Loc::device(1, "/USB0/Spiele/X"),
        )]);
        assert_eq!(parallel_for(&one), 1);
    }

    #[test]
    fn ausfuehren_sichern_zurueckholen() {
        let conn = crate::db::open_in_memory().unwrap();
        let tmp = tempfile::tempdir().unwrap();
        let src = tmp.path().join("neu.prg");
        std::fs::write(&src, b"NEU").unwrap();
        let leer = tmp.path().join("leer.prg");
        std::fs::write(&leer, b"").unwrap();
        let s = |p: &Path| p.to_string_lossy().into_owned();

        let mut dev = MemStore::with_drive("/USB0");
        dev.dirs.insert("/USB0/Spiele".into());
        dev.files
            .insert("/USB0/Spiele/alt.prg".into(), b"ALT".to_vec());
        dev.files
            .insert("/USB0/Spiele/weg.prg".into(), b"WEG".to_vec());
        dev.fail_store = 1; // erster Schreibversuch scheitert → Wiederholung
        let mut stores = MemStores(HashMap::from([(1, dev)]));

        let mut p = plan(vec![
            op(
                "1",
                OpKind::Upload,
                Some(Loc::local(&s(&src))),
                Loc::device(1, "/USB0/Spiele/Unter/neu.prg"),
            ),
            op(
                "2",
                OpKind::Overwrite,
                Some(Loc::local(&s(&src))),
                Loc::device(1, "/USB0/Spiele/alt.prg"),
            ),
            op(
                "3",
                OpKind::Delete,
                None,
                Loc::device(1, "/USB0/Spiele/weg.prg"),
            ),
            op(
                "4",
                OpKind::Upload,
                Some(Loc::local(&s(&leer))),
                Loc::device(1, "/USB0/Spiele/leer.prg"),
            ),
            op(
                "5",
                OpKind::Upload,
                Some(Loc::sha1("abc")),
                Loc::device(1, "/USB0/Spiele/aus-bibliothek.prg"),
            ),
            op(
                "6",
                OpKind::Delete,
                None,
                Loc::device(1, "/USB0/Spiele/bleibt.prg"),
            ),
        ]);
        validate(
            &mut p,
            &manifest(r#""plan.device""#),
            &[device(1)],
            Mode::Interactive,
        )
        .unwrap();
        let selected: HashSet<String> = ["1", "2", "3", "4", "5"]
            .iter()
            .map(|s| s.to_string())
            .collect();
        let cancel = AtomicBool::new(false);
        let read = |sha: &str| -> Result<Vec<u8>> { Ok(format!("INHALT-{sha}").into_bytes()) };
        let opts = ExecOptions {
            plugin: "t".into(),
            backup_root: tmp.path().join("sicherungen"),
            verify_hash: true,
            attempts: 3,
            mode: Mode::Interactive,
            job_id: None,
            cancel: &cancel,
            read_sha1: &read,
            parallel: 1,
            connect: None,
        };
        let mut steps = Vec::new();
        let rep = execute(&conn, &p, &selected, &mut stores, &opts, &mut |d, t, _| {
            steps.push((d, t))
        })
        .unwrap();
        assert_eq!(
            (rep.ok, rep.failed, rep.skipped),
            (4, 1, 1),
            "{:?}",
            rep.results
        );
        assert!(
            rep.results
                .iter()
                .find(|r| r.op_id == "4")
                .unwrap()
                .error
                .as_deref()
                .unwrap()
                .contains("Leere")
        );
        assert_eq!(steps.last(), Some(&(5, 5)));

        let dev = &stores.0[&1];
        assert_eq!(dev.files["/USB0/Spiele/Unter/neu.prg"], b"NEU");
        assert_eq!(dev.files["/USB0/Spiele/alt.prg"], b"NEU");
        assert!(!dev.files.contains_key("/USB0/Spiele/weg.prg"));
        assert_eq!(dev.files["/USB0/Spiele/aus-bibliothek.prg"], b"INHALT-abc");

        // Sicherungen liegen lokal.
        let preview = restore_preview(&conn, rep.run_id).unwrap();
        let backups: Vec<&RestoreStep> = preview
            .iter()
            .filter(|s| s.action == "restore_backup")
            .collect();
        assert_eq!(backups.len(), 2);
        for b in &backups {
            assert!(Path::new(&b.backup).is_file());
        }
        assert_eq!(results(&conn, "t", rep.run_id).unwrap().len(), 6);
        assert!(results(&conn, "anderes", rep.run_id).unwrap().is_empty());
        let r = runs(&conn, 10).unwrap();
        assert_eq!((r[0].ok, r[0].failed, r[0].skipped), (4, 1, 1));

        // Seit dem Lauf auf dem Gerät gespeichert (Spielstand): bleibt beim Zurückholen.
        let dev = stores.0.get_mut(&1).unwrap();
        dev.files.insert(
            "/USB0/Spiele/aus-bibliothek.prg".into(),
            b"SPIELSTAND".to_vec(),
        );

        // Zurückholen: alter Zustand, neue Dateien weg – nur Unverändertes.
        let out = restore(&conn, rep.run_id, &mut stores).unwrap();
        let errors: Vec<&String> = out.iter().filter_map(|(_, e)| e.as_ref()).collect();
        assert_eq!(errors.len(), 1, "{out:?}");
        assert!(errors[0].contains("aus-bibliothek.prg") && errors[0].contains("verändert"));
        let dev = &stores.0[&1];
        assert_eq!(dev.files["/USB0/Spiele/alt.prg"], b"ALT");
        assert_eq!(dev.files["/USB0/Spiele/weg.prg"], b"WEG");
        assert!(!dev.files.contains_key("/USB0/Spiele/Unter/neu.prg"));
        assert_eq!(dev.files["/USB0/Spiele/aus-bibliothek.prg"], b"SPIELSTAND");
        assert!(restore(&conn, rep.run_id, &mut stores).is_err());
    }

    #[test]
    fn lokal_nie_ueberschreiben() {
        let conn = crate::db::open_in_memory().unwrap();
        let tmp = tempfile::tempdir().unwrap();
        let a = tmp.path().join("a.prg");
        std::fs::write(&a, b"A").unwrap();
        let ziel = tmp.path().join("ziel");
        std::fs::create_dir_all(&ziel).unwrap();
        std::fs::write(ziel.join("da.prg"), b"DA").unwrap();
        let s = |p: &Path| p.to_string_lossy().into_owned();
        let mut p = Plan {
            title: Text::new("L", "L"),
            view: "tree".into(),
            roots: vec![Loc::local(&s(&ziel))],
            ops: vec![
                op(
                    "1",
                    OpKind::CopyLocal,
                    Some(Loc::local(&s(&a))),
                    Loc::local(&s(&ziel.join("neu/a.prg"))),
                ),
                op(
                    "2",
                    OpKind::CopyLocal,
                    Some(Loc::local(&s(&a))),
                    Loc::local(&s(&ziel.join("da.prg"))),
                ),
            ],
            notes: vec![],
            row_actions: vec![],
        };
        validate(&mut p, &manifest(r#""plan.local""#), &[], Mode::Interactive).unwrap();
        assert_eq!(p.ops.len(), 2);
        let sel: HashSet<String> = ["1", "2"].iter().map(|s| s.to_string()).collect();
        let cancel = AtomicBool::new(false);
        let read = |_: &str| -> Result<Vec<u8>> { bail!("nein") };
        let opts = ExecOptions {
            plugin: "t".into(),
            backup_root: tmp.path().join("s"),
            verify_hash: false,
            attempts: 3,
            mode: Mode::Interactive,
            job_id: None,
            cancel: &cancel,
            read_sha1: &read,
            parallel: 1,
            connect: None,
        };
        let rep = execute(
            &conn,
            &p,
            &sel,
            &mut MemStores(HashMap::new()),
            &opts,
            &mut |_, _, _| {},
        )
        .unwrap();
        assert_eq!((rep.ok, rep.failed), (1, 1));
        assert_eq!(std::fs::read(ziel.join("da.prg")).unwrap(), b"DA");
        assert_eq!(std::fs::read(ziel.join("neu/a.prg")).unwrap(), b"A");
    }
}
