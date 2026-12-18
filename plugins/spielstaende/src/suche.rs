//! Spielstände finden: im Startordner und in eingetragenen Ordnern. Ohne Breadbin testbar
//! (Prüfsummen und Bibliothek über [`Lookup`]).

use anyhow::Result;
use breadbin_plugin_sdk::{DeviceInfo, DirEntry};
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet};

const DISK_EXTS: [&str; 4] = ["d64", "d71", "d81", "g64"];

/// Zuletzt gesehener Stand einer Gerätedatei (spart erneutes Herunterladen bei gleicher Zeit/Größe).
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Seen {
    pub size: u64,
    pub modify: i64,
    pub sha1: String,
}

pub trait Lookup {
    /// SHA-1 einer Gerätedatei (lädt sie herunter).
    fn sha1(&mut self, device: i64, path: &str) -> Result<String>;
    /// Welche dieser Prüfsummen kennt die Bibliothek?
    fn known(&mut self, sha1s: &[String]) -> Result<HashSet<String>>;
}

/// Gefundener Spielstand.
#[derive(Debug, Clone, PartialEq)]
pub struct Candidate {
    pub device: i64,
    pub device_name: String,
    pub path: String,
    pub size: u64,
    pub sha1: String,
    /// Pfad unterhalb des Zielordners, mit `/` getrennt.
    pub target: String,
}

pub fn clean_path(p: &str) -> String {
    let parts: Vec<&str> = p
        .split('/')
        .filter(|s| !s.is_empty() && *s != "." && *s != "..")
        .collect();
    format!("/{}", parts.join("/"))
}

pub fn looks_unreachable(msg: &str) -> bool {
    let m = msg.to_lowercase();
    m.contains("nicht erreichbar")
        || m.contains("not reachable")
        || m.contains("unreachable")
        || m.contains("timed out")
        || m.contains("connection refused")
}

/// Teil eines Dateinamens für Windows, macOS und Linux unbedenklich machen.
pub fn safe(part: &str) -> String {
    let s: String = part
        .chars()
        .map(|c| {
            if c.is_control() || "/\\:*?\"<>|".contains(c) {
                '_'
            } else {
                c
            }
        })
        .collect();
    let s = s.trim().trim_end_matches('.').trim().to_string();
    if s.is_empty() { "_".into() } else { s }
}

/// Einfacher Mustervergleich mit `*` und `?`, ohne Groß-/Kleinschreibung.
pub fn glob(pattern: &str, text: &str) -> bool {
    let p: Vec<char> = pattern.to_lowercase().chars().collect();
    let t: Vec<char> = text.to_lowercase().chars().collect();
    let (mut pi, mut ti) = (0, 0);
    let (mut star, mut mark) = (None, 0);
    while ti < t.len() {
        if pi < p.len() && (p[pi] == '?' || p[pi] == t[ti]) {
            pi += 1;
            ti += 1;
        } else if pi < p.len() && p[pi] == '*' {
            star = Some(pi);
            mark = ti;
            pi += 1;
        } else if let Some(s) = star {
            pi = s + 1;
            mark += 1;
            ti = mark;
        } else {
            return false;
        }
    }
    while pi < p.len() && p[pi] == '*' {
        pi += 1;
    }
    pi == p.len()
}

fn is_system(name: &str) -> bool {
    let l = name.to_lowercase();
    l.starts_with("._") || l == ".ds_store" || l == "thumbs.db" || l == "desktop.ini"
}

fn split_ext(name: &str) -> (&str, &str) {
    match name.rsplit_once('.') {
        Some((s, e)) if !s.is_empty() => (s, e),
        _ => (name, ""),
    }
}

/// `Titel_1a2b3c4d.d64` → (`Titel`, `1a2b3c4d`, `d64`), nur für Disketten, die Breadbin ablegt.
pub fn breadbin_disk(name: &str) -> Option<(String, String, String)> {
    let (stem, ext) = split_ext(name);
    let ext = ext.to_lowercase();
    if !DISK_EXTS.contains(&ext.as_str()) {
        return None;
    }
    let (title, hash) = stem.rsplit_once('_')?;
    if hash.len() != 8
        || !hash
            .chars()
            .all(|c| c.is_ascii_hexdigit() && !c.is_ascii_uppercase())
    {
        return None;
    }
    let title = title.replace('_', " ");
    let title = if title.trim().is_empty() {
        "Spiel".to_string()
    } else {
        title.trim().to_string()
    };
    Some((title, hash.to_string(), ext))
}

/// SHA-1 holen, bei unveränderter Größe und Zeit aus dem Gedächtnis.
fn sha1_of(
    dev: &DeviceInfo,
    e: &DirEntry,
    seen: &mut HashMap<String, Seen>,
    lookup: &mut dyn Lookup,
) -> Result<String> {
    let key = format!("{}\t{}", dev.id, e.path);
    if e.modify > 0
        && let Some(s) = seen.get(&key)
        && s.size == e.size
        && s.modify == e.modify
        && !s.sha1.is_empty()
    {
        return Ok(s.sha1.clone());
    }
    let sha1 = lookup.sha1(dev.id, &e.path)?;
    seen.insert(
        key,
        Seen {
            size: e.size,
            modify: e.modify,
            sha1: sha1.clone(),
        },
    );
    Ok(sha1)
}

/// Startordner: Disketten von Breadbin, deren Inhalt nicht mehr zur Prüfsumme im Namen passt.
pub fn launch_dir(
    dev: &DeviceInfo,
    dir: &str,
    entries: &[DirEntry],
    seen: &mut HashMap<String, Seen>,
    lookup: &mut dyn Lookup,
) -> Result<Vec<Candidate>> {
    let prefix = format!("{}/", dir.trim_end_matches('/'));
    let mut out = Vec::new();
    for e in entries.iter().filter(|e| !e.is_dir && e.size > 0) {
        let Some(name) = e.path.strip_prefix(&prefix).filter(|n| !n.contains('/')) else {
            continue;
        };
        let Some((title, hash, ext)) = breadbin_disk(name) else {
            continue;
        };
        let sha1 = sha1_of(dev, e, seen, lookup)?;
        if sha1.starts_with(&hash) {
            continue;
        }
        out.push(Candidate {
            device: dev.id,
            device_name: dev.name.clone(),
            path: e.path.clone(),
            size: e.size,
            target: format!(
                "{}/{} ({}).{ext}",
                safe(&dev.name),
                safe(&title),
                &sha1[..8]
            ),
            sha1,
        });
    }
    Ok(out)
}

/// Eingetragener Ordner (rekursiv): Dateien nach Muster, die die Bibliothek nicht kennt.
pub fn folder(
    dev: &DeviceInfo,
    dir: &str,
    entries: &[DirEntry],
    patterns: &[String],
    seen: &mut HashMap<String, Seen>,
    lookup: &mut dyn Lookup,
) -> Result<Vec<Candidate>> {
    let prefix = format!("{}/", dir.trim_end_matches('/'));
    let pats: Vec<&str> = patterns
        .iter()
        .map(|p| p.trim())
        .filter(|p| !p.is_empty())
        .collect();
    let mut files: Vec<(&DirEntry, String, String)> = Vec::new();
    for e in entries.iter().filter(|e| !e.is_dir && e.size > 0) {
        let Some(rel) = e.path.strip_prefix(&prefix) else {
            continue;
        };
        if rel.split('/').any(is_system) {
            continue;
        }
        let name = rel.rsplit('/').next().unwrap_or(rel);
        if !pats.is_empty() && !pats.iter().any(|p| glob(p, name) || glob(p, rel)) {
            continue;
        }
        let sha1 = sha1_of(dev, e, seen, lookup)?;
        files.push((e, rel.to_string(), sha1));
    }
    let sha1s: Vec<String> = files.iter().map(|(_, _, s)| s.clone()).collect();
    let known = if sha1s.is_empty() {
        HashSet::new()
    } else {
        lookup.known(&sha1s)?
    };
    let base: Vec<String> = dir.split('/').filter(|s| !s.is_empty()).map(safe).collect();
    Ok(files
        .into_iter()
        .filter(|(_, _, s)| !known.contains(s))
        .map(|(e, rel, sha1)| {
            let mut parts = base.clone();
            let segs: Vec<&str> = rel.split('/').collect();
            parts.extend(segs[..segs.len() - 1].iter().map(|s| safe(s)));
            let (stem, ext) = split_ext(segs[segs.len() - 1]);
            let file = if ext.is_empty() {
                format!("{} ({})", safe(stem), &sha1[..8])
            } else {
                format!("{} ({}).{}", safe(stem), &sha1[..8], safe(ext))
            };
            Candidate {
                device: dev.id,
                device_name: dev.name.clone(),
                path: e.path.clone(),
                size: e.size,
                target: format!("{}/{}/{file}", safe(&dev.name), parts.join("/")),
                sha1,
            }
        })
        .collect())
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Fake {
        files: HashMap<String, String>,
        library: HashSet<String>,
        hashed: usize,
    }

    impl Lookup for Fake {
        fn sha1(&mut self, _device: i64, path: &str) -> Result<String> {
            self.hashed += 1;
            Ok(self.files[path].clone())
        }
        fn known(&mut self, sha1s: &[String]) -> Result<HashSet<String>> {
            Ok(sha1s
                .iter()
                .filter(|s| self.library.contains(*s))
                .cloned()
                .collect())
        }
    }

    fn dev() -> DeviceInfo {
        DeviceInfo {
            id: 7,
            name: "Elite II".into(),
            kind: "ultimate".into(),
            host: "192.0.2.1".into(),
            upload_dir: "/USB0/Breadbin".into(),
            has_mtime: true,
        }
    }

    fn entry(path: &str, modify: i64) -> DirEntry {
        DirEntry {
            path: path.into(),
            is_dir: false,
            size: 174848,
            modify,
        }
    }

    fn sha(prefix: &str) -> String {
        format!("{prefix:0<40}")
    }

    #[test]
    fn startordner() {
        let mut f = Fake {
            files: HashMap::from([
                (
                    "/USB0/Breadbin/Pirates_1a2b3c4d.d64".into(),
                    sha("1a2b3c4d"),
                ),
                ("/USB0/Breadbin/Elite_aaaabbbb.d64".into(), sha("ffff0000")),
                ("/USB0/Breadbin/Modul_aaaabbbb.crt".into(), sha("12345678")),
            ]),
            library: HashSet::new(),
            hashed: 0,
        };
        let entries = vec![
            entry("/USB0/Breadbin/Pirates_1a2b3c4d.d64", 1),
            entry("/USB0/Breadbin/Elite_aaaabbbb.d64", 1),
            entry("/USB0/Breadbin/Modul_aaaabbbb.crt", 1),
            entry("/USB0/Breadbin/frei.d64", 1),
        ];
        let mut seen = HashMap::new();
        let c = launch_dir(&dev(), "/USB0/Breadbin", &entries, &mut seen, &mut f).unwrap();
        assert_eq!(c.len(), 1);
        assert_eq!(c[0].path, "/USB0/Breadbin/Elite_aaaabbbb.d64");
        assert_eq!(c[0].target, "Elite II/Elite (ffff0000).d64");
        assert_eq!(f.hashed, 2);
        // Zweiter Lauf mit gleicher Zeit: nichts neu herunterladen.
        launch_dir(&dev(), "/USB0/Breadbin", &entries, &mut seen, &mut f).unwrap();
        assert_eq!(f.hashed, 2);
        // Geänderte Zeit: neu prüfen.
        let entries2 = vec![entry("/USB0/Breadbin/Elite_aaaabbbb.d64", 2)];
        launch_dir(&dev(), "/USB0/Breadbin", &entries2, &mut seen, &mut f).unwrap();
        assert_eq!(f.hashed, 3);
    }

    #[test]
    fn eigener_ordner() {
        let mut f = Fake {
            files: HashMap::from([
                ("/USB0/Spiele/Bard/Bard1.d64".into(), sha("aaaa")),
                ("/USB0/Spiele/Bard/Charakter.d64".into(), sha("bbbb")),
                ("/USB0/Spiele/x.prg".into(), sha("cccc")),
            ]),
            library: HashSet::from([sha("aaaa")]),
            hashed: 0,
        };
        let entries = vec![
            entry("/USB0/Spiele/Bard/Bard1.d64", 1),
            entry("/USB0/Spiele/Bard/Charakter.d64", 1),
            entry("/USB0/Spiele/x.prg", 1),
            entry("/USB0/Spiele/Bard/._Charakter.d64", 1),
        ];
        let mut seen = HashMap::new();
        let c = folder(
            &dev(),
            "/USB0/Spiele",
            &entries,
            &["*.d64".into()],
            &mut seen,
            &mut f,
        )
        .unwrap();
        assert_eq!(c.len(), 1);
        assert_eq!(
            c[0].target,
            "Elite II/USB0/Spiele/Bard/Charakter (bbbb0000).d64"
        );
    }

    #[test]
    fn namen() {
        assert_eq!(
            breadbin_disk("Last_Ninja_2_0123abcd.d64"),
            Some(("Last Ninja 2".into(), "0123abcd".into(), "d64".into()))
        );
        assert_eq!(breadbin_disk("Spiel_0123ABCD.d64"), None);
        assert_eq!(breadbin_disk("Spiel_0123abcd.prg"), None);
        assert_eq!(safe("a:b?c. "), "a_b_c");
        assert_eq!(clean_path("//USB0/../Spiele/"), "/USB0/Spiele");
        assert!(looks_unreachable("Gerät x ist nicht erreichbar"));
    }
}
