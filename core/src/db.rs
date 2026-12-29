//! SQLite-Datenbank: Quellen, gefundene Dateien und deren Inhalte.
//!
//! Inhalte (`contents`) sind über die SHA-1-Prüfsumme eindeutig. Dieselbe Datei an
//! mehreren Orten ergibt mehrere Zeilen in `files`, aber nur einen Inhalt.

use crate::tr;
use anyhow::{Context, Result, bail};
use rusqlite::{Connection, OptionalExtension, params};
use serde::Serialize;
use std::path::Path;

use crate::formats::DirEntry;

const SCHEMA: &str = "
CREATE TABLE IF NOT EXISTS sources(
    id        INTEGER PRIMARY KEY,
    kind      TEXT NOT NULL,            -- 'local' (später 'ultimate')
    label     TEXT NOT NULL,
    location  TEXT NOT NULL UNIQUE,     -- Ordnerpfad bzw. Geräteadresse
    last_scan INTEGER,
    quick     INTEGER NOT NULL DEFAULT 0, -- Schnellscan: Bekanntes aus anderen Quellen übernehmen
    platform  TEXT NOT NULL DEFAULT 'c64' -- Vorgabe für Funde dieser Quelle (siehe PLATFORMS)
);
CREATE TABLE IF NOT EXISTS contents(
    sha1       TEXT PRIMARY KEY,
    md5        TEXT NOT NULL,
    crc32      TEXT NOT NULL,
    size       INTEGER NOT NULL,
    format     TEXT NOT NULL,
    image_name TEXT,
    detail     TEXT,
    platform   TEXT NOT NULL DEFAULT 'c64', -- geltender Rechner (siehe PLATFORMS und refresh_platforms)
    model      TEXT NOT NULL DEFAULT '',    -- geltendes Modell der Plattform (leer = Vorgabe)
    detected   TEXT NOT NULL DEFAULT ''     -- Rechner laut Dateikopf, nur wenn er eindeutig ist
);
-- Angabe des Nutzers zu Rechner und Modell je Inhalt (leer = automatisch). Eigene Tabelle, damit sie bleibt, auch
-- wenn die Datei vorübergehend fehlt oder neu eingelesen wird.
CREATE TABLE IF NOT EXISTS platform_choice(
    sha1     TEXT PRIMARY KEY,
    platform TEXT NOT NULL DEFAULT '',
    model    TEXT NOT NULL DEFAULT ''
);
CREATE TABLE IF NOT EXISTS entries(
    sha1   TEXT NOT NULL REFERENCES contents(sha1) ON DELETE CASCADE,
    idx    INTEGER NOT NULL,
    name   TEXT NOT NULL,
    kind   TEXT NOT NULL,
    blocks INTEGER NOT NULL,
    PRIMARY KEY(sha1, idx)
);
CREATE TABLE IF NOT EXISTS files(
    id        INTEGER PRIMARY KEY,
    source_id INTEGER NOT NULL REFERENCES sources(id) ON DELETE CASCADE,
    path      TEXT NOT NULL,            -- relativ zur Quelle, mit '/'
    member    TEXT NOT NULL DEFAULT '', -- Name im ZIP-Archiv, sonst leer
    fsize     INTEGER NOT NULL,         -- Größe und Zeit der Datei auf dem Datenträger
    fmtime    INTEGER NOT NULL,
    sha1      TEXT NOT NULL REFERENCES contents(sha1),
    title     TEXT NOT NULL,
    year      TEXT,
    publisher TEXT,
    seen      INTEGER NOT NULL,         -- Kennung des letzten Scans, der die Datei sah
    quick     INTEGER NOT NULL DEFAULT 0, -- 1 = per Schnellscan übernommen, nicht selbst gelesen
    UNIQUE(source_id, path, member)
);
CREATE INDEX IF NOT EXISTS files_sha1 ON files(sha1);
-- Angaben von Online-Datenbanken, je Inhalt; bleiben erhalten, auch wenn die Datei
-- vorübergehend fehlt (spart Abfragen beim nächsten Scan).
CREATE TABLE IF NOT EXISTS metadata(
    sha1       TEXT PRIMARY KEY,
    provider   TEXT NOT NULL,          -- 'screenscraper'
    status     TEXT NOT NULL,          -- 'ok', 'notfound' oder 'rejected' (vom Nutzer als falsch markiert)
    game_id    TEXT,
    title      TEXT,
    synopsis   TEXT,
    year       TEXT,
    publisher  TEXT,
    developer  TEXT,
    genres     TEXT,                   -- durch ', ' getrennt
    players    TEXT,
    rating     REAL,                   -- 0–20
    fetched_at INTEGER NOT NULL
);
CREATE TABLE IF NOT EXISTS media(
    sha1 TEXT NOT NULL,
    kind TEXT NOT NULL,                -- 'ss', 'sstitle', 'box-2D', weitere Szenen 'ss2'…'ss4'
    file TEXT NOT NULL,                -- Dateiname im Bilderordner der App
    PRIMARY KEY(sha1, kind)
);
CREATE TABLE IF NOT EXISTS settings(key TEXT PRIMARY KEY, value TEXT NOT NULL);
CREATE TABLE IF NOT EXISTS favorites(sha1 TEXT PRIMARY KEY, added INTEGER NOT NULL);
-- Eigene Listen („Partyspiele“) und ihre Einträge (je Fassung).
CREATE TABLE IF NOT EXISTS lists(id INTEGER PRIMARY KEY, name TEXT NOT NULL UNIQUE COLLATE NOCASE);
CREATE TABLE IF NOT EXISTS list_items(
    list_id INTEGER NOT NULL REFERENCES lists(id) ON DELETE CASCADE,
    sha1    TEXT NOT NULL,
    added   INTEGER NOT NULL,
    PRIMARY KEY(list_id, sha1)
);
-- Eigene Bewertung (0 = keine, 1–5), „durchgespielt“ und Notiz je Fassung.
-- Zusätzliche Emulator-Optionen je Spiel (für alle Fassungen gespeichert), z. B. „-ntsc -reu“,
-- getrennt nach Emulatorfamilie („vice“, „denise“ …), weil jeder Emulator andere Optionen kennt.
CREATE TABLE IF NOT EXISTS emu_game_options(
    sha1    TEXT NOT NULL,
    family  TEXT NOT NULL,
    args    TEXT NOT NULL,
    PRIMARY KEY(sha1, family)
);
CREATE TABLE IF NOT EXISTS notes(
    sha1    TEXT PRIMARY KEY,
    rating  INTEGER NOT NULL DEFAULT 0,
    done    INTEGER NOT NULL DEFAULT 0,
    note    TEXT NOT NULL DEFAULT '',
    changed INTEGER NOT NULL
);
-- Vom Nutzer aus einer Gruppe gelöste Fassungen: stehen beim Zusammenfassen allein.
CREATE TABLE IF NOT EXISTS ungrouped(sha1 TEXT PRIMARY KEY);
-- Was zuletzt an die Gemeinschaftsdatenbank eingesandt wurde: Fingerabdruck aus Angaben und Bildern.
CREATE TABLE IF NOT EXISTS submitted(sha1 TEXT PRIMARY KEY, fingerprint TEXT NOT NULL, at INTEGER NOT NULL);
-- Zuletzt eingelesener Gemeinschaftsstand je Inhalt (Vergleichsform, siehe share::Compare): damit eigene Einträge
-- spätere Verbesserungen bekommen und nur wirklich Neues eingesandt wird.
CREATE TABLE IF NOT EXISTS community(sha1 TEXT PRIMARY KEY, cmp TEXT NOT NULL);
-- Eingesandte Beiträge mit Abrufschlüssel und zuletzt abgefragtem Stand (Rückmeldung der Prüfenden).
CREATE TABLE IF NOT EXISTS submissions(
    url        TEXT NOT NULL,            -- Adresse, an die eingesandt wurde
    id         INTEGER NOT NULL,         -- Nummer des Beitrags auf dem Server
    key        TEXT NOT NULL,            -- Abrufschlüssel für status.php
    sent_at    INTEGER NOT NULL,
    games      INTEGER NOT NULL,
    status     TEXT NOT NULL DEFAULT 'neu', -- neu | angenommen | abgelehnt | unbekannt
    accepted   INTEGER,                  -- übernommene Spiele (bei angenommen)
    message    TEXT NOT NULL DEFAULT '', -- Nachricht der Prüfenden
    decided    TEXT NOT NULL DEFAULT '',
    in_db      INTEGER NOT NULL DEFAULT 0, -- in den Gemeinschaftsdaten angekommen
    seen       INTEGER NOT NULL DEFAULT 1, -- Entscheidung schon gemeldet
    checked_at INTEGER NOT NULL DEFAULT 0,
    PRIMARY KEY(url, id)
);
-- An ScreenScraper geschickte Vorschläge mit Antwort.
CREATE TABLE IF NOT EXISTS proposals(
    id       INTEGER PRIMARY KEY,
    game_id  TEXT NOT NULL,
    typ      TEXT NOT NULL,              -- modiftypeinfo bzw. modiftypemedia
    ok       INTEGER NOT NULL,
    response TEXT NOT NULL,
    sent_at  INTEGER NOT NULL
);
-- Starts auf Geräten und im Emulator (device = Gerätename bzw. „Emulator“), für „Zuletzt gestartet“ und den Startzähler.
CREATE TABLE IF NOT EXISTS launches(
    id     INTEGER PRIMARY KEY,
    sha1   TEXT NOT NULL,
    device TEXT NOT NULL,
    at     INTEGER NOT NULL
);
CREATE INDEX IF NOT EXISTS launches_sha1 ON launches(sha1);
-- Ultimate-Geräte, auf denen gestartet werden kann.
CREATE TABLE IF NOT EXISTS devices(
    id         INTEGER PRIMARY KEY,
    name       TEXT NOT NULL,
    host       TEXT NOT NULL UNIQUE,
    product    TEXT NOT NULL,
    upload_dir TEXT NOT NULL,        -- Ordner für Dateien, die zum Starten hinkopiert werden
    wifi_mac   TEXT NOT NULL DEFAULT '', -- zum Einschalten per Wake-on-WiFi
    kind       TEXT NOT NULL DEFAULT 'ultimate', -- Geräteart: ultimate | bmc64 | teensyrom | bmx
    unique_id  TEXT NOT NULL DEFAULT '', -- Kennung des Ultimate (/v1/info), zum Wiederfinden nach Adresswechsel
    mac        TEXT NOT NULL DEFAULT ''  -- MAC der zuletzt erreichten Adresse (ARP), ebenso
);
-- Plugins: eingeschaltet und Einstellungen (JSON wie im Formular). Das Manifest liegt im Plugin-Ordner.
CREATE TABLE IF NOT EXISTS plugins(
    id       TEXT PRIMARY KEY,
    enabled  INTEGER NOT NULL DEFAULT 0,
    settings TEXT NOT NULL DEFAULT '{}'
);
-- Journal ausgeführter Pläne (zum Nachsehen, für plan.applied/journal.results und zum Zurückholen).
CREATE TABLE IF NOT EXISTS plan_runs(
    id         INTEGER PRIMARY KEY,
    plugin     TEXT NOT NULL,
    title      TEXT NOT NULL,
    at         INTEGER NOT NULL,          -- Unix-Sekunden
    unattended INTEGER NOT NULL DEFAULT 0,
    job_id     INTEGER,                    -- automatischer Lauf: welcher Auftrag
    backup_dir TEXT NOT NULL DEFAULT '',
    plan       TEXT NOT NULL,              -- Plan als JSON
    restored   INTEGER NOT NULL DEFAULT 0
);
CREATE TABLE IF NOT EXISTS plan_ops(
    run_id     INTEGER NOT NULL REFERENCES plan_runs(id) ON DELETE CASCADE,
    op_id      TEXT NOT NULL,
    op         TEXT NOT NULL,
    device     INTEGER,
    path       TEXT NOT NULL DEFAULT '',   -- Gerätepfad bzw. lokaler Pfad des Ziels
    ok         INTEGER NOT NULL DEFAULT 0,
    skipped    INTEGER NOT NULL DEFAULT 0,
    error      TEXT,
    existed    INTEGER NOT NULL DEFAULT 0, -- Ziel gab es vorher schon
    backup     TEXT NOT NULL DEFAULT '',   -- Sicherung der vorherigen Datei
    dst_size   INTEGER NOT NULL DEFAULT 0,
    dst_modify INTEGER NOT NULL DEFAULT 0,
    dst_sha1   TEXT NOT NULL DEFAULT '',   -- SHA-1 des Geschriebenen (Zurückholen nur bei unverändertem Ziel)
    PRIMARY KEY(run_id, op_id)
);
-- Automatische Läufe von Plugin-Aktionen: beim Programmstart und/oder zu Uhrzeit an Wochentagen.
CREATE TABLE IF NOT EXISTS plugin_jobs(
    id        INTEGER PRIMARY KEY,
    plugin    TEXT NOT NULL,
    action    TEXT NOT NULL,
    context   TEXT NOT NULL DEFAULT '{}',
    label     TEXT NOT NULL DEFAULT '',
    enabled   INTEGER NOT NULL DEFAULT 1,
    on_start  INTEGER NOT NULL DEFAULT 0,
    days      TEXT NOT NULL DEFAULT '',    -- Wochentage 1 (Mo) … 7 (So), z. B. '135'
    time      TEXT NOT NULL DEFAULT '',    -- 'HH:MM' oder leer
    device_id INTEGER,                     -- Gerät zum Wecken/Ausschalten
    wake      INTEGER NOT NULL DEFAULT 0,
    poweroff  INTEGER NOT NULL DEFAULT 0,
    last_slot TEXT NOT NULL DEFAULT '',    -- zuletzt ausgeführter Termin 'JJJJ-MM-TT HH:MM'
    last_run  INTEGER
);
-- Werte, die Plugins in der Oberfläche zeigen (Recht ui.extend): 'col:<spalte>' je Inhalt (sha1),
-- 'card:<karte>' mit sha1 = '' (JSON {text: {de, en}, games: [{sha1, note}]}).
-- `sort`: Sortierschlüssel der Spalte (leer = nach `value`).
CREATE TABLE IF NOT EXISTS plugin_values(
    plugin TEXT NOT NULL,
    key    TEXT NOT NULL,
    sha1   TEXT NOT NULL DEFAULT '',
    value  TEXT NOT NULL,
    sort   TEXT,
    PRIMARY KEY(plugin, key, sha1)
);
";

pub fn open(path: &Path) -> Result<Connection> {
    let conn = Connection::open(path).with_context(|| {
        tr!(
            "Datenbank {} lässt sich nicht öffnen",
            "Cannot open database {}",
            path.display()
        )
    })?;
    keep_old_version(&conn, path)?;
    init(&conn)?;
    crate::sid::attach(&conn, Some(&crate::sid::db_path_for(path)))?;
    Ok(conn)
}

pub fn open_in_memory() -> Result<Connection> {
    let conn = Connection::open_in_memory()?;
    init(&conn)?;
    crate::sid::attach(&conn, None)?;
    Ok(conn)
}

/// Version des Datenbankaufbaus (`PRAGMA user_version`). Neue Spalten und Tabellen baut [`migrate`]
/// in ältere Datenbanken ein, ohne die Version zu ändern. Sie steigt nur, wenn eine ältere Fassung
/// von Breadbin die Datenbank nicht mehr richtig lesen oder beim Schreiben beschädigen würde (Spalte
/// umgedeutet, Tabelle ersetzt); solche Datenbanken öffnet eine ältere Fassung dann nicht mehr.
/// Beschreibung: `docs/Datenbank.md`.
///
/// 2 (seit 0.10.0): weitere Plattformen neben dem C64; ältere Fassungen würden sie als C64-Spiele zeigen und starten.
pub const SCHEMA_VERSION: i64 = 2;

/// Vor dem Anheben der Version einmalig eine Kopie der alten Datenbank daneben legen
/// (`spiele.vor-version-2.sqlite`): Ältere Fassungen von Breadbin öffnen die angehobene nicht mehr.
fn keep_old_version(conn: &Connection, path: &Path) -> Result<()> {
    conn.busy_timeout(std::time::Duration::from_secs(10))?;
    let filled: bool = conn.query_row(
        "SELECT EXISTS(SELECT 1 FROM sqlite_master WHERE type = 'table' AND name = 'sources')",
        [],
        |r| r.get(0),
    )?;
    if !filled || schema_version(conn)? >= SCHEMA_VERSION {
        return Ok(());
    }
    let keep = path.with_extension(format!("vor-version-{SCHEMA_VERSION}.sqlite"));
    if keep.exists() {
        return Ok(());
    }
    // Erst unter anderem Namen: Eine abgebrochene Kopie soll nicht als fertige gelten.
    let part = keep.with_extension("part");
    let _ = std::fs::remove_file(&part);
    conn.execute("VACUUM INTO ?", [part.to_string_lossy()])
        .map_err(anyhow::Error::from)
        .and_then(|_| Ok(std::fs::rename(&part, &keep)?))
        .with_context(|| {
            let _ = std::fs::remove_file(&part);
            tr!(
                "Vor dem Umstellen der Bibliothek lässt sich keine Sicherungskopie anlegen ({}). Ist genug Platz frei?",
                "Cannot create a backup copy before converting the library ({}). Is there enough free space?",
                keep.display()
            )
        })
}

/// Eine Plattform, die diese Fassung kennt.
#[derive(Debug, PartialEq, Serialize)]
pub struct Platform {
    /// Kennung in Datenbank und Austauschformat.
    pub id: &'static str,
    /// Anzeigename, in allen Sprachen gleich.
    pub name: &'static str,
    /// Systemnummer bei ScreenScraper.
    pub screenscraper: u32,
    /// Modelle (Kennung, Anzeigename), das erste ist die Vorgabe; leer = keine Auswahl.
    pub models: &'static [(&'static str, &'static str)],
    /// Übliche Ladeadresse von BASIC-Programmen; nur Abweichungen werden angezeigt.
    pub load_address: u16,
    /// VICE-Programme für diesen Rechner; das erste nimmt Breadbin von sich aus. Leer = VICE kennt ihn nicht.
    pub vice: &'static [&'static str],
}

/// Plattformen, die diese Fassung annimmt (Spalte `platform` in `contents`/`sources`, Feld `platform` im
/// Austauschformat); der C64 zuerst. Eine weitere freischalten: Zeile hier ergänzen, Kennung im Dateikopf in
/// [`crate::formats`], Emulator in [`crate::emulator`]. Kennt eine veröffentlichte Fassung sie noch nicht, muss auch
/// [`SCHEMA_VERSION`] steigen.
pub const PLATFORMS: &[Platform] = &[
    Platform {
        id: "c64",
        name: "C64",
        screenscraper: 66,
        models: &[],
        load_address: 0x0801,
        vice: &["x64sc", "x64", "x128", "xscpu64"],
    },
    Platform {
        id: "c16",
        name: "C16/Plus4",
        // ScreenScraper führt die ganze 264er-Reihe unter „Plus/4“.
        screenscraper: 99,
        models: &[("plus4", "Plus/4"), ("c16", "C16")],
        load_address: 0x1001,
        vice: &["xplus4"],
    },
    Platform {
        id: "vc20",
        name: "VC20",
        screenscraper: 73,
        // Speicherstufe, siehe `crate::vc20::Memory`. Ohne Angabe schlägt Breadbin sie je Spiel vor (`auto_memory`).
        models: &[
            ("none", "5K"),
            ("3k", "+3K"),
            ("8k", "+8K"),
            ("16k", "+16K"),
            ("24k", "+24K"),
            ("32k", "+32K"),
            ("35k", "+35K"),
            ("b5", "+8K ($A000)"),
        ],
        load_address: 0x1001,
        vice: &["xvic"],
    },
    Platform {
        id: "amiga",
        name: "Amiga",
        // Ohne AGA; ScreenScraper führt Amiga (AGA), CD32 und CDTV als eigene Systeme.
        screenscraper: 64,
        models: &[
            ("a500", "Amiga 500"),
            ("a500plus", "Amiga 500 Plus"),
            ("a600", "Amiga 600"),
            ("a1000", "Amiga 1000"),
            ("a1200", "Amiga 1200"),
            ("a2000", "Amiga 2000"),
            ("a4000", "Amiga 4000"),
            ("cd32", "Amiga CD32"),
        ],
        load_address: 0,
        // Eigene Emulatoren, siehe [`crate::amiga::Emu`].
        vice: &[],
    },
];
pub const DEFAULT_PLATFORM: &str = "c64";

/// Beschreibung einer Plattform; Unbekanntes und Leeres zählt als C64.
pub fn platform(id: &str) -> &'static Platform {
    PLATFORMS
        .iter()
        .find(|p| p.id == id)
        .unwrap_or(&PLATFORMS[0])
}

/// Plattform zum Speichern: leer → `c64`, sonst klein geschrieben; `None`, wenn diese Fassung sie nicht kennt.
pub fn normalize_platform(platform: &str) -> Option<&'static str> {
    let p = platform.trim().to_ascii_lowercase();
    if p.is_empty() {
        return Some(DEFAULT_PLATFORM);
    }
    PLATFORMS.iter().map(|x| x.id).find(|x| *x == p)
}

/// Modell zum Speichern: leer, wenn die Plattform es nicht kennt.
pub fn normalize_model(platform_id: &str, model: &str) -> &'static str {
    let m = model.trim().to_ascii_lowercase();
    platform(platform_id)
        .models
        .iter()
        .map(|x| x.0)
        .find(|x| *x == m)
        .unwrap_or_default()
}

/// Geltende Plattform eines Inhalts.
pub fn platform_of(conn: &Connection, sha1: &str) -> Result<&'static Platform> {
    let id: Option<String> = conn
        .prepare_cached("SELECT platform FROM contents WHERE sha1 = ?")?
        .query_row([sha1], |r| r.get(0))
        .optional()?;
    Ok(platform(id.as_deref().unwrap_or_default()))
}

/// Rechnet geltende Plattform und Modell aller Inhalte (oder nur von `only`) neu aus. Es zählt der Reihe nach: Angabe
/// des Nutzers, eindeutiger Dateikopf, Gemeinschaftsdaten, eine Quelle für einen anderen Rechner als den C64, sonst C64.
///
/// Wechselt die Plattform, fallen Ergebnisse weg, die ScreenScraper von selbst für das falsche System geliefert hat;
/// eigene, von Hand zugeordnete und Gemeinschaftsangaben bleiben.
pub fn refresh_platforms(conn: &Connection, only: Option<&str>) -> Result<usize> {
    let mut st = conn.prepare_cached(&format!(
        "SELECT c.sha1, c.platform, c.model,
                COALESCE(NULLIF(pc.platform, ''), NULLIF(c.detected, ''), json_extract(cm.cmp, '$.platform'),
                         (SELECT s.platform FROM files f JOIN sources s ON s.id = f.source_id
                          WHERE f.sha1 = c.sha1 AND s.platform <> '{DEFAULT_PLATFORM}' ORDER BY f.id LIMIT 1),
                         '{DEFAULT_PLATFORM}'),
                COALESCE(NULLIF(pc.model, ''), json_extract(cm.cmp, '$.model'), '')
         FROM contents c LEFT JOIN platform_choice pc ON pc.sha1 = c.sha1 LEFT JOIN community cm ON cm.sha1 = c.sha1
         {}",
        if only.is_some() { "WHERE c.sha1 = ?1" } else { "" }
    ))?;
    let params: &[&dyn rusqlite::ToSql] = match &only {
        Some(s) => &[s],
        None => &[],
    };
    let mut changed = Vec::new();
    let mut rows = st.query(params)?;
    while let Some(r) = rows.next()? {
        let (old_platform, old_model): (String, String) = (r.get(1)?, r.get(2)?);
        let new_platform = normalize_platform(&r.get::<_, String>(3)?).unwrap_or(DEFAULT_PLATFORM);
        let new_model = normalize_model(new_platform, &r.get::<_, String>(4)?);
        if new_platform != old_platform || new_model != old_model {
            changed.push((
                r.get::<_, String>(0)?,
                new_platform,
                new_model,
                new_platform != old_platform,
            ));
        }
    }
    drop(rows);
    for (sha1, platform, model, moved) in &changed {
        conn.prepare_cached("UPDATE contents SET platform = ?, model = ? WHERE sha1 = ?")?
            .execute(params![platform, model, sha1])?;
        if *moved
            && conn
                .prepare_cached(
                    "DELETE FROM metadata WHERE sha1 = ? AND status <> 'rejected'
                     AND provider IN ('screenscraper', 'screenscraper:name')",
                )?
                .execute([sha1])?
                > 0
        {
            conn.execute(
                "DELETE FROM media WHERE sha1 = ? AND file LIKE 'ss\\_%' ESCAPE '\\'",
                [sha1],
            )?;
        }
    }
    Ok(changed.len())
}

/// Angabe des Nutzers zu Rechner bzw. Modell setzen; `None` = unverändert lassen, leer = wieder automatisch.
pub fn set_platform_choice(
    conn: &Connection,
    sha1s: &[String],
    platform: Option<&str>,
    model: Option<&str>,
) -> Result<()> {
    let platform = match platform.map(str::trim) {
        Some("") => Some(""),
        Some(p) => Some(
            normalize_platform(p)
                .with_context(|| tr!("Unbekannte Plattform „{p}“", "Unknown platform “{p}”"))?,
        ),
        None => None,
    };
    let tx = conn.unchecked_transaction()?;
    for sha1 in sha1s {
        tx.prepare_cached(
            "INSERT INTO platform_choice(sha1, platform, model) VALUES(?1, COALESCE(?2, ''), COALESCE(?3, ''))
             ON CONFLICT(sha1) DO UPDATE SET platform = COALESCE(?2, platform), model = COALESCE(?3, model)",
        )?
        .execute(params![sha1, platform, model.map(|m| m.trim().to_ascii_lowercase())])?;
        tx.prepare_cached(
            "DELETE FROM platform_choice WHERE sha1 = ? AND platform = '' AND model = ''",
        )?
        .execute([sha1])?;
        refresh_platforms(&tx, Some(sha1))?;
    }
    tx.commit()?;
    Ok(())
}

/// Plattformen der Bibliothek (Inhalte und Quellen), in fester Reihenfolge. Mehr als eine → Filter und Kennzeichen.
pub fn platforms_in_use(conn: &Connection) -> Result<Vec<&'static str>> {
    let used: Vec<String> = conn
        .prepare("SELECT platform FROM contents UNION SELECT platform FROM sources")?
        .query_map([], |r| r.get(0))?
        .collect::<rusqlite::Result<_>>()?;
    Ok(PLATFORMS
        .iter()
        .map(|p| p.id)
        .filter(|p| used.iter().any(|u| u == p))
        .collect())
}

/// Zusatzhardware, die ein Inhalt braucht (Spalte `metadata.requires`, Feld `requires` im Austauschformat), in fester
/// Reihenfolge: `ultimate` = läuft nur auf dem Ultimate (Ultimate 64 Elite I/II, C64 Ultimate, 1541 Ultimate II+) aus
/// anderen Gründen (z. B. Ultimate-DOS), `ultimate_audio`, `upic`, `reu` = REU (Standardgröße), `reu16m` = REU mit 16 MB.
/// Seit 0.9.10.
pub const REQUIRES: [&str; 5] = ["ultimate", "ultimate_audio", "upic", "reu", "reu16m"];

/// Merkmale, die nur der Ultimate erfüllt (Emulatoren und andere Geräte nicht).
pub const ULTIMATE_ONLY: [&str; 3] = ["ultimate", "ultimate_audio", "upic"];

/// Zusatzhardware zum Speichern: Werte durch Komma oder Leerzeichen getrennt; Unbekanntes fällt weg (ältere Fassungen
/// lesen so Einträge neuerer), doppelte ebenfalls, `reu16m` schließt `reu` ein. Leer → `None`.
pub fn normalize_requires(list: &str) -> Option<String> {
    let given: Vec<String> = list
        .split([',', ' ', ';'])
        .map(|x| x.trim().to_ascii_lowercase().replace('-', "_"))
        .filter(|x| !x.is_empty())
        .collect();
    let has = |x: &str| given.iter().any(|g| g == x);
    let out: Vec<&str> = REQUIRES
        .iter()
        .copied()
        .filter(|r| has(r) && !(*r == "reu" && has("reu16m")))
        .collect();
    (!out.is_empty()).then(|| out.join(","))
}

/// Braucht dieser Inhalt den Ultimate (Liste wie in `metadata.requires`)?
pub fn needs_ultimate(requires: &str) -> bool {
    requires
        .split(',')
        .any(|r| ULTIMATE_ONLY.contains(&r.trim()))
}

/// Arten von Einträgen (Feld `kind` im Austauschformat). Gespeichert wird `NULL` für Spiele.
pub const KINDS: [&str; 7] = [
    "game", "demo", "intro", "music", "diskmag", "tool", "graphics",
];

/// Art zum Speichern: leer oder „game“ → `None`, sonst klein geschrieben (höchstens 20 Zeichen a–z).
pub fn normalize_kind(kind: &str) -> Option<String> {
    let k = kind.trim().to_ascii_lowercase();
    (!k.is_empty() && k != "game" && k.len() <= 20 && k.bytes().all(|b| b.is_ascii_lowercase()))
        .then_some(k)
}

/// Datenbankaufbau-Version einer offenen Datenbank (0 = vor der Einführung, Stand bis 0.9.4).
pub fn schema_version(conn: &Connection) -> Result<i64> {
    Ok(conn.query_row("PRAGMA user_version", [], |r| r.get(0))?)
}

fn init(conn: &Connection) -> Result<()> {
    // busy_timeout: Scan, Abruf und Oberfläche schreiben über eigene Verbindungen.
    // temp_store: Zwischendaten beim Sortieren im Arbeitsspeicher statt auf der Platte; bei großen
    // Bibliotheken schrieb sonst jeder Aufbau der Liste mehrere hundert MB.
    conn.execute_batch(
        "PRAGMA journal_mode=WAL; PRAGMA foreign_keys=ON; PRAGMA busy_timeout=10000; PRAGMA temp_store=MEMORY;",
    )?;
    let found = schema_version(conn)?;
    if found > SCHEMA_VERSION {
        bail!(tr!(
            "Die Bibliothek stammt aus einer neueren Fassung von Breadbin (Datenbank-Version {found}). Bitte Breadbin aktualisieren.",
            "The library comes from a newer version of Breadbin (database version {found}). Please update Breadbin."
        ));
    }
    conn.execute_batch(SCHEMA)?;
    migrate(conn)?;
    if found < SCHEMA_VERSION {
        conn.execute_batch(&format!("PRAGMA user_version = {SCHEMA_VERSION}"))?;
    }
    Ok(())
}

/// Spalten, die nach dem ersten Stand dazugekommen sind, in ältere Datenbanken einbauen.
fn migrate(conn: &Connection) -> Result<()> {
    let has_column = |table: &str, column: &str| -> Result<bool> {
        let mut st = conn.prepare(&format!("PRAGMA table_info({table})"))?;
        let names: Vec<String> = st.query_map([], |r| r.get(1))?.collect::<Result<_, _>>()?;
        Ok(names.iter().any(|n| n == column))
    };
    if !has_column("devices", "wifi_mac")? {
        conn.execute_batch("ALTER TABLE devices ADD COLUMN wifi_mac TEXT NOT NULL DEFAULT ''")?;
    }
    if !has_column("devices", "kind")? {
        conn.execute_batch("ALTER TABLE devices ADD COLUMN kind TEXT NOT NULL DEFAULT 'ultimate'")?;
    }
    if !has_column("devices", "unique_id")? {
        conn.execute_batch("ALTER TABLE devices ADD COLUMN unique_id TEXT NOT NULL DEFAULT ''")?;
    }
    if !has_column("devices", "mac")? {
        conn.execute_batch("ALTER TABLE devices ADD COLUMN mac TEXT NOT NULL DEFAULT ''")?;
    }
    if !has_column("sources", "quick")? {
        conn.execute_batch("ALTER TABLE sources ADD COLUMN quick INTEGER NOT NULL DEFAULT 0")?;
    }
    // SID-Musik einlesen (seit 0.9.10; die SIDs selbst stehen in der eigenen Datei, siehe crate::sid).
    if !has_column("sources", "sids")? {
        conn.execute_batch("ALTER TABLE sources ADD COLUMN sids INTEGER NOT NULL DEFAULT 0")?;
    }
    // Spiele einlesen (seit 0.9.10; aus = reine SID-Quelle, etwa eine HVSC).
    if !has_column("sources", "games")? {
        conn.execute_batch("ALTER TABLE sources ADD COLUMN games INTEGER NOT NULL DEFAULT 1")?;
    }
    // Plattform (vorbereitet seit 0.9.9): alles Bisherige ist C64.
    if !has_column("contents", "platform")? {
        conn.execute_batch("ALTER TABLE contents ADD COLUMN platform TEXT NOT NULL DEFAULT 'c64'")?;
    }
    if !has_column("sources", "platform")? {
        conn.execute_batch("ALTER TABLE sources ADD COLUMN platform TEXT NOT NULL DEFAULT 'c64'")?;
    }
    if !has_column("contents", "model")? {
        conn.execute_batch("ALTER TABLE contents ADD COLUMN model TEXT NOT NULL DEFAULT ''")?;
    }
    if !has_column("contents", "detected")? {
        // Lesbare CRTs hatten bisher immer den C64-Kopf. Als beschädigt geltende Module und Bänder können von einem
        // anderen Rechner sein: Der nächste Scan liest sie noch einmal.
        conn.execute_batch(
            "ALTER TABLE contents ADD COLUMN detected TEXT NOT NULL DEFAULT '';
             UPDATE contents SET detected = 'c64' WHERE format = 'CRT' AND detail NOT LIKE '%beschädigt%';
             UPDATE files SET fsize = -1 WHERE sha1 IN
                 (SELECT sha1 FROM contents WHERE format IN ('CRT', 'TAP') AND detail LIKE '%beschädigt%');",
        )?;
    }
    // Englische Beschreibung zu eigenen und Gemeinschaftsangaben (`synopsis` = deutsch bzw. bisheriger Text).
    if !has_column("metadata", "history")? {
        conn.execute_batch("ALTER TABLE metadata ADD COLUMN history TEXT")?;
    }
    if !has_column("metadata", "synopsis_en")? {
        conn.execute_batch("ALTER TABLE metadata ADD COLUMN synopsis_en TEXT")?;
    }
    // Art des Eintrags (NULL = Spiel) und Angaben für Demos, Intros usw.: Gruppe, Party, Platzierung.
    if !has_column("metadata", "kind")? {
        conn.execute_batch(
            "ALTER TABLE metadata ADD COLUMN kind TEXT;
             ALTER TABLE metadata ADD COLUMN grp TEXT;
             ALTER TABLE metadata ADD COLUMN party TEXT;
             ALTER TABLE metadata ADD COLUMN place INTEGER;",
        )?;
    }
    // Zusatzhardware (seit 0.9.10), siehe REQUIRES.
    if !has_column("metadata", "requires")? {
        conn.execute_batch("ALTER TABLE metadata ADD COLUMN requires TEXT")?;
    }
    if !has_column("plugin_values", "sort")? {
        conn.execute_batch("ALTER TABLE plugin_values ADD COLUMN sort TEXT")?;
    }
    if !has_column("files", "quick")? {
        conn.execute_batch("ALTER TABLE files ADD COLUMN quick INTEGER NOT NULL DEFAULT 0")?;
    }
    // Ordner eines Fundorts (Quelle + Verzeichnis, bei ZIP-Inhalten das Archiv) für Diskettenreihen;
    // ein Trigger hält ihn aktuell, damit der Scanner nichts davon wissen muss.
    if !has_column("files", "folder")? {
        conn.execute_batch(
            "ALTER TABLE files ADD COLUMN folder TEXT NOT NULL DEFAULT '';
             UPDATE files SET folder = CASE WHEN member <> '' THEN source_id || ':' || path || '/' ELSE source_id || ':' || rtrim(path, replace(path, '/', '')) END;",
        )?;
    }
    conn.execute_batch(
        "CREATE INDEX IF NOT EXISTS files_folder ON files(folder);
         CREATE INDEX IF NOT EXISTS metadata_game ON metadata(game_id);
         CREATE TRIGGER IF NOT EXISTS files_folder_ins AFTER INSERT ON files BEGIN
             UPDATE files SET folder = CASE WHEN NEW.member <> '' THEN NEW.source_id || ':' || NEW.path || '/' ELSE NEW.source_id || ':' || rtrim(NEW.path, replace(NEW.path, '/', '')) END WHERE id = NEW.id;
         END;
         CREATE TRIGGER IF NOT EXISTS files_folder_upd AFTER UPDATE OF path, member, source_id ON files BEGIN
             UPDATE files SET folder = CASE WHEN NEW.member <> '' THEN NEW.source_id || ':' || NEW.path || '/' ELSE NEW.source_id || ':' || rtrim(NEW.path, replace(NEW.path, '/', '')) END WHERE id = NEW.id;
         END;",
    )?;
    // Erste Fassung der Optionen je Spiel kannte nur VICE (unveröffentlicht, nur Testfassungen).
    let old_options: bool = conn.query_row(
        "SELECT EXISTS(SELECT 1 FROM sqlite_master WHERE type = 'table' AND name = 'emu_options')",
        [],
        |r| r.get(0),
    )?;
    if old_options {
        conn.execute_batch(
            "INSERT OR IGNORE INTO emu_game_options(sha1, family, args) SELECT sha1, 'vice', args FROM emu_options;
             DROP TABLE emu_options;",
        )?;
    }
    // Die übliche Ladeadresse $0801 wird nicht mehr angezeigt, nur Abweichungen.
    if get_setting(conn, "migr_load_0801")?.is_none() {
        conn.execute(
            "UPDATE contents SET detail = NULL WHERE detail = 'Ladeadresse $0801'",
            [],
        )?;
        set_setting(conn, "migr_load_0801", "1")?;
    }
    // Eigene Angaben zu Spielen mit ScreenScraper-Nummer stammen aus der Zeit, als der Dialog die Angaben
    // von ScreenScraper vorbelegte, ohne das zu vermerken: vorsichtshalber als „bearbeitet“ (nicht teilbar).
    if get_setting(conn, "migr_own_edited")?.is_none() {
        conn.execute("UPDATE metadata SET provider = 'own:edited' WHERE provider = 'own' AND game_id IS NOT NULL", [])?;
        set_setting(conn, "migr_own_edited", "1")?;
    }
    Ok(())
}

// ---------------------------------------------------------------- Quellen

#[derive(Debug, Clone, Serialize)]
pub struct Source {
    pub id: i64,
    pub kind: String,
    pub label: String,
    pub location: String,
    pub last_scan: Option<i64>,
    pub files: i64,
    /// Schnellscan: Dateien mit gleichem Namen und gleicher Größe wie in einer anderen Quelle
    /// werden übernommen statt gelesen.
    pub quick: bool,
    /// SID-Musik einlesen (eigene Datei, siehe [`crate::sid`]).
    pub sids: bool,
    /// Zahl der eingelesenen SIDs dieser Quelle.
    pub sid_files: i64,
    /// Spiele einlesen (aus = nur SID-Musik).
    pub games: bool,
    /// Rechner, für den die Spiele dieser Quelle sind (Kennung aus [`PLATFORMS`]).
    pub platform: String,
}

pub fn list_sources(conn: &Connection) -> Result<Vec<Source>> {
    let mut st = conn.prepare(
        "SELECT s.id, s.kind, s.label, s.location, s.last_scan,
                (SELECT COUNT(*) FROM files f WHERE f.source_id = s.id), s.quick, s.sids,
                (SELECT COUNT(*) FROM sid.sid_files sf WHERE sf.source_id = s.id), s.games, s.platform
         FROM sources s ORDER BY s.label COLLATE NOCASE",
    )?;
    let rows = st.query_map([], |r| {
        Ok(Source {
            id: r.get(0)?,
            kind: r.get(1)?,
            label: r.get(2)?,
            location: r.get(3)?,
            last_scan: r.get(4)?,
            files: r.get(5)?,
            quick: r.get(6)?,
            sids: r.get(7)?,
            sid_files: r.get(8)?,
            games: r.get(9)?,
            platform: r.get(10)?,
        })
    })?;
    Ok(rows.collect::<Result<_, _>>()?)
}

pub fn get_source(conn: &Connection, id: i64) -> Result<Source> {
    list_sources(conn)?
        .into_iter()
        .find(|s| s.id == id)
        .with_context(|| tr!("Quelle {id} gibt es nicht", "Source {id} does not exist"))
}

pub fn add_local_source(conn: &Connection, folder: &Path) -> Result<i64> {
    if !folder.is_dir() {
        bail!(tr!(
            "{} ist kein erreichbarer Ordner",
            "{} is not a reachable folder",
            folder.display()
        ));
    }
    let location = folder.to_string_lossy().to_string();
    let label = folder
        .file_name()
        .map_or_else(|| location.clone(), |n| n.to_string_lossy().to_string());
    if let Some(id) = conn
        .query_row(
            "SELECT id FROM sources WHERE location = ?",
            [&location],
            |r| r.get(0),
        )
        .optional()?
    {
        return Ok(id);
    }
    conn.execute(
        "INSERT INTO sources(kind, label, location) VALUES('local', ?, ?)",
        params![label, location],
    )?;
    Ok(conn.last_insert_rowid())
}

/// Ordner auf einem Ultimate-Gerät als Quelle, `path` z. B. `/USB0/Spiele`.
pub fn add_ultimate_source(conn: &Connection, host: &str, path: &str, label: &str) -> Result<i64> {
    add_device_source(conn, crate::remote::ULTIMATE, host, path, label)
}

/// Ordner auf einem Gerät als Quelle (Art der Quelle bleibt „ultimate“ = Gerät; das Protokoll steht
/// im Ort: `ftp://…` für den Ultimate, `bmc64://…` für BMC64).
pub fn add_device_source(
    conn: &Connection,
    device_kind: &str,
    host: &str,
    path: &str,
    label: &str,
) -> Result<i64> {
    let path = format!("/{}", path.trim().trim_matches('/'));
    let location = crate::remote::location(device_kind, host, &path);
    if let Some(id) = conn
        .query_row(
            "SELECT id FROM sources WHERE location = ?",
            [&location],
            |r| r.get(0),
        )
        .optional()?
    {
        return Ok(id);
    }
    conn.execute(
        "INSERT INTO sources(kind, label, location) VALUES('ultimate', ?, ?)",
        params![format!("{label}: {path}"), location],
    )?;
    Ok(conn.last_insert_rowid())
}

/// Schnellscan für eine Quelle ein- oder ausschalten. Ausgeschaltet liest der nächste Scan
/// die übernommenen Dateien doch noch selbst.
pub fn set_source_quick(conn: &Connection, id: i64, quick: bool) -> Result<()> {
    conn.execute(
        "UPDATE sources SET quick = ? WHERE id = ?",
        params![quick, id],
    )?;
    Ok(())
}

/// Spiele dieser Quelle einlesen (Standard) oder nicht (nur SID-Musik). Ausgeschaltet fallen die Spiele
/// dieser Quelle beim nächsten Scan weg.
pub fn set_source_games(conn: &Connection, id: i64, on: bool) -> Result<()> {
    conn.execute("UPDATE sources SET games = ? WHERE id = ?", params![on, id])?;
    Ok(())
}

/// Rechner, für den die Spiele dieser Quelle sind; gilt sofort für alles schon Eingelesene.
pub fn set_source_platform(conn: &Connection, id: i64, platform: &str) -> Result<()> {
    let p = normalize_platform(platform).with_context(|| {
        tr!(
            "Unbekannte Plattform „{platform}“",
            "Unknown platform “{platform}”"
        )
    })?;
    let tx = conn.unchecked_transaction()?;
    if tx.execute(
        "UPDATE sources SET platform = ?1 WHERE id = ?2 AND platform <> ?1",
        params![p, id],
    )? > 0
    {
        refresh_platforms(&tx, None)?;
        if p == "vc20" {
            // Rohe Module galten bisher als beschädigt: beim nächsten Scan neu lesen.
            tx.execute(
                "UPDATE files SET fsize = -1 WHERE source_id = ? AND sha1 IN
                 (SELECT sha1 FROM contents WHERE format = 'CRT' AND detail LIKE '%beschädigt%')",
                [id],
            )?;
        }
    }
    tx.commit()?;
    Ok(())
}

/// SID-Musik dieser Quelle einlesen (ab dem nächsten Scan) oder vergessen.
pub fn set_source_sids(conn: &Connection, id: i64, on: bool) -> Result<()> {
    conn.execute("UPDATE sources SET sids = ? WHERE id = ?", params![on, id])?;
    if !on {
        crate::sid::forget_source(conn, id)?;
    }
    Ok(())
}

pub fn remove_source(conn: &Connection, id: i64) -> Result<()> {
    crate::sid::forget_source(conn, id)?;
    conn.execute("DELETE FROM files WHERE source_id = ?", [id])?;
    conn.execute("DELETE FROM sources WHERE id = ?", [id])?;
    remove_orphans(conn)?;
    refresh_platforms(conn, None)?;
    Ok(())
}

/// Inhalte löschen, auf die keine Datei mehr verweist.
pub fn remove_orphans(conn: &Connection) -> Result<()> {
    conn.execute(
        "DELETE FROM contents WHERE sha1 NOT IN (SELECT sha1 FROM files)",
        [],
    )?;
    Ok(())
}

// ---------------------------------------------------------------- Liste und Details

#[derive(Debug, Clone, Serialize)]
pub struct GameRow {
    pub sha1: String,
    pub title: String,
    pub format: String,
    pub size: i64,
    pub image_name: Option<String>,
    pub detail: Option<String>,
    pub year: Option<String>,
    pub publisher: Option<String>,
    pub locations: i64,
    pub genres: Option<String>,
    /// 'ok', 'notfound', 'rejected' oder `None`, wenn noch nicht nachgeschlagen.
    pub meta_status: Option<String>,
    pub favorite: bool,
    /// Zeitpunkt des letzten Starts (Unix-Sekunden).
    pub last_launched: Option<i64>,
    /// Zahl der Starts (Geräte und Emulator; beim Zusammenfassen über alle Fassungen).
    pub launch_count: i64,
    /// Art des Eintrags (`demo`, `intro` …); `None` = Spiel.
    pub kind: Option<String>,
    /// Zusatzhardware (`ultimate,reu16m` …, siehe [`REQUIRES`]); `None` = läuft auf jedem C64.
    pub requires: Option<String>,
    /// Rechner (Kennung aus [`PLATFORMS`]) und Modell (leer = Vorgabe).
    pub platform: String,
    pub model: String,
    /// Spielnummer bei ScreenScraper, wenn bekannt.
    pub game_id: Option<String>,
    /// Beim Zusammenfassen: alle Inhalte dieses Spiels, dieser zuerst; sonst nur dieser.
    pub variants: Vec<String>,
    /// Beim Zusammenfassen: die Formate aller Fassungen, z. B. „D64, CRT“; sonst das Format.
    pub formats: String,
    /// Vom Nutzer aus der Gruppe gelöst.
    pub ungrouped: bool,
    /// Disk-/Seitenkennung aus dem Dateinamen („1“, „2“, „A“, „1/B“), sonst `None`.
    pub disk: Option<String>,
    /// Kennung der Diskettenreihe (Format + bereinigter Name): gleiche Reihe, andere Seite.
    pub disk_set: Option<String>,
    /// Beim Zusammenfassen: Zahl der Disks/Seiten der größten Reihe, sonst 0.
    pub disks: i64,
    /// Eigene Bewertung 0–5 (beim Zusammenfassen die höchste der Fassungen).
    pub rating: i64,
    /// Als durchgespielt markiert (eine Fassung genügt).
    pub done: bool,
    /// Name aus dem Dateinamen und Ordner (Quelle + Pfad, ZIP zählt als Ordner) – für Diskettenreihen.
    #[serde(skip)]
    file_title: String,
    #[serde(skip)]
    folder: String,
}

const ROW_SELECT: &str =
    "SELECT c.sha1, COALESCE(m.title, MIN(f.title)), c.format, c.size, c.image_name, c.detail,
                COALESCE(m.year, MIN(f.year)), COALESCE(m.publisher, MIN(f.publisher)), COUNT(*),
                m.genres, m.status,
                EXISTS(SELECT 1 FROM favorites fv WHERE fv.sha1 = c.sha1),
                (SELECT MAX(l.at) FROM launches l WHERE l.sha1 = c.sha1),
                CASE WHEN m.status = 'ok' THEN m.game_id END,
                EXISTS(SELECT 1 FROM ungrouped u WHERE u.sha1 = c.sha1),
                MIN(f.title),
                MIN(f.folder),
                (SELECT n.rating FROM notes n WHERE n.sha1 = c.sha1),
                (SELECT n.done FROM notes n WHERE n.sha1 = c.sha1),
                (SELECT COUNT(*) FROM launches l WHERE l.sha1 = c.sha1),
                CASE WHEN m.status = 'ok' THEN m.kind END,
                CASE WHEN m.status = 'ok' THEN m.requires END,
                c.platform, c.model,
                MIN(CASE WHEN c.format = 'ADF' THEN f.path || '/' || f.member END)
         FROM files f JOIN contents c ON c.sha1 = f.sha1 LEFT JOIN metadata m ON m.sha1 = c.sha1";

/// Diskettennummer und Reihe einer Amiga-Diskette aus Pfad (und ZIP-Mitglied).
fn amiga_disk(path: &str) -> (Option<String>, Option<String>) {
    let name = path.trim_end_matches('/').rsplit(['/', '\\']).next();
    let stem = name.map(|n| n.rsplit_once('.').map_or(n, |s| s.0));
    match stem.and_then(crate::amiga::disk_no) {
        Some(d) => (
            Some(d.number.to_string()),
            Some(format!("ADF:{}|{}", d.set, d.of.unwrap_or(0))),
        ),
        None => (None, None),
    }
}

fn game_row(r: &rusqlite::Row) -> rusqlite::Result<GameRow> {
    let sha1: String = r.get(0)?;
    let format: String = r.get(2)?;
    // Die Seite steht im Dateinamen, nicht im Titel von ScreenScraper.
    let file_title: String = r.get(15)?;
    let (disk, disk_set) = if format == "ADF" {
        // Amiga: Nummern über 9 und Seiten hinter Klammern stehen nur im vollen Dateinamen.
        let path: String = r.get::<_, Option<String>>(24)?.unwrap_or_default();
        amiga_disk(&path)
    } else {
        let disk = crate::screenscraper::disk_side(&file_title);
        let set = disk.as_ref().map(|_| {
            format!(
                "{format}:{}",
                crate::screenscraper::normalize_title(&crate::screenscraper::clean_title(
                    &file_title
                ))
            )
        });
        (disk, set)
    };
    let platform: String = r.get(22)?;
    let usual = format!(
        "Ladeadresse ${:04X}",
        self::platform(&platform).load_address
    );
    Ok(GameRow {
        variants: vec![sha1.clone()],
        formats: format.clone(),
        sha1,
        title: r.get(1)?,
        format,
        size: r.get(3)?,
        image_name: r.get(4)?,
        detail: r.get::<_, Option<String>>(5)?.filter(|d| *d != usual),
        year: r.get(6)?,
        publisher: r.get(7)?,
        locations: r.get(8)?,
        genres: r.get(9)?,
        meta_status: r.get(10)?,
        favorite: r.get(11)?,
        last_launched: r.get(12)?,
        launch_count: r.get(19)?,
        kind: r.get(20)?,
        requires: r.get(21)?,
        platform,
        model: r.get(23)?,
        game_id: r.get(13)?,
        ungrouped: r.get(14)?,
        disk,
        disk_set,
        disks: 0,
        rating: r.get::<_, Option<i64>>(17)?.unwrap_or(0),
        done: r.get::<_, Option<i64>>(18)?.unwrap_or(0) != 0,
        file_title,
        folder: r.get(16)?,
    })
}

/// Such- und Filtereinstellungen der Liste.
#[derive(Debug, Clone, Default, serde::Deserialize)]
#[serde(default)]
pub struct Search {
    pub query: String,
    pub format: Option<String>,
    /// Nur Inhalte, die (auch) in dieser Quelle liegen.
    pub source_id: Option<i64>,
    /// Nur Einträge mit Beschreibung.
    pub only_meta: bool,
    /// Nur Inhalte, die an mehreren Orten liegen.
    pub only_duplicates: bool,
    /// Nur Favoriten.
    pub only_favorites: bool,
    /// Nur schon gestartete, der zuletzt gestartete zuerst (ersetzt die Sortierung).
    pub recent: bool,
    /// Nur schon gestartete, der am häufigsten gestartete zuerst (ersetzt die Sortierung).
    pub most_launched: bool,
    /// Nur selbst geschriebene Angaben (die geteilt werden können).
    pub shareable: bool,
    /// Nur Einträge dieser eigenen Liste.
    pub list_id: Option<i64>,
    /// Nur Abbilder, die beim Scan als beschädigt bzw. unbekannt aufgebaut erkannt wurden.
    pub only_damaged: bool,
    /// Nur Einträge ohne Angaben (nicht erkannt oder noch nicht nachgeschlagen).
    pub without_meta: bool,
    /// Art: leer = alle, `game` = Spiele (auch Einträge ohne Angaben), sonst genau diese Art.
    pub kind: String,
    /// Zusatzhardware: leer = alle, `ultimate` = nur auf dem Ultimate, `reu` = braucht eine REU, `none` = ohne
    /// Zusatzhardware.
    pub requires: String,
    /// Rechner (Kennung aus [`PLATFORMS`]); leer = alle.
    pub platform: String,
    /// Spalte: title, year, publisher, genre, format, locations, `p:<plugin>/<spalte>` für eine
    /// Plugin-Spalte (sonst title).
    pub sort: String,
    pub desc: bool,
    pub limit: i64,
    /// Verschiedene Dateien desselben Spiels zu einer Zeile zusammenfassen.
    pub group: bool,
}

/// Sucht in Titel, Disk-/Modulname, Pfad, Angaben von ScreenScraper und den Dateinamen im
/// Verzeichnis eines Abbilds.
pub fn search(
    conn: &Connection,
    query: &str,
    format: Option<&str>,
    limit: i64,
) -> Result<Vec<GameRow>> {
    search_with(
        conn,
        &Search {
            query: query.into(),
            format: format.map(str::to_string),
            limit,
            ..Default::default()
        },
    )
}

pub fn search_with(conn: &Connection, s: &Search) -> Result<Vec<GameRow>> {
    // % und _ sind Platzhalter in LIKE: wörtlich suchen.
    let escaped = s
        .query
        .trim()
        .replace('\\', "\\\\")
        .replace('%', "\\%")
        .replace('_', "\\_");
    let pattern = format!("%{escaped}%");
    // Ohne Leerzeichen verglichen: „spacegun“ findet „Space Gun“ und umgekehrt.
    let squeezed = format!("%{}%", escaped.replace(' ', ""));
    // Plugin-Spalte: nach ihrem Sortierschlüssel; Zeilen ohne Wert ans Ende.
    let plugin_col = plugin_sort(&s.sort);
    let (pv_plugin, pv_key) = plugin_col
        .map(|(p, c)| (p.to_string(), format!("col:{c}")))
        .unwrap_or_default();
    // Ausdrücke statt Spaltennummern: „7 IS NULL“ wäre in SQLite die Zahl 7, nicht Spalte 7.
    let sort = match s.sort.as_str() {
        _ if plugin_col.is_some() => {
            "(SELECT COALESCE(pv.sort, pv.value) FROM plugin_values pv
               WHERE pv.plugin = ?15 AND pv.key = ?16 AND pv.sha1 = c.sha1)"
        }
        "year" => "COALESCE(m.year, MIN(f.year))",
        "publisher" => "COALESCE(m.publisher, MIN(f.publisher))",
        "genre" => "m.genres",
        "format" => "c.format",
        "locations" => "COUNT(*)",
        _ => "COALESCE(m.title, MIN(f.title))",
    };
    let (sort, dir) = if s.most_launched {
        (
            "-(SELECT COUNT(*) FROM launches l WHERE l.sha1 = c.sha1)",
            "ASC",
        )
    } else if s.recent {
        (
            "-(SELECT MAX(l.at) FROM launches l WHERE l.sha1 = c.sha1)",
            "ASC",
        )
    } else {
        (sort, if s.desc { "DESC" } else { "ASC" })
    };
    let mut st = conn.prepare(&format!(
        "{ROW_SELECT}
         WHERE (?1 = '%%' OR f.title LIKE ?1 ESCAPE '\\' OR c.image_name LIKE ?1 ESCAPE '\\'
                OR f.path LIKE ?1 ESCAPE '\\' OR replace(f.title, ' ', '') LIKE ?9 ESCAPE '\\'
                -- Angaben und Verzeichnisse als einmal berechnete Mengen statt je Datei (bei ~90 000 Dateien
                -- ein Vielfaches schneller als die frühere Unterabfrage je Zeile).
                OR c.sha1 IN (SELECT mt.sha1 FROM metadata mt WHERE mt.title LIKE ?1 ESCAPE '\\'
                              OR replace(mt.title, ' ', '') LIKE ?9 ESCAPE '\\'
                              OR mt.genres LIKE ?1 ESCAPE '\\' OR mt.publisher LIKE ?1 ESCAPE '\\')
                OR c.sha1 IN (SELECT e.sha1 FROM entries e WHERE e.name LIKE ?1 ESCAPE '\\'))
           AND (?2 IS NULL OR c.format = ?2)
           AND (?3 IS NULL OR EXISTS(SELECT 1 FROM files f3 WHERE f3.sha1 = c.sha1 AND f3.source_id = ?3))
           AND (?4 = 0 OR m.status = 'ok')
           AND (?7 = 0 OR EXISTS(SELECT 1 FROM favorites fv WHERE fv.sha1 = c.sha1))
           AND (?8 = 0 OR EXISTS(SELECT 1 FROM launches l WHERE l.sha1 = c.sha1))
           AND (?10 = 0 OR (m.provider = 'own' AND m.status = 'ok'))
           AND (?11 IS NULL OR EXISTS(SELECT 1 FROM list_items li WHERE li.sha1 = c.sha1 AND li.list_id = ?11))
           AND (?12 = 0 OR c.detail LIKE '%beschädigt%')
           AND (?13 = 0 OR m.status IS NULL OR m.status <> 'ok')
           AND (?14 = '' OR (?14 = 'game' AND (m.kind IS NULL OR COALESCE(m.status, '') <> 'ok'))
                OR (m.status = 'ok' AND m.kind = ?14))
           -- ?15/?16 (Plugin-Spalte) braucht nur die Sortierung; hier stehen sie, damit die Zahl
           -- der Parameter immer passt.
           AND ?15 IS NOT NULL AND ?16 IS NOT NULL
           AND (?17 = ''
                OR (?17 = 'none' AND (m.requires IS NULL OR COALESCE(m.status, '') <> 'ok'))
                OR (m.status = 'ok' AND ((?17 = 'ultimate' AND (instr(',' || m.requires || ',', ',ultimate,') > 0
                                              OR instr(',' || m.requires || ',', ',ultimate_audio,') > 0
                                              OR instr(',' || m.requires || ',', ',upic,') > 0))
                                         OR (?17 = 'reu' AND instr(',' || m.requires, ',reu') > 0))))
           AND (?18 = '' OR c.platform = ?18)
         GROUP BY c.sha1
         HAVING (?5 = 0 OR COUNT(*) > 1)
         ORDER BY ({sort} IS NULL OR {sort} = ''), {sort} COLLATE NOCASE {dir}, 2 COLLATE NOCASE, c.format
         LIMIT ?6"
    ))?;
    let limit = if s.limit > 0 { s.limit } else { 1000 };
    // Zusammengefasst wird erst nach dem Lesen; daher hier ohne Obergrenze.
    let sql_limit = if s.group { i64::MAX } else { limit };
    let rows = st.query_map(
        params![
            pattern,
            s.format,
            s.source_id,
            s.only_meta as i64,
            s.only_duplicates as i64,
            sql_limit,
            s.only_favorites as i64,
            (s.recent || s.most_launched) as i64,
            squeezed,
            s.shareable as i64,
            s.list_id,
            s.only_damaged as i64,
            s.without_meta as i64,
            s.kind,
            pv_plugin,
            pv_key,
            s.requires,
            s.platform
        ],
        game_row,
    )?;
    let rows: Vec<GameRow> = rows.collect::<Result<_, _>>()?;
    if !s.group {
        return Ok(rows);
    }
    let mut rows = rows;
    // Gefiltert (Suchtext, nur mit Beschreibung …): die übrigen Fassungen und Disks gefundener Spiele
    // dazuholen – sonst fehlt etwa SUMMER1A, wenn nach „Summer Games“ gesucht wird. Format- und
    // Quellenfilter bleiben streng.
    let filtered = !s.query.trim().is_empty()
        || s.only_meta
        || s.only_duplicates
        || s.only_favorites
        || s.recent
        || s.most_launched
        || (!s.kind.is_empty() && s.kind != "game")
        || !s.requires.is_empty()
        || s.shareable
        || s.list_id.is_some()
        || s.only_damaged;
    let hits: Option<std::collections::HashSet<String>> =
        (filtered && s.format.is_none() && s.source_id.is_none())
            .then(|| rows.iter().map(|r| r.sha1.clone()).collect());
    if let Some(hits) = &hits {
        rows.extend(
            group_members(conn, &rows)?
                .into_iter()
                .filter(|r| !hits.contains(&r.sha1)),
        );
    }
    mark_folder_sets(conn, &mut rows)?;
    let mut groups = group_rows(rows);
    if let Some(hits) = &hits {
        groups.retain(|g| g.variants.iter().any(|v| hits.contains(v)));
    }
    if s.most_launched {
        // Starts aller Fassungen zählen zusammen; stabil, damit Gleichstände in der SQL-Reihenfolge bleiben.
        groups.sort_by_key(|g| std::cmp::Reverse(g.launch_count));
    } else if let Some((plugin, column)) = plugin_col {
        // Zusammengefasst zählt der Wert irgendeiner Fassung (die Liste zeigt ihn genauso).
        let keys = crate::plugin::ui::sort_keys(conn, plugin, column)?;
        let key = |g: &GameRow| -> Option<String> {
            g.variants
                .iter()
                .chain(std::iter::once(&g.sha1))
                .filter_map(|v| keys.get(v))
                .map(|k| k.to_lowercase())
                .min()
        };
        let mut keyed: Vec<(Option<String>, GameRow)> =
            groups.into_iter().map(|g| (key(&g), g)).collect();
        // stabil: Gleichstände behalten die Reihenfolge nach Titel
        keyed.sort_by(|(a, _), (b, _)| match (a, b) {
            (Some(a), Some(b)) => {
                if s.desc {
                    b.cmp(a)
                } else {
                    a.cmp(b)
                }
            }
            (Some(_), None) => std::cmp::Ordering::Less,
            (None, Some(_)) => std::cmp::Ordering::Greater,
            (None, None) => std::cmp::Ordering::Equal,
        });
        groups = keyed.into_iter().map(|(_, g)| g).collect();
    }
    groups.truncate(limit.try_into().unwrap_or(usize::MAX));
    Ok(groups)
}

/// `p:<plugin>/<spalte>` → (Plugin, Spalte).
fn plugin_sort(sort: &str) -> Option<(&str, &str)> {
    let (p, c) = sort.strip_prefix("p:")?.split_once('/')?;
    (!p.is_empty() && !c.is_empty()).then_some((p, c))
}

/// Alle Inhalte mit derselben ScreenScraper-Spielnummer oder aus denselben Ordnern wie `rows`
/// (Kandidaten fürs Zusammenfassen).
fn group_members(conn: &Connection, rows: &[GameRow]) -> Result<Vec<GameRow>> {
    let mut ids: Vec<&str> = rows.iter().filter_map(|r| r.game_id.as_deref()).collect();
    ids.sort_unstable();
    ids.dedup();
    let mut folders: Vec<&str> = rows
        .iter()
        .filter(|r| matches!(r.format.as_str(), "D64" | "D71" | "D81" | "G64" | "TAP"))
        .map(|r| r.folder.as_str())
        .collect();
    folders.sort_unstable();
    folders.dedup();
    if ids.is_empty() && folders.is_empty() {
        return Ok(Vec::new());
    }
    // Als JSON-Listen statt einzelner Platzhalter: SQLite erlaubt höchstens 32 766 Parameter, große
    // Bibliotheken haben mehr Spiele und Ordner.
    let sql = format!(
        "{ROW_SELECT} WHERE c.sha1 IN (SELECT sha1 FROM metadata WHERE status = 'ok'
                                         AND game_id IN (SELECT value FROM json_each(?1)))
                              OR c.sha1 IN (SELECT sha1 FROM files
                                         WHERE folder IN (SELECT value FROM json_each(?2))) GROUP BY c.sha1"
    );
    let mut st = conn.prepare(&sql)?;
    let out = st
        .query_map(
            params![
                serde_json::to_string(&ids)?,
                serde_json::to_string(&folders)?
            ],
            game_row,
        )?
        .collect::<rusqlite::Result<_>>()?;
    Ok(out)
}

/// Allerweltsnamen von Abbildern („side1“, „disk b“, „image3“), unter denen verschiedene
/// Spiele liegen – sie fassen nichts zusammen.
const GENERIC_TITLES: &[&str] = &[
    "side", "disk", "disc", "seite", "image", "part", "teil", "tape", "game", "file", "data",
    "intro", "menu", "boot", "loader", "demo", "untitled", "noname", "copy",
];

/// Kennung, unter der ein Inhalt mit anderen zusammengefasst wird: die Spielnummer von
/// ScreenScraper, sonst der bereinigte Titel. Zu kurze, rein numerische und allgemeine Titel
/// („a“, „1“, „side2“) fassen nichts zusammen.
fn title_key(title: &str) -> Option<String> {
    let t = crate::screenscraper::normalize_title(title);
    let base = t.trim_end_matches(|c: char| c.is_ascii_digit());
    let generic = GENERIC_TITLES.contains(&base)
        || base
            .strip_suffix(['a', 'b', 'c', 'd'])
            .is_some_and(|b| GENERIC_TITLES.contains(&b));
    (t.chars().count() >= 4 && !base.is_empty() && !generic).then_some(t)
}

/// Fasst Zeilen desselben Spiels zusammen. Reihenfolge: wie die erste Fassung in `rows`.
/// Vertreter einer Gruppe ist die Fassung mit Beschreibung, sonst eine ohne Szene-Kennung im
/// Namen, sonst die mit den meisten Orten.
/// Ordner mit höchstens so vielen Inhalten gelten als Ordner eines Spiels (Sammlungen wie
/// „GamesCollection“: `SUMMER1A_07545_03/SUMMER1A.G64, SUMMER1B.D64 …`); größere sind Sammelordner.
const SET_FOLDER_MAX: i64 = 16;

/// Erkennt Diskettenreihen ohne Seitenkennung im Namen: gleicher Ordner, gleicher Name bis auf das
/// letzte Zeichen (A–F oder Ziffer), z. B. SUMMER1A/SUMMER1B/SUMMER1C.
fn mark_folder_sets(conn: &Connection, rows: &mut [GameRow]) -> Result<()> {
    use std::collections::HashMap;
    let cand: Vec<(usize, String, String)> = rows
        .iter()
        .enumerate()
        // Nur Disketten und Bänder; bei Modulen und PRGs sind A/B/1/2 eher Teile oder Bände.
        .filter(|(_, r)| {
            r.disk.is_none()
                && !r.folder.is_empty()
                && matches!(r.format.as_str(), "D64" | "D71" | "D81" | "G64" | "TAP")
        })
        .filter_map(|(i, r)| {
            let stem = r.file_title.trim();
            let last = stem.chars().last()?;
            let last = last.to_ascii_uppercase();
            if !(last.is_ascii_digit() || matches!(last, 'A'..='F')) {
                return None;
            }
            let prefix = stem[..stem.len() - last.len_utf8()]
                .trim_end_matches([' ', '_', '-'])
                .to_uppercase();
            (prefix.chars().count() >= 3).then(|| (i, prefix, last.to_string()))
        })
        .collect();
    let mut count: HashMap<(String, String), usize> = HashMap::new();
    for (i, prefix, _) in &cand {
        *count
            .entry((rows[*i].folder.clone(), prefix.clone()))
            .or_default() += 1;
    }
    if !count.values().any(|&n| n > 1) {
        return Ok(());
    }
    let mut wanted: Vec<&str> = count
        .iter()
        .filter(|(_, n)| **n > 1)
        .map(|((f, _), _)| f.as_str())
        .collect();
    wanted.sort_unstable();
    wanted.dedup();
    let mut st = conn.prepare(
        "SELECT folder, COUNT(DISTINCT sha1) FROM files
         WHERE folder IN (SELECT value FROM json_each(?1)) GROUP BY folder",
    )?;
    let sizes: HashMap<String, i64> = st
        .query_map([serde_json::to_string(&wanted)?], |r| {
            Ok((r.get(0)?, r.get(1)?))
        })?
        .collect::<rusqlite::Result<_>>()?;
    let marks: Vec<(usize, String, String)> = cand
        .into_iter()
        .filter(|(i, prefix, _)| {
            let folder = rows[*i].folder.as_str();
            count
                .get(&(folder.to_string(), prefix.clone()))
                .is_some_and(|&n| n > 1)
                && sizes.get(folder).is_some_and(|&n| n <= SET_FOLDER_MAX)
        })
        .map(|(i, prefix, side)| (i, format!("dir:{}|{prefix}", rows[i].folder), side))
        .collect();
    for (i, set, side) in marks {
        rows[i].disk = Some(side);
        rows[i].disk_set = Some(set);
    }
    Ok(())
}

/// Dateiname mit Szene-Kennung: ein „+“ direkt hinter dem Namen („ai-cyberpatrol+.prg“,
/// „djar104+ds[r]“, „Void Striker+(AI)“, „Jack+2D“). Nur für die Wahl des Vertreters einer Gruppe
/// (Original vor Crack); Gruppen und Suche bleiben unberührt. „International Karate +“ mit
/// Leerzeichen zählt nicht; Namen wie „ik+“ verlieren höchstens den Gleichstand.
fn scene_file(file_title: &str) -> bool {
    let mut prev: Option<char> = None;
    for c in file_title.chars() {
        if c == '+' && prev.is_some_and(|p| !p.is_whitespace() && p != '+') {
            return true;
        }
        prev = Some(c);
    }
    false
}

fn group_rows(rows: Vec<GameRow>) -> Vec<GameRow> {
    use std::collections::HashMap;
    // Titel → Spielnummer, damit Fassungen ohne Abruf zu abgerufenen finden.
    // Zwei Spielnummern unter einem Titel: nicht über den Titel zuordnen.
    let mut by_title: HashMap<(String, String), Option<String>> = HashMap::new();
    for r in rows.iter().filter(|r| r.game_id.is_some() && !r.ungrouped) {
        if let Some(t) = title_key(&r.title) {
            by_title
                .entry((r.platform.clone(), t))
                .and_modify(|g| {
                    if g.as_ref() != r.game_id.as_ref() {
                        *g = None;
                    }
                })
                .or_insert(r.game_id.clone());
        }
    }
    // Ordner-Diskettenreihen halten zusammen; kennt ScreenScraper eine Disk, zählt deren Spielnummer.
    let mut by_set: HashMap<(String, String), Option<String>> = HashMap::new();
    for r in rows.iter().filter(|r| !r.ungrouped) {
        if let Some(set) = r.disk_set.as_deref().filter(|s| s.starts_with("dir:")) {
            let e = by_set
                .entry((r.platform.clone(), set.to_string()))
                .or_default();
            if e.is_none() {
                e.clone_from(&r.game_id);
            }
        }
    }
    // Gleichnamige Spiele verschiedener Rechner bleiben getrennt.
    let group = |r: &GameRow| -> String {
        if r.ungrouped {
            return format!("sha:{}", r.sha1);
        }
        if let Some(set) = r.disk_set.as_deref().filter(|s| s.starts_with("dir:")) {
            return match by_set
                .get(&(r.platform.clone(), set.to_string()))
                .cloned()
                .flatten()
            {
                Some(g) => format!("ss:{g}"),
                None => format!("set:{set}"),
            };
        }
        if let Some(g) = &r.game_id {
            return format!("ss:{g}");
        }
        match title_key(&r.title) {
            Some(t) => match by_title.get(&(r.platform.clone(), t.clone())) {
                Some(Some(g)) => format!("ss:{g}"),
                _ => format!("t:{t}"),
            },
            None => format!("sha:{}", r.sha1),
        }
    };
    let key = |r: &GameRow| format!("{}|{}", r.platform, group(r));
    let mut order: Vec<String> = Vec::new();
    let mut members: HashMap<String, Vec<GameRow>> = HashMap::new();
    for r in rows {
        let k = key(&r);
        if !members.contains_key(&k) {
            order.push(k.clone());
        }
        members.entry(k).or_default().push(r);
    }
    order
        .into_iter()
        .map(|k| {
            let mut v = members.remove(&k).unwrap();
            // Vertreter: mit Beschreibung, sonst ein Name ohne Trainer-/Versionskennung, sonst die meisten Orte.
            let plain = |r: &GameRow| crate::screenscraper::clean_title(&r.title) == r.title.trim();
            // Bei Diskettenreihen die erste Disk/Seite, damit „Starten“ vorn beginnt.
            let mut first: HashMap<&str, &str> = HashMap::new();
            for r in &v {
                if let (Some(set), Some(d)) = (r.disk_set.as_deref(), r.disk.as_deref()) {
                    let e = first.entry(set).or_insert(d);
                    if d < *e {
                        *e = d;
                    }
                }
            }
            let first: HashMap<String, String> = first
                .into_iter()
                .map(|(k, v)| (k.to_string(), v.to_string()))
                .collect();
            let first_disk = |r: &GameRow| match (r.disk_set.as_deref(), r.disk.as_deref()) {
                (Some(set), Some(d)) => first.get(set).is_some_and(|f| f == d),
                _ => true,
            };
            let best = (0..v.len())
                .max_by_key(|&i| {
                    (
                        v[i].meta_status.as_deref() == Some("ok"),
                        first_disk(&v[i]),
                        plain(&v[i]),
                        // „+“ im Spielnamen selbst (Fist+, Uridium+) ist keine Szene-Kennung.
                        !(scene_file(&v[i].file_title) && !scene_file(&v[i].title)),
                        v[i].locations,
                        std::cmp::Reverse(i),
                    )
                })
                .unwrap();
            v.swap(0, best);
            let mut formats: Vec<String> = Vec::new();
            for r in &v {
                if !formats.contains(&r.format) {
                    formats.push(r.format.clone());
                }
            }
            let mut sets: HashMap<&str, std::collections::HashSet<&str>> = HashMap::new();
            for r in &v {
                if let (Some(set), Some(d)) = (&r.disk_set, &r.disk) {
                    sets.entry(set).or_default().insert(d);
                }
            }
            let disks = sets
                .values()
                .map(|s| s.len() as i64)
                .max()
                .filter(|&n| n > 1)
                .unwrap_or(0);
            let variants = v.iter().map(|r| r.sha1.clone()).collect();
            let locations = v.iter().map(|r| r.locations).sum();
            let favorite = v.iter().any(|r| r.favorite);
            let rating = v.iter().map(|r| r.rating).max().unwrap_or(0);
            let done = v.iter().any(|r| r.done);
            let last_launched = v.iter().filter_map(|r| r.last_launched).max();
            let launch_count = v.iter().map(|r| r.launch_count).sum();
            let mut head = v.swap_remove(0);
            head.variants = variants;
            head.formats = formats.join(", ");
            head.locations = locations;
            head.favorite = favorite;
            head.rating = rating;
            head.done = done;
            head.last_launched = last_launched;
            head.launch_count = launch_count;
            head.disks = disks;
            // Name ohne „- Side 1“, die Seiten stehen in den Details.
            if disks > 0 && head.meta_status.as_deref() != Some("ok") {
                head.title = match head
                    .disk_set
                    .as_deref()
                    .and_then(|s| s.strip_prefix("dir:"))
                {
                    // Ordnerreihe: Name ohne das Seitenzeichen (SUMMER1A → SUMMER1).
                    Some(set) => set.rsplit('|').next().unwrap_or(&head.title).to_string(),
                    None => crate::screenscraper::clean_title(&head.title)
                        .trim_end_matches([' ', '-'])
                        .to_string(),
                };
            }
            head
        })
        .collect()
}

/// Zeilen zu bestimmten Inhalten (für die Fassungen eines zusammengefassten Spiels).
pub fn rows_for(conn: &Connection, sha1s: &[String]) -> Result<Vec<GameRow>> {
    let mut st = conn.prepare_cached(&format!("{ROW_SELECT} WHERE c.sha1 = ? GROUP BY c.sha1"))?;
    let mut out = Vec::new();
    for sha1 in sha1s {
        if let Some(r) = st.query_row([sha1], game_row).optional()? {
            out.push(r);
        }
    }
    mark_folder_sets(conn, &mut out)?;
    Ok(out)
}

fn csv_field(s: &str) -> String {
    if s.contains([';', '"', '\n', '\r']) {
        format!("\"{}\"", s.replace('"', "\"\""))
    } else {
        s.to_string()
    }
}

/// Alle Treffer einer Suche (ohne Obergrenze) als CSV: Semikolon getrennt und mit BOM,
/// damit Excel in deutscher Einstellung die Spalten und Umlaute richtig erkennt.
pub fn export_csv(conn: &Connection, search: &Search) -> Result<(String, usize)> {
    let rows = search_with(
        conn,
        &Search {
            limit: i64::MAX,
            group: false,
            ..search.clone()
        },
    )?;
    let mut st = conn.prepare(
        "SELECT f.sha1, group_concat(s.label || ': ' || f.path
                    || CASE WHEN f.member <> '' THEN ' → ' || f.member ELSE '' END, ' | ')
         FROM files f JOIN sources s ON s.id = f.source_id GROUP BY f.sha1",
    )?;
    let places: std::collections::HashMap<String, String> = st
        .query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?
        .collect::<Result<_, _>>()?;
    let english = crate::i18n::is_english();
    let mut out = String::from(if english {
        "\u{feff}Title;Year;Publisher;Genre;Format;Name in image;Technical;Places;Locations;SHA-1\r\n"
    } else {
        "\u{feff}Titel;Jahr;Herausgeber;Genre;Format;Name im Abbild;Technik;Orte;Speicherorte;SHA-1\r\n"
    });
    // Spalte „System“ am Ende, nur wenn es etwas zu unterscheiden gibt (reine C64-Listen bleiben, wie sie waren).
    let with_platform = rows.iter().any(|r| r.platform != DEFAULT_PLATFORM);
    if with_platform {
        out.truncate(out.len() - 2);
        out.push_str(";System\r\n");
    }
    for r in &rows {
        let mut fields = vec![
            r.title.clone(),
            r.year.clone().unwrap_or_default(),
            r.publisher.clone().unwrap_or_default(),
            r.genres.clone().unwrap_or_default(),
            r.format.clone(),
            r.image_name.clone().unwrap_or_default(),
            match &r.detail {
                Some(d) if english => crate::formats::detail_en(d),
                Some(d) => d.clone(),
                None => String::new(),
            },
            r.locations.to_string(),
            places.get(&r.sha1).cloned().unwrap_or_default(),
            r.sha1.clone(),
        ];
        if with_platform {
            fields.push(platform(&r.platform).name.to_string());
        }
        out.push_str(
            &fields
                .iter()
                .map(|f| csv_field(f))
                .collect::<Vec<_>>()
                .join(";"),
        );
        out.push_str("\r\n");
    }
    Ok((out, rows.len()))
}

#[derive(Debug, Clone, Serialize)]
pub struct Location {
    pub source_id: i64,
    pub source_label: String,
    pub source_kind: String,
    pub source_location: String,
    pub path: String,
    pub member: String,
    /// Per Schnellscan übernommen, Inhalt nicht selbst gelesen.
    pub quick: bool,
}

#[derive(Debug, Clone, Serialize)]
pub struct Details {
    pub row: GameRow,
    pub md5: String,
    pub crc32: String,
    pub entries: Vec<DirEntry>,
    pub locations: Vec<Location>,
    pub meta: Option<Meta>,
    /// (Bildart, Dateiname im Bilderordner)
    pub media: Vec<(String, String)>,
    /// Angabe des Nutzers zu Rechner und Modell (leer = automatisch); was gilt, steht in `row`.
    pub platform_choice: String,
    pub model_choice: String,
    /// Vorgeschlagenes Modell dieses Spiels (VC20: Speicherstufe), soweit bekannt.
    pub model_auto: Option<&'static str>,
}

/// Herkunft eines Gemeinschaftseintrags (Feld `history` im Austauschformat; trägt der Breadbin-Server beim
/// Übernehmen ein): wann und von wem aufgenommen bzw. geändert.
#[derive(Debug, Clone, Default, PartialEq, Serialize, serde::Deserialize)]
#[serde(default)]
pub struct HistoryEntry {
    /// JJJJ-MM-TT
    pub date: String,
    /// Einsender (selbst gewählter Name, „anonym“ ohne Angabe, „Breadbin“ für Einträge des Betreibers).
    pub by: String,
    /// `added` oder `changed`
    pub action: String,
    /// Nummer des Beitrags auf dem Annahme-Server, falls bekannt.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub contribution: Option<u32>,
    /// Auf der Prüfseite bearbeitet von (immer „Breadbin“).
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub edited_by: Vec<String>,
}

#[derive(Debug, Clone, Serialize)]
pub struct Meta {
    pub provider: String,
    pub status: String,
    pub game_id: Option<String>,
    pub title: Option<String>,
    pub synopsis: Option<String>,
    /// Englische Beschreibung (eigene und Gemeinschaftsangaben).
    pub synopsis_en: Option<String>,
    pub developer: Option<String>,
    pub players: Option<String>,
    pub rating: Option<f64>,
    pub fetched_at: i64,
    /// Art (`None` = Spiel), bei Demos usw. Gruppe, Party und Platzierung.
    pub kind: Option<String>,
    pub group: Option<String>,
    pub party: Option<String>,
    pub place: Option<i64>,
    /// Zusatzhardware (siehe [`REQUIRES`]).
    pub requires: Option<String>,
    /// Herkunft (nur Gemeinschaftsangaben), älteste zuerst.
    pub history: Vec<HistoryEntry>,
}

pub fn details(conn: &Connection, sha1: &str) -> Result<Details> {
    let row = conn.query_row(
        &format!("{ROW_SELECT} WHERE c.sha1 = ? GROUP BY c.sha1"),
        [sha1],
        game_row,
    )?;
    let (md5, crc32): (String, String) = conn.query_row(
        "SELECT md5, crc32 FROM contents WHERE sha1 = ?",
        [sha1],
        |r| Ok((r.get(0)?, r.get(1)?)),
    )?;
    let meta = conn
        .query_row(
            "SELECT provider, status, game_id, title, synopsis, developer, players, rating, fetched_at, synopsis_en,
                    history, kind, grp, party, place, requires
             FROM metadata WHERE sha1 = ?",
            [sha1],
            |r| {
                Ok(Meta {
                    provider: r.get(0)?,
                    status: r.get(1)?,
                    game_id: r.get(2)?,
                    title: r.get(3)?,
                    synopsis: r.get(4)?,
                    synopsis_en: r.get(9)?,
                    developer: r.get(5)?,
                    players: r.get(6)?,
                    rating: r.get(7)?,
                    fetched_at: r.get(8)?,
                    kind: r.get(11)?,
                    group: r.get(12)?,
                    party: r.get(13)?,
                    place: r.get(14)?,
                    requires: r.get(15)?,
                    history: r
                        .get::<_, Option<String>>(10)?
                        .and_then(|s| serde_json::from_str(&s).ok())
                        .unwrap_or_default(),
                })
            },
        )
        .optional()?;
    let mut st = conn.prepare("SELECT kind, file FROM media WHERE sha1 = ?
         ORDER BY CASE kind WHEN 'sstitle' THEN 0 WHEN 'ss' THEN 1 WHEN 'ss2' THEN 2 WHEN 'ss3' THEN 3
                            WHEN 'ss4' THEN 4 ELSE 9 END")?;
    let media = st
        .query_map([sha1], |r| Ok((r.get(0)?, r.get(1)?)))?
        .collect::<Result<_, _>>()?;
    let mut st =
        conn.prepare("SELECT name, kind, blocks FROM entries WHERE sha1 = ? ORDER BY idx")?;
    let entries = st
        .query_map([sha1], |r| {
            Ok(DirEntry {
                name: r.get(0)?,
                kind: r.get(1)?,
                blocks: r.get(2)?,
            })
        })?
        .collect::<Result<_, _>>()?;
    let mut st = conn.prepare(
        "SELECT s.id, s.label, s.kind, s.location, f.path, f.member, f.quick
         FROM files f JOIN sources s ON s.id = f.source_id
         WHERE f.sha1 = ? ORDER BY s.label, f.path",
    )?;
    let locations = st
        .query_map([sha1], |r| {
            Ok(Location {
                source_id: r.get(0)?,
                source_label: r.get(1)?,
                source_kind: r.get(2)?,
                source_location: r.get(3)?,
                path: r.get(4)?,
                member: r.get(5)?,
                quick: r.get(6)?,
            })
        })?
        .collect::<Result<_, _>>()?;
    let (platform_choice, model_choice) = conn
        .query_row(
            "SELECT platform, model FROM platform_choice WHERE sha1 = ?",
            [sha1],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .optional()?
        .unwrap_or_default();
    let mut d = Details {
        platform_choice,
        model_choice,
        model_auto: None,
        row,
        md5,
        crc32,
        entries,
        locations,
        meta,
        media,
    };
    if d.row.platform == "vc20" {
        d.model_auto = crate::vc20::auto_memory(&d).map(crate::vc20::Memory::key);
    }
    Ok(d)
}

#[derive(Debug, Clone, Serialize)]
pub struct Stats {
    pub files: i64,
    pub contents: i64,
    pub by_format: Vec<(String, i64)>,
    /// Inhalte mit Beschreibung (abgerufen oder selbst eingetragen).
    pub with_meta: i64,
    /// Bei ScreenScraper nicht gefunden oder als falsch markiert.
    pub not_found: i64,
    /// Rechner in der Bibliothek (siehe [`platforms_in_use`]).
    pub platforms: Vec<&'static str>,
}

pub fn stats(conn: &Connection) -> Result<Stats> {
    let files = conn.query_row("SELECT COUNT(*) FROM files", [], |r| r.get(0))?;
    let contents = conn.query_row("SELECT COUNT(*) FROM contents", [], |r| r.get(0))?;
    let mut st =
        conn.prepare("SELECT format, COUNT(*) FROM contents GROUP BY format ORDER BY 2 DESC")?;
    let by_format = st
        .query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?
        .collect::<Result<_, _>>()?;
    let (with_meta, not_found) = conn.query_row(
        "SELECT COALESCE(SUM(m.status = 'ok'), 0), COALESCE(SUM(m.status <> 'ok'), 0)
         FROM metadata m JOIN contents c ON c.sha1 = m.sha1",
        [],
        |r| Ok((r.get(0)?, r.get(1)?)),
    )?;
    Ok(Stats {
        files,
        contents,
        by_format,
        with_meta,
        not_found,
        platforms: platforms_in_use(conn)?,
    })
}

/// Ausführliche Statistik der eigenen Sammlung (Dialog „Statistik“). Gezählt werden verschiedene
/// Inhalte, nicht Dateien; Jahr und Herausgeber wie in der Liste (Angaben vor Dateiname).
#[derive(Debug, Clone, Default, Serialize, PartialEq)]
pub struct CollectionStats {
    pub files: i64,
    pub contents: i64,
    /// Größe aller verschiedenen Inhalte in Bytes.
    pub bytes: i64,
    pub sources: i64,
    /// Inhalte mit Beschreibung, davon selbst geschrieben.
    pub with_meta: i64,
    pub own: i64,
    pub favorites: i64,
    pub rated: i64,
    pub done: i64,
    /// Starts insgesamt und verschiedene gestartete Inhalte.
    pub launches: i64,
    pub launched: i64,
    /// Jahrzehnt („1980“) → Inhalte; ohne Jahr fehlen sie hier und stehen in `without_year`.
    pub by_decade: Vec<(String, i64)>,
    pub without_year: i64,
    /// Häufigste Genres und Herausgeber (höchstens 12).
    pub top_genres: Vec<(String, i64)>,
    pub top_publishers: Vec<(String, i64)>,
    /// Rechner (Anzeigename) → Inhalte; leer, solange alles C64 ist.
    pub by_platform: Vec<(String, i64)>,
}

pub fn collection_stats(conn: &Connection) -> Result<CollectionStats> {
    let one = |sql: &str| -> Result<i64> { Ok(conn.query_row(sql, [], |r| r.get(0))?) };
    let mut s = CollectionStats {
        files: one("SELECT COUNT(*) FROM files")?,
        contents: one("SELECT COUNT(*) FROM contents")?,
        bytes: one("SELECT COALESCE(SUM(size), 0) FROM contents")?,
        sources: one("SELECT COUNT(*) FROM sources")?,
        with_meta: one(
            "SELECT COUNT(*) FROM metadata m JOIN contents c ON c.sha1 = m.sha1 WHERE m.status = 'ok'",
        )?,
        own: one(
            "SELECT COUNT(*) FROM metadata m JOIN contents c ON c.sha1 = m.sha1
                  WHERE m.status = 'ok' AND m.provider LIKE 'own%'",
        )?,
        favorites: one("SELECT COUNT(*) FROM favorites fv JOIN contents c ON c.sha1 = fv.sha1")?,
        rated: one(
            "SELECT COUNT(*) FROM notes n JOIN contents c ON c.sha1 = n.sha1 WHERE n.rating > 0",
        )?,
        done: one(
            "SELECT COUNT(*) FROM notes n JOIN contents c ON c.sha1 = n.sha1 WHERE n.done <> 0",
        )?,
        launches: one("SELECT COUNT(*) FROM launches")?,
        launched: one("SELECT COUNT(DISTINCT sha1) FROM launches")?,
        ..Default::default()
    };
    // Jahr und Herausgeber je Inhalt wie in der Liste: Angaben, sonst aus dem Dateinamen.
    let mut st = conn.prepare(
        "SELECT COALESCE(m.year, (SELECT MIN(f.year) FROM files f WHERE f.sha1 = c.sha1)),
                COALESCE(m.publisher, (SELECT MIN(f.publisher) FROM files f WHERE f.sha1 = c.sha1)),
                CASE WHEN m.status = 'ok' THEN m.genres END
         FROM contents c LEFT JOIN metadata m ON m.sha1 = c.sha1",
    )?;
    let mut decades: std::collections::BTreeMap<String, i64> = Default::default();
    use std::collections::HashMap;
    let mut genres: HashMap<String, i64> = HashMap::new();
    let mut publishers: HashMap<String, i64> = HashMap::new();
    let rows = st.query_map([], |r| {
        Ok((
            r.get::<_, Option<String>>(0)?,
            r.get::<_, Option<String>>(1)?,
            r.get::<_, Option<String>>(2)?,
        ))
    })?;
    for row in rows {
        let (year, publisher, genre) = row?;
        let decade = year
            .as_deref()
            .and_then(|y| y.get(..4))
            .and_then(|y| y.parse::<u32>().ok())
            .filter(|y| (1970..2100).contains(y))
            .map(|y| (y / 10 * 10).to_string());
        match decade {
            Some(d) => *decades.entry(d).or_default() += 1,
            None => s.without_year += 1,
        }
        if let Some(p) = publisher
            .map(|p| p.trim().to_string())
            .filter(|p| !p.is_empty())
        {
            *publishers.entry(p).or_default() += 1;
        }
        // Abgebildet wie beim Speichern, damit z. B. ältere „Überlegung“ und „Denkspiel“ zusammen zählen.
        let genre = crate::metadata::normalize_genres(genre.as_deref().unwrap_or(""));
        for g in genre.split(", ") {
            let g = g.trim();
            if !g.is_empty() {
                *genres.entry(g.to_string()).or_default() += 1;
            }
        }
    }
    let top = |m: HashMap<String, i64>| -> Vec<(String, i64)> {
        let mut v: Vec<(String, i64)> = m.into_iter().collect();
        v.sort_by(|a, b| {
            b.1.cmp(&a.1)
                .then_with(|| a.0.to_lowercase().cmp(&b.0.to_lowercase()))
        });
        v.truncate(12);
        v
    };
    let by_platform: Vec<(String, i64)> = conn
        .prepare("SELECT platform, COUNT(*) FROM contents GROUP BY platform ORDER BY 2 DESC")?
        .query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?
        .collect::<rusqlite::Result<_>>()?;
    if by_platform.iter().any(|(p, _)| p != DEFAULT_PLATFORM) {
        s.by_platform = by_platform
            .into_iter()
            .map(|(p, n)| (platform(&p).name.to_string(), n))
            .collect();
    }
    s.by_decade = decades.into_iter().collect();
    s.top_genres = top(genres);
    s.top_publishers = top(publishers);
    Ok(s)
}

// ---------------------------------------------------------------- Aufräumen

/// Übersicht zum Aufräumen. Breadbin löscht selbst nichts – die Zahlen führen zu Listen, die man
/// durchgehen und als CSV speichern kann.
#[derive(Debug, Clone, Default, Serialize, PartialEq)]
pub struct Cleanup {
    /// Inhalte, die an mehreren Orten liegen, und alle ihre Dateien.
    pub dup_contents: i64,
    pub dup_files: i64,
    /// Platz der zusätzlichen Kopien (je Inhalt alle Orte außer einem).
    pub dup_bytes: i64,
    /// Davon innerhalb derselben Quelle (echte Doppel, keine Kopie auf einem anderen Datenträger).
    pub same_source_contents: i64,
    pub same_source_bytes: i64,
    /// Beschädigte bzw. unbekannt aufgebaute Abbilder.
    pub damaged: i64,
    /// Inhalte ohne Angaben (nicht erkannt oder noch nicht nachgeschlagen).
    pub without_meta: i64,
}

pub fn cleanup(conn: &Connection) -> Result<Cleanup> {
    let (dup_contents, dup_files, dup_bytes) = conn.query_row(
        "SELECT COUNT(*), COALESCE(SUM(n), 0), COALESCE(SUM((n - 1) * size), 0)
         FROM (SELECT c.size AS size, COUNT(*) AS n FROM files f JOIN contents c ON c.sha1 = f.sha1
               GROUP BY f.sha1 HAVING COUNT(*) > 1)",
        [],
        |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
    )?;
    let (same_source_contents, same_source_bytes) = conn.query_row(
        "SELECT COUNT(DISTINCT sha1), COALESCE(SUM((n - 1) * size), 0)
         FROM (SELECT f.sha1 AS sha1, c.size AS size, COUNT(*) AS n FROM files f JOIN contents c ON c.sha1 = f.sha1
               GROUP BY f.sha1, f.source_id HAVING COUNT(*) > 1)",
        [],
        |r| Ok((r.get(0)?, r.get(1)?)),
    )?;
    let damaged = conn.query_row(
        "SELECT COUNT(*) FROM contents WHERE detail LIKE '%beschädigt%'",
        [],
        |r| r.get(0),
    )?;
    let without_meta = conn.query_row(
        "SELECT COUNT(*) FROM contents c LEFT JOIN metadata m ON m.sha1 = c.sha1 WHERE m.status IS NULL OR m.status <> 'ok'",
        [],
        |r| r.get(0),
    )?;
    Ok(Cleanup {
        dup_contents,
        dup_files,
        dup_bytes,
        same_source_contents,
        same_source_bytes,
        damaged,
        without_meta,
    })
}

// ---------------------------------------------------------------- Favoriten und Starts

/// Schaltet den Favoriten-Stern um; gibt den neuen Zustand zurück.
pub fn toggle_favorite(conn: &Connection, sha1: &str) -> Result<bool> {
    if conn.execute("DELETE FROM favorites WHERE sha1 = ?", [sha1])? > 0 {
        return Ok(false);
    }
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_secs() as i64);
    conn.execute(
        "INSERT INTO favorites(sha1, added) VALUES(?, ?)",
        params![sha1, now],
    )?;
    Ok(true)
}

// ---------------------------------------------------------------- Eigene Listen und Notizen

fn now_secs() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_secs() as i64)
}

#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct GameList {
    pub id: i64,
    pub name: String,
    /// Fassungen in der Liste.
    pub count: i64,
}

pub fn lists(conn: &Connection) -> Result<Vec<GameList>> {
    let mut st = conn.prepare(
        "SELECT l.id, l.name, (SELECT COUNT(*) FROM list_items li WHERE li.list_id = l.id)
         FROM lists l ORDER BY l.name COLLATE NOCASE",
    )?;
    let out = st.query_map([], |r| {
        Ok(GameList {
            id: r.get(0)?,
            name: r.get(1)?,
            count: r.get(2)?,
        })
    })?;
    Ok(out.collect::<rusqlite::Result<_>>()?)
}

/// Legt eine Liste an; gibt es den Namen schon, deren Nummer.
pub fn create_list(conn: &Connection, name: &str) -> Result<i64> {
    let name = name.trim();
    anyhow::ensure!(
        !name.is_empty(),
        crate::tr!("Bitte einen Namen eingeben.", "Please enter a name.")
    );
    conn.execute("INSERT OR IGNORE INTO lists(name) VALUES(?)", [name])?;
    Ok(conn.query_row("SELECT id FROM lists WHERE name = ?", [name], |r| r.get(0))?)
}

pub fn rename_list(conn: &Connection, id: i64, name: &str) -> Result<()> {
    let name = name.trim();
    anyhow::ensure!(
        !name.is_empty(),
        crate::tr!("Bitte einen Namen eingeben.", "Please enter a name.")
    );
    conn.execute("UPDATE lists SET name = ? WHERE id = ?", params![name, id])
        .map_err(|_| {
            anyhow::anyhow!(crate::tr!(
                "Eine Liste „{name}“ gibt es schon.",
                "A list “{name}” already exists."
            ))
        })?;
    Ok(())
}

pub fn delete_list(conn: &Connection, id: i64) -> Result<()> {
    conn.execute("DELETE FROM list_items WHERE list_id = ?", [id])?;
    conn.execute("DELETE FROM lists WHERE id = ?", [id])?;
    Ok(())
}

/// Fassungen in eine Liste aufnehmen (`on`) oder herausnehmen.
pub fn set_in_list(conn: &Connection, id: i64, sha1s: &[String], on: bool) -> Result<()> {
    for sha1 in sha1s {
        if on {
            conn.execute(
                "INSERT OR IGNORE INTO list_items(list_id, sha1, added) VALUES(?, ?, ?)",
                params![id, sha1, now_secs()],
            )?;
        } else {
            conn.execute(
                "DELETE FROM list_items WHERE list_id = ? AND sha1 = ?",
                params![id, sha1],
            )?;
        }
    }
    Ok(())
}

/// Listen, in denen mindestens eine der Fassungen steht.
pub fn lists_of(conn: &Connection, sha1s: &[String]) -> Result<Vec<i64>> {
    let mut st = conn.prepare_cached("SELECT list_id FROM list_items WHERE sha1 = ?")?;
    let mut ids: Vec<i64> = Vec::new();
    for sha1 in sha1s {
        for id in st.query_map([sha1], |r| r.get(0))? {
            ids.push(id?);
        }
    }
    ids.sort_unstable();
    ids.dedup();
    Ok(ids)
}

#[derive(Debug, Clone, Default, Serialize, serde::Deserialize, PartialEq)]
pub struct Note {
    pub rating: i64,
    pub done: bool,
    pub note: String,
}

/// Notiz zu einem Spiel: die erste vorhandene unter den Fassungen (die gezeigte zuerst übergeben).
pub fn note_of(conn: &Connection, sha1s: &[String]) -> Result<Note> {
    let mut st = conn.prepare_cached("SELECT rating, done, note FROM notes WHERE sha1 = ?")?;
    for sha1 in sha1s {
        if let Some(n) = st
            .query_row([sha1], |r| {
                Ok(Note {
                    rating: r.get(0)?,
                    done: r.get::<_, i64>(1)? != 0,
                    note: r.get(2)?,
                })
            })
            .optional()?
        {
            return Ok(n);
        }
    }
    Ok(Note::default())
}

/// Zusätzliche Emulator-Optionen eines Spiels für eine Emulatorfamilie: die ersten vorhandenen unter den Fassungen.
pub fn emu_options_of(conn: &Connection, sha1s: &[String], family: &str) -> Result<String> {
    let mut st =
        conn.prepare_cached("SELECT args FROM emu_game_options WHERE sha1 = ? AND family = ?")?;
    for sha1 in sha1s {
        if let Some(a) = st.query_row([sha1, family], |r| r.get(0)).optional()? {
            return Ok(a);
        }
    }
    Ok(String::new())
}

/// Emulator-Optionen für alle Fassungen eines Spiels speichern; leer = löschen.
pub fn save_emu_options(
    conn: &Connection,
    sha1s: &[String],
    family: &str,
    args: &str,
) -> Result<()> {
    let args = args.trim();
    for sha1 in sha1s {
        if args.is_empty() {
            conn.execute(
                "DELETE FROM emu_game_options WHERE sha1 = ? AND family = ?",
                [sha1, family],
            )?;
        } else {
            conn.execute(
                "INSERT OR REPLACE INTO emu_game_options(sha1, family, args) VALUES(?, ?, ?)",
                params![sha1, family, args],
            )?;
        }
    }
    Ok(())
}

/// Notiz für alle Fassungen eines Spiels speichern; leer = löschen.
pub fn save_note(conn: &Connection, sha1s: &[String], n: &Note) -> Result<()> {
    let rating = n.rating.clamp(0, 5);
    let note = n.note.trim();
    for sha1 in sha1s {
        if rating == 0 && !n.done && note.is_empty() {
            conn.execute("DELETE FROM notes WHERE sha1 = ?", [sha1])?;
        } else {
            conn.execute(
                "INSERT OR REPLACE INTO notes(sha1, rating, done, note, changed) VALUES(?, ?, ?, ?, ?)",
                params![sha1, rating, n.done as i64, note, now_secs()],
            )?;
        }
    }
    Ok(())
}

#[derive(Debug, Clone, Serialize)]
pub struct ProposalLog {
    pub typ: String,
    pub ok: bool,
    pub response: String,
    pub sent_at: i64,
}

pub fn log_proposal(
    conn: &Connection,
    game_id: &str,
    typ: &str,
    ok: bool,
    response: &str,
) -> Result<()> {
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_secs() as i64);
    conn.execute(
        "INSERT INTO proposals(game_id, typ, ok, response, sent_at) VALUES(?, ?, ?, ?, ?)",
        params![game_id, typ, ok, response, now],
    )?;
    Ok(())
}

/// Bisher geschickte Vorschläge zu einem Spiel, neueste zuerst.
pub fn proposals(conn: &Connection, game_id: &str) -> Result<Vec<ProposalLog>> {
    let mut st = conn.prepare(
        "SELECT typ, ok, response, sent_at FROM proposals WHERE game_id = ? ORDER BY id DESC",
    )?;
    let rows = st.query_map([game_id], |r| {
        Ok(ProposalLog {
            typ: r.get(0)?,
            ok: r.get(1)?,
            response: r.get(2)?,
            sent_at: r.get(3)?,
        })
    })?;
    Ok(rows.collect::<Result<_, _>>()?)
}

/// Fassung beim Zusammenfassen allein stehen lassen (`true`) oder wieder einordnen.
pub fn set_ungrouped(conn: &Connection, sha1: &str, on: bool) -> Result<()> {
    if on {
        conn.execute("INSERT OR IGNORE INTO ungrouped(sha1) VALUES(?)", [sha1])?;
    } else {
        conn.execute("DELETE FROM ungrouped WHERE sha1 = ?", [sha1])?;
    }
    Ok(())
}

pub fn record_launch(conn: &Connection, sha1: &str, device: &str) -> Result<()> {
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_secs() as i64);
    conn.execute(
        "INSERT INTO launches(sha1, device, at) VALUES(?, ?, ?)",
        params![sha1, device, now],
    )?;
    Ok(())
}

// ---------------------------------------------------------------- Einstellungen

pub fn get_setting(conn: &Connection, key: &str) -> Result<Option<String>> {
    Ok(conn
        .query_row("SELECT value FROM settings WHERE key = ?", [key], |r| {
            r.get(0)
        })
        .optional()?)
}

pub fn set_setting(conn: &Connection, key: &str, value: &str) -> Result<()> {
    conn.execute(
        "INSERT INTO settings(key, value) VALUES(?, ?) ON CONFLICT(key) DO UPDATE SET value = excluded.value",
        params![key, value],
    )?;
    Ok(())
}

/// Tragbare Fassung: Der Stick hat an diesem Rechner einen anderen Laufwerksbuchstaben bekommen.
/// Schreibt Ordner-Quellen und den Emulator-Pfad von `old` (z. B. `"E:"`) auf `new` um und merkt
/// sich `new` als Laufwerk der App. Gibt die Zahl der geänderten Einträge zurück.
pub fn rewrite_drive(conn: &Connection, old: &str, new: &str) -> Result<usize> {
    let pattern =
        |col: &str| format!("upper(substr({col}, 1, 3)) IN (upper(?1) || '\\', upper(?1) || '/')");
    let mut n = conn.execute(
        &format!(
            "UPDATE OR IGNORE sources SET location = ?2 || substr(location, 3)
             WHERE kind = 'local' AND {}",
            pattern("location")
        ),
        params![old, new],
    )?;
    n += conn.execute(
        &format!(
            "UPDATE settings SET value = ?2 || substr(value, 3)
             WHERE (key = 'emulator_path' OR key GLOB 'emulator_path_[0-9]*') AND {}",
            pattern("value")
        ),
        params![old, new],
    )?;
    set_setting(conn, "portable_drive", new)?;
    Ok(n)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn szene_kennung_im_dateinamen() {
        for f in [
            "ai-cyberpatrol+",
            "djar104+ds[r]",
            "Void Striker+(AI)",
            "xi-coastdefense+",
            "Jack the Ninja+2D",
        ] {
            assert!(scene_file(f), "{f}");
        }
        for f in [
            "International Karate +",
            "Void Striker",
            "coastdefense",
            "+start",
            "",
        ] {
            assert!(!scene_file(f), "{f}");
        }
    }

    #[test]
    fn suche_mit_sehr_vielen_treffern() {
        // Mehr Ordner, als SQLite Parameter in einer Abfrage erlaubt (32 766).
        let conn = open_in_memory().unwrap();
        conn.execute_batch(
            "INSERT INTO sources(id, kind, label, location) VALUES (1, 'folder', 'x', '/x');
             WITH RECURSIVE n(i) AS (SELECT 1 UNION ALL SELECT i + 1 FROM n WHERE i < 33000)
             INSERT INTO contents(sha1, md5, crc32, format, size) SELECT 's' || i, '', '', 'D64', 1 FROM n;
             INSERT INTO files(source_id, path, member, sha1, title, fsize, fmtime, seen)
             SELECT 1, 'o' || sha1 || '/spiel a.d64', '', sha1, 'Spiel ' || sha1, 1, 1, 1 FROM contents;",
        )
        .unwrap();
        let hits = search_with(
            &conn,
            &Search {
                query: "spiel".into(),
                group: true,
                limit: 50,
                ..Default::default()
            },
        )
        .unwrap();
        assert_eq!(hits.len(), 50);
    }

    #[test]
    fn zwischendaten_bleiben_im_arbeitsspeicher() {
        let conn = open_in_memory().unwrap();
        let store: i64 = conn
            .query_row("PRAGMA temp_store", [], |r| r.get(0))
            .unwrap();
        assert_eq!(store, 2);
    }

    #[test]
    fn emulator_optionen_je_spiel() {
        let conn = open_in_memory().unwrap();
        let both = ["a".to_string(), "b".to_string()];
        save_emu_options(&conn, &both, "vice", " -ntsc ").unwrap();
        save_emu_options(&conn, &both, "denise", "-vic-6567R8").unwrap();
        assert_eq!(
            emu_options_of(&conn, &["b".to_string()], "vice").unwrap(),
            "-ntsc"
        );
        assert_eq!(
            emu_options_of(&conn, &both, "denise").unwrap(),
            "-vic-6567R8"
        );
        save_emu_options(&conn, &both, "vice", "").unwrap();
        assert_eq!(emu_options_of(&conn, &both, "vice").unwrap(), "");
        assert_eq!(
            emu_options_of(&conn, &both, "denise").unwrap(),
            "-vic-6567R8"
        );
    }

    #[test]
    fn laufwerk_umschreiben() {
        let conn = open_in_memory().unwrap();
        conn.execute_batch(
            "INSERT INTO sources(kind, label, location) VALUES
               ('local', 'Stick', 'E:\\Games'), ('local', 'Platte', 'C:\\Spiele'),
               ('local', 'Wurzel', 'e:/'), ('ultimate', 'U64', 'ftp://192.0.2.1/USB0')",
        )
        .unwrap();
        set_setting(&conn, "emulator_path", "E:\\VICE\\bin\\x64sc.exe").unwrap();
        set_setting(&conn, "emulator_path_2", "E:\\Denise\\Denise.exe").unwrap();
        assert_eq!(rewrite_drive(&conn, "E:", "F:").unwrap(), 4);
        let locs: Vec<String> = conn
            .prepare("SELECT location FROM sources ORDER BY id")
            .unwrap()
            .query_map([], |r| r.get(0))
            .unwrap()
            .map(|r| r.unwrap())
            .collect();
        assert_eq!(
            locs,
            ["F:\\Games", "C:\\Spiele", "F:/", "ftp://192.0.2.1/USB0"]
        );
        assert_eq!(
            get_setting(&conn, "emulator_path").unwrap().as_deref(),
            Some("F:\\VICE\\bin\\x64sc.exe")
        );
        assert_eq!(
            get_setting(&conn, "emulator_path_2").unwrap().as_deref(),
            Some("F:\\Denise\\Denise.exe")
        );
        assert_eq!(
            get_setting(&conn, "portable_drive").unwrap().as_deref(),
            Some("F:")
        );
    }

    fn file(
        conn: &Connection,
        source: i64,
        path: &str,
        sha1: &str,
        title: &str,
        year: Option<&str>,
    ) {
        conn.execute(
            "INSERT OR IGNORE INTO contents(sha1, md5, crc32, size, format) VALUES(?, '', '', 1, 'PRG')",
            [sha1],
        )
        .unwrap();
        conn.execute(
            "INSERT INTO files(source_id, path, fsize, fmtime, sha1, title, year, seen) VALUES(?, ?, 1, 0, ?, ?, ?, 1)",
            params![source, path, sha1, title, year],
        )
        .unwrap();
    }

    #[test]
    fn filter_und_sortierung() {
        let conn = open_in_memory().unwrap();
        conn.execute_batch(
            "INSERT INTO sources(id, kind, label, location) VALUES(1, 'local', 'A', '/a'), (2, 'local', 'B', '/b')",
        )
        .unwrap();
        file(&conn, 1, "x/100%_game.prg", "s1", "Zaxxon", Some("1984"));
        file(&conn, 1, "x/b.prg", "s2", "Archon", Some("1983"));
        file(&conn, 2, "y/b.prg", "s2", "Archon", Some("1983"));
        file(&conn, 2, "y/c.prg", "s3", "Boulder Dash", None);
        conn.execute("INSERT INTO metadata(sha1, provider, status, fetched_at) VALUES('s3', 'screenscraper', 'ok', 0)", [])
            .unwrap();

        let titles = |s: Search| {
            search_with(&conn, &s)
                .unwrap()
                .into_iter()
                .map(|r| r.title)
                .collect::<Vec<_>>()
        };
        assert_eq!(
            titles(Search::default()),
            ["Archon", "Boulder Dash", "Zaxxon"]
        );
        assert_eq!(
            titles(Search {
                desc: true,
                ..Default::default()
            }),
            ["Zaxxon", "Boulder Dash", "Archon"]
        );
        // Jahr: fehlende Angaben stehen immer am Ende.
        assert_eq!(
            titles(Search {
                sort: "year".into(),
                ..Default::default()
            }),
            ["Archon", "Zaxxon", "Boulder Dash"]
        );
        assert_eq!(
            titles(Search {
                sort: "year".into(),
                desc: true,
                ..Default::default()
            }),
            ["Zaxxon", "Archon", "Boulder Dash"]
        );
        // Plugin-Spalte: nach Sortierschlüssel, ohne Wert ans Ende – zusammengefasst und einzeln.
        conn.execute_batch(
            "INSERT INTO plugin_values(plugin, key, sha1, value, sort) VALUES
               ('m', 'col:pin', 's1', '01.12.2026', '2026-12-01'),
               ('m', 'col:pin', 's3', '30.11.2026', '2026-11-30')",
        )
        .unwrap();
        for group in [false, true] {
            assert_eq!(
                titles(Search {
                    sort: "p:m/pin".into(),
                    group,
                    ..Default::default()
                }),
                ["Boulder Dash", "Zaxxon", "Archon"]
            );
            assert_eq!(
                titles(Search {
                    sort: "p:m/pin".into(),
                    desc: true,
                    group,
                    ..Default::default()
                }),
                ["Zaxxon", "Boulder Dash", "Archon"]
            );
        }
        assert_eq!(plugin_sort("p:/x"), None);
        assert_eq!(plugin_sort("title"), None);
        assert_eq!(
            titles(Search {
                source_id: Some(2),
                ..Default::default()
            }),
            ["Archon", "Boulder Dash"]
        );
        assert_eq!(
            titles(Search {
                only_duplicates: true,
                ..Default::default()
            }),
            ["Archon"]
        );
        assert_eq!(
            titles(Search {
                only_meta: true,
                ..Default::default()
            }),
            ["Boulder Dash"]
        );
        // % und _ werden wörtlich gesucht.
        assert_eq!(
            titles(Search {
                query: "100%_".into(),
                ..Default::default()
            }),
            ["Zaxxon"]
        );
        assert!(
            titles(Search {
                query: "1000".into(),
                ..Default::default()
            })
            .is_empty()
        );
    }

    #[test]
    fn gleiche_spiele_zusammenfassen() {
        let conn = open_in_memory().unwrap();
        conn.execute(
            "INSERT INTO sources(id, kind, label, location) VALUES(1, 'local', 'A', '/a')",
            [],
        )
        .unwrap();
        file(
            &conn,
            1,
            "giana.d64",
            "g1",
            "Great Giana Sisters, The",
            Some("1987"),
        );
        file(
            &conn,
            1,
            "giana2.d64",
            "g1",
            "Great Giana Sisters, The",
            Some("1987"),
        );
        file(
            &conn,
            1,
            "Giana (crack).prg",
            "g2",
            "Great Giana Sisters",
            None,
        );
        file(&conn, 1, "gs.crt", "g3", "GS EasyFlash", None);
        file(&conn, 1, "boulder.prg", "b1", "Boulder Dash", None);
        file(&conn, 1, "boulder2.prg", "b2", "Boulder Dash II", None);
        file(&conn, 1, "x/a.prg", "x1", "a", None);
        file(&conn, 1, "u/side1.d64", "u1", "side1", None);
        file(&conn, 1, "v/side1.d64", "u2", "side1", None);
        file(&conn, 1, "y/a.prg", "x2", "a", None);
        conn.execute("UPDATE contents SET format = 'CRT' WHERE sha1 = 'g3'", [])
            .unwrap();
        // g3 hat einen anderen Namen, aber dieselbe Spielnummer wie g2.
        conn.execute_batch(
            "INSERT INTO metadata(sha1, provider, status, game_id, title, fetched_at)
               VALUES('g3', 'screenscraper', 'ok', '42', 'Great Giana Sisters', 0),
                     ('b1', 'screenscraper', 'ok', '7', 'Boulder Dash', 0)",
        )
        .unwrap();

        let rows = search_with(
            &conn,
            &Search {
                group: true,
                ..Default::default()
            },
        )
        .unwrap();
        let summary: Vec<(String, usize, String)> = rows
            .iter()
            .map(|r| (r.title.clone(), r.variants.len(), r.formats.clone()))
            .collect();
        assert_eq!(
            summary,
            [
                ("a".to_string(), 1, "PRG".to_string()),
                ("a".to_string(), 1, "PRG".to_string()),
                ("Boulder Dash".to_string(), 1, "PRG".to_string()),
                ("Boulder Dash II".to_string(), 1, "PRG".to_string()),
                ("Great Giana Sisters".to_string(), 3, "CRT, PRG".to_string()),
                ("side1".to_string(), 1, "PRG".to_string()),
                ("side1".to_string(), 1, "PRG".to_string()),
            ]
        );
        let giana = &rows[4];
        assert_eq!(
            giana.sha1, "g3",
            "Fassung mit Beschreibung vertritt die Gruppe"
        );
        assert_eq!(giana.locations, 4);
        assert_eq!(rows_for(&conn, &giana.variants).unwrap().len(), 3);
        assert_eq!(
            search_with(
                &conn,
                &Search {
                    group: true,
                    limit: 2,
                    ..Default::default()
                }
            )
            .unwrap()
            .len(),
            2
        );
        assert_eq!(
            search_with(&conn, &Search::default()).unwrap().len(),
            9,
            "ohne Zusammenfassen je Inhalt"
        );
    }

    #[test]
    fn filter_nach_art() {
        let conn = open_in_memory().unwrap();
        conn.execute(
            "INSERT INTO sources(id, kind, label, location) VALUES(1, 'local', 'A', '/a')",
            [],
        )
        .unwrap();
        file(&conn, 1, "a.prg", "s1", "Alpha", None);
        file(&conn, 1, "b.prg", "s2", "Beta", None);
        file(&conn, 1, "c.prg", "s3", "Gamma", None);
        conn.execute(
            "INSERT INTO metadata(sha1, provider, status, title, kind, fetched_at) VALUES
             ('s1', 'own', 'ok', 'Alpha', NULL, 0), ('s2', 'own', 'ok', 'Beta', 'demo', 0)",
            [],
        )
        .unwrap();
        let titles = |kind: &str| {
            search_with(
                &conn,
                &Search {
                    kind: kind.into(),
                    ..Default::default()
                },
            )
            .unwrap()
            .into_iter()
            .map(|r| r.title)
            .collect::<Vec<_>>()
        };
        assert_eq!(titles(""), ["Alpha", "Beta", "Gamma"]);
        assert_eq!(
            titles("game"),
            ["Alpha", "Gamma"],
            "ohne Angaben zählt als Spiel"
        );
        assert_eq!(titles("demo"), ["Beta"]);
        assert_eq!(normalize_kind(" Game "), None);
        assert_eq!(normalize_kind("Intro").as_deref(), Some("intro"));
    }

    #[test]
    fn datenbank_version() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("t.sqlite");
        let conn = open(&path).unwrap();
        assert_eq!(schema_version(&conn).unwrap(), SCHEMA_VERSION);
        // Datenbank einer künftigen Fassung: nicht öffnen statt kaputtschreiben.
        conn.execute_batch(&format!("PRAGMA user_version = {}", SCHEMA_VERSION + 1))
            .unwrap();
        drop(conn);
        let e = open(&path).unwrap_err().to_string();
        assert!(e.contains("neueren Fassung"), "{e}");
    }

    #[test]
    fn sammlungsstatistik() {
        let conn = open_in_memory().unwrap();
        conn.execute(
            "INSERT INTO sources(id, kind, label, location) VALUES(1, 'local', 'A', '/a')",
            [],
        )
        .unwrap();
        file(&conn, 1, "x.d64", "s1", "Alpha", None);
        file(&conn, 1, "y.prg", "s2", "Beta", None);
        file(&conn, 1, "z.crt", "s3", "Gamma", None);
        conn.execute("UPDATE contents SET size = 10", []).unwrap();
        conn.execute(
            "UPDATE files SET year = '1984', publisher = 'Datei' WHERE sha1 = 's3'",
            [],
        )
        .unwrap();
        conn.execute(
            "INSERT INTO metadata(sha1, provider, status, year, publisher, genres, fetched_at) VALUES
             ('s1', 'own', 'ok', '1987', 'Rainbow Arts', 'Plattform / Jump ''n'' Run, Action', 0),
             ('s2', 'screenscraper', 'ok', '1991-05-01', 'Rainbow Arts', 'Action', 0)",
            [],
        )
        .unwrap();
        conn.execute(
            "INSERT INTO launches(sha1, device, at) VALUES('s1', 'E2', 1), ('s1', 'Emulator', 2)",
            [],
        )
        .unwrap();
        conn.execute("INSERT INTO favorites(sha1, added) VALUES('s2', 0)", [])
            .unwrap();
        let s = collection_stats(&conn).unwrap();
        assert_eq!((s.files, s.contents, s.bytes, s.sources), (3, 3, 30, 1));
        assert_eq!((s.with_meta, s.own, s.favorites), (2, 1, 1));
        assert_eq!((s.launches, s.launched), (2, 1));
        assert_eq!(
            s.by_decade,
            [("1980".to_string(), 2), ("1990".to_string(), 1)]
        );
        assert_eq!(s.without_year, 0);
        assert_eq!(s.top_genres[0], ("Action".to_string(), 2));
        assert_eq!(s.top_publishers[0], ("Rainbow Arts".to_string(), 2));
        assert_eq!(s.top_publishers[1], ("Datei".to_string(), 1));
    }

    #[test]
    fn aufraeum_uebersicht() {
        let conn = open_in_memory().unwrap();
        conn.execute("INSERT INTO sources(id, kind, label, location) VALUES(1, 'local', 'A', '/a'), (2, 'local', 'B', '/b')", [])
            .unwrap();
        file(&conn, 1, "x.d64", "s1", "Alpha", None);
        file(&conn, 1, "kopie/x.d64", "s1", "Alpha", None);
        file(&conn, 2, "x.d64", "s1", "Alpha", None);
        file(&conn, 1, "y.prg", "s2", "Beta", None);
        conn.execute("UPDATE contents SET size = 100", []).unwrap();
        conn.execute("UPDATE contents SET detail = 'D64: Datei beschädigt oder unbekannter Aufbau' WHERE sha1 = 's2'", [])
            .unwrap();
        conn.execute(
            "INSERT INTO metadata(sha1, provider, status, fetched_at) VALUES('s1', 'own', 'ok', 0)",
            [],
        )
        .unwrap();
        let c = cleanup(&conn).unwrap();
        assert_eq!((c.dup_contents, c.dup_files, c.dup_bytes), (1, 3, 200));
        assert_eq!((c.same_source_contents, c.same_source_bytes), (1, 100));
        assert_eq!((c.damaged, c.without_meta), (1, 1));
        let titles = |s: Search| {
            search_with(&conn, &s)
                .unwrap()
                .into_iter()
                .map(|r| r.title)
                .collect::<Vec<_>>()
        };
        assert_eq!(
            titles(Search {
                only_damaged: true,
                ..Default::default()
            }),
            ["Beta"]
        );
        assert_eq!(
            titles(Search {
                without_meta: true,
                ..Default::default()
            }),
            ["Beta"]
        );
    }

    #[test]
    fn listen_und_notizen() {
        let conn = open_in_memory().unwrap();
        conn.execute(
            "INSERT INTO sources(id, kind, label, location) VALUES(1, 'local', 'A', '/a')",
            [],
        )
        .unwrap();
        file(&conn, 1, "a.prg", "s1", "Alpha", None);
        file(&conn, 1, "b.prg", "s2", "Beta", None);
        let id = create_list(&conn, "Partyspiele").unwrap();
        assert_eq!(
            create_list(&conn, "partyspiele").unwrap(),
            id,
            "gleicher Name ohne Groß/klein = dieselbe Liste"
        );
        set_in_list(&conn, id, &["s2".into()], true).unwrap();
        let titles = |s: Search| {
            search_with(&conn, &s)
                .unwrap()
                .into_iter()
                .map(|r| r.title)
                .collect::<Vec<_>>()
        };
        assert_eq!(
            titles(Search {
                list_id: Some(id),
                ..Default::default()
            }),
            ["Beta"]
        );
        assert_eq!(
            lists(&conn).unwrap(),
            [GameList {
                id,
                name: "Partyspiele".into(),
                count: 1
            }]
        );
        assert_eq!(lists_of(&conn, &["s1".into(), "s2".into()]).unwrap(), [id]);
        rename_list(&conn, id, "Mit Freunden").unwrap();
        assert_eq!(lists(&conn).unwrap()[0].name, "Mit Freunden");

        let n = Note {
            rating: 4,
            done: true,
            note: "Code: 1234".into(),
        };
        save_note(&conn, &["s1".into()], &n).unwrap();
        assert_eq!(note_of(&conn, &["s2".into(), "s1".into()]).unwrap(), n);
        let r = search_with(&conn, &Search::default()).unwrap();
        let alpha = r.iter().find(|r| r.title == "Alpha").unwrap();
        assert_eq!((alpha.rating, alpha.done), (4, true));
        save_note(&conn, &["s1".into()], &Note::default()).unwrap();
        assert_eq!(note_of(&conn, &["s1".into()]).unwrap(), Note::default());
        let n: i64 = conn
            .query_row("SELECT COUNT(*) FROM notes", [], |r| r.get(0))
            .unwrap();
        assert_eq!(n, 0, "leere Notiz wird gelöscht");

        delete_list(&conn, id).unwrap();
        assert!(lists(&conn).unwrap().is_empty());
        let n: i64 = conn
            .query_row("SELECT COUNT(*) FROM list_items", [], |r| r.get(0))
            .unwrap();
        assert_eq!(n, 0);
    }

    #[test]
    fn favoriten_und_zuletzt_gestartet() {
        let conn = open_in_memory().unwrap();
        conn.execute(
            "INSERT INTO sources(id, kind, label, location) VALUES(1, 'local', 'A', '/a')",
            [],
        )
        .unwrap();
        file(&conn, 1, "a.prg", "s1", "Alpha", None);
        file(&conn, 1, "b.prg", "s2", "Beta", None);
        file(&conn, 1, "c.prg", "s3", "Gamma", None);
        assert!(toggle_favorite(&conn, "s2").unwrap());
        let titles = |s: Search| {
            search_with(&conn, &s)
                .unwrap()
                .into_iter()
                .map(|r| r.title)
                .collect::<Vec<_>>()
        };
        assert_eq!(
            titles(Search {
                only_favorites: true,
                ..Default::default()
            }),
            ["Beta"]
        );
        assert!(!toggle_favorite(&conn, "s2").unwrap());
        assert!(
            titles(Search {
                only_favorites: true,
                ..Default::default()
            })
            .is_empty()
        );

        conn.execute("INSERT INTO launches(sha1, device, at) VALUES('s1', 'E2', 100), ('s3', 'E2', 200), ('s1', 'C64U', 50)", [])
            .unwrap();
        assert_eq!(
            titles(Search {
                recent: true,
                ..Default::default()
            }),
            ["Gamma", "Alpha"]
        );
        let rows = search_with(&conn, &Search::default()).unwrap();
        assert_eq!(rows[0].last_launched, Some(100));
        assert_eq!(rows[0].launch_count, 2);
        assert_eq!(rows[1].last_launched, None);
        assert_eq!(rows[1].launch_count, 0);
        // Am häufigsten gestartet: Alpha (2) vor Gamma (1), Beta (nie) fehlt.
        assert_eq!(
            titles(Search {
                most_launched: true,
                ..Default::default()
            }),
            ["Alpha", "Gamma"]
        );

        // Selbst geschrieben (teilbar): eigene Angaben, nicht die auf Grundlage von ScreenScraper bearbeiteten.
        conn.execute(
            "INSERT INTO metadata(sha1, provider, status, game_id, title, fetched_at) VALUES
             ('s1', 'own', 'ok', NULL, 'Alpha', 0), ('s2', 'own:edited', 'ok', '123', 'Beta', 0),
             ('s3', 'screenscraper', 'notfound', NULL, NULL, 0)",
            [],
        )
        .unwrap();
        assert_eq!(
            titles(Search {
                shareable: true,
                ..Default::default()
            }),
            ["Alpha"]
        );
    }

    #[test]
    fn csv_export() {
        let conn = open_in_memory().unwrap();
        conn.execute(
            "INSERT INTO sources(id, kind, label, location) VALUES(1, 'local', 'Spiele', '/s')",
            [],
        )
        .unwrap();
        file(
            &conn,
            1,
            "a/x.prg",
            "s1",
            "Spy vs. Spy; Island \"Caper\"",
            Some("1985"),
        );
        file(
            &conn,
            1,
            "b/x.prg",
            "s1",
            "Spy vs. Spy; Island \"Caper\"",
            Some("1985"),
        );
        let (csv, n) = export_csv(&conn, &Search::default()).unwrap();
        assert_eq!(n, 1);
        let lines: Vec<&str> = csv.lines().collect();
        assert!(lines[0].starts_with("\u{feff}Titel;Jahr"));
        assert!(
            lines[1].starts_with("\"Spy vs. Spy; Island \"\"Caper\"\"\";1985;"),
            "{}",
            lines[1]
        );
        assert!(
            lines[1].contains("Spiele: a/x.prg | Spiele: b/x.prg")
                || lines[1].contains("Spiele: b/x.prg | Spiele: a/x.prg")
        );
    }

    #[test]
    fn alte_geraetetabelle_bekommt_wlan_mac() {
        let conn = Connection::open_in_memory().unwrap();
        conn.execute_batch(
            "CREATE TABLE devices(id INTEGER PRIMARY KEY, name TEXT NOT NULL, host TEXT NOT NULL UNIQUE,
                                  product TEXT NOT NULL, upload_dir TEXT NOT NULL);
             INSERT INTO devices(name, host, product, upload_dir) VALUES('E2', '1.2.3.4', 'U64', '/USB0/B');",
        )
        .unwrap();
        init(&conn).unwrap();
        init(&conn).unwrap(); // zweimal: darf nichts doppelt anlegen
        let mac: String = conn
            .query_row("SELECT wifi_mac FROM devices", [], |r| r.get(0))
            .unwrap();
        assert_eq!(mac, "");
    }

    #[test]
    fn alte_eigene_angaben_mit_spielnummer_gelten_als_bearbeitet() {
        let conn = Connection::open_in_memory().unwrap();
        conn.execute_batch(SCHEMA).unwrap();
        conn.execute(
            "INSERT INTO metadata(sha1, provider, status, game_id, fetched_at) VALUES('a', 'own', 'ok', '7', 0), ('b', 'own', 'ok', NULL, 0)",
            [],
        )
        .unwrap();
        init(&conn).unwrap();
        // Danach selbst geschrieben, mit Spielnummer: darf ein zweiter Start nicht umstellen.
        conn.execute("INSERT INTO metadata(sha1, provider, status, game_id, fetched_at) VALUES('c', 'own', 'ok', '8', 0)", []).unwrap();
        init(&conn).unwrap();
        let p = |s: &str| {
            conn.query_row("SELECT provider FROM metadata WHERE sha1 = ?", [s], |r| {
                r.get::<_, String>(0)
            })
            .unwrap()
        };
        assert_eq!(
            (p("a"), p("b"), p("c")),
            ("own:edited".into(), "own".into(), "own".into())
        );
    }

    #[test]
    fn titelkennung_mit_umlaut_am_ende() {
        // Früher Absturz beim Start: Abschneiden des letzten Bytes traf mitten ins „ö“.
        assert_eq!(title_key("Schlümpfö").as_deref(), Some("schlümpfö"));
        assert_eq!(title_key("Göö"), None);
        assert_eq!(title_key("Disk B"), None);
        assert_eq!(title_key("Side 2"), None);
        assert!(title_key("Diskö").is_some());
    }

    #[test]
    fn aus_gruppe_geloeste_fassung_steht_allein() {
        let conn = open_in_memory().unwrap();
        let dir = tempfile::tempdir().unwrap();
        let src = add_local_source(&conn, dir.path()).unwrap();
        for (sha1, title) in [("s1", "Speed"), ("s2", "SPEED")] {
            conn.execute(
                "INSERT INTO contents(sha1, size, crc32, md5, format) VALUES(?, 1, '', '', 'D64')",
                [sha1],
            )
            .unwrap();
            conn.execute(
                "INSERT INTO files(source_id, path, fsize, fmtime, sha1, title, seen) VALUES(?, ?, 1, 0, ?, ?, 0)",
                params![src, format!("{sha1}.d64"), sha1, title],
            )
            .unwrap();
        }
        let grouped = |c: &Connection| {
            search_with(
                c,
                &Search {
                    group: true,
                    ..Default::default()
                },
            )
            .unwrap()
            .len()
        };
        assert_eq!(grouped(&conn), 1);
        set_ungrouped(&conn, "s2", true).unwrap();
        assert_eq!(grouped(&conn), 2);
        set_ungrouped(&conn, "s2", false).unwrap();
        assert_eq!(grouped(&conn), 1);
    }

    #[test]
    fn diskettenreihe_zaehlt_seiten_und_beginnt_mit_disk_1() {
        let conn = open_in_memory().unwrap();
        let dir = tempfile::tempdir().unwrap();
        let src = add_local_source(&conn, dir.path()).unwrap();
        for (sha1, title) in [
            ("d2", "Comaland - Side 2"),
            ("d1", "Comaland - Side 1"),
            ("d3", "Comaland - Side 3"),
        ] {
            conn.execute(
                "INSERT INTO contents(sha1, size, crc32, md5, format) VALUES(?, 1, '', '', 'D64')",
                [sha1],
            )
            .unwrap();
            conn.execute(
                "INSERT INTO files(source_id, path, fsize, fmtime, sha1, title, seen) VALUES(?, ?, 1, 0, ?, ?, 0)",
                params![src, format!("{sha1}.d64"), sha1, title],
            )
            .unwrap();
        }
        let rows = search_with(
            &conn,
            &Search {
                group: true,
                ..Default::default()
            },
        )
        .unwrap();
        assert_eq!(rows.len(), 1);
        let r = &rows[0];
        assert_eq!(
            (
                r.sha1.as_str(),
                r.disk.as_deref(),
                r.disks,
                r.title.as_str()
            ),
            ("d1", Some("1"), 3, "Comaland")
        );
        assert_eq!(r.disk_set.as_deref(), Some("D64:comaland"));
    }

    #[test]
    fn diskettenreihe_ueber_den_ordner() {
        let conn = open_in_memory().unwrap();
        let dir = tempfile::tempdir().unwrap();
        let src = add_local_source(&conn, dir.path()).unwrap();
        let files = [
            ("a", "SUMMER1A", "s5/SUMMER1A_07545_03/SUMMER1A.G64", "G64"),
            ("b", "SUMMER1B", "s5/SUMMER1A_07545_03/SUMMER1B.D64", "D64"),
            ("c", "SUMMER1C", "s5/SUMMER1A_07545_03/SUMMER1C.D64", "D64"),
            // gleicher Name bis aufs letzte Zeichen, aber anderer Ordner: keine Reihe
            ("x", "SUMMER1D", "anderswo/SUMMER1D.D64", "D64"),
        ];
        for (sha1, title, path, format) in files {
            conn.execute(
                "INSERT INTO contents(sha1, size, crc32, md5, format) VALUES(?, 1, '', '', ?)",
                [sha1, format],
            )
            .unwrap();
            conn.execute(
                "INSERT INTO files(source_id, path, fsize, fmtime, sha1, title, seen) VALUES(?, ?, 1, 0, ?, ?, 0)",
                params![src, path, sha1, title],
            )
            .unwrap();
        }
        let rows = search_with(
            &conn,
            &Search {
                group: true,
                ..Default::default()
            },
        )
        .unwrap();
        let set = rows
            .iter()
            .find(|r| r.variants.len() == 3)
            .expect("A, B, C zusammen");
        assert_eq!(
            (set.sha1.as_str(), set.disks, set.title.as_str()),
            ("a", 3, "SUMMER1")
        );
        let v = rows_for(&conn, &set.variants).unwrap();
        assert_eq!(
            v.iter()
                .map(|r| r.disk.clone().unwrap())
                .collect::<Vec<_>>(),
            ["A", "B", "C"]
        );
        assert!(rows.iter().any(|r| r.sha1 == "x" && r.disk.is_none()));
    }

    /// Quelle mit Dateien gleichen Namens für verschiedene Rechner: (Datenbank, C64-Quelle, C16-Quelle).
    fn two_systems(dir: &Path) -> (Connection, i64, i64) {
        let conn = open(&dir.join("spiele.sqlite")).unwrap();
        let mut ids = Vec::new();
        for (name, b) in [("c64", 1u8), ("c16", 2)] {
            let folder = dir.join(name);
            std::fs::create_dir_all(&folder).unwrap();
            std::fs::write(folder.join("Archon.prg"), [0x01, 0x10, b]).unwrap();
            let id = add_local_source(&conn, &folder).unwrap();
            set_source_platform(&conn, id, name).unwrap();
            ids.push(id);
        }
        for id in &ids {
            rescan(&conn, *id);
        }
        (conn, ids[0], ids[1])
    }

    fn rescan(conn: &Connection, id: i64) {
        let no = std::sync::atomic::AtomicBool::new(false);
        crate::scan::scan_local(conn, id, &no, &mut |_| {}).unwrap();
    }

    #[test]
    fn plattform_je_quelle_und_spiel() {
        let dir = tempfile::tempdir().unwrap();
        let (conn, c64, c16) = two_systems(dir.path());
        let find = |platform: &str| {
            search_with(
                &conn,
                &Search {
                    platform: platform.into(),
                    group: true,
                    ..Default::default()
                },
            )
            .unwrap()
        };
        assert_eq!(platforms_in_use(&conn).unwrap(), ["c64", "c16"]);
        // Gleicher Titel, anderer Rechner: nie eine Zeile.
        assert_eq!(find("").len(), 2);
        let (a, b) = (find("c64").remove(0), find("c16").remove(0));
        assert_eq!((a.variants.len(), b.variants.len()), (1, 1));
        // $1001 ist beim C16 üblich, beim C64 nicht.
        assert_eq!(a.detail.as_deref(), Some("Ladeadresse $1001"));
        assert_eq!(b.detail, None);

        // Angabe des Nutzers geht vor und übersteht Verschwinden und Neuscan.
        let sha1s = [b.sha1.clone()];
        set_platform_choice(&conn, &sha1s, Some("c64"), None).unwrap();
        assert_eq!(platform_of(&conn, &b.sha1).unwrap().id, "c64");
        let file = dir.path().join("c16/Archon.prg");
        let data = std::fs::read(&file).unwrap();
        std::fs::remove_file(&file).unwrap();
        rescan(&conn, c16);
        assert!(rows_for(&conn, &sha1s).unwrap().is_empty());
        std::fs::write(&file, data).unwrap();
        rescan(&conn, c16);
        assert_eq!(platform_of(&conn, &b.sha1).unwrap().id, "c64");
        assert_eq!(details(&conn, &b.sha1).unwrap().platform_choice, "c64");
        // Wieder automatisch: die Quelle zählt. Ein Modell gilt nur bei seiner Plattform.
        set_platform_choice(&conn, &sha1s, Some(""), Some("c16")).unwrap();
        let row = details(&conn, &b.sha1).unwrap().row;
        assert_eq!((row.platform.as_str(), row.model.as_str()), ("c16", "c16"));
        set_source_platform(&conn, c16, "c64").unwrap();
        let row = details(&conn, &b.sha1).unwrap().row;
        assert_eq!((row.platform.as_str(), row.model.as_str()), ("c64", ""));
        assert_eq!(platforms_in_use(&conn).unwrap(), ["c64"]);
        assert!(set_source_platform(&conn, c64, "atari").is_err());
        assert!(set_platform_choice(&conn, &sha1s, Some("atari"), None).is_err());
    }

    #[test]
    fn plattformwechsel_verwirft_nur_automatisches() {
        let dir = tempfile::tempdir().unwrap();
        let (conn, _, c16) = two_systems(dir.path());
        let sha1 = search_with(
            &conn,
            &Search {
                platform: "c16".into(),
                ..Default::default()
            },
        )
        .unwrap()[0]
            .sha1
            .clone();
        for (provider, bleibt) in [
            ("screenscraper:name", false),
            ("screenscraper:manual", true),
            ("own", true),
            ("shared", true),
        ] {
            conn.execute(
                "INSERT OR REPLACE INTO metadata(sha1, provider, status, title, fetched_at) VALUES(?, ?, 'ok', 'X', 0)",
                [&sha1, provider],
            )
            .unwrap();
            set_source_platform(&conn, c16, "c64").unwrap();
            assert_eq!(
                details(&conn, &sha1).unwrap().meta.is_some(),
                bleibt,
                "{provider}"
            );
            set_source_platform(&conn, c16, "c16").unwrap();
        }
    }

    #[test]
    fn kopfkennung_geht_vor_quelle() {
        let dir = tempfile::tempdir().unwrap();
        let conn = open(&dir.path().join("spiele.sqlite")).unwrap();
        let folder = dir.path().join("gemischt");
        std::fs::create_dir_all(&folder).unwrap();
        let mut crt = crate::formats::testdata::crt("MORIA8", 0);
        std::fs::write(folder.join("c64.crt"), &crt).unwrap();
        crt[..16].copy_from_slice(b"PLUS4 CARTRIDGE ");
        std::fs::write(folder.join("plus4.crt"), &crt).unwrap();
        let id = add_local_source(&conn, &folder).unwrap();
        rescan(&conn, id);
        let of = |q: &str| search(&conn, q, None, 10).unwrap()[0].platform.clone();
        assert_eq!((of("c64").as_str(), of("plus4").as_str()), ("c64", "c16"));
        set_source_platform(&conn, id, "c16").unwrap();
        assert_eq!((of("c64").as_str(), of("plus4").as_str()), ("c64", "c16"));
    }

    #[test]
    fn version_1_wird_gesichert_und_umgestellt() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("spiele.sqlite");
        let keep = dir.path().join("spiele.vor-version-2.sqlite");
        let folder = dir.path().join("alt");
        std::fs::create_dir_all(&folder).unwrap();
        std::fs::write(folder.join("Archon.prg"), [0x01, 0x08, 1]).unwrap();
        let mut crt = crate::formats::testdata::crt("MORIA8", 0);
        crt[..16].copy_from_slice(b"PLUS4 CARTRIDGE ");
        std::fs::write(folder.join("moria8.crt"), &crt).unwrap();
        let id = {
            let conn = open(&path).unwrap();
            let id = add_local_source(&conn, &folder).unwrap();
            rescan(&conn, id);
            assert!(!keep.exists(), "neue Bibliothek: nichts zu sichern");
            // Stand vor dieser Fassung nachstellen.
            conn.execute_batch(
                "DROP TABLE platform_choice;
                 ALTER TABLE contents DROP COLUMN model;
                 ALTER TABLE contents DROP COLUMN detected;
                 UPDATE contents SET platform = 'c64';
                 UPDATE contents SET detail = 'CRT: Datei beschädigt oder unbekannter Aufbau' WHERE format = 'CRT';
                 PRAGMA user_version = 1;",
            )
            .unwrap();
            id
        };
        let conn = open(&path).unwrap();
        assert_eq!(schema_version(&conn).unwrap(), SCHEMA_VERSION);
        assert_eq!(platforms_in_use(&conn).unwrap(), ["c64"]);
        let old = Connection::open(&keep).unwrap();
        assert_eq!(schema_version(&old).unwrap(), 1);
        let n: i64 = old
            .query_row("SELECT COUNT(*) FROM contents", [], |r| r.get(0))
            .unwrap();
        assert_eq!(n, 2);
        // Das bisher unlesbare Modul liest der nächste Scan neu, auch wenn die Datei unverändert ist.
        rescan(&conn, id);
        let row = &search(&conn, "moria8", None, 10).unwrap()[0];
        assert_eq!(row.platform, "c16");
        assert_eq!(row.detail.as_deref(), Some("Plus/4, 9 KB"));
    }
}
