//! Die Abgleich-Regeln, ohne Ein- und Ausgabe: aus Quelle, Gerätestand und Gedächtnis
//! entstehen Operationen und Hinweise. Nachgebaut nach der Beschreibung von Ultimate64
//! FileSync (Upload-Gedächtnis, Inhaltsvergleich, Dateien nur im Ziel), ohne dessen Code.

use anyhow::Result;
use breadbin_plugin_sdk::{Loc, Note, Op, OpKind};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, HashMap, HashSet};
use std::path::PathBuf;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Overwrite {
    /// Nur wenn sich die Quelle seit dem letzten Upload geändert hat (Vorgabe).
    Changed,
    Never,
    Always,
}

impl Overwrite {
    pub fn parse(s: &str) -> Overwrite {
        match s {
            "never" => Overwrite::Never,
            "always" => Overwrite::Always,
            _ => Overwrite::Changed,
        }
    }
}

/// Woher eine Quelldatei kommt.
#[derive(Debug, Clone, PartialEq)]
pub enum SrcRef {
    Local(PathBuf),
    Sha1(String),
}

/// Eine Datei der Quelle, Pfad relativ zum Zielordner mit „/“.
#[derive(Debug, Clone, PartialEq)]
pub struct SrcItem {
    pub rel: String,
    pub size: u64,
    /// Änderungszeit (Unix-Sekunden) der lokalen Datei, 0 bei Listen.
    pub mtime: i64,
    /// Bekannte Prüfsumme (Listen), sonst `None`.
    pub sha1: Option<String>,
    pub src: SrcRef,
}

/// Eine Datei im Zielordner.
#[derive(Debug, Clone, PartialEq)]
pub struct DevFile {
    pub rel: String,
    pub size: u64,
    pub modify: i64,
}

/// Was das Gedächtnis je Zieldatei behält.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct MemEntry {
    pub src_size: u64,
    pub src_mtime: i64,
    pub src_sha1: String,
    pub dst_size: u64,
    pub dst_modify: i64,
}

pub type Memory = BTreeMap<String, MemEntry>;

/// Prüfsummen auf Anfrage (lokal rechnen bzw. vom Gerät holen).
pub trait Oracle {
    fn source_sha1(&mut self, item: &SrcItem) -> Result<String>;
    fn device_sha1(&mut self, rel: &str) -> Result<String>;
}

pub struct Target<'a> {
    pub device: i64,
    /// Zielordner, bereinigt, z. B. „/USB0/Spiele“.
    pub root: &'a str,
    /// Liefert das Gerät Dateizeiten?
    pub has_mtime: bool,
    pub files: &'a [DevFile],
}

pub struct Rules<'a> {
    pub overwrite: Overwrite,
    /// Dateien nur auf dem Gerät als (nicht angehakte) Löschung vorschlagen.
    pub suggest_delete: bool,
    /// Quelle ist eine Liste (Grund `not_in_list` statt `device_only`).
    pub from_list: bool,
    pub unattended: bool,
    pub ignore: &'a HashSet<String>,
    /// Gilt eine Gerätedatei als Teil des Abgleichs (Filter)? Andere bleiben unberührt.
    pub in_scope: &'a dyn Fn(&str) -> bool,
}

/// Wartet auf das Ergebnis: was nach erfolgreichem Schreiben ins Gedächtnis kommt.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Pending {
    pub op_id: String,
    pub rel: String,
    pub src_size: u64,
    pub src_mtime: i64,
    /// Bekannt (Liste) oder später zu rechnen (lokal).
    pub src_sha1: Option<String>,
    pub local: Option<PathBuf>,
}

#[derive(Debug, Default)]
pub struct Outcome {
    pub ops: Vec<Op>,
    pub notes: Vec<Note>,
    pub pending: Vec<Pending>,
    /// Ohne Übertragung als gleich erkannt (schon ins Gedächtnis geschrieben).
    pub identical: usize,
}

/// Disk-Abbilder, in die der C64 speichern kann – auf Geräten ohne Dateizeit per Prüfsumme prüfen.
pub fn is_disk_image(rel: &str) -> bool {
    let l = rel.to_ascii_lowercase();
    [".d64", ".d71", ".d81", ".g64"]
        .iter()
        .any(|e| l.ends_with(e))
}

fn full(root: &str, rel: &str) -> String {
    format!("{}/{}", root.trim_end_matches('/'), rel)
}

/// Plant einen Zielordner. `next_id` zählt die Operationen über alle Ziele hoch.
pub fn plan_target(
    items: &[SrcItem],
    target: &Target,
    mem: &mut Memory,
    rules: &Rules,
    oracle: &mut dyn Oracle,
    next_id: &mut usize,
) -> Result<Outcome> {
    let mut out = Outcome::default();
    // Gerätedateien nach Pfad, ohne Groß-/Kleinschreibung (FAT auf den Sticks).
    let mut by_rel: HashMap<String, &DevFile> = HashMap::new();
    for f in target.files {
        by_rel.insert(f.rel.to_lowercase(), f);
    }
    let mut seen: HashSet<String> = HashSet::new();
    let mut new_id = || {
        *next_id += 1;
        next_id.to_string()
    };
    for item in items {
        let key = item.rel.to_lowercase();
        seen.insert(key.clone());
        let dst = Loc::device(target.device, &full(target.root, &item.rel));
        let src = Some(match &item.src {
            SrcRef::Local(p) => Loc::local(&p.to_string_lossy()),
            SrcRef::Sha1(s) => Loc::sha1(s),
        });
        if item.size == 0 {
            out.notes.push(note(&dst, "empty_file"));
            continue;
        }
        let pending = |id: &str| Pending {
            op_id: id.into(),
            rel: item.rel.clone(),
            src_size: item.size,
            src_mtime: item.mtime,
            src_sha1: item.sha1.clone(),
            local: match &item.src {
                SrcRef::Local(p) => Some(p.clone()),
                SrcRef::Sha1(_) => None,
            },
        };
        let Some(dev) = by_rel.get(&key) else {
            let id = new_id();
            out.pending.push(pending(&id));
            out.ops
                .push(op(&id, OpKind::Upload, src, dst, item.size, "new", true));
            continue;
        };
        // Gerätedatei unter ihrem tatsächlichen Namen ansprechen.
        let dst = Loc::device(target.device, &full(target.root, &dev.rel));
        let mut overwrite = |out: &mut Outcome, reason: &str, src: Option<Loc>| {
            let id = new_id();
            let mut p = pending(&id);
            p.rel = dev.rel.clone();
            out.pending.push(p);
            out.ops.push(op(
                &id,
                OpKind::Overwrite,
                src,
                dst.clone(),
                item.size,
                reason,
                true,
            ));
        };
        if let Some(m) = mem.get(&dev.rel).cloned() {
            let device_changed = dev.size != m.dst_size
                || (target.has_mtime && m.dst_modify != 0 && dev.modify != m.dst_modify)
                || (!target.has_mtime
                    && is_disk_image(&dev.rel)
                    && !m.src_sha1.is_empty()
                    && oracle.device_sha1(&dev.rel)? != m.src_sha1);
            if device_changed {
                if rules.overwrite == Overwrite::Always && !rules.unattended {
                    overwrite(&mut out, "changed_on_device", src);
                } else {
                    out.notes.push(note(&dst, "changed_on_device"));
                }
                continue;
            }
            let source_changed = match &item.sha1 {
                Some(s) => !m.src_sha1.is_empty() && !s.eq_ignore_ascii_case(&m.src_sha1),
                None => false,
            } || item.size != m.src_size
                || (item.mtime != 0 && item.mtime != m.src_mtime);
            if !source_changed {
                continue;
            }
            // Zeit anders, Inhalt gleich (z. B. kopiert): nur das Gedächtnis auffrischen.
            if item.size == m.src_size
                && !m.src_sha1.is_empty()
                && oracle.source_sha1(item)? == m.src_sha1
            {
                let e = mem.get_mut(&dev.rel).expect("da");
                e.src_mtime = item.mtime;
                continue;
            }
            match rules.overwrite {
                Overwrite::Never => out.notes.push(note(&dst, "changed")),
                _ => overwrite(&mut out, "changed", src),
            }
            continue;
        }
        // Kein Gedächtnis: Inhalt vergleichen.
        let differs = if dev.size != item.size {
            true
        } else {
            let s = oracle.source_sha1(item)?;
            let d = oracle.device_sha1(&dev.rel)?;
            if s.eq_ignore_ascii_case(&d) {
                mem.insert(
                    dev.rel.clone(),
                    MemEntry {
                        src_size: item.size,
                        src_mtime: item.mtime,
                        src_sha1: s,
                        dst_size: dev.size,
                        dst_modify: dev.modify,
                    },
                );
                out.identical += 1;
                false
            } else {
                true
            }
        };
        if differs {
            match rules.overwrite {
                Overwrite::Never => out.notes.push(note(&dst, "changed")),
                _ => overwrite(&mut out, "changed", src),
            }
        }
    }
    // Nur auf dem Gerät.
    if rules.suggest_delete && !rules.unattended {
        let reason = if rules.from_list {
            "not_in_list"
        } else {
            "device_only"
        };
        let mut extra: Vec<&DevFile> = target
            .files
            .iter()
            .filter(|f| !seen.contains(&f.rel.to_lowercase()))
            .filter(|f| !rules.ignore.contains(&f.rel))
            .filter(|f| (rules.in_scope)(&f.rel))
            .collect();
        extra.sort_by(|a, b| a.rel.cmp(&b.rel));
        for f in extra {
            let id = new_id();
            out.ops.push(op(
                &id,
                OpKind::Delete,
                None,
                Loc::device(target.device, &full(target.root, &f.rel)),
                f.size,
                reason,
                false,
            ));
        }
    }
    // Gedächtnis aufräumen: Einträge zu Dateien, die es in der Quelle nicht mehr gibt.
    mem.retain(|rel, _| seen.contains(&rel.to_lowercase()));
    Ok(out)
}

fn op(
    id: &str,
    kind: OpKind,
    src: Option<Loc>,
    dst: Loc,
    size: u64,
    reason: &str,
    checked: bool,
) -> Op {
    Op {
        id: id.into(),
        op: kind,
        src,
        dst,
        size,
        reason: reason.into(),
        text: None,
        checked,
    }
}

fn note(dst: &Loc, reason: &str) -> Note {
    Note {
        path: dst.path.clone().unwrap_or_default(),
        reason: reason.into(),
        text: None,
    }
}

/// Nach dem Lauf: erfolgreiche Übertragungen ins Gedächtnis.
pub fn apply_results(
    mem: &mut Memory,
    pending: &[Pending],
    ok: &HashMap<String, (u64, i64)>,
    sha1_of_local: &dyn Fn(&std::path::Path) -> Result<String>,
) {
    for p in pending {
        let Some((size, modify)) = ok.get(&p.op_id) else {
            continue;
        };
        let sha1 = match (&p.src_sha1, &p.local) {
            (Some(s), _) => s.clone(),
            (None, Some(l)) => sha1_of_local(l).unwrap_or_default(),
            _ => String::new(),
        };
        mem.insert(
            p.rel.clone(),
            MemEntry {
                src_size: p.src_size,
                src_mtime: p.src_mtime,
                src_sha1: sha1,
                dst_size: *size,
                dst_modify: *modify,
            },
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Fake {
        src: HashMap<String, String>,
        dev: HashMap<String, String>,
        dev_calls: usize,
    }
    impl Oracle for Fake {
        fn source_sha1(&mut self, item: &SrcItem) -> Result<String> {
            Ok(item
                .sha1
                .clone()
                .unwrap_or_else(|| self.src[&item.rel].clone()))
        }
        fn device_sha1(&mut self, rel: &str) -> Result<String> {
            self.dev_calls += 1;
            Ok(self.dev[rel].clone())
        }
    }

    fn item(rel: &str, size: u64, mtime: i64) -> SrcItem {
        SrcItem {
            rel: rel.into(),
            size,
            mtime,
            sha1: None,
            src: SrcRef::Local(PathBuf::from(format!("/q/{rel}"))),
        }
    }
    fn dev(rel: &str, size: u64, modify: i64) -> DevFile {
        DevFile {
            rel: rel.into(),
            size,
            modify,
        }
    }
    fn mem_e(size: u64, mtime: i64, sha: &str, dsize: u64, dmod: i64) -> MemEntry {
        MemEntry {
            src_size: size,
            src_mtime: mtime,
            src_sha1: sha.into(),
            dst_size: dsize,
            dst_modify: dmod,
        }
    }

    fn rules<'a>(ign: &'a HashSet<String>, scope: &'a dyn Fn(&str) -> bool) -> Rules<'a> {
        Rules {
            overwrite: Overwrite::Changed,
            suggest_delete: true,
            from_list: false,
            unattended: false,
            ignore: ign,
            in_scope: scope,
        }
    }

    #[test]
    fn ultimate_mit_dateizeit() {
        let items = vec![
            item("neu.prg", 10, 1),
            item("gleich.prg", 20, 2),
            item("quelle-neu.prg", 30, 99),
            item("spielstand.d64", 174848, 4),
            item("ohne-gedaechtnis.prg", 40, 5),
            item("anders.prg", 50, 6),
            item("leer.prg", 0, 7),
            item("Gross.PRG", 60, 8),
        ];
        let files = vec![
            dev("gleich.prg", 20, 100),
            dev("quelle-neu.prg", 30, 100),
            dev("spielstand.d64", 174848, 222), // auf dem Gerät gespeichert: neue Zeit
            dev("ohne-gedaechtnis.prg", 40, 100),
            dev("anders.prg", 51, 100),
            dev("gross.prg", 60, 100),
            dev("nur-geraet.prg", 5, 100),
            dev("ignoriert.prg", 5, 100),
            dev("anderes.txt", 5, 100),
        ];
        let mut mem = Memory::new();
        mem.insert("gleich.prg".into(), mem_e(20, 2, "g", 20, 100));
        mem.insert("quelle-neu.prg".into(), mem_e(30, 3, "q", 30, 100));
        mem.insert("spielstand.d64".into(), mem_e(174848, 4, "s", 174848, 100));
        mem.insert("weg.prg".into(), mem_e(1, 1, "w", 1, 1));
        let mut o = Fake {
            src: HashMap::from([
                ("quelle-neu.prg".into(), "q2".into()),
                ("ohne-gedaechtnis.prg".into(), "x".into()),
                ("Gross.PRG".into(), "y".into()),
            ]),
            dev: HashMap::from([
                ("ohne-gedaechtnis.prg".into(), "x".into()),
                ("gross.prg".into(), "z".into()),
            ]),
            dev_calls: 0,
        };
        let ign: HashSet<String> = ["ignoriert.prg".to_string()].into();
        let scope = |r: &str| r.ends_with(".prg");
        let t = Target {
            device: 1,
            root: "/USB0/Spiele",
            has_mtime: true,
            files: &files,
        };
        let mut n = 0;
        let out = plan_target(&items, &t, &mut mem, &rules(&ign, &scope), &mut o, &mut n).unwrap();
        let ops: Vec<(String, OpKind, String, bool)> = out
            .ops
            .iter()
            .map(|o| {
                (
                    o.dst.path.clone().unwrap(),
                    o.op,
                    o.reason.clone(),
                    o.checked,
                )
            })
            .collect();
        assert_eq!(
            ops,
            vec![
                (
                    "/USB0/Spiele/neu.prg".into(),
                    OpKind::Upload,
                    "new".into(),
                    true
                ),
                (
                    "/USB0/Spiele/quelle-neu.prg".into(),
                    OpKind::Overwrite,
                    "changed".into(),
                    true
                ),
                (
                    "/USB0/Spiele/anders.prg".into(),
                    OpKind::Overwrite,
                    "changed".into(),
                    true
                ),
                (
                    "/USB0/Spiele/gross.prg".into(),
                    OpKind::Overwrite,
                    "changed".into(),
                    true
                ),
                (
                    "/USB0/Spiele/nur-geraet.prg".into(),
                    OpKind::Delete,
                    "device_only".into(),
                    false
                ),
            ]
        );
        let notes: Vec<&str> = out.notes.iter().map(|n| n.reason.as_str()).collect();
        assert_eq!(notes, ["changed_on_device", "empty_file"]);
        assert_eq!(out.identical, 1);
        assert!(mem.contains_key("ohne-gedaechtnis.prg"));
        assert!(!mem.contains_key("weg.prg"));
        assert_eq!(o.dev_calls, 2); // nur bei gleicher Größe ohne Gedächtnis
        assert_eq!(out.pending.len(), 4);
    }

    #[test]
    fn ohne_dateizeit_disk_per_pruefsumme() {
        let items = vec![item("a.d64", 174848, 1), item("b.prg", 10, 1)];
        let files = vec![dev("a.d64", 174848, 0), dev("b.prg", 10, 0)];
        let mut mem = Memory::new();
        mem.insert("a.d64".into(), mem_e(174848, 1, "alt", 174848, 0));
        mem.insert("b.prg".into(), mem_e(10, 1, "b", 10, 0));
        let mut o = Fake {
            src: HashMap::new(),
            dev: HashMap::from([("a.d64".into(), "gespeichert".into())]),
            dev_calls: 0,
        };
        let ign = HashSet::new();
        let scope = |_: &str| true;
        let t = Target {
            device: 2,
            root: "/SD/Spiele",
            has_mtime: false,
            files: &files,
        };
        let mut n = 0;
        let out = plan_target(&items, &t, &mut mem, &rules(&ign, &scope), &mut o, &mut n).unwrap();
        assert!(out.ops.is_empty());
        assert_eq!(out.notes[0].reason, "changed_on_device");
        assert_eq!(o.dev_calls, 1); // PRG nicht geprüft
    }

    #[test]
    fn nie_ueberschreiben_und_unbeaufsichtigt() {
        let items = vec![item("a.prg", 11, 2)];
        let files = vec![dev("a.prg", 10, 1), dev("x.prg", 1, 1)];
        let mut mem = Memory::new();
        let mut o = Fake {
            src: HashMap::new(),
            dev: HashMap::new(),
            dev_calls: 0,
        };
        let ign = HashSet::new();
        let scope = |_: &str| true;
        let t = Target {
            device: 1,
            root: "/USB0/S",
            has_mtime: true,
            files: &files,
        };
        let mut r = rules(&ign, &scope);
        r.overwrite = Overwrite::Never;
        r.unattended = true;
        let mut n = 0;
        let out = plan_target(&items, &t, &mut mem, &r, &mut o, &mut n).unwrap();
        assert!(out.ops.is_empty()); // keine Überschreibung, keine Löschung
        assert_eq!(out.notes[0].reason, "changed");
    }

    #[test]
    fn liste_mit_pruefsummen() {
        let mut a = item("Spiel.crt", 100, 0);
        a.sha1 = Some("neu".into());
        a.src = SrcRef::Sha1("neu".into());
        let files = vec![dev("Spiel.crt", 100, 1), dev("raus.d64", 5, 1)];
        let mut mem = Memory::new();
        mem.insert("Spiel.crt".into(), mem_e(100, 0, "alt", 100, 1));
        let mut o = Fake {
            src: HashMap::new(),
            dev: HashMap::new(),
            dev_calls: 0,
        };
        let ign = HashSet::new();
        let scope = |_: &str| true;
        let t = Target {
            device: 1,
            root: "/USB0/Fav",
            has_mtime: true,
            files: &files,
        };
        let mut r = rules(&ign, &scope);
        r.from_list = true;
        let mut n = 0;
        let out = plan_target(&[a], &t, &mut mem, &r, &mut o, &mut n).unwrap();
        assert_eq!(out.ops[0].op, OpKind::Overwrite);
        assert_eq!(out.ops[0].src, Some(Loc::sha1("neu")));
        assert_eq!(out.ops[1].reason, "not_in_list");
        assert!(!out.ops[1].checked);
    }

    #[test]
    fn ergebnisse_ins_gedaechtnis() {
        let mut mem = Memory::new();
        let pending = vec![
            Pending {
                op_id: "1".into(),
                rel: "a.prg".into(),
                src_size: 3,
                src_mtime: 9,
                src_sha1: None,
                local: Some("/q/a.prg".into()),
            },
            Pending {
                op_id: "2".into(),
                rel: "b.prg".into(),
                src_size: 4,
                src_mtime: 0,
                src_sha1: Some("bb".into()),
                local: None,
            },
        ];
        let ok = HashMap::from([("1".to_string(), (3u64, 777i64))]);
        apply_results(&mut mem, &pending, &ok, &|_| Ok("aa".into()));
        assert_eq!(mem["a.prg"], mem_e(3, 9, "aa", 3, 777));
        assert!(!mem.contains_key("b.prg"));
    }
}
