//! Plugin-Prozess starten und mit ihm sprechen.

use super::sdk::rpc::{Handler, Peer};
use super::sdk::{ActionResult, AppliedParams, InitParams, PROTOCOL, RunParams, methods};
use super::{Installed, command_of, current_os, data_dir_of, effective_settings};
use crate::tr;
use anyhow::{Context, Result, bail};
use serde_json::{Value, json};
use std::io::{BufRead, BufReader, Write};
use std::path::PathBuf;
use std::process::{Child, ChildStdin, ChildStdout, Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

/// Zeit für `initialize`.
const INIT_TIMEOUT: Duration = Duration::from_secs(10);
/// Höchstens so viele stderr-Zeilen behalten.
const MAX_LOG: usize = 2000;

pub struct Options {
    /// „de“ oder „en“.
    pub lang: String,
    /// Version von Breadbin.
    pub breadbin: String,
    /// Datenordner der App (darin `plugin-data/<id>`).
    pub data_dir: PathBuf,
}

/// Schreibseite, die auch ein anderer Faden benutzen kann (für `$/cancel`).
#[derive(Clone)]
struct SharedStdin(Arc<Mutex<ChildStdin>>);

impl Write for SharedStdin {
    fn write(&mut self, b: &[u8]) -> std::io::Result<usize> {
        self.0.lock().unwrap().write(b)
    }
    fn flush(&mut self) -> std::io::Result<()> {
        self.0.lock().unwrap().flush()
    }
}

/// Bricht einen laufenden Plugin-Aufruf von einem anderen Faden aus ab.
#[derive(Clone)]
pub struct Canceller {
    child: Arc<Mutex<Child>>,
    stdin: SharedStdin,
    cancelled: Arc<AtomicBool>,
}

impl Canceller {
    /// Erst höflich (`$/cancel`), nach `grace` hart beenden.
    pub fn cancel(&self, grace: Duration) {
        self.cancelled.store(true, Ordering::Relaxed);
        let msg = json!({"jsonrpc": "2.0", "method": methods::CANCEL, "params": {}});
        let mut w = self.stdin.clone();
        let _ = writeln!(w, "{msg}").and_then(|_| w.flush());
        let child = self.child.clone();
        std::thread::spawn(move || {
            let until = Instant::now() + grace;
            while Instant::now() < until {
                if matches!(child.lock().unwrap().try_wait(), Ok(Some(_))) {
                    return;
                }
                std::thread::sleep(Duration::from_millis(100));
            }
            let _ = child.lock().unwrap().kill();
        });
    }

    pub fn kill(&self) {
        self.cancelled.store(true, Ordering::Relaxed);
        let _ = self.child.lock().unwrap().kill();
    }

    pub fn was_cancelled(&self) -> bool {
        self.cancelled.load(Ordering::Relaxed)
    }
}

/// Laufender Plugin-Prozess.
pub struct Session {
    pub id: String,
    peer: Peer<BufReader<ChildStdout>, SharedStdin>,
    canceller: Canceller,
    /// stderr des Plugins.
    pub log: Arc<Mutex<Vec<String>>>,
}

impl Session {
    /// Startet ein eingeschaltetes Plugin und führt `initialize` aus.
    pub fn start(inst: &Installed, opts: &Options, api: &mut dyn Handler) -> Result<Session> {
        if !inst.enabled {
            bail!(tr!(
                "Plugin „{}“ ist ausgeschaltet",
                "Plugin '{}' is turned off",
                inst.manifest.id
            ));
        }
        let (prog, args) = command_of(inst)?;
        let mut cmd = Command::new(&prog);
        cmd.args(&args)
            .current_dir(&inst.dir)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .env("BREADBIN_PLUGIN", "1");
        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt;
            const CREATE_NO_WINDOW: u32 = 0x0800_0000;
            cmd.creation_flags(CREATE_NO_WINDOW);
        }
        let mut child = cmd.spawn().with_context(|| {
            tr!(
                "Plugin „{}“ ließ sich nicht starten ({})",
                "Could not start plugin '{}' ({})",
                inst.manifest.id,
                prog.display()
            )
        })?;
        let stdin = SharedStdin(Arc::new(Mutex::new(child.stdin.take().expect("stdin"))));
        let stdout = BufReader::new(child.stdout.take().expect("stdout"));
        let stderr = child.stderr.take().expect("stderr");
        let log = Arc::new(Mutex::new(Vec::new()));
        {
            let log = log.clone();
            std::thread::spawn(move || {
                for line in BufReader::new(stderr).lines().map_while(Result::ok) {
                    let mut l = log.lock().unwrap();
                    if l.len() < MAX_LOG {
                        l.push(line);
                    }
                }
            });
        }
        let canceller = Canceller {
            child: Arc::new(Mutex::new(child)),
            stdin: stdin.clone(),
            cancelled: Arc::new(AtomicBool::new(false)),
        };
        let mut s = Session {
            id: inst.manifest.id.clone(),
            peer: Peer::new(stdout, stdin, "h"),
            canceller,
            log,
        };
        let init = InitParams {
            protocol: PROTOCOL,
            breadbin: opts.breadbin.clone(),
            lang: opts.lang.clone(),
            data_dir: data_dir_of(&opts.data_dir, &inst.manifest.id)?
                .to_string_lossy()
                .into_owned(),
            settings: effective_settings(inst),
            os: current_os().into(),
        };
        let done = Arc::new(AtomicBool::new(false));
        {
            let done = done.clone();
            let c = s.canceller.clone();
            std::thread::spawn(move || {
                let until = Instant::now() + INIT_TIMEOUT;
                while Instant::now() < until {
                    if done.load(Ordering::Relaxed) {
                        return;
                    }
                    std::thread::sleep(Duration::from_millis(50));
                }
                c.kill();
            });
        }
        let r = s
            .peer
            .call(methods::INITIALIZE, serde_json::to_value(&init)?, api);
        done.store(true, Ordering::Relaxed);
        let r = r.map_err(|e| s.explain(e, methods::INITIALIZE))?;
        let proto = r.get("protocol").and_then(Value::as_u64).unwrap_or(0);
        if proto != u64::from(PROTOCOL) {
            s.canceller.kill();
            bail!(tr!(
                "Plugin „{}“ spricht Protokoll {proto}, Breadbin {PROTOCOL}",
                "Plugin '{}' speaks protocol {proto}, Breadbin {PROTOCOL}",
                s.id
            ));
        }
        Ok(s)
    }

    pub fn canceller(&self) -> Canceller {
        self.canceller.clone()
    }

    /// Fehler mit dem Ende von stderr ergänzen; Abbruch und Zeitüberschreitung verständlich melden.
    fn explain(&self, e: anyhow::Error, method: &str) -> anyhow::Error {
        if self.canceller.was_cancelled() {
            return anyhow::anyhow!(tr!("Abgebrochen", "Cancelled"));
        }
        let tail: Vec<String> = {
            let l = self.log.lock().unwrap();
            l.iter().rev().take(5).rev().cloned().collect()
        };
        let mut msg = tr!(
            "Plugin „{}“ ({method}): {e:#}",
            "Plugin '{}' ({method}): {e:#}",
            self.id
        );
        if !tail.is_empty() {
            msg.push('\n');
            msg.push_str(&tail.join("\n"));
        }
        anyhow::anyhow!(msg)
    }

    pub fn run(
        &mut self,
        action: &str,
        context: Value,
        api: &mut dyn Handler,
    ) -> Result<ActionResult> {
        let p = RunParams {
            action: action.into(),
            context,
        };
        let r = self
            .peer
            .call(methods::ACTION_RUN, serde_json::to_value(&p)?, api)
            .map_err(|e| self.explain(e, methods::ACTION_RUN))?;
        serde_json::from_value(r).with_context(|| {
            tr!(
                "Antwort von „{}“ unlesbar",
                "Unreadable answer from '{}'",
                self.id
            )
        })
    }

    pub fn applied(&mut self, params: &AppliedParams, api: &mut dyn Handler) -> Result<()> {
        self.peer
            .call(methods::PLAN_APPLIED, serde_json::to_value(params)?, api)
            .map_err(|e| self.explain(e, methods::PLAN_APPLIED))?;
        Ok(())
    }

    /// `shutdown` schicken und das Ende abwarten (höchstens 3 s, dann hart beenden).
    pub fn shutdown(mut self, api: &mut dyn Handler) {
        let _ = self.peer.call(methods::SHUTDOWN, Value::Null, api);
        let until = Instant::now() + Duration::from_secs(3);
        while Instant::now() < until {
            if matches!(self.canceller.child.lock().unwrap().try_wait(), Ok(Some(_))) {
                return;
            }
            std::thread::sleep(Duration::from_millis(50));
        }
        self.canceller.kill();
        let _ = self.canceller.child.lock().unwrap().wait();
    }
}

impl Drop for Session {
    fn drop(&mut self) {
        let mut c = self.canceller.child.lock().unwrap();
        if !matches!(c.try_wait(), Ok(Some(_))) {
            let _ = c.kill();
            let _ = c.wait();
        }
    }
}

/// Startet, führt eine Aktion aus und beendet das Plugin wieder.
pub fn run_once(
    inst: &Installed,
    opts: &Options,
    action: &str,
    context: Value,
    api: &mut dyn Handler,
) -> Result<ActionResult> {
    if !inst.manifest.actions.iter().any(|a| a.id == action) {
        bail!(tr!(
            "Plugin „{}“ kennt die Aktion „{action}“ nicht",
            "Plugin '{}' has no action '{action}'",
            inst.manifest.id
        ));
    }
    let mut s = Session::start(inst, opts, api)?;
    let r = s.run(action, context, api);
    s.shutdown(api);
    r
}
