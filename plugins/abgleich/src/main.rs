//! Breadbin-Plugin „Abgleich“: Ordner oder Listen mit einem oder mehreren Geräteordnern abgleichen.
//!
//! Neues und Geändertes geht aufs Gerät; auf dem Gerät veränderte Dateien (Spielstände) bleiben;
//! Dateien nur auf dem Gerät werden höchstens als nicht angehakte Löschung vorgeschlagen. Das
//! Plugin schreibt selbst nichts aufs Gerät – es liefert einen Plan, den Breadbin ausführt.

mod filter;
mod regeln;

use anyhow::{Context, Result, bail};
use breadbin_plugin_sdk::*;
use regeln::{DevFile, Memory, Oracle, Overwrite, Pending, Rules, SrcItem, SrcRef, Target};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use sha1::{Digest, Sha1};
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};

#[derive(Debug, Clone, Deserialize, Default)]
#[serde(default)]
struct Profile {
    name: String,
    source: String,
    device: Option<i64>,
    target: String,
    more_targets: Vec<MoreTarget>,
    include: Vec<String>,
    include_formats: Vec<String>,
    exclude: Vec<String>,
    overwrite: String,
    device_only: String,
}

#[derive(Debug, Clone, Deserialize, Default)]
struct MoreTarget {
    device: i64,
    path: String,
}

/// Was zwischen Plan und `plan.applied` gemerkt wird (auch auf der Platte, falls der Prozess endet).
#[derive(Debug, Default, Serialize, Deserialize)]
struct PendingFile {
    /// Gedächtnisdatei → offene Einträge.
    by_memory: HashMap<String, Vec<Pending>>,
}

#[derive(Default)]
struct Abgleich {
    data_dir: PathBuf,
    settings: Value,
    lang: String,
}

fn sha1_file(p: &Path) -> Result<String> {
    let data = std::fs::read(p).with_context(|| p.display().to_string())?;
    Ok(hex::encode(Sha1::digest(&data)))
}

fn clean_path(p: &str) -> String {
    let parts: Vec<&str> = p
        .split('/')
        .filter(|s| !s.is_empty() && *s != ".")
        .collect();
    format!("/{}", parts.join("/"))
}

impl Abgleich {
    fn t(&self, de: &str, en: &str) -> String {
        if self.lang == "de" {
            de.into()
        } else {
            en.into()
        }
    }

    fn profile(&self, name: &str) -> Result<Profile> {
        let list: Vec<Profile> =
            serde_json::from_value(self.settings.get("profiles").cloned().unwrap_or(json!([])))
                .unwrap_or_default();
        list.into_iter().find(|p| p.name == name).with_context(|| {
            self.t(
                &format!("Profil „{name}“ nicht gefunden"),
                &format!("Profile '{name}' not found"),
            )
        })
    }

    /// Datei für Gedächtnis bzw. Ignorierliste eines Ziels.
    fn store_file(&self, kind: &str, profile: &str, device: i64, root: &str) -> PathBuf {
        let key = hex::encode(Sha1::digest(
            format!("{profile}\n{device}\n{root}").as_bytes(),
        ));
        self.data_dir
            .join(kind)
            .join(format!("{}.json", &key[..16]))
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

    fn pending_path(&self) -> PathBuf {
        self.data_dir.join("pending.json")
    }

    /// Quelle einlesen: lokaler Ordner (rekursiv) oder Breadbin-Liste.
    fn source_items(
        &self,
        p: &Profile,
        filter: &filter::Filter,
        host: &mut Host,
    ) -> Result<(Vec<SrcItem>, bool)> {
        if let Some(id) = p.source.strip_prefix("list:") {
            let id: i64 = id.trim().parse().context("list id")?;
            let items: Vec<Value> =
                serde_json::from_value(host.call(methods::LISTS_ITEMS, json!({"list_id": id}))?)?;
            let mut out = Vec::new();
            let mut names: HashSet<String> = HashSet::new();
            for it in items {
                let sha1 = it["sha1"].as_str().unwrap_or_default().to_string();
                let size = it["size"].as_u64().unwrap_or(0);
                let details = host.call(methods::LIBRARY_DETAILS, json!({"sha1": sha1}))?;
                let loc = &details["locations"][0];
                let raw = match loc["member"].as_str() {
                    Some(m) if !m.is_empty() => m.to_string(),
                    _ => loc["path"].as_str().unwrap_or("spiel").to_string(),
                };
                let base = raw.rsplit(['/', '\\']).next().unwrap_or(&raw);
                let mut name: String = base
                    .chars()
                    .map(|c| {
                        if c.is_control() || "/\\:*?\"<>|".contains(c) {
                            '_'
                        } else {
                            c
                        }
                    })
                    .collect();
                if name.trim().is_empty() {
                    name = format!("{}.prg", &sha1[..8.min(sha1.len())]);
                }
                if !names.insert(name.to_lowercase()) {
                    name = match name.rsplit_once('.') {
                        Some((s, e)) => format!("{s}_{}.{e}", &sha1[..8]),
                        None => format!("{name}_{}", &sha1[..8]),
                    };
                    names.insert(name.to_lowercase());
                }
                if filter.accepts(&name) {
                    out.push(SrcItem {
                        rel: name,
                        size,
                        mtime: 0,
                        sha1: Some(sha1.clone()),
                        src: SrcRef::Sha1(sha1),
                    });
                }
            }
            return Ok((out, true));
        }
        let root = PathBuf::from(&p.source);
        if p.source.is_empty() || !root.is_dir() {
            bail!(self.t(
                &format!("Quellordner fehlt: {}", p.source),
                &format!("Source folder missing: {}", p.source)
            ));
        }
        let mut out = Vec::new();
        let mut todo = vec![root.clone()];
        while let Some(dir) = todo.pop() {
            for e in std::fs::read_dir(&dir).with_context(|| dir.display().to_string())? {
                let e = e?;
                let path = e.path();
                let rel = path
                    .strip_prefix(&root)?
                    .to_string_lossy()
                    .replace('\\', "/");
                let ft = e.file_type()?;
                if ft.is_symlink() || filter::is_system(&rel) {
                    continue;
                }
                if ft.is_dir() {
                    todo.push(path);
                } else if ft.is_file() && filter.accepts(&rel) {
                    let md = e.metadata()?;
                    let mtime = md
                        .modified()
                        .ok()
                        .and_then(|m| m.duration_since(std::time::UNIX_EPOCH).ok())
                        .map(|d| d.as_secs() as i64)
                        .unwrap_or(0);
                    out.push(SrcItem {
                        rel,
                        size: md.len(),
                        mtime,
                        sha1: None,
                        src: SrcRef::Local(path),
                    });
                }
            }
        }
        out.sort_by(|a, b| a.rel.cmp(&b.rel));
        Ok((out, false))
    }

    /// Zielordner lesen; fehlt er (Elternordner lesbar, Eintrag fehlt), gilt er als leer.
    fn device_files(host: &mut Host, device: i64, root: &str) -> Result<Vec<DevFile>> {
        let entries = match host.list_dir(device, root, true) {
            Ok(e) => e,
            Err(e) => {
                let (parent, name) = root.rsplit_once('/').unwrap_or(("", root));
                let parent = if parent.is_empty() { "/" } else { parent };
                let siblings = host.list_dir(device, parent, false).map_err(|_| e)?;
                if siblings
                    .iter()
                    .any(|s| s.path.rsplit('/').next() == Some(name))
                {
                    bail!("{root}: unlesbar");
                }
                Vec::new()
            }
        };
        let prefix = format!("{}/", root.trim_end_matches('/'));
        Ok(entries
            .into_iter()
            .filter(|e| !e.is_dir)
            .filter_map(|e| {
                let rel = e.path.strip_prefix(&prefix)?.to_string();
                (!filter::is_system(&rel)).then_some(DevFile {
                    rel,
                    size: e.size,
                    modify: e.modify,
                })
            })
            .collect())
    }

    fn sync(&mut self, ctx: &Value, host: &mut Host) -> Result<ActionResult> {
        let name = ctx["profile"].as_str().unwrap_or_default();
        let unattended = ctx["unattended"].as_bool().unwrap_or(false);
        let p = self.profile(name)?;
        let filter = filter::Filter {
            include: p.include.clone(),
            formats: p.include_formats.clone(),
            exclude: p.exclude.clone(),
        };
        let mut targets: Vec<(i64, String)> = Vec::new();
        if let Some(d) = p.device
            && !p.target.trim().is_empty()
        {
            targets.push((d, clean_path(&p.target)));
        }
        for t in &p.more_targets {
            if !t.path.trim().is_empty() {
                targets.push((t.device, clean_path(&t.path)));
            }
        }
        targets.dedup();
        if targets.is_empty() {
            bail!(self.t("Im Profil fehlt ein Ziel", "The profile has no target"));
        }
        let devices = host.devices()?;
        host.progress(
            0,
            targets.len() as u64 + 1,
            &self.t("Quelle lesen", "Reading source"),
        )?;
        let (items, from_list) = self.source_items(&p, &filter, host)?;
        let mut plan = Plan {
            title: Text::new(
                &format!("Abgleich „{}“", p.name),
                &format!("Sync '{}'", p.name),
            ),
            view: "list".into(),
            roots: targets.iter().map(|(d, r)| Loc::device(*d, r)).collect(),
            ops: vec![],
            notes: vec![],
            row_actions: vec![RowAction {
                id: "ignore".into(),
                label: Text::new("In Zukunft ignorieren", "Ignore in future"),
                reasons: vec!["device_only".into(), "not_in_list".into()],
            }],
        };
        let mut pending = PendingFile::default();
        let mut next_id = 0;
        let mut identical = 0;
        for (i, (device, root)) in targets.iter().enumerate() {
            let dev = devices.iter().find(|d| d.id == *device).with_context(|| {
                self.t(
                    &format!("Gerät {device} fehlt"),
                    &format!("Device {device} missing"),
                )
            })?;
            host.progress(
                i as u64 + 1,
                targets.len() as u64 + 1,
                &format!("{} {root}", dev.name),
            )?;
            let files = Self::device_files(host, *device, root)?;
            let mem_path = self.store_file("memory", &p.name, *device, root);
            let ign_path = self.store_file("ignore", &p.name, *device, root);
            let mut mem: Memory = Self::load(&mem_path);
            let ignore: HashSet<String> =
                Self::load::<Vec<String>>(&ign_path).into_iter().collect();
            let scope = |rel: &str| filter.accepts(rel);
            let rules = Rules {
                overwrite: Overwrite::parse(&p.overwrite),
                suggest_delete: p.device_only != "ignore",
                from_list,
                unattended,
                ignore: &ignore,
                in_scope: &scope,
            };
            let mut oracle = HostOracle {
                host,
                device: *device,
                root,
                cache: HashMap::new(),
            };
            let out = regeln::plan_target(
                &items,
                &Target {
                    device: *device,
                    root,
                    has_mtime: dev.has_mtime,
                    files: &files,
                },
                &mut mem,
                &rules,
                &mut oracle,
                &mut next_id,
            )?;
            Self::save(&mem_path, &mem)?;
            identical += out.identical;
            plan.ops.extend(out.ops);
            plan.notes.extend(out.notes);
            pending
                .by_memory
                .insert(mem_path.to_string_lossy().into_owned(), out.pending);
        }
        Self::save(&self.pending_path(), &pending)?;
        let n_new = plan.ops.iter().filter(|o| o.op == OpKind::Upload).count();
        let n_chg = plan
            .ops
            .iter()
            .filter(|o| o.op == OpKind::Overwrite)
            .count();
        let n_del = plan.ops.iter().filter(|o| o.op == OpKind::Delete).count();
        let msg = Text::new(
            &format!(
                "{n_new} neu, {n_chg} geändert, {n_del} nur auf dem Gerät, {identical} als gleich erkannt, {} Hinweise",
                plan.notes.len()
            ),
            &format!(
                "{n_new} new, {n_chg} changed, {n_del} only on the device, {identical} found identical, {} notes",
                plan.notes.len()
            ),
        );
        let has_work = !plan.ops.is_empty() || !plan.notes.is_empty();
        Ok(ActionResult {
            messages: vec![msg],
            plan: has_work.then_some(plan),
            ..Default::default()
        })
    }

    fn ignore(&mut self, ctx: &Value) -> Result<ActionResult> {
        let p = self.profile(ctx["profile"].as_str().unwrap_or_default())?;
        let op: Op = serde_json::from_value(ctx["op"].clone()).context("op")?;
        let (Some(device), Some(path)) = (op.dst.device, op.dst.path.clone()) else {
            bail!("op without device path")
        };
        let mut roots: Vec<(i64, String)> = Vec::new();
        if let Some(d) = p.device {
            roots.push((d, clean_path(&p.target)));
        }
        roots.extend(
            p.more_targets
                .iter()
                .map(|t| (t.device, clean_path(&t.path))),
        );
        let (_, root) = roots
            .into_iter()
            .find(|(d, r)| *d == device && path.starts_with(&format!("{r}/")))
            .context("target not in profile")?;
        let rel = path[root.len() + 1..].to_string();
        let file = self.store_file("ignore", &p.name, device, &root);
        let mut list: Vec<String> = Self::load(&file);
        if !list.contains(&rel) {
            list.push(rel.clone());
            list.sort();
            Self::save(&file, &list)?;
        }
        Ok(ActionResult {
            messages: vec![Text::new(
                &format!("{rel} wird künftig ignoriert"),
                &format!("{rel} will be ignored from now on"),
            )],
            ..Default::default()
        })
    }
}

/// Prüfsummen: lokal rechnen, auf dem Gerät über Breadbin holen (mit Zwischenspeicher).
struct HostOracle<'a> {
    host: &'a mut Host,
    device: i64,
    root: &'a str,
    cache: HashMap<String, String>,
}

impl Oracle for HostOracle<'_> {
    fn source_sha1(&mut self, item: &SrcItem) -> Result<String> {
        if let Some(s) = &item.sha1 {
            return Ok(s.clone());
        }
        match &item.src {
            SrcRef::Local(p) => sha1_file(p),
            SrcRef::Sha1(s) => Ok(s.clone()),
        }
    }
    fn device_sha1(&mut self, rel: &str) -> Result<String> {
        if let Some(s) = self.cache.get(rel) {
            return Ok(s.clone());
        }
        let path = format!("{}/{rel}", self.root.trim_end_matches('/'));
        let s = self.host.hash(self.device, &path)?.sha1;
        self.cache.insert(rel.into(), s.clone());
        Ok(s)
    }
}

impl Plugin for Abgleich {
    fn initialize(&mut self, init: &InitParams) -> Result<()> {
        self.data_dir = PathBuf::from(&init.data_dir);
        self.settings = init.settings.clone();
        self.lang = init.lang.clone();
        Ok(())
    }

    fn run(&mut self, p: RunParams, host: &mut Host) -> Result<ActionResult> {
        match p.action.as_str() {
            "sync" => self.sync(&p.context, host),
            "ignore" => self.ignore(&p.context),
            a => bail!("unknown action {a}"),
        }
    }

    fn plan_applied(&mut self, p: AppliedParams, _host: &mut Host) -> Result<()> {
        let pending: PendingFile = Self::load(&self.pending_path());
        let ok: HashMap<String, (u64, i64)> = p
            .results
            .iter()
            .filter(|r| r.ok)
            .map(|r| (r.op_id.clone(), (r.dst_size, r.dst_modify)))
            .collect();
        for (mem_file, list) in &pending.by_memory {
            let path = PathBuf::from(mem_file);
            let mut mem: Memory = Self::load(&path);
            regeln::apply_results(&mut mem, list, &ok, &sha1_file);
            Self::save(&path, &mem)?;
        }
        let _ = std::fs::remove_file(self.pending_path());
        Ok(())
    }
}

fn main() -> Result<()> {
    serve(Abgleich::default())
}

#[cfg(test)]
mod tests {
    #[test]
    fn manifest_gueltig() {
        let m = breadbin_plugin_sdk::Manifest::parse(include_str!("../plugin.json")).unwrap();
        assert_eq!(m.id, "abgleich");
        assert!(m.actions.iter().any(|a| a.id == "sync" && a.automatic));
    }
}
