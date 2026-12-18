//! Breadbin-Plugin „Spielstände sichern“: holt Spielstände von den Geräten auf den Rechner.
//!
//! Gesucht wird an zwei Stellen:
//! - im Startordner von Breadbin: Disketten `Titel_1a2b3c4d.d64`, deren Inhalt nicht mehr zur
//!   Prüfsumme im Namen passt (das Spiel hat darauf gespeichert);
//! - in Ordnern, die der Nutzer einträgt: Dateien nach Muster, deren Inhalt die Bibliothek nicht kennt.
//!
//! Jeder Stand wird eine eigene Datei mit Prüfsummen-Anfang im Namen; vorhandene Dateien bleiben.
//! Das Plugin schreibt selbst nichts – es liefert einen Plan aus `download`-Operationen.

mod suche;

use anyhow::{Context, Result, bail};
use breadbin_plugin_sdk::*;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use suche::{Candidate, Lookup, Seen};

#[derive(Debug, Clone, Deserialize, Default)]
#[serde(default)]
struct Settings {
    backup_dir: String,
    launch_dirs: bool,
    folders: Vec<Folder>,
    patterns: Vec<String>,
}

#[derive(Debug, Clone, Deserialize, Default)]
struct Folder {
    device: i64,
    path: String,
}

/// Zwischen Plan und `plan.applied`: welche Operation welchen Stand holt.
#[derive(Debug, Default, Serialize, Deserialize)]
struct Pending {
    sha1_of: HashMap<String, String>,
}

#[derive(Default)]
struct Spielstaende {
    data_dir: PathBuf,
    settings: Settings,
    lang: String,
}

fn load<T: for<'de> Deserialize<'de> + Default>(path: &Path) -> T {
    std::fs::read_to_string(path)
        .ok()
        .and_then(|s| serde_json::from_str(&s).ok())
        .unwrap_or_default()
}

fn save<T: Serialize>(path: &Path, v: &T) -> Result<()> {
    if let Some(d) = path.parent() {
        std::fs::create_dir_all(d)?;
    }
    let tmp = path.with_extension("tmp");
    std::fs::write(&tmp, serde_json::to_vec_pretty(v)?)?;
    std::fs::rename(&tmp, path)?;
    Ok(())
}

/// Prüfsummen und Bibliotheksabfragen über Breadbin.
struct HostLookup<'a> {
    host: &'a mut Host,
}

impl Lookup for HostLookup<'_> {
    fn sha1(&mut self, device: i64, path: &str) -> Result<String> {
        Ok(self.host.hash(device, path)?.sha1)
    }
    fn known(&mut self, sha1s: &[String]) -> Result<HashSet<String>> {
        Ok(self.host.known(sha1s)?.into_iter().collect())
    }
}

impl Spielstaende {
    fn t(&self, de: &str, en: &str) -> String {
        if self.lang == "de" {
            de.into()
        } else {
            en.into()
        }
    }

    fn backup_root(&self) -> PathBuf {
        let s = self.settings.backup_dir.trim();
        if s.is_empty() {
            self.data_dir.join(self.t("Spielstände", "Savegames"))
        } else {
            PathBuf::from(s)
        }
    }

    fn backup(&mut self, ctx: &Value, host: &mut Host) -> Result<ActionResult> {
        let _unattended = ctx["unattended"].as_bool().unwrap_or(false);
        let root = self.backup_root();
        if !root.is_absolute() {
            bail!(self.t(
                "Der Zielordner muss ein vollständiger Pfad sein",
                "The target folder must be a full path"
            ));
        }
        let s = &self.settings;
        if !s.launch_dirs && s.folders.is_empty() {
            bail!(self.t(
                "Nichts zu durchsuchen: in den Einstellungen den Startordner einschalten oder Ordner eintragen.",
                "Nothing to search: turn on the launch folder or add folders in the settings."
            ));
        }
        let devices = host.devices()?;
        // Was durchsucht wird: (Gerät, Ordner, Startordner?)
        let mut places: Vec<(DeviceInfo, String, bool)> = Vec::new();
        for d in &devices {
            if s.launch_dirs && d.upload_dir.trim_matches('/').contains('/') {
                places.push((d.clone(), d.upload_dir.clone(), true));
            }
        }
        for f in &s.folders {
            let Some(d) = devices.iter().find(|d| d.id == f.device) else {
                continue;
            };
            let p = suche::clean_path(&f.path);
            if p != "/" {
                places.push((d.clone(), p, false));
            }
        }

        let mem_path = self.data_dir.join("stand.json");
        let saved_path = self.data_dir.join("gesichert.json");
        let mut seen: HashMap<String, Seen> = load(&mem_path);
        let saved: HashSet<String> = load::<Vec<String>>(&saved_path).into_iter().collect();
        let mut candidates: Vec<Candidate> = Vec::new();
        let mut unreachable: Vec<String> = Vec::new();
        let mut down: HashSet<i64> = HashSet::new();
        let total = places.len() as u64;
        for (i, (dev, dir, launch)) in places.iter().enumerate() {
            if host.cancelled() {
                bail!(self.t("Abgebrochen", "Cancelled"));
            }
            if down.contains(&dev.id) {
                continue;
            }
            host.progress(i as u64, total, &format!("{}: {dir}", dev.name))?;
            let entries = match host.list_dir(dev.id, dir, !launch) {
                Ok(e) => e,
                Err(e) => {
                    let msg = format!("{e:#}");
                    // Fehlender Ordner ist kein Fehler (noch nie etwas gestartet); Gerät aus schon.
                    if suche::looks_unreachable(&msg) {
                        down.insert(dev.id);
                        unreachable.push(dev.name.clone());
                    }
                    continue;
                }
            };
            let mut lookup = HostLookup { host };
            let found = if *launch {
                suche::launch_dir(dev, dir, &entries, &mut seen, &mut lookup)?
            } else {
                suche::folder(dev, dir, &entries, &s.patterns, &mut seen, &mut lookup)?
            };
            candidates.extend(found);
        }
        save(&mem_path, &seen)?;

        let mut plan = Plan {
            title: Text::new("Spielstände sichern", "Back up savegames"),
            view: "list".into(),
            roots: vec![Loc::local(&root.to_string_lossy())],
            ops: vec![],
            notes: vec![],
            row_actions: vec![],
        };
        let mut pending = Pending::default();
        let mut already = 0;
        let mut taken: HashSet<String> = HashSet::new();
        for (n, c) in candidates.into_iter().enumerate() {
            let dst = root.join(&c.target);
            if saved.contains(&c.sha1) || dst.exists() || !taken.insert(c.sha1.clone()) {
                already += 1;
                continue;
            }
            let id = format!("{}", n + 1);
            pending.sha1_of.insert(id.clone(), c.sha1.clone());
            plan.ops.push(Op {
                id,
                op: OpKind::Download,
                src: Some(Loc::device(c.device, &c.path)),
                dst: Loc::local(&dst.to_string_lossy()),
                size: c.size,
                reason: "changed_on_device".into(),
                text: Some(Text::new(
                    &format!("{}: {}", c.device_name, c.path),
                    &format!("{}: {}", c.device_name, c.path),
                )),
                checked: true,
            });
        }
        save(&self.data_dir.join("pending.json"), &pending)?;
        let mut msg_de = format!(
            "{} neue Spielstände, {already} schon gesichert",
            plan.ops.len()
        );
        let mut msg_en = format!(
            "{} new savegames, {already} already backed up",
            plan.ops.len()
        );
        if !unreachable.is_empty() {
            msg_de.push_str(&format!("; nicht erreichbar: {}", unreachable.join(", ")));
            msg_en.push_str(&format!("; unreachable: {}", unreachable.join(", ")));
        }
        msg_de.push_str(&format!(" – Ziel: {}", root.display()));
        msg_en.push_str(&format!(" – target: {}", root.display()));
        let has_work = !plan.ops.is_empty();
        Ok(ActionResult {
            messages: vec![Text::new(&msg_de, &msg_en)],
            plan: has_work.then_some(plan),
            ..Default::default()
        })
    }
}

impl Plugin for Spielstaende {
    fn initialize(&mut self, init: &InitParams) -> Result<()> {
        self.data_dir = PathBuf::from(&init.data_dir);
        self.settings = serde_json::from_value(init.settings.clone()).unwrap_or_default();
        self.lang = init.lang.clone();
        Ok(())
    }

    fn run(&mut self, p: RunParams, host: &mut Host) -> Result<ActionResult> {
        match p.action.as_str() {
            "backup" => self.backup(&p.context, host),
            a => bail!("unknown action {a}"),
        }
    }

    fn plan_applied(&mut self, p: AppliedParams, _host: &mut Host) -> Result<()> {
        let pending_path = self.data_dir.join("pending.json");
        let pending: Pending = load(&pending_path);
        let saved_path = self.data_dir.join("gesichert.json");
        let mut saved: Vec<String> = load(&saved_path);
        for r in p.results.iter().filter(|r| r.ok) {
            if let Some(s) = pending.sha1_of.get(&r.op_id)
                && !saved.contains(s)
            {
                saved.push(s.clone());
            }
        }
        saved.sort();
        save(&saved_path, &saved).context("gesichert.json")?;
        let _ = std::fs::remove_file(pending_path);
        Ok(())
    }
}

fn main() -> Result<()> {
    serve(Spielstaende::default())
}

#[cfg(test)]
mod tests {
    #[test]
    fn manifest_gueltig() {
        let m = breadbin_plugin_sdk::Manifest::parse(include_str!("../plugin.json")).unwrap();
        assert_eq!(m.id, "spielstaende");
        assert!(m.actions.iter().any(|a| a.id == "backup" && a.automatic));
        assert!(!m.permissions.iter().any(|p| p == "plan.device"));
    }
}
