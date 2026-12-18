//! Abgleich-Plugin gegen ein echtes Gerät (nur von Hand):
//!
//! ```text
//! cargo build --release -p breadbin-abgleich
//! BREADBIN_TEST_HOST=<adresse> BREADBIN_TEST_DIR=/USB0/Claude/Breadbin_Test/abgleich \
//!   cargo test -p breadbin-core --test plugin_geraet -- --ignored --nocapture
//! ```
//!
//! Legt im Testordner Dateien an, gleicht ab, ändert lokal und auf dem Gerät, holt einen Lauf
//! zurück und räumt den Testordner am Ende wieder leer. Fasst nichts außerhalb des Ordners an.

use breadbin_core::launch::{self, Device};
use breadbin_core::plugin::{
    self,
    api::HostApi,
    host,
    plan::{self, ExecOptions, Mode, RemoteStores},
    sdk::{AppliedParams, OpKind, Plan},
};
use breadbin_core::{db, ftp::Ftp, remote::Remote};
use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::sync::atomic::AtomicBool;

fn plugin_exe() -> PathBuf {
    if let Ok(p) = std::env::var("BREADBIN_ABGLEICH_EXE") {
        return p.into();
    }
    let name = if cfg!(windows) {
        "breadbin-abgleich.exe"
    } else {
        "breadbin-abgleich"
    };
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../target/release")
        .join(name)
}

fn bytes(seed: u8, len: usize) -> Vec<u8> {
    (0..len)
        .map(|i| (i as u8).wrapping_mul(31).wrapping_add(seed))
        .collect()
}

/// Inhalt des Testordners (rekursiv): Pfad relativ → Größe.
fn listing(r: &mut Remote, dir: &str, rel: &str, out: &mut Vec<(String, u64)>) {
    let Ok(entries) = r.list(dir) else { return };
    for e in entries {
        let p = format!("{dir}/{}", e.name);
        let rp = if rel.is_empty() {
            e.name.clone()
        } else {
            format!("{rel}/{}", e.name)
        };
        if e.is_dir {
            listing(r, &p, &rp, out);
        } else {
            out.push((rp, e.size));
        }
    }
}

/// Testordner leeren (Dateien und Unterordner), den Ordner selbst behalten.
fn clean(host: &str, dir: &str) {
    fn walk(f: &mut Ftp, dir: &str) {
        let Ok(entries) = f.list(dir) else { return };
        for e in entries {
            let p = format!("{dir}/{}", e.name);
            if e.is_dir {
                walk(f, &p);
                f.rmdir(&p).unwrap();
            } else {
                f.delete(&p).unwrap();
            }
        }
    }
    let mut f = Ftp::connect(host, "").unwrap();
    walk(&mut f, dir);
    f.quit();
}

fn test_dir() -> (String, String) {
    let host = std::env::var("BREADBIN_TEST_HOST").expect("BREADBIN_TEST_HOST");
    let dir = std::env::var("BREADBIN_TEST_DIR").expect("BREADBIN_TEST_DIR");
    let dir = dir.trim_end_matches('/').to_string();
    assert!(
        dir.contains("/Claude/") && dir.matches('/').count() >= 3,
        "nur im Testordner: {dir}"
    );
    (host, dir)
}

fn test_device(host: &str) -> Device {
    Device {
        id: 1,
        name: "Testgerät".into(),
        host: host.into(),
        product: "Ultimate".into(),
        upload_dir: "/USB0/Breadbin".into(),
        wifi_mac: String::new(),
        kind: "ultimate".into(),
        unique_id: String::new(),
        mac: String::new(),
    }
}

/// Zeit für 16 kleine Dateien mit 1–4 Verbindungen zum selben Gerät (ohne Plugin, nur Ausführung).
/// Ergebnis am Elite II (FW 3.15a, 2026-12-10): 1–3 Verbindungen gleich schnell (64–67 s), mit 4
/// PASV-Fehler und abgewiesene Verbindungen. Deshalb bedient Breadbin je Gerät nur eine Verbindung;
/// der Test baut die Verbindungen hier eigens selbst auf.
#[test]
#[ignore = "braucht ein Gerät: BREADBIN_TEST_HOST, BREADBIN_TEST_DIR"]
fn verbindungen_messen() {
    use breadbin_core::plugin::sdk::{Loc, Op, Text};
    let (host, dir) = test_dir();
    let tmp = tempfile::tempdir().unwrap();
    let conn = db::open_in_memory().unwrap();
    let devices = vec![test_device(&host)];
    let mut ops = Vec::new();
    for i in 0..16 {
        let f = tmp.path().join(format!("m{i}.prg"));
        std::fs::write(&f, bytes(i as u8, 20_000)).unwrap();
        ops.push(Op {
            id: i.to_string(),
            op: OpKind::Upload,
            src: Some(Loc::local(&f.to_string_lossy())),
            dst: Loc::device(1, &format!("{dir}/m{i}.prg")),
            size: 20_000,
            reason: "new".into(),
            text: None,
            checked: true,
        });
    }
    let p = Plan {
        title: Text::new("Messung", "Measurement"),
        view: "list".into(),
        roots: vec![Loc::device(1, &dir)],
        ops,
        notes: vec![],
        row_actions: vec![],
    };
    let selected: HashSet<String> = p.ops.iter().map(|o| o.id.clone()).collect();
    let cancel = AtomicBool::new(false);
    let pw = |_: &str| String::new();
    let read = |_: &str| -> anyhow::Result<Vec<u8>> { anyhow::bail!("nicht gebraucht") };
    let connect =
        || -> Box<dyn plan::Stores + Send + '_> { Box::new(RemoteStores::new(&devices, &pw)) };
    let mut r = Remote::connect("ultimate", &host, "").unwrap();
    let parent = dir.rsplit_once('/').unwrap().0.to_string();
    let _ = r.mkdir(&parent);
    let _ = r.mkdir(&dir);
    r.quit();
    for n in [1usize, 2, 3, 4] {
        clean(&host, &dir);
        let eo = ExecOptions {
            plugin: "messung".into(),
            backup_root: tmp.path().join("sich"),
            verify_hash: false,
            attempts: 3,
            mode: Mode::Interactive,
            job_id: None,
            cancel: &cancel,
            read_sha1: &read,
            parallel: n,
            connect: Some(&connect),
        };
        let mut stores = RemoteStores::new(&devices, &pw);
        let t = std::time::Instant::now();
        let rep = plan::execute(&conn, &p, &selected, &mut stores, &eo, &mut |_, _, _| {}).unwrap();
        println!(
            "{n} Verbindung(en): {:.1} s für 16 Dateien · erledigt {} · Fehler {}",
            t.elapsed().as_secs_f32(),
            rep.ok,
            rep.failed
        );
        for f in rep.results.iter().filter(|r| !r.ok) {
            println!("   FEHLER {} {:?}", f.op_id, f.error);
        }
        assert_eq!(rep.failed, 0);
        let mut r = Remote::connect("ultimate", &host, "").unwrap();
        let mut l = Vec::new();
        listing(&mut r, &dir, "", &mut l);
        r.quit();
        assert_eq!(l.len(), 16, "{l:?}");
        assert!(l.iter().all(|(_, size)| *size == 20_000));
    }
    clean(&host, &dir);
    let mut f = Ftp::connect(&host, "").unwrap();
    f.rmdir(&dir).unwrap();
    f.quit();
}

/// Zwei Geräte gleichzeitig: je 8 Dateien, erst nacheinander (parallel = 1), dann gleichzeitig.
/// Zusätzlich BREADBIN_TEST_HOST2 und BREADBIN_TEST_DIR2 (zweites Gerät, eigener Testordner).
#[test]
#[ignore = "braucht zwei Geräte: BREADBIN_TEST_HOST(2), BREADBIN_TEST_DIR(2)"]
fn zwei_geraete_gleichzeitig() {
    use breadbin_core::plugin::sdk::{Loc, Op, Text};
    let (host1, dir1) = test_dir();
    let host2 = std::env::var("BREADBIN_TEST_HOST2").expect("BREADBIN_TEST_HOST2");
    let dir2 = std::env::var("BREADBIN_TEST_DIR2").expect("BREADBIN_TEST_DIR2");
    let dir2 = dir2.trim_end_matches('/').to_string();
    assert!(
        dir2.contains("/Claude/") && dir2.matches('/').count() >= 3,
        "nur im Testordner: {dir2}"
    );
    let targets = [
        (1i64, host1.clone(), dir1.clone()),
        (2, host2.clone(), dir2.clone()),
    ];

    let tmp = tempfile::tempdir().unwrap();
    let conn = db::open_in_memory().unwrap();
    let mut d2 = test_device(&host2);
    d2.id = 2;
    let devices = vec![test_device(&host1), d2];
    let mut ops = Vec::new();
    for (dev, _, dir) in &targets {
        for i in 0..8 {
            let f = tmp.path().join(format!("g{dev}-{i}.prg"));
            std::fs::write(&f, bytes((*dev as u8) * 16 + i, 20_000)).unwrap();
            ops.push(Op {
                id: format!("{dev}-{i}"),
                op: OpKind::Upload,
                src: Some(Loc::local(&f.to_string_lossy())),
                dst: Loc::device(*dev, &format!("{dir}/g{i}.prg")),
                size: 20_000,
                reason: "new".into(),
                text: None,
                checked: true,
            });
        }
    }
    let p = Plan {
        title: Text::new("Zwei Geräte", "Two devices"),
        view: "list".into(),
        roots: targets
            .iter()
            .map(|(d, _, dir)| Loc::device(*d, dir))
            .collect(),
        ops,
        notes: vec![],
        row_actions: vec![],
    };
    assert_eq!(plan::parallel_for(&p), 2);
    let selected: HashSet<String> = p.ops.iter().map(|o| o.id.clone()).collect();
    let cancel = AtomicBool::new(false);
    let pw = |_: &str| String::new();
    let read = |_: &str| -> anyhow::Result<Vec<u8>> { anyhow::bail!("nicht gebraucht") };
    let connect =
        || -> Box<dyn plan::Stores + Send + '_> { Box::new(RemoteStores::new(&devices, &pw)) };
    for (_, host, dir) in &targets {
        let mut r = Remote::connect("ultimate", host, "").unwrap();
        let _ = r.mkdir(dir.rsplit_once('/').unwrap().0);
        let _ = r.mkdir(dir);
        r.quit();
    }
    let mut times = Vec::new();
    for n in [1usize, 2] {
        for (_, host, dir) in &targets {
            clean(host, dir);
        }
        let eo = ExecOptions {
            plugin: "zwei".into(),
            backup_root: tmp.path().join("sich"),
            verify_hash: false,
            attempts: 3,
            mode: Mode::Interactive,
            job_id: None,
            cancel: &cancel,
            read_sha1: &read,
            parallel: n,
            connect: Some(&connect),
        };
        let mut stores = RemoteStores::new(&devices, &pw);
        let t = std::time::Instant::now();
        let rep = plan::execute(&conn, &p, &selected, &mut stores, &eo, &mut |_, _, _| {}).unwrap();
        let secs = t.elapsed().as_secs_f32();
        times.push(secs);
        println!(
            "parallel = {n}: {secs:.1} s für 2 × 8 Dateien · erledigt {} · Fehler {}",
            rep.ok, rep.failed
        );
        for f in rep.results.iter().filter(|r| !r.ok) {
            println!("   FEHLER {} {:?}", f.op_id, f.error);
        }
        assert_eq!(rep.failed, 0);
        for (_, host, dir) in &targets {
            let mut r = Remote::connect("ultimate", host, "").unwrap();
            let mut l = Vec::new();
            listing(&mut r, dir, "", &mut l);
            r.quit();
            assert_eq!(l.len(), 8, "{host}: {l:?}");
            assert!(l.iter().all(|(_, size)| *size == 20_000));
        }
    }
    println!("Gewinn: {:.0} %", (1.0 - times[1] / times[0]) * 100.0);
    for (_, host, dir) in &targets {
        clean(host, dir);
        let mut f = Ftp::connect(host, "").unwrap();
        f.rmdir(dir).unwrap();
        f.quit();
    }
}

struct Env {
    tmp: tempfile::TempDir,
    conn: rusqlite::Connection,
    devices: Vec<Device>,
}

impl Env {
    fn inst(&self) -> plugin::Installed {
        let (found, broken) =
            plugin::discover(&self.conn, None, &self.tmp.path().join("plugins")).unwrap();
        assert!(broken.is_empty(), "{broken:?}");
        found
            .into_iter()
            .find(|i| i.manifest.id == "abgleich")
            .unwrap()
    }

    /// Aktion „sync“ ausführen, Plan prüfen, angehakte Operationen ausführen.
    fn sync(&self, label: &str) -> (Plan, plan::RunReport) {
        let cancel = AtomicBool::new(false);
        let inst = self.inst();
        let pw = |_: &str| String::new();
        let opts = host::Options {
            lang: "de".into(),
            breadbin: "test".into(),
            data_dir: plugin::data_dir_of(self.tmp.path(), "abgleich").unwrap(),
        };
        let mut api = HostApi::new(&self.conn, &inst.manifest, &pw);
        let t0 = std::time::Instant::now();
        let mut s = host::Session::start(&inst, &opts, &mut api).unwrap();
        let r = s
            .run("sync", serde_json::json!({"profile": "Test"}), &mut api)
            .unwrap();
        for m in &r.messages {
            println!("[{label}] {}", m.de);
        }
        println!("[{label}] Plan nach {:.1} s", t0.elapsed().as_secs_f32());
        let t1 = std::time::Instant::now();
        let mut p = r.plan.expect("Plan");
        let rejected =
            plan::validate(&mut p, &inst.manifest, &self.devices, Mode::Interactive).unwrap();
        assert!(rejected.is_empty(), "{rejected:?}");
        for o in &p.ops {
            println!(
                "[{label}]   {:?} {} {}",
                o.op,
                o.dst.path.as_deref().unwrap_or(""),
                if o.checked { "✓" } else { "–" }
            );
        }
        for n in &p.notes {
            println!("[{label}]   Hinweis {} {}", n.reason, n.path);
        }
        let selected: HashSet<String> = p
            .ops
            .iter()
            .filter(|o| o.checked)
            .map(|o| o.id.clone())
            .collect();
        let read = |_: &str| -> anyhow::Result<Vec<u8>> { anyhow::bail!("nicht gebraucht") };
        // Eigene Kopie nach `cancel`: ExecOptions bindet beide an dieselbe Lebensdauer.
        let devices_local = self.devices.clone();
        let devices: &[Device] = &devices_local;
        let pw_ref = &pw;
        let connect = move || -> Box<dyn plan::Stores + Send + '_> {
            Box::new(RemoteStores::new(devices, pw_ref))
        };
        let eo = ExecOptions {
            plugin: "abgleich".into(),
            backup_root: self.tmp.path().join("sicherungen"),
            verify_hash: true,
            attempts: 3,
            mode: Mode::Interactive,
            job_id: None,
            cancel: &cancel,
            read_sha1: &read,
            parallel: plan::parallel_for(&p),
            connect: Some(&connect),
        };
        let mut stores = RemoteStores::new(&self.devices, &pw);
        let report = plan::execute(
            &self.conn,
            &p,
            &selected,
            &mut stores,
            &eo,
            &mut |_, _, _| {},
        )
        .unwrap();
        println!(
            "[{label}] erledigt {} · Fehler {} · nicht angehakt {} · Ausführung {:.1} s",
            report.ok,
            report.failed,
            report.skipped,
            t1.elapsed().as_secs_f32()
        );
        for f in report.results.iter().filter(|r| !r.ok && !r.skipped) {
            println!("[{label}]   FEHLER {} {:?}", f.op_id, f.error);
        }
        s.applied(
            &AppliedParams {
                plan_id: report.run_id.to_string(),
                results: report.results.clone(),
            },
            &mut api,
        )
        .unwrap();
        s.shutdown(&mut api);
        (p, report)
    }
}

fn ops_of(p: &Plan, kind: OpKind) -> Vec<String> {
    let mut v: Vec<String> = p
        .ops
        .iter()
        .filter(|o| o.op == kind)
        .filter_map(|o| {
            o.dst
                .path
                .as_deref()
                .map(|s| s.rsplit('/').next().unwrap().to_string())
        })
        .collect();
    v.sort();
    v
}

#[test]
#[ignore = "braucht ein Gerät: BREADBIN_TEST_HOST, BREADBIN_TEST_DIR"]
fn abgleich_am_geraet() {
    let host = std::env::var("BREADBIN_TEST_HOST").expect("BREADBIN_TEST_HOST");
    let dir = std::env::var("BREADBIN_TEST_DIR").expect("BREADBIN_TEST_DIR");
    let dir = dir.trim_end_matches('/').to_string();
    assert!(
        dir.contains("/Claude/") && dir.matches('/').count() >= 3,
        "nur im Testordner: {dir}"
    );

    let tmp = tempfile::tempdir().unwrap();
    let conn = db::open(&tmp.path().join("spiele.sqlite")).unwrap();
    let id = launch::save_device(
        &conn,
        &Device {
            id: 0,
            name: "Testgerät".into(),
            host: host.clone(),
            product: "Ultimate".into(),
            upload_dir: "/USB0/Breadbin".into(),
            wifi_mac: String::new(),
            kind: "ultimate".into(),
            unique_id: String::new(),
            mac: String::new(),
        },
    )
    .unwrap();
    let devices = launch::list_devices(&conn).unwrap();

    // Plugin installieren und einrichten.
    let pdir = tmp.path().join("plugins/abgleich");
    std::fs::create_dir_all(&pdir).unwrap();
    let manifest = Path::new(env!("CARGO_MANIFEST_DIR")).join("../plugins/abgleich/plugin.json");
    std::fs::copy(&manifest, pdir.join("plugin.json")).unwrap();
    let exe = plugin_exe();
    assert!(
        exe.is_file(),
        "erst bauen: cargo build --release -p breadbin-abgleich ({})",
        exe.display()
    );
    std::fs::copy(&exe, pdir.join(exe.file_name().unwrap())).unwrap();
    let src = tmp.path().join("quelle");
    std::fs::create_dir_all(src.join("Unterordner")).unwrap();
    std::fs::write(src.join("Spiel A.d64"), bytes(1, 174_848)).unwrap();
    std::fs::write(src.join("spiel-b.prg"), bytes(2, 9_000)).unwrap();
    std::fs::write(src.join("Unterordner/spiel-c.prg"), bytes(3, 4_000)).unwrap();
    std::fs::write(src.join("notiz.txt"), b"kein C64-Format").unwrap();
    std::fs::write(src.join("leer.prg"), b"").unwrap();
    plugin::set_enabled(&conn, "abgleich", true).unwrap();
    plugin::save_settings(
        &conn,
        "abgleich",
        &serde_json::json!({
            "verify_hash": true,
            "profiles": [{
                "name": "Test", "source": src.to_string_lossy(), "device": id, "target": dir,
                "more_targets": [], "include": [], "include_formats": [], "exclude": [],
                "overwrite": "changed", "device_only": "suggest"
            }]
        }),
    )
    .unwrap();
    let env = Env { tmp, conn, devices };

    // Testordner vorbereiten: leer, plus eine Datei nur auf dem Gerät.
    let mut r = Remote::connect("ultimate", &host, "").unwrap();
    let parent = dir.rsplit_once('/').unwrap().0.to_string();
    let _ = r.mkdir(&parent);
    let _ = r.mkdir(&dir);
    clean(&host, &dir);
    r.store(&format!("{dir}/nur-geraet.prg"), &bytes(9, 500))
        .unwrap();
    r.quit();

    // 1. Erster Abgleich: vier neue Dateien (leere Formatwahl = alle Dateien), leere Datei als Hinweis, eine nur auf dem Gerät (nicht angehakt).
    let (p1, rep1) = env.sync("1");
    assert_eq!(
        ops_of(&p1, OpKind::Upload),
        ["Spiel A.d64", "notiz.txt", "spiel-b.prg", "spiel-c.prg"]
    );
    assert_eq!(ops_of(&p1, OpKind::Delete), ["nur-geraet.prg"]);
    assert_eq!(rep1.failed, 0);
    let mut r = Remote::connect("ultimate", &host, "").unwrap();
    let mut l = Vec::new();
    listing(&mut r, &dir, "", &mut l);
    l.sort();
    println!("Gerät nach 1: {l:?}");
    assert!(l.contains(&("Spiel A.d64".into(), 174_848)));
    assert!(l.contains(&("Unterordner/spiel-c.prg".into(), 4_000)));
    assert!(l.contains(&("nur-geraet.prg".into(), 500)));
    assert!(l.contains(&("notiz.txt".into(), 15)));
    assert!(
        !l.iter().any(|(n, _)| n.ends_with("leer.prg")),
        "leere Datei nur als Hinweis"
    );

    // 2. Nichts geändert: keine Übertragung.
    let (p2, _) = env.sync("2");
    assert!(ops_of(&p2, OpKind::Upload).is_empty() && ops_of(&p2, OpKind::Overwrite).is_empty());

    // 3. Lokal geändert (b), auf dem Gerät geändert (A = Spielstand): b ersetzen, A bleibt.
    std::fs::write(env.tmp.path().join("quelle/spiel-b.prg"), bytes(4, 9_500)).unwrap();
    r.store(&format!("{dir}/Spiel A.d64"), &bytes(5, 174_848))
        .unwrap();
    r.quit();
    let (p3, rep3) = env.sync("3");
    assert_eq!(ops_of(&p3, OpKind::Overwrite), ["spiel-b.prg"]);
    assert!(
        p3.notes.iter().any(|n| n.path.ends_with("Spiel A.d64")),
        "Spielstand als Hinweis"
    );
    assert_eq!(rep3.failed, 0);
    let mut r = Remote::connect("ultimate", &host, "").unwrap();
    assert_eq!(
        r.retrieve(&format!("{dir}/spiel-b.prg"), 1 << 20).unwrap(),
        bytes(4, 9_500)
    );
    assert_eq!(
        r.retrieve(&format!("{dir}/Spiel A.d64"), 1 << 20).unwrap(),
        bytes(5, 174_848)
    );

    // 4. Lauf 3 zurückholen: alte Fassung von b wieder da.
    let steps = plan::restore_preview(&env.conn, rep3.run_id).unwrap();
    println!("Zurückholen: {steps:?}");
    r.quit();
    let pw = |_: &str| String::new();
    let mut stores = RemoteStores::new(&env.devices, &pw);
    let res = plan::restore(&env.conn, rep3.run_id, &mut stores).unwrap();
    assert!(res.iter().all(|(_, e)| e.is_none()), "{res:?}");
    drop(stores);
    let mut r = Remote::connect("ultimate", &host, "").unwrap();
    assert_eq!(
        r.retrieve(&format!("{dir}/spiel-b.prg"), 1 << 20).unwrap(),
        bytes(2, 9_000)
    );

    // 5. Lauf 1 zurückholen: neu angelegte Dateien wieder weg, fremde Datei bleibt.
    r.quit();
    let mut stores = RemoteStores::new(&env.devices, &pw);
    let res = plan::restore(&env.conn, rep1.run_id, &mut stores).unwrap();
    println!("Zurückholen 1: {res:?}");
    drop(stores);
    let mut r = Remote::connect("ultimate", &host, "").unwrap();
    let mut l = Vec::new();
    listing(&mut r, &dir, "", &mut l);
    println!("Gerät nach Zurückholen 1: {l:?}");
    assert!(l.contains(&("nur-geraet.prg".into(), 500)));
    assert!(
        !l.iter()
            .any(|(n, _)| n == "spiel-c.prg" || n.ends_with("/spiel-c.prg"))
    );
    // Der Spielstand in „Spiel A.d64“ ist seit Lauf 1 verändert: bleibt stehen.
    assert!(
        l.contains(&("Spiel A.d64".into(), 174_848)),
        "Spielstand muss bleiben"
    );
    assert!(
        res.iter()
            .any(|(s, e)| s.path.ends_with("Spiel A.d64") && e.is_some())
    );

    // Aufräumen.
    r.quit();
    clean(&host, &dir);
    let mut f = Ftp::connect(&host, "").unwrap();
    f.rmdir(&dir).unwrap();
    f.quit();
}
