//! SID-Musik: nur lokal, in einer eigenen Datei neben der Spieledatenbank (`<name>.sids.sqlite`, beim Öffnen als
//! Schema `sid` angehängt). SIDs kommen nie in die Gemeinschaftsdaten.
//!
//! - Eingelesen werden `.sid`-Dateien aus Quellen mit Häkchen „SID-Musik einlesen“ (Spalte `sources.sids`).
//! - Angaben aus dem PSID/RSID-Kopf: Titel, Autor, Released, Unterlieder, SID-Modell, Zahl der SIDs, PAL/NTSC.
//! - HVSC-Begleitdateien: `Songlengths.md5` (Längen je Unterlied, Schlüssel MD5 der ganzen Datei; Kommentarzeilen
//!   nennen den HVSC-Pfad) und `STIL.txt` (Kommentare, Titel einzelner Unterlieder). Pfade von Hand in den
//!   Einstellungen, sonst erkannt in einer gescannten HVSC (`DOCUMENTS/` bzw. `C64Music/DOCUMENTS/`).

use crate::tr;
use anyhow::{Context, Result, bail};
use md5::{Digest, Md5};
use rusqlite::{Connection, OptionalExtension, params};
use serde::Serialize;
use std::io::Read;
use std::path::{Path, PathBuf};

/// Tabellen der SID-Datei (Schema `sid`).
pub const SCHEMA: &str = "
CREATE TABLE IF NOT EXISTS sid.sids(
    md5        TEXT PRIMARY KEY,       -- MD5 der ganzen Datei (Schlüssel der HVSC-Songlängen)
    sha1       TEXT NOT NULL,
    size       INTEGER NOT NULL,
    kind       TEXT NOT NULL,          -- PSID | RSID
    version    INTEGER NOT NULL,
    title      TEXT NOT NULL,
    author     TEXT NOT NULL,
    released   TEXT NOT NULL,
    year       TEXT,
    songs      INTEGER NOT NULL,
    start_song INTEGER NOT NULL,
    models     TEXT NOT NULL,          -- je SID: 6581 | 8580 | beide | '' (unbekannt), durch Komma getrennt
    chips      INTEGER NOT NULL,       -- 1–3
    clock      TEXT NOT NULL           -- PAL | NTSC | PAL/NTSC | ''
);
CREATE TABLE IF NOT EXISTS sid.sid_files(
    source_id INTEGER NOT NULL,
    path      TEXT NOT NULL,
    fsize     INTEGER NOT NULL,
    fmtime    INTEGER NOT NULL,
    md5       TEXT NOT NULL,
    seen      INTEGER NOT NULL,
    PRIMARY KEY(source_id, path)
);
CREATE INDEX IF NOT EXISTS sid.sid_files_md5 ON sid_files(md5);
-- Längen in Sekunden je Unterlied (durch Komma getrennt) und der HVSC-Pfad aus der Songlängen-Datei.
CREATE TABLE IF NOT EXISTS sid.sid_lengths(md5 TEXT PRIMARY KEY, lengths TEXT NOT NULL, hvsc_path TEXT);
-- STIL-Eintrag je HVSC-Pfad (Datei oder Ordner mit / am Ende), Text wie in STIL.txt.
CREATE TABLE IF NOT EXISTS sid.sid_stil(hvsc_path TEXT PRIMARY KEY, text TEXT NOT NULL);
CREATE TABLE IF NOT EXISTS sid.sid_favorites(md5 TEXT PRIMARY KEY, added INTEGER NOT NULL);
-- Stand der eingelesenen Begleitdateien: 'lengths' / 'stil' → 'Pfad|Größe|Änderungszeit'.
CREATE TABLE IF NOT EXISTS sid.sid_meta(key TEXT PRIMARY KEY, value TEXT NOT NULL);
";

/// Einstellungen (Tabelle `settings` der Spieledatenbank): von Hand gewählte Begleitdateien.
pub const SETTING_LENGTHS: &str = "sid_songlengths_path";
pub const SETTING_STIL: &str = "sid_stil_path";

/// Pfad der SID-Datei zu einer Spieledatenbank: `spiele.sqlite` → `spiele.sids.sqlite`.
pub fn db_path_for(main: &Path) -> PathBuf {
    main.with_extension("sids.sqlite")
}

/// Hängt die SID-Datei an (`ATTACH … AS sid`) und legt die Tabellen an. `None` = im Speicher (Tests).
pub fn attach(conn: &Connection, path: Option<&Path>) -> Result<()> {
    let p = path.map_or_else(
        || ":memory:".to_string(),
        |p| p.to_string_lossy().into_owned(),
    );
    conn.execute("ATTACH DATABASE ?1 AS sid", [p])?;
    if path.is_some() {
        conn.execute_batch("PRAGMA sid.journal_mode=WAL;")?;
    }
    conn.execute_batch(SCHEMA)?;
    Ok(())
}

// ---------------------------------------------------------------- Kopf

#[derive(Debug, Clone, Default, Serialize, PartialEq)]
pub struct Header {
    pub kind: String,
    pub version: u16,
    pub songs: u16,
    pub start_song: u16,
    pub title: String,
    pub author: String,
    pub released: String,
    pub models: Vec<String>,
    pub chips: u8,
    pub clock: String,
}

fn latin1(b: &[u8]) -> String {
    b.iter()
        .take_while(|&&c| c != 0)
        .map(|&c| c as char)
        .collect::<String>()
        .trim()
        .to_string()
}

/// Liest den PSID/RSID-Kopf (Offsets Big Endian, siehe PSID-Spezifikation).
pub fn parse_header(d: &[u8]) -> Result<Header> {
    if d.len() < 0x76 || !(d.starts_with(b"PSID") || d.starts_with(b"RSID")) {
        bail!(tr!("keine SID-Datei", "not a SID file"));
    }
    let be = |o: usize| u16::from_be_bytes([d[o], d[o + 1]]);
    let version = be(4);
    let songs = be(0x0E).max(1);
    let start = be(0x10);
    let start_song = if (1..=songs).contains(&start) {
        start
    } else {
        1
    };
    let mut h = Header {
        kind: String::from_utf8_lossy(&d[0..4]).into_owned(),
        version,
        songs,
        start_song,
        title: latin1(&d[0x16..0x36]),
        author: latin1(&d[0x36..0x56]),
        released: latin1(&d[0x56..0x76]),
        models: Vec::new(),
        chips: 1,
        clock: String::new(),
    };
    if version >= 2 && d.len() >= 0x7C {
        let flags = be(0x76);
        h.clock = match (flags >> 2) & 3 {
            1 => "PAL",
            2 => "NTSC",
            3 => "PAL/NTSC",
            _ => "",
        }
        .into();
        let valid = |a: u8| {
            a.is_multiple_of(2) && ((0x42..=0x7F).contains(&a) || (0xE0..=0xFE).contains(&a))
        };
        let mut addrs = vec![true];
        if version >= 3 {
            addrs.push(valid(d[0x7A]));
        }
        if version >= 4 {
            addrs.push(valid(d[0x7B]));
        }
        h.chips = addrs.iter().filter(|&&a| a).count() as u8;
        for (i, used) in addrs.iter().enumerate() {
            if !used {
                continue;
            }
            let m = (flags >> (4 + 2 * i)) & 3;
            h.models.push(
                match m {
                    1 => "6581",
                    2 => "8580",
                    3 => "6581/8580",
                    _ => "",
                }
                .into(),
            );
        }
    }
    Ok(h)
}

/// Jahr aus „Released“ (erste vier Ziffern, z. B. „1986 Hewson“ → 1986).
pub fn year_of(released: &str) -> Option<String> {
    let b = released.as_bytes();
    (0..b.len().saturating_sub(3))
        .find(|&i| {
            b[i..i + 4].iter().all(u8::is_ascii_digit)
                && (i + 4 == b.len() || !b[i + 4].is_ascii_digit())
        })
        .map(|i| released[i..i + 4].to_string())
        .filter(|y| ("1975".."2100").contains(&y.as_str()))
}

// ---------------------------------------------------------------- Scan

/// Größte SID-Datei, die gelesen wird (echte sind < 64 KB plus Kopf).
const MAX_SID: u64 = 1024 * 1024;

/// Was beim Scan einer SID-Datei passiert ist.
pub enum ScanOutcome {
    Unchanged,
    Added,
    Changed,
}

/// Trägt eine SID-Datei ein. `open` liefert den Inhalt und wird nur aufgerufen, wenn sie neu oder geändert ist.
#[allow(clippy::too_many_arguments)]
pub fn scan_file(
    conn: &Connection,
    source_id: i64,
    rel: &str,
    fsize: i64,
    fmtime: i64,
    scan_id: i64,
    open: &mut dyn FnMut(u64) -> Result<Box<dyn crate::scan::ReadSeek>>,
) -> Result<ScanOutcome> {
    let old: Option<(i64, i64)> = conn
        .prepare_cached("SELECT fsize, fmtime FROM sid.sid_files WHERE source_id = ? AND path = ?")?
        .query_row(params![source_id, rel], |r| Ok((r.get(0)?, r.get(1)?)))
        .optional()?;
    if old == Some((fsize, fmtime)) {
        conn.prepare_cached("UPDATE sid.sid_files SET seen = ? WHERE source_id = ? AND path = ?")?
            .execute(params![scan_id, source_id, rel])?;
        return Ok(ScanOutcome::Unchanged);
    }
    let mut data = Vec::new();
    open(MAX_SID)?.take(MAX_SID + 1).read_to_end(&mut data)?;
    if data.len() as u64 > MAX_SID {
        bail!(tr!(
            "zu groß für eine SID-Datei",
            "too large for a SID file"
        ));
    }
    let h = parse_header(&data)?;
    let md5 = hex::encode(Md5::digest(&data));
    let sha1 = hex::encode(sha1::Sha1::digest(&data));
    conn.prepare_cached(
        "INSERT OR IGNORE INTO sid.sids(md5, sha1, size, kind, version, title, author, released, year, songs,
                                        start_song, models, chips, clock)
         VALUES(?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?)",
    )?
    .execute(params![
        md5,
        sha1,
        data.len() as i64,
        h.kind,
        h.version,
        h.title,
        h.author,
        h.released,
        year_of(&h.released),
        h.songs,
        h.start_song,
        h.models.join(","),
        h.chips,
        h.clock
    ])?;
    conn.prepare_cached(
        "INSERT OR REPLACE INTO sid.sid_files(source_id, path, fsize, fmtime, md5, seen) VALUES(?, ?, ?, ?, ?, ?)",
    )?
    .execute(params![source_id, rel, fsize, fmtime, md5, scan_id])?;
    Ok(if old.is_some() {
        ScanOutcome::Changed
    } else {
        ScanOutcome::Added
    })
}

/// Am Ende eines vollständigen Scans: nicht mehr gesehene SIDs der Quelle entfernen. Gibt ihre Pfade zurück.
pub fn finish_scan(conn: &Connection, source_id: i64, scan_id: i64) -> Result<Vec<String>> {
    let gone: Vec<String> = conn
        .prepare("SELECT path FROM sid.sid_files WHERE source_id = ? AND seen <> ? ORDER BY path")?
        .query_map(params![source_id, scan_id], |r| r.get(0))?
        .collect::<rusqlite::Result<_>>()?;
    conn.execute(
        "DELETE FROM sid.sid_files WHERE source_id = ? AND seen <> ?",
        params![source_id, scan_id],
    )?;
    remove_orphans(conn)?;
    Ok(gone)
}

/// Alle SIDs einer Quelle vergessen (Häkchen aus, Quelle entfernt).
pub fn forget_source(conn: &Connection, source_id: i64) -> Result<()> {
    conn.execute("DELETE FROM sid.sid_files WHERE source_id = ?", [source_id])?;
    remove_orphans(conn)
}

fn remove_orphans(conn: &Connection) -> Result<()> {
    conn.execute(
        "DELETE FROM sid.sids WHERE md5 NOT IN (SELECT md5 FROM sid.sid_files)",
        [],
    )?;
    Ok(())
}

// ---------------------------------------------------------------- Songlängen und STIL

/// Zeit „m:ss[.mmm]“ (evtl. mit Zusatz wie „(G)“) in Sekunden; ab ,500 aufgerundet.
fn parse_time(t: &str) -> Option<u32> {
    let t = t.split('(').next()?.trim();
    let (m, s) = t.split_once(':')?;
    let (s, ms) = s.split_once('.').unwrap_or((s, "0"));
    let m: u32 = m.parse().ok()?;
    let s: u32 = s.parse().ok()?;
    let ms: u32 = format!("{ms:0<3}").get(..3)?.parse().ok()?;
    Some(m * 60 + s + u32::from(ms >= 500))
}

/// Einträge einer `Songlengths.md5`: (MD5, Sekunden je Unterlied, HVSC-Pfad aus der Kommentarzeile davor).
pub fn parse_songlengths(text: &str) -> Vec<(String, Vec<u32>, Option<String>)> {
    let mut out = Vec::new();
    let mut path: Option<String> = None;
    let mut pending_md5: Option<String> = None;
    let is_md5 = |s: &str| s.len() == 32 && s.bytes().all(|b| b.is_ascii_hexdigit());
    for line in text.lines() {
        let line = line.trim();
        if line.is_empty() || line.starts_with('[') {
            continue;
        }
        if let Some(c) = line.strip_prefix(';') {
            let c = c.trim();
            path = c.starts_with('/').then(|| c.to_string());
            continue;
        }
        let times = |s: &str| {
            s.split_whitespace()
                .filter_map(parse_time)
                .collect::<Vec<_>>()
        };
        if let Some((md5, rest)) = line.split_once('=') {
            let md5 = md5.trim();
            if is_md5(md5) {
                out.push((md5.to_ascii_lowercase(), times(rest), path.take()));
            } else if md5.is_empty()
                && let Some(m) = pending_md5.take()
            {
                // Altes Format: MD5 allein, Zeiten in der nächsten Zeile mit „=“.
                out.push((m, times(rest), path.take()));
            }
        } else if is_md5(line) {
            pending_md5 = Some(line.to_ascii_lowercase());
        }
    }
    out
}

/// Einträge einer `STIL.txt`: (HVSC-Pfad, Text). Pfadzeilen beginnen mit „/“, „#“ = Kommentar.
pub fn parse_stil(text: &str) -> Vec<(String, String)> {
    let mut out: Vec<(String, String)> = Vec::new();
    let mut cur: Option<(String, Vec<String>)> = None;
    let flush = |cur: &mut Option<(String, Vec<String>)>, out: &mut Vec<(String, String)>| {
        if let Some((p, lines)) = cur.take() {
            let mut lines = lines;
            while lines.last().is_some_and(|l| l.trim().is_empty()) {
                lines.pop();
            }
            if !lines.is_empty() {
                out.push((p, lines.join("\n")));
            }
        }
    };
    for raw in text.lines() {
        let line = raw.trim_end();
        if line.starts_with('#') {
            continue;
        }
        if line.starts_with('/') {
            flush(&mut cur, &mut out);
            cur = Some((line.trim().to_string(), Vec::new()));
        } else if let Some((_, lines)) = cur.as_mut() {
            if line.trim().is_empty() && lines.is_empty() {
                continue;
            }
            lines.push(line.to_string());
        }
    }
    flush(&mut cur, &mut out);
    out
}

fn stamp_of(path: &Path) -> Option<String> {
    let m = std::fs::metadata(path).ok()?;
    let mtime = m
        .modified()
        .ok()
        .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
        .map_or(0, |d| d.as_secs());
    Some(format!("{}|{}|{mtime}", path.display(), m.len()))
}

fn meta_get(conn: &Connection, key: &str) -> Result<Option<String>> {
    Ok(conn
        .query_row("SELECT value FROM sid.sid_meta WHERE key = ?", [key], |r| {
            r.get(0)
        })
        .optional()?)
}

fn meta_set(conn: &Connection, key: &str, value: &str) -> Result<()> {
    conn.execute(
        "INSERT OR REPLACE INTO sid.sid_meta(key, value) VALUES(?, ?)",
        params![key, value],
    )?;
    Ok(())
}

fn read_latin1(path: &Path) -> Result<String> {
    let bytes = std::fs::read(path)
        .with_context(|| tr!("Datei fehlt: {}", "File missing: {}", path.display()))?;
    Ok(match String::from_utf8(bytes) {
        Ok(s) => s,
        Err(e) => e.into_bytes().iter().map(|&c| c as char).collect(),
    })
}

/// Liest eine `Songlengths.md5` ein (ersetzt die bisherigen Längen). Gibt die Zahl der Einträge zurück.
pub fn import_songlengths(conn: &Connection, path: &Path) -> Result<usize> {
    let list = parse_songlengths(&read_latin1(path)?);
    if list.is_empty() {
        bail!(tr!(
            "{} enthält keine Songlängen.",
            "{} contains no song lengths.",
            path.display()
        ));
    }
    let tx = conn.unchecked_transaction()?;
    tx.execute("DELETE FROM sid.sid_lengths", [])?;
    {
        let mut st = tx.prepare(
            "INSERT OR REPLACE INTO sid.sid_lengths(md5, lengths, hvsc_path) VALUES(?, ?, ?)",
        )?;
        for (md5, secs, p) in &list {
            let l = secs
                .iter()
                .map(u32::to_string)
                .collect::<Vec<_>>()
                .join(",");
            st.execute(params![md5, l, p])?;
        }
    }
    meta_set(&tx, "lengths", &stamp_of(path).unwrap_or_default())?;
    tx.commit()?;
    Ok(list.len())
}

/// Liest eine `STIL.txt` ein (ersetzt die bisherigen Einträge). Gibt die Zahl der Einträge zurück.
pub fn import_stil(conn: &Connection, path: &Path) -> Result<usize> {
    let list = parse_stil(&read_latin1(path)?);
    if list.is_empty() {
        bail!(tr!(
            "{} enthält keine STIL-Einträge.",
            "{} contains no STIL entries.",
            path.display()
        ));
    }
    let tx = conn.unchecked_transaction()?;
    tx.execute("DELETE FROM sid.sid_stil", [])?;
    {
        let mut st =
            tx.prepare("INSERT OR REPLACE INTO sid.sid_stil(hvsc_path, text) VALUES(?, ?)")?;
        for (p, t) in &list {
            st.execute(params![p, t])?;
        }
    }
    meta_set(&tx, "stil", &stamp_of(path).unwrap_or_default())?;
    tx.commit()?;
    Ok(list.len())
}

/// Begleitdateien in einem gescannten Ordner: HVSC-Wurzel, Ordner darüber oder ein Sammelordner mit der HVSC
/// als direktem Unterordner (`SID-Tunes/HVSC 78`; bei mehreren der letzte im Alphabet, also der neueste Stand).
pub fn find_docs(root: &Path) -> (Option<PathBuf>, Option<PathBuf>) {
    let in_dir = |dir: &Path| {
        let find = |name: &str| {
            [
                "DOCUMENTS",
                "C64Music/DOCUMENTS",
                "documents",
                "C64Music/documents",
            ]
            .iter()
            .map(|d| dir.join(d).join(name))
            .find(|p| p.is_file())
        };
        (find("Songlengths.md5"), find("STIL.txt"))
    };
    let direct = in_dir(root);
    if direct.0.is_some() || direct.1.is_some() {
        return direct;
    }
    let mut subs: Vec<PathBuf> = std::fs::read_dir(root)
        .into_iter()
        .flatten()
        .filter_map(|e| e.ok())
        .filter(|e| e.file_type().is_ok_and(|t| t.is_dir()))
        .map(|e| e.path())
        .collect();
    subs.sort();
    // Beide Dateien aus demselben Ordner, damit sie zusammenpassen.
    subs.iter()
        .rev()
        .map(|d| in_dir(d))
        .find(|(l, s)| l.is_some() || s.is_some())
        .unwrap_or_default()
}

/// Stand der Begleitdateien (für die Einstellungen).
#[derive(Debug, Clone, Default, Serialize)]
pub struct DocsState {
    /// Von Hand gewählte Pfade (leer = automatisch).
    pub lengths_path: String,
    pub stil_path: String,
    /// Zuletzt eingelesene Dateien (Pfad), leer = keine.
    pub lengths_loaded: String,
    pub stil_loaded: String,
    pub lengths_count: i64,
    pub stil_count: i64,
    /// Fehlt eine gewählte Datei gerade (Netzlaufwerk ab)?
    pub lengths_missing: bool,
    pub stil_missing: bool,
    pub sids: i64,
}

pub fn docs_state(conn: &Connection) -> Result<DocsState> {
    let setting = |k| crate::db::get_setting(conn, k).map(Option::unwrap_or_default);
    let loaded = |k| -> Result<String> {
        Ok(meta_get(conn, k)?
            .and_then(|v| v.split('|').next().map(str::to_string))
            .unwrap_or_default())
    };
    let count = |t: &str| -> Result<i64> {
        Ok(conn.query_row(&format!("SELECT COUNT(*) FROM sid.{t}"), [], |r| r.get(0))?)
    };
    let lengths_path = setting(SETTING_LENGTHS)?;
    let stil_path = setting(SETTING_STIL)?;
    Ok(DocsState {
        lengths_missing: !lengths_path.is_empty() && !Path::new(&lengths_path).is_file(),
        stil_missing: !stil_path.is_empty() && !Path::new(&stil_path).is_file(),
        lengths_path,
        stil_path,
        lengths_loaded: loaded("lengths")?,
        stil_loaded: loaded("stil")?,
        lengths_count: count("sid_lengths")?,
        stil_count: count("sid_stil")?,
        sids: count("sids")?,
    })
}

/// Liest die Begleitdateien neu ein, wenn sie sich geändert haben (oder immer mit `force`). Vorrang haben die von
/// Hand gewählten Pfade, sonst die in `auto_root` gefundenen. Fehlt eine Datei, bleiben die alten Angaben stehen.
/// Gibt kurze Meldungen zurück (leer = nichts zu tun).
pub fn refresh_docs(conn: &Connection, auto_root: Option<&Path>, force: bool) -> Vec<String> {
    let (auto_l, auto_s) = auto_root.map(find_docs).unwrap_or_default();
    let mut notes = Vec::new();
    for (key, setting, auto) in [
        ("lengths", SETTING_LENGTHS, auto_l),
        ("stil", SETTING_STIL, auto_s),
    ] {
        let manual = crate::db::get_setting(conn, setting)
            .ok()
            .flatten()
            .filter(|s| !s.trim().is_empty())
            .map(PathBuf::from);
        let Some(path) = manual.or(auto) else {
            continue;
        };
        let Some(stamp) = stamp_of(&path) else {
            notes.push(tr!(
                "{} ist nicht erreichbar – die zuletzt eingelesenen Angaben bleiben.",
                "{} is not reachable – the last imported data stays.",
                path.display()
            ));
            continue;
        };
        if !force && meta_get(conn, key).ok().flatten().as_deref() == Some(stamp.as_str()) {
            continue;
        }
        let r = if key == "lengths" {
            import_songlengths(conn, &path)
                .map(|n| tr!("{n} Songlängen eingelesen.", "{n} song lengths imported."))
        } else {
            import_stil(conn, &path).map(|n| {
                tr!(
                    "{n} STIL-Einträge eingelesen.",
                    "{n} STIL entries imported."
                )
            })
        };
        notes.push(r.unwrap_or_else(|e| format!("{e:#}")));
    }
    notes
}

// ---------------------------------------------------------------- Liste und Details

#[derive(Debug, Clone, Default, serde::Deserialize)]
#[serde(default)]
pub struct SidSearch {
    pub query: String,
    pub only_favorites: bool,
    /// title (Standard), author, year, songs, length
    pub sort: String,
    pub desc: bool,
    pub limit: i64,
}

#[derive(Debug, Clone, Serialize)]
pub struct SidRow {
    pub md5: String,
    pub title: String,
    pub author: String,
    pub released: String,
    pub year: Option<String>,
    pub songs: i64,
    pub start_song: i64,
    pub models: String,
    pub chips: i64,
    pub clock: String,
    pub kind: String,
    /// Sekunden je Unterlied (leer, wenn die Songlängen ihn nicht kennen).
    pub lengths: Vec<u32>,
    pub favorite: bool,
    /// Erster Fundort (Pfad in der Quelle).
    pub path: String,
}

const SID_SELECT: &str =
    "SELECT s.md5, s.title, s.author, s.released, s.year, s.songs, s.start_song, s.models,
        s.chips, s.clock, s.kind, l.lengths,
        EXISTS(SELECT 1 FROM sid.sid_favorites fv WHERE fv.md5 = s.md5),
        (SELECT f.path FROM sid.sid_files f WHERE f.md5 = s.md5 ORDER BY f.path LIMIT 1)
     FROM sid.sids s LEFT JOIN sid.sid_lengths l ON l.md5 = s.md5";

fn sid_row(r: &rusqlite::Row) -> rusqlite::Result<SidRow> {
    let lengths: Option<String> = r.get(11)?;
    Ok(SidRow {
        md5: r.get(0)?,
        title: r.get(1)?,
        author: r.get(2)?,
        released: r.get(3)?,
        year: r.get(4)?,
        songs: r.get(5)?,
        start_song: r.get(6)?,
        models: r.get(7)?,
        chips: r.get(8)?,
        clock: r.get(9)?,
        kind: r.get(10)?,
        lengths: lengths
            .unwrap_or_default()
            .split(',')
            .filter_map(|x| x.parse().ok())
            .collect(),
        favorite: r.get(12)?,
        path: r.get::<_, Option<String>>(13)?.unwrap_or_default(),
    })
}

/// Suche über Titel, Autor, Released, Pfad und STIL-Text. Gibt (Treffer, Gesamtzahl der Treffer) zurück.
pub fn search(conn: &Connection, s: &SidSearch) -> Result<(Vec<SidRow>, i64)> {
    let escaped = s
        .query
        .trim()
        .replace('\\', "\\\\")
        .replace('%', "\\%")
        .replace('_', "\\_");
    let pattern = format!("%{escaped}%");
    let sort = match s.sort.as_str() {
        "author" => "s.author",
        "year" => "s.year",
        "songs" => "s.songs",
        "length" => "CAST(l.lengths AS INTEGER)",
        _ => "s.title",
    };
    let dir = if s.desc { "DESC" } else { "ASC" };
    let filter = "WHERE (?1 = '%%' OR s.title LIKE ?1 ESCAPE '\\' OR s.author LIKE ?1 ESCAPE '\\'
                  OR s.released LIKE ?1 ESCAPE '\\'
                  OR s.md5 IN (SELECT f.md5 FROM sid.sid_files f WHERE f.path LIKE ?1 ESCAPE '\\')
                  OR l.hvsc_path IN (SELECT st.hvsc_path FROM sid.sid_stil st WHERE st.text LIKE ?1 ESCAPE '\\'))
             AND (?2 = 0 OR EXISTS(SELECT 1 FROM sid.sid_favorites fv WHERE fv.md5 = s.md5))";
    let total: i64 = conn.query_row(
        &format!(
            "SELECT COUNT(*) FROM sid.sids s LEFT JOIN sid.sid_lengths l ON l.md5 = s.md5 {filter}"
        ),
        params![pattern, s.only_favorites as i64],
        |r| r.get(0),
    )?;
    let limit = if s.limit > 0 { s.limit } else { 2000 };
    let mut st = conn.prepare(&format!(
        "{SID_SELECT} {filter}
         ORDER BY ({sort} IS NULL OR {sort} = ''), {sort} COLLATE NOCASE {dir}, s.title COLLATE NOCASE
         LIMIT ?3"
    ))?;
    let rows = st
        .query_map(params![pattern, s.only_favorites as i64, limit], sid_row)?
        .collect::<rusqlite::Result<_>>()?;
    Ok((rows, total))
}

#[derive(Debug, Clone, Serialize)]
pub struct SidLocation {
    pub source_id: i64,
    pub source_label: String,
    pub source_kind: String,
    pub source_location: String,
    pub path: String,
}

#[derive(Debug, Clone, Serialize)]
pub struct SidDetails {
    pub row: SidRow,
    pub sha1: String,
    pub size: i64,
    pub version: i64,
    /// HVSC-Pfad (aus den Songlängen, sonst aus dem Dateipfad), leer wenn unbekannt.
    pub hvsc_path: String,
    /// STIL-Einträge: erst die Ordner darüber (Künstler), dann die Datei selbst.
    pub stil: Vec<(String, String)>,
    pub locations: Vec<SidLocation>,
}

/// HVSC-Pfad aus einem Dateipfad: ab dem ersten HVSC-Hauptordner („/MUSICIANS/…“).
fn hvsc_from_path(path: &str) -> Option<String> {
    let p = format!("/{}", path.trim_start_matches('/'));
    ["/MUSICIANS/", "/DEMOS/", "/GAMES/"]
        .iter()
        .filter_map(|d| p.find(d))
        .min()
        .map(|i| p[i..].to_string())
}

pub fn details(conn: &Connection, md5: &str) -> Result<SidDetails> {
    let row = conn
        .query_row(&format!("{SID_SELECT} WHERE s.md5 = ?"), [md5], sid_row)
        .optional()?
        .context(tr!("SID nicht in der Bibliothek", "SID not in the library"))?;
    let (sha1, size, version): (String, i64, i64) = conn.query_row(
        "SELECT sha1, size, version FROM sid.sids WHERE md5 = ?",
        [md5],
        |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
    )?;
    let locations: Vec<SidLocation> = conn
        .prepare(
            "SELECT f.source_id, s.label, s.kind, s.location, f.path FROM sid.sid_files f
             JOIN sources s ON s.id = f.source_id WHERE f.md5 = ? ORDER BY s.label, f.path",
        )?
        .query_map([md5], |r| {
            Ok(SidLocation {
                source_id: r.get(0)?,
                source_label: r.get(1)?,
                source_kind: r.get(2)?,
                source_location: r.get(3)?,
                path: r.get(4)?,
            })
        })?
        .collect::<rusqlite::Result<_>>()?;
    let from_lengths: Option<String> = conn
        .query_row(
            "SELECT hvsc_path FROM sid.sid_lengths WHERE md5 = ?",
            [md5],
            |r| r.get(0),
        )
        .optional()?
        .flatten();
    let hvsc_path = from_lengths
        .or_else(|| locations.iter().find_map(|l| hvsc_from_path(&l.path)))
        .unwrap_or_default();
    let mut stil = Vec::new();
    if !hvsc_path.is_empty() {
        // Ordner von oben nach unten (Künstler-Einträge), dann die Datei.
        let mut keys: Vec<String> = Vec::new();
        let mut acc = String::new();
        let parts: Vec<&str> = hvsc_path.trim_start_matches('/').split('/').collect();
        for (i, part) in parts.iter().enumerate() {
            acc.push('/');
            acc.push_str(part);
            keys.push(if i + 1 < parts.len() {
                format!("{acc}/")
            } else {
                acc.clone()
            });
        }
        let mut st = conn.prepare("SELECT text FROM sid.sid_stil WHERE hvsc_path = ?")?;
        for k in keys {
            if let Some(t) = st.query_row([&k], |r| r.get::<_, String>(0)).optional()? {
                stil.push((k, t));
            }
        }
    }
    Ok(SidDetails {
        row,
        sha1,
        size,
        version,
        hvsc_path,
        stil,
        locations,
    })
}

pub fn set_favorite(conn: &Connection, md5: &str, on: bool) -> Result<()> {
    if on {
        conn.execute(
            "INSERT OR IGNORE INTO sid.sid_favorites(md5, added) VALUES(?, strftime('%s','now'))",
            [md5],
        )?;
    } else {
        conn.execute("DELETE FROM sid.sid_favorites WHERE md5 = ?", [md5])?;
    }
    Ok(())
}

/// Inhalt einer SID aus der Bibliothek holen (lokaler Fundort zuerst) und die Prüfsumme kontrollieren.
pub fn read_sid(
    conn: &Connection,
    md5: &str,
    password_for: &dyn Fn(&str) -> String,
) -> Result<Vec<u8>> {
    let d = details(conn, md5)?;
    let mut locs: Vec<&SidLocation> = d.locations.iter().collect();
    locs.sort_by_key(|l| {
        !(l.source_kind == "local" && Path::new(&l.source_location).join(&l.path).is_file())
    });
    let mut last_err = None;
    for l in locs {
        let loc = crate::db::Location {
            source_id: l.source_id,
            source_label: l.source_label.clone(),
            source_kind: l.source_kind.clone(),
            source_location: l.source_location.clone(),
            path: l.path.clone(),
            member: String::new(),
            quick: false,
        };
        match crate::launch::read_location(&loc, password_for) {
            Ok(data) if hex::encode(Md5::digest(&data)) == md5 => return Ok(data),
            Ok(_) => {
                last_err = Some(anyhow::anyhow!(tr!(
                    "Datei hat sich seit dem Scan verändert: {}",
                    "File changed since the scan: {}",
                    l.path
                )))
            }
            Err(e) => last_err = Some(e),
        }
    }
    Err(last_err.unwrap_or_else(|| {
        anyhow::anyhow!(tr!(
            "Für diese SID ist kein Speicherort bekannt",
            "No storage location is known for this SID"
        ))
    }))
}

// ---------------------------------------------------------------- Abspielen

/// Spielt eine SID auf einem Ultimate ab (`runners:sidplay`). Liegt sie auf dem Gerät, von dort; sonst kommt eine
/// Kopie in den Startordner (fester Name, „Startordner leeren“ räumt sie weg). `song` ist 1-basiert.
pub fn play_on_device(
    conn: &Connection,
    md5: &str,
    song: u16,
    dev: &crate::launch::Device,
    device_password: &str,
    password_for: &dyn Fn(&str) -> String,
) -> Result<String> {
    if dev.is_bmc64() || dev.is_bmx() || dev.is_teensyrom() {
        return play_as_prg(conn, md5, song, dev, device_password, password_for);
    }
    let d = details(conn, md5)?;
    let on_device = d.locations.iter().find_map(|l| {
        let (host, root) = crate::ftp::split_location(&l.source_location)?;
        (l.source_kind == "ultimate" && host.eq_ignore_ascii_case(dev.host.trim()))
            .then(|| format!("{}/{}", root.trim_end_matches('/'), l.path))
    });
    let path = match on_device {
        Some(p) => p,
        None => {
            let data = read_sid(conn, md5, password_for)?;
            let dir = format!("/{}", dev.upload_dir.trim().trim_matches('/'));
            let mut f = crate::launch::connect(dev, device_password)?;
            let path = format!(
                "{dir}/{}",
                crate::launch::device_file_name(&d.row.title, &d.sha1, "sid")
            );
            let r = crate::launch::make_dirs(&mut f, &dir).and_then(|_| f.store(&path, &data));
            f.quit();
            r?;
            path
        }
    };
    crate::launch::Rest::new(&dev.host, device_password).sidplay(&path, song.max(1))?;
    Ok(tr!(
        "„{}“ (Stück {song}) spielt auf {}.",
        "“{}” (tune {song}) is playing on {}.",
        d.row.title,
        dev.name
    ))
}

/// Geräte ohne SID-Player (BMC64, BMX, TeensyROM): die SID wird zum PRG mit eingebautem Abspieler
/// (`sidprg`), das wie ein Spiel startet.
fn play_as_prg(
    conn: &Connection,
    md5: &str,
    song: u16,
    dev: &crate::launch::Device,
    device_password: &str,
    password_for: &dyn Fn(&str) -> String,
) -> Result<String> {
    let d = details(conn, md5)?;
    let prg = crate::sidprg::to_prg(&read_sid(conn, md5, password_for)?, song.max(1))?;
    let sha1 = hex::encode(sha1::Sha1::digest(&prg));
    let name = crate::launch::device_file_name(&format!("{} {song}", d.row.title), &sha1, "prg");
    crate::launch::run_prg_bytes(dev, device_password, &name, &prg)?;
    Ok(tr!(
        "„{}“ (Stück {song}) spielt auf {} (als Programm mit Abspieler).",
        "“{}” (tune {song}) is playing on {} (as a program with a player).",
        d.row.title,
        dev.name
    ))
}

/// `vsid` neben dem eingestellten VICE (x64sc → vsid, x64sc.app → vsid.app, x64sc.exe → vsid.exe).
pub fn vsid_for(emulator: &str) -> Option<PathBuf> {
    let p = Path::new(emulator.trim().trim_end_matches(['/', '\\']));
    let name = p.file_name()?.to_string_lossy().into_owned();
    let swapped = ["x64sc", "xscpu64", "x128", "x64"]
        .iter()
        .find(|s| name.contains(*s))
        .map(|s| name.replacen(s, "vsid", 1))?;
    let candidate = p.with_file_name(swapped);
    candidate.exists().then_some(candidate)
}

/// Programm und Argumente für vsid. `song` ist 1-basiert. Unter macOS wird bei einer `.app` das Programm im
/// Bündel direkt gestartet, damit Breadbin den Prozess später wieder beenden kann; fehlt es, geht es über `open`.
pub fn vsid_command(vsid: &Path, song: u16, file: &Path) -> (String, Vec<String>) {
    let mut args = vec![
        "-tune".to_string(),
        song.to_string(),
        file.to_string_lossy().into_owned(),
    ];
    let v = vsid.to_string_lossy().into_owned();
    if cfg!(target_os = "macos") && v.ends_with(".app") {
        let stem = vsid
            .file_stem()
            .map(|s| s.to_string_lossy().into_owned())
            .unwrap_or_default();
        let inner = vsid.join("Contents/MacOS").join(&stem);
        if inner.is_file() {
            return (inner.to_string_lossy().into_owned(), args);
        }
        let mut a = vec!["-n".into(), "-a".into(), v, "--args".into()];
        a.append(&mut args);
        ("open".into(), a)
    } else {
        (v, args)
    }
}

/// Das zuletzt von Breadbin gestartete vsid (zum Anhalten und damit nicht mehrere gleichzeitig spielen).
static VSID: std::sync::Mutex<Option<std::process::Child>> = std::sync::Mutex::new(None);

/// Beendet das von Breadbin gestartete vsid. `true`, wenn noch eines lief.
pub fn stop_vice() -> bool {
    let Some(mut child) = VSID.lock().map(|mut g| g.take()).unwrap_or(None) else {
        return false;
    };
    let running = matches!(child.try_wait(), Ok(None));
    if running {
        let _ = child.kill();
    }
    let _ = child.wait();
    running
}

/// Spielt eine SID in vsid ab (Kopie im Emulator-Ordner). Liegt kein vsid neben dem Emulator (Denise,
/// VICE ohne vsid), startet der Emulator selbst die SID als PRG mit eingebautem Abspieler.
pub fn play_in_vice(
    conn: &Connection,
    md5: &str,
    song: u16,
    emulator: &str,
    args: &str,
    dir: &Path,
    password_for: &dyn Fn(&str) -> String,
) -> Result<String> {
    let d = details(conn, md5)?;
    let song = song.max(1);
    let (program, args, how) = match vsid_for(emulator) {
        Some(vsid) => {
            let file = dir.join(crate::launch::device_file_name(
                &d.row.title,
                &d.sha1,
                "sid",
            ));
            if !file.exists() {
                let data = read_sid(conn, md5, password_for)?;
                std::fs::create_dir_all(dir)?;
                std::fs::write(&file, data)?;
            }
            let (p, a) = vsid_command(&vsid, song, &file);
            (p, a, "vsid".to_string())
        }
        None => {
            if emulator.trim().is_empty() || !Path::new(emulator.trim()).exists() {
                bail!(tr!(
                    "Emulator nicht gefunden: {emulator}",
                    "Emulator not found: {emulator}"
                ));
            }
            let prg = crate::sidprg::to_prg(&read_sid(conn, md5, password_for)?, song)?;
            let sha1 = hex::encode(sha1::Sha1::digest(&prg));
            let file = dir.join(crate::launch::device_file_name(
                &format!("{} {song}", d.row.title),
                &sha1,
                "prg",
            ));
            std::fs::create_dir_all(dir)?;
            std::fs::write(&file, &prg)?;
            let (p, a) = crate::emulator::command_line(emulator.trim(), args, &file, None);
            (p, a, crate::emulator::display_name(emulator))
        }
    };
    stop_vice();
    let child = std::process::Command::new(&program)
        .args(&args)
        .current_dir(dir)
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .spawn()
        .with_context(|| {
            tr!(
                "{how} lässt sich nicht starten: {program}",
                "Cannot start {how}: {program}"
            )
        })?;
    if let Ok(mut g) = VSID.lock() {
        *g = Some(child);
    }
    Ok(tr!(
        "„{}“ (Stück {song}) in {how} gestartet.",
        "“{}” (tune {song}) started in {how}.",
        d.row.title
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Kleine PSID v2 (Kopf 0x7C) mit `songs` Unterliedern und 4 Byte Daten.
    pub(crate) fn psid(title: &str, author: &str, released: &str, songs: u16) -> Vec<u8> {
        let mut d = vec![0u8; 0x7C];
        d[0..4].copy_from_slice(b"PSID");
        d[4..6].copy_from_slice(&2u16.to_be_bytes());
        d[6..8].copy_from_slice(&0x7Cu16.to_be_bytes());
        d[0x0E..0x10].copy_from_slice(&songs.to_be_bytes());
        d[0x10..0x12].copy_from_slice(&1u16.to_be_bytes());
        for (off, s) in [(0x16, title), (0x36, author), (0x56, released)] {
            d[off..off + s.len()].copy_from_slice(s.as_bytes());
        }
        // PAL (Bits 2–3 = 1), 8580 (Bits 4–5 = 2)
        d[0x76..0x78].copy_from_slice(&((1u16 << 2) | (2u16 << 4)).to_be_bytes());
        d.extend_from_slice(&[0x00, 0x10, 0x60, 0x60]);
        d
    }

    #[test]
    fn kopf() {
        let h = parse_header(&psid("Commando", "Rob Hubbard", "1985 Elite", 3)).unwrap();
        assert_eq!(h.title, "Commando");
        assert_eq!(h.author, "Rob Hubbard");
        assert_eq!((h.songs, h.start_song, h.chips), (3, 1, 1));
        assert_eq!(h.models, vec!["8580"]);
        assert_eq!(h.clock, "PAL");
        assert_eq!(year_of(&h.released).as_deref(), Some("1985"));
        assert_eq!(year_of("19?? Unknown"), None);
        assert_eq!(year_of("2026 Protovision"), Some("2026".into()));
        assert!(parse_header(b"PSIDxx").is_err());
        assert!(parse_header(&[0u8; 200]).is_err());
    }

    #[test]
    fn songlaengen_und_stil() {
        let text = "[Database]\n; /MUSICIANS/H/Hubbard_Rob/Commando.sid\n0123456789abcdef0123456789ABCDEF=3:37 0:02.500(G) 1:00.499\n\
                    ; /DEMOS/A-F/Alt.sid\nfedcba9876543210fedcba9876543210\n=0:30\n";
        let l = parse_songlengths(text);
        assert_eq!(l.len(), 2);
        assert_eq!(l[0].0, "0123456789abcdef0123456789abcdef");
        assert_eq!(l[0].1, vec![217, 3, 60]);
        assert_eq!(
            l[0].2.as_deref(),
            Some("/MUSICIANS/H/Hubbard_Rob/Commando.sid")
        );
        assert_eq!(
            (l[1].1.clone(), l[1].2.as_deref()),
            (vec![30], Some("/DEMOS/A-F/Alt.sid"))
        );
        let stil = "### Kopf\n/MUSICIANS/H/Hubbard_Rob/\n  BUG: nein\n\n/MUSICIANS/H/Hubbard_Rob/Commando.sid\n(#2)\n   TITLE: Hi-Score\n COMMENT: Ein Kommentar,\n          COMMENT: mit Doppelpunkt\n\n";
        let s = parse_stil(stil);
        assert_eq!(s.len(), 2);
        assert_eq!(s[0].0, "/MUSICIANS/H/Hubbard_Rob/");
        assert!(s[1].1.contains("TITLE: Hi-Score") && s[1].1.ends_with("mit Doppelpunkt"));
        assert_eq!(
            hvsc_from_path("HVSC/C64Music/MUSICIANS/H/x.sid").as_deref(),
            Some("/MUSICIANS/H/x.sid")
        );
        assert_eq!(hvsc_from_path("Musik/x.sid"), None);
    }

    #[test]
    fn scan_suche_details() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().join("HVSC");
        let music = root.join("C64Music/MUSICIANS/H/Hubbard_Rob");
        std::fs::create_dir_all(&music).unwrap();
        std::fs::create_dir_all(root.join("C64Music/DOCUMENTS")).unwrap();
        let commando = psid("Commando", "Rob Hubbard", "1985 Elite", 3);
        std::fs::write(music.join("Commando.sid"), &commando).unwrap();
        std::fs::write(
            music.join("Monty.sid"),
            psid("Monty on the Run", "Rob Hubbard", "1985 Gremlin", 1),
        )
        .unwrap();
        std::fs::write(root.join("spiel.prg"), [1u8, 8, 0, 0]).unwrap();
        let md5 = hex::encode(Md5::digest(&commando));
        std::fs::write(
            root.join("C64Music/DOCUMENTS/Songlengths.md5"),
            format!("[Database]\n; /MUSICIANS/H/Hubbard_Rob/Commando.sid\n{md5}=3:37 0:05 1:00\n"),
        )
        .unwrap();
        std::fs::write(
            root.join("C64Music/DOCUMENTS/STIL.txt"),
            "/MUSICIANS/H/Hubbard_Rob/Commando.sid\n(#2)\n   TITLE: Hi-Score Tune\n",
        )
        .unwrap();
        let conn = crate::db::open(&dir.path().join("spiele.sqlite")).unwrap();
        assert!(
            dir.path().join("spiele.sids.sqlite").is_file(),
            "eigene Datei"
        );
        let id = crate::db::add_local_source(&conn, &root).unwrap();
        let never = std::sync::atomic::AtomicBool::new(false);
        // Ohne Häkchen keine SIDs.
        let p = crate::scan::scan_local(&conn, id, &never, &mut |_| {}).unwrap();
        assert_eq!((p.read, p.sids), (1, 0));
        crate::db::set_source_sids(&conn, id, true).unwrap();
        let p = crate::scan::scan_local(&conn, id, &never, &mut |_| {}).unwrap();
        assert_eq!(p.sids, 2);
        assert_eq!(p.notes.len(), 2, "{:?}", p.notes);
        let src = crate::db::get_source(&conn, id).unwrap();
        assert_eq!(
            (src.files, src.sid_files),
            (1, 2),
            "Spiele und SIDs getrennt"
        );
        let all = |q: &str| {
            search(
                &conn,
                &SidSearch {
                    query: q.into(),
                    ..Default::default()
                },
            )
            .unwrap()
        };
        assert_eq!(all("").1, 2);
        assert_eq!(all("monty").0[0].title, "Monty on the Run");
        assert_eq!(all("hi-score").0[0].md5, md5, "Suche im STIL-Text");
        let d = details(&conn, &md5).unwrap();
        assert_eq!(d.row.lengths, vec![217, 5, 60]);
        assert_eq!(d.hvsc_path, "/MUSICIANS/H/Hubbard_Rob/Commando.sid");
        assert_eq!(d.stil.len(), 1);
        set_favorite(&conn, &md5, true).unwrap();
        let fav = search(
            &conn,
            &SidSearch {
                only_favorites: true,
                ..Default::default()
            },
        )
        .unwrap();
        assert_eq!(fav.1, 1);
        // Zweiter Scan: unverändert, Begleitdateien nicht noch einmal.
        let p = crate::scan::scan_local(&conn, id, &never, &mut |_| {}).unwrap();
        assert_eq!((p.sids, p.unchanged, p.notes.len()), (0, 3, 0));
        // Datei weg → fällt heraus; Häkchen aus → alle weg.
        std::fs::remove_file(music.join("Monty.sid")).unwrap();
        let p = crate::scan::scan_local(&conn, id, &never, &mut |_| {}).unwrap();
        assert_eq!(p.removed, 1);
        assert_eq!(all("").1, 1);
        crate::db::set_source_sids(&conn, id, false).unwrap();
        assert_eq!(all("").1, 0);
        // Die Spiele bleiben davon unberührt; nichts davon ist teilbar.
        assert_eq!(crate::db::get_source(&conn, id).unwrap().files, 1);
        // Nur SID-Musik: Spiele fallen beim nächsten Scan weg, SIDs kommen wieder.
        crate::db::set_source_sids(&conn, id, true).unwrap();
        crate::db::set_source_games(&conn, id, false).unwrap();
        let p = crate::scan::scan_local(&conn, id, &never, &mut |_| {}).unwrap();
        assert_eq!((p.sids, p.removed), (1, 1));
        let src = crate::db::get_source(&conn, id).unwrap();
        assert_eq!((src.files, src.sid_files, src.games), (0, 1, false));
    }

    #[test]
    fn begleitdateien_im_unterordner() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        assert_eq!(find_docs(root), (None, None));
        for d in ["HVSC 77/DOCUMENTS", "HVSC 78/DOCUMENTS", "X24"] {
            std::fs::create_dir_all(root.join(d)).unwrap();
        }
        for d in ["HVSC 77", "HVSC 78"] {
            std::fs::write(root.join(d).join("DOCUMENTS/Songlengths.md5"), "x").unwrap();
        }
        std::fs::write(root.join("HVSC 78/DOCUMENTS/STIL.txt"), "x").unwrap();
        let (l, s) = find_docs(root);
        assert_eq!(l, Some(root.join("HVSC 78/DOCUMENTS/Songlengths.md5")));
        assert_eq!(s, Some(root.join("HVSC 78/DOCUMENTS/STIL.txt")));
        // Direkt gewählte HVSC geht vor.
        assert_eq!(
            find_docs(&root.join("HVSC 77")).0,
            Some(root.join("HVSC 77/DOCUMENTS/Songlengths.md5"))
        );
    }

    #[test]
    fn vsid_neben_vice() {
        let dir = tempfile::tempdir().unwrap();
        let exe = if cfg!(windows) { "x64sc.exe" } else { "x64sc" };
        let vs = if cfg!(windows) { "vsid.exe" } else { "vsid" };
        std::fs::write(dir.path().join(exe), b"").unwrap();
        assert_eq!(vsid_for(&dir.path().join(exe).to_string_lossy()), None);
        std::fs::write(dir.path().join(vs), b"").unwrap();
        assert_eq!(
            vsid_for(&dir.path().join(exe).to_string_lossy()),
            Some(dir.path().join(vs))
        );
        let (p, a) = vsid_command(Path::new("/usr/bin/vsid"), 2, Path::new("/t/a.sid"));
        assert_eq!(p, "/usr/bin/vsid");
        assert_eq!(a, vec!["-tune", "2", "/t/a.sid"]);
    }
}
