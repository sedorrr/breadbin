//! Welche Dateien zum Abgleich gehören: Systemdateien, Sicherungen, Muster und Formate.

/// Betriebssystem-Metadateien und -ordner, die nie abgeglichen werden.
const SYSTEM: [&str; 7] = [
    ".ds_store",
    "thumbs.db",
    "desktop.ini",
    "system volume information",
    "lost+found",
    ".documentrevisions-v100",
    ".trashes",
];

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

/// Passt ein Muster auf den Dateinamen oder den relativen Pfad?
fn matches(pattern: &str, rel: &str) -> bool {
    let pattern = pattern.trim();
    if pattern.is_empty() {
        return false;
    }
    let name = rel.rsplit('/').next().unwrap_or(rel);
    glob(pattern, name) || glob(pattern, rel)
}

/// Vom Abgleich immer ausgenommen: Systemdateien, versteckte „._“-Dateien, Sicherungen `*.JJJJ-MM-TT_hhmmss.bak`.
pub fn is_system(rel: &str) -> bool {
    rel.split('/').any(|part| {
        let l = part.to_lowercase();
        SYSTEM.contains(&l.as_str()) || l.starts_with("._") || is_backup_name(&l)
    })
}

fn is_backup_name(l: &str) -> bool {
    let Some(stem) = l.strip_suffix(".bak") else {
        return false;
    };
    let Some((_, stamp)) = stem.rsplit_once('.') else {
        return false;
    };
    let b = stamp.as_bytes();
    b.len() == 17
        && b[4] == b'-'
        && b[7] == b'-'
        && b[10] == b'_'
        && b.iter()
            .enumerate()
            .all(|(i, c)| matches!(i, 4 | 7 | 10) || c.is_ascii_digit())
}

pub struct Filter {
    pub include: Vec<String>,
    pub formats: Vec<String>,
    pub exclude: Vec<String>,
}

impl Filter {
    /// Gehört die Datei zum Abgleich?
    pub fn accepts(&self, rel: &str) -> bool {
        if is_system(rel) {
            return false;
        }
        if self.exclude.iter().any(|p| matches(p, rel)) {
            return false;
        }
        let ext = rel
            .rsplit_once('.')
            .map(|(_, e)| e.to_lowercase())
            .unwrap_or_default();
        let fmt_ok =
            self.formats.is_empty() || self.formats.iter().any(|f| f.eq_ignore_ascii_case(&ext));
        let inc_ok = self.include.iter().all(|p| p.trim().is_empty())
            || self.include.iter().any(|p| matches(p, rel));
        fmt_ok && inc_ok
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn muster() {
        assert!(glob("*.d64", "Spiel.D64"));
        assert!(glob("a?c", "abc"));
        assert!(!glob("*.d64", "spiel.d71"));
        assert!(glob("cache/*", "cache/x/y"));
        assert!(glob("*", ""));
    }

    #[test]
    fn filter() {
        let f = Filter {
            include: vec![],
            formats: vec!["d64".into(), "crt".into()],
            exclude: vec!["Demos/*".into(), "*beta*".into()],
        };
        assert!(f.accepts("Spiele/Giana.d64"));
        assert!(!f.accepts("Spiele/Giana.prg"));
        assert!(!f.accepts("Demos/x.d64"));
        assert!(!f.accepts("Spiel-Beta.crt"));
        assert!(!f.accepts("Spiele/.DS_Store"));
        assert!(!f.accepts("._Giana.d64"));
        assert!(!f.accepts("Giana.d64.2026-09-07_143201.bak"));
        let alle = Filter {
            include: vec!["".into()],
            formats: vec![],
            exclude: vec![],
        };
        assert!(alle.accepts("readme.txt"));
        let nur = Filter {
            include: vec!["Top*".into()],
            formats: vec![],
            exclude: vec![],
        };
        assert!(nur.accepts("Top10/a.prg") && nur.accepts("x/Top.prg") && !nur.accepts("x/a.prg"));
    }
}
