//! Plugin-Schnittstelle mit einem echten Prozess (breadbin-echo-plugin).

use breadbin_core::db;
use breadbin_core::plugin::{self, api::HostApi, host};
use std::path::Path;
use std::time::Duration;

fn install(dir: &Path, perms: &str) {
    let exe = Path::new(env!("CARGO_BIN_EXE_breadbin-echo-plugin"));
    let name = if cfg!(windows) { "echo.exe" } else { "echo" };
    let pdir = dir.join("echo");
    std::fs::create_dir_all(&pdir).unwrap();
    std::fs::copy(exe, pdir.join(name)).unwrap();
    std::fs::write(
        pdir.join("plugin.json"),
        format!(
            r#"{{"protocol":1,"id":"echo","version":"1","name":"Echo",
                "run":{{"windows":"echo.exe","macos":"echo","linux":"echo"}},
                "permissions":[{perms}],
                "actions":[
                  {{"id":"hello","context":"global","label":"Hallo"}},
                  {{"id":"plan","context":"global","label":"Plan"}},
                  {{"id":"fail","context":"global","label":"Fehler"}},
                  {{"id":"wait","context":"global","label":"Warten"}},
                  {{"id":"ask","context":"global","label":"Fragen"}}]}}"#
        ),
    )
    .unwrap();
}

fn opts(data: &Path) -> host::Options {
    host::Options {
        lang: "de".into(),
        breadbin: "0.9.9".into(),
        data_dir: data.to_path_buf(),
    }
}

#[test]
fn plugin_laeuft() {
    let tmp = tempfile::tempdir().unwrap();
    let conn = db::open_in_memory().unwrap();
    install(&tmp.path().join("plugins"), r#""devices.read""#);
    let (found, broken) = plugin::discover(&conn, None, &tmp.path().join("plugins")).unwrap();
    assert!(broken.is_empty(), "{broken:?}");
    let mut inst = found.into_iter().next().unwrap();
    let pw = |_: &str| String::new();

    // Ausgeschaltet: startet nicht.
    let mut api = HostApi::new(&conn, &inst.manifest, &pw);
    assert!(
        host::run_once(
            &inst,
            &opts(tmp.path()),
            "hello",
            serde_json::json!({}),
            &mut api
        )
        .is_err()
    );

    plugin::set_enabled(&conn, "echo", true).unwrap();
    inst.enabled = true;
    let mut progress = Vec::new();
    let mut logs = Vec::new();
    {
        let mut api = HostApi::new(&conn, &inst.manifest, &pw);
        api.on_progress = Box::new(|d, t, s| progress.push(format!("{d}/{t} {s}")));
        api.on_log = Box::new(|l, s| logs.push(format!("{l}: {s}")));
        let r = host::run_once(
            &inst,
            &opts(tmp.path()),
            "hello",
            serde_json::json!({"x": 1}),
            &mut api,
        )
        .unwrap();
        assert_eq!(r.messages[0].de, r#"Hallo (de), 0 Geräte, Kontext {"x":1}"#);
    }
    assert_eq!(progress, ["1/2 zähle"]);
    assert_eq!(logs, ["info: hallo aus dem Plugin"]);
    assert!(tmp.path().join("plugin-data/echo").is_dir());

    let mut api = HostApi::new(&conn, &inst.manifest, &pw);
    let r = host::run_once(
        &inst,
        &opts(tmp.path()),
        "plan",
        serde_json::json!({}),
        &mut api,
    )
    .unwrap();
    let plan = r.plan.unwrap();
    assert_eq!(plan.ops.len(), 1);
    assert_eq!(plan.ops[0].dst.path.as_deref(), Some("/USB0/Test/a.prg"));

    let e = host::run_once(
        &inst,
        &opts(tmp.path()),
        "fail",
        serde_json::json!({}),
        &mut api,
    )
    .unwrap_err();
    assert!(format!("{e:#}").contains("absichtlicher Fehler"), "{e:#}");

    // Recht device.read fehlt → Fehler kommt beim Plugin an und zurück.
    let e = host::run_once(
        &inst,
        &opts(tmp.path()),
        "ask",
        serde_json::json!({}),
        &mut api,
    )
    .unwrap_err();
    assert!(format!("{e:#}").contains("device.read"), "{e:#}");

    // Unbekannte Aktion wird vor dem Start abgelehnt.
    assert!(
        host::run_once(
            &inst,
            &opts(tmp.path()),
            "gibts-nicht",
            serde_json::json!({}),
            &mut api
        )
        .is_err()
    );
}

#[test]
fn abbrechen() {
    let tmp = tempfile::tempdir().unwrap();
    let conn = db::open_in_memory().unwrap();
    install(&tmp.path().join("plugins"), "");
    plugin::set_enabled(&conn, "echo", true).unwrap();
    let (found, _) = plugin::discover(&conn, None, &tmp.path().join("plugins")).unwrap();
    let inst = &found[0];
    let pw = |_: &str| String::new();
    let mut api = HostApi::new(&conn, &inst.manifest, &pw);
    let mut s = host::Session::start(inst, &opts(tmp.path()), &mut api).unwrap();
    let c = s.canceller();
    std::thread::spawn(move || {
        std::thread::sleep(Duration::from_millis(300));
        c.cancel(Duration::from_secs(2));
    });
    let t = std::time::Instant::now();
    let e = s.run("wait", serde_json::json!({}), &mut api).unwrap_err();
    assert!(e.to_string().contains("Abgebrochen"), "{e:#}");
    assert!(t.elapsed() < Duration::from_secs(5));
    s.shutdown(&mut api);
}

#[test]
fn auftrag_unbeaufsichtigt() {
    use breadbin_core::plugin::jobs;
    let tmp = tempfile::tempdir().unwrap();
    let conn = db::open_in_memory().unwrap();
    install(&tmp.path().join("plugins"), r#""devices.read""#);
    plugin::set_enabled(&conn, "echo", true).unwrap();
    let (found, _) = plugin::discover(&conn, None, &tmp.path().join("plugins")).unwrap();
    let job = jobs::Job {
        plugin: "echo".into(),
        action: "hello".into(),
        context: serde_json::json!({"profile": "P"}),
        label: "Test".into(),
        enabled: true,
        on_start: true,
        ..Default::default()
    };
    let id = jobs::save(&conn, &job).unwrap();
    let job = jobs::get(&conn, id).unwrap();
    let pw = |_: &str| String::new();
    let cancel = std::sync::atomic::AtomicBool::new(false);
    let o = opts(tmp.path());
    let env = jobs::JobEnv {
        conn: &conn,
        devices: &[],
        password_for: &pw,
        host_opts: &o,
        backup_root: tmp.path().join("sicherungen"),
        verify_hash: false,
        cancel: &cancel,
    };
    let rep = jobs::run(&env, &found[0], &job).unwrap();
    // Das Plugin sieht „unattended“ im Kontext.
    assert!(
        rep.messages[0].de.contains(r#""unattended":true"#),
        "{:?}",
        rep.messages
    );
    assert_eq!(rep.run_id, None);
}
