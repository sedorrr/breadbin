//! Eigene Angaben mit anderen teilen: Austauschdatei (ZIP) schreiben und einlesen.
//!
//! Aufbau, zugleich der Aufbau der späteren Gemeinschaftsdatenbank (Repository):
//! `breadbin-share.json` (Kopf), je Spiel `games/<ab>/<sha1>.json` und je Bild
//! `images/<ab>/<sha1 des Bildes>.<ext>` – Schlüssel sind Prüfsummen, keine laufenden Nummern.
//! Geteilt wird nur Selbsterstelltes: selbst geschriebene Angaben (nicht die auf Grundlage von
//! ScreenScraper bearbeiteten), ohne Bilder von ScreenScraper.
//!
//! Vorrang: eigene Angaben, dann Gemeinschaft, dann ScreenScraper (Einstellung `preferred_source`;
//! mit `screenscraper` geht ScreenScraper der Gemeinschaft vor).

use crate::metadata::{self, BASE_KINDS, EXTRA_SCENES, PROVIDER_OWN};
use crate::tr;
use anyhow::{Context, Result, bail, ensure};
use rusqlite::{Connection, OptionalExtension, params};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::io::{Read, Write};
use std::path::Path;
use std::time::{SystemTime, UNIX_EPOCH};

/// Kennung und Version des Formats; neuere Versionen liest diese Fassung nicht.
pub const FORMAT: &str = "breadbin-share";
pub const VERSION: u32 = 1;
/// Lizenz der geteilten Angaben.
pub const LICENSE: &str = "CC-BY-SA-4.0";
/// Von anderen übernommene Angaben (Gemeinschaft).
pub const PROVIDER_SHARED: &str = "shared";
/// Einstellung: bevorzugte Quelle, `community` (Standard) oder `screenscraper`.
pub const PREFERRED_SOURCE: &str = "preferred_source";

/// Gehen Gemeinschaftsangaben denen von ScreenScraper vor?
pub fn prefer_shared(conn: &Connection) -> Result<bool> {
    Ok(crate::db::get_setting(conn, PREFERRED_SOURCE)?.as_deref() != Some("screenscraper"))
}

const MANIFEST: &str = "breadbin-share.json";
const MAX_JSON: u64 = 256 * 1024;
const MAX_IMAGE: u64 = 8 * 1024 * 1024;
const MAX_GAMES: usize = 200_000;
const MAX_DOWNLOAD: u64 = 512 * 1024 * 1024;
/// Wo Breadbin die Gemeinschaftsdaten abholt: Spiegel des Daten-Repositorys auf 8bitcavern.de
/// (spiegel.yml lädt jeden neuen Stand hoch). Seit 0.7.0 über die Subdomain; sie zeigt auf denselben Ordner wie
/// die frühere Adresse `https://8bitcavern.de/breadbin/db/breadbindb/…`, die ältere Fassungen weiter benutzen.
pub const DEFAULT_COMMUNITY_URL: &str = "https://breadbindb.8bitcavern.de/breadbin-db.zip";
/// Eingebaute Adresse bis 0.6.3 (weiter erreichbar, gleicher Ordner).
pub const LEGACY_COMMUNITY_URL: &str =
    "https://8bitcavern.de/breadbin/db/breadbindb/breadbin-db.zip";
/// Wohin „Beitrag einsenden“ schickt: Annahme-Server auf 8bitcavern.de (Daten-Repository `server/`), seit 0.8.2
/// über die Subdomain (zeigt auf denselben Ordner wie die frühere Adresse).
pub const DEFAULT_SUBMIT_URL: &str = "https://breadbindbsubmit.8bitcavern.de/beitrag.php";
/// Eingebaute Adresse für Beiträge bis 0.8.1 (weiter erreichbar, gleicher Ordner).
pub const LEGACY_SUBMIT_URL: &str =
    "https://8bitcavern.de/breadbin/db/breadbin/annahme/public/api/beitrag.php";
const IMAGE_EXTS: [&str; 4] = ["png", "jpg", "gif", "webp"];

#[derive(Debug, Serialize, Deserialize)]
pub struct Manifest {
    pub format: String,
    pub version: u32,
    /// Unix-Zeit der Erstellung.
    pub created: i64,
    pub app: String,
    pub license: String,
    pub games: usize,
}

fn is_empty(s: &str) -> bool {
    s.is_empty()
}

/// Ein Spiel (genauer: ein Inhalt mit seinen Prüfsummen) mit den eigenen Angaben.
#[derive(Debug, Default, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct SharedGame {
    pub version: u32,
    pub sha1: String,
    pub md5: String,
    pub crc32: String,
    pub size: i64,
    pub format: String,
    /// Dateinamen, unter denen der Inhalt bekannt ist (zum Wiedererkennen, ohne Ordner).
    pub files: Vec<String>,
    /// Spielnummer bei ScreenScraper, falls bekannt (zum Zusammenfassen von Fassungen).
    #[serde(skip_serializing_if = "is_empty")]
    pub screenscraper_id: String,
    pub title: String,
    #[serde(skip_serializing_if = "is_empty")]
    pub year: String,
    #[serde(skip_serializing_if = "is_empty")]
    pub publisher: String,
    #[serde(skip_serializing_if = "is_empty")]
    pub developer: String,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub genres: Vec<String>,
    #[serde(skip_serializing_if = "is_empty")]
    pub players: String,
    /// Beschreibung: Deutsch bzw. die einzige vorhandene Sprache (so lesen es auch Fassungen vor 0.8.0).
    #[serde(skip_serializing_if = "is_empty")]
    pub synopsis: String,
    /// Beschreibung je Sprache (`de`, `en`); nur geschrieben, wenn es eine englische gibt, damit der Fingerabdruck
    /// einsprachiger Einträge gleich bleibt. Ältere Fassungen überlesen das Feld.
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub texts: BTreeMap<String, String>,
    /// Bildart (`sstitle`, `ss`, `box-2D`) → Pfad im Archiv.
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub images: BTreeMap<String, String>,
    /// Weitere Spielszenen (`ss2` … `ss4`) → Pfad im Archiv. Eigenes Feld, damit Fassungen vor 0.9.4 es
    /// überlesen, statt das Spiel wegen einer unbekannten Bildart abzulehnen.
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub more_images: BTreeMap<String, String>,
    /// Herkunft (wann/von wem aufgenommen und geändert). Trägt nur der Breadbin-Server beim Übernehmen ein;
    /// eigene Einträge schicken keine mit, deshalb ändert das Feld den Fingerabdruck nicht.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub history: Vec<crate::db::HistoryEntry>,
    /// Art (`demo`, `intro`, `music`, `diskmag`, `tool`, `graphics`); fehlt bei Spielen. Ältere Fassungen
    /// überlesen das Feld (und zeigen solche Einträge als Spiel).
    #[serde(skip_serializing_if = "is_empty")]
    pub kind: String,
    /// Bei Demos usw.: Gruppe, Party und Platzierung dort.
    #[serde(skip_serializing_if = "is_empty")]
    pub group: String,
    #[serde(skip_serializing_if = "is_empty")]
    pub party: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub place: Option<u32>,
    /// Plattform (vorbereitet seit 0.9.9); fehlt beim C64, damit Fingerabdruck und Dateien aller bisherigen Einträge
    /// gleich bleiben. Andere Werte nimmt erst eine Fassung an, die die Plattform kennt ([`crate::db::PLATFORMS`]).
    #[serde(skip_serializing_if = "is_empty")]
    pub platform: String,
    /// Zusatzhardware (seit 0.9.10, Werte siehe [`crate::db::REQUIRES`]); fehlt, wenn keine nötig ist – so bleiben
    /// Fingerabdruck und Dateien aller bisherigen Einträge gleich. Unbekannte Werte überliest das Einlesen.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub requires: Vec<String>,
    /// Modell der Plattform (etwa `c16` oder `plus4`, siehe [`crate::db::PLATFORMS`]); fehlt ohne Angabe und beim C64.
    #[serde(skip_serializing_if = "is_empty")]
    pub model: String,
}

/// Zusatzhardware aus der Datenbank (`ultimate,reu16m`) als Liste fürs Austauschformat.
fn requires_list(s: Option<&str>) -> Vec<String> {
    s.and_then(crate::db::normalize_requires)
        .map(|r| r.split(',').map(str::to_string).collect())
        .unwrap_or_default()
}

/// Plattform fürs Austauschformat: C64 bleibt leer.
fn platform_field(p: &str) -> String {
    match crate::db::normalize_platform(p) {
        Some(crate::db::DEFAULT_PLATFORM) => String::new(),
        Some(x) => x.to_string(),
        None => p.trim().to_ascii_lowercase(),
    }
}

#[derive(Debug, Default, Clone, Serialize)]
pub struct ImportReport {
    /// Spiele in der Datei.
    pub games: usize,
    /// Übernommen (neu oder aktualisiert).
    pub imported: usize,
    /// Davon zu Dateien, die in der eigenen Sammlung liegen.
    pub in_library: usize,
    /// Übergangen, weil schon eigene (bzw. bei Vorrang für ScreenScraper dessen) Angaben vorliegen.
    pub kept: usize,
    pub errors: Vec<String>,
    /// Erstellungszeit des eingelesenen Stands (Unix-Zeit, aus dem Kopf).
    pub created: i64,
    /// Davon eigene Einträge, deren leere Felder (oder fehlende Bilder) aus den Gemeinschaftsdaten ergänzt wurden.
    pub filled: usize,
    /// Hinweise, etwa auf Systeme, für die es noch keine Gemeinschaftsdaten gibt.
    pub notes: Vec<String>,
}

impl ImportReport {
    /// Zählt den Bericht einer weiteren Datei dazu (Gemeinschaftsdaten mehrerer Systeme).
    pub fn add(&mut self, o: ImportReport) {
        self.games += o.games;
        self.imported += o.imported;
        self.in_library += o.in_library;
        self.kept += o.kept;
        self.filled += o.filled;
        self.errors.extend(o.errors);
        self.notes.extend(o.notes);
        self.created = self.created.max(o.created);
    }
}

fn now() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_secs() as i64)
}

fn is_hex(s: &str, len: usize) -> bool {
    s.len() == len
        && s.bytes()
            .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
}

pub fn game_path(sha1: &str) -> String {
    format!("games/{}/{sha1}.json", &sha1[..2])
}

fn image_path(data: &[u8], ext: &str) -> String {
    use sha1::Digest;
    let h = hex::encode(sha1::Sha1::digest(data));
    format!("images/{}/{h}.{ext}", &h[..2])
}

/// Prüft einen Bildpfad aus einer fremden Datei: `images/<ab>/<40 hex>.<ext>`; gibt die Endung zurück.
fn check_image_path(p: &str) -> Option<&str> {
    let rest = p.strip_prefix("images/")?;
    let (dir, file) = rest.split_once('/')?;
    let (hash, ext) = file.split_once('.')?;
    (is_hex(dir, 2) && is_hex(hash, 40) && hash.starts_with(dir) && IMAGE_EXTS.contains(&ext))
        .then_some(ext)
}

/// `synopsis` und `texts` aus deutscher und englischer Beschreibung (siehe [`SharedGame::texts`]).
fn texts_fields(de: String, en: String) -> SharedGame {
    let mut g = SharedGame::default();
    if en.trim().is_empty() {
        g.synopsis = de;
        return g;
    }
    if !de.trim().is_empty() {
        g.texts.insert("de".into(), de.clone());
    }
    g.texts.insert("en".into(), en.clone());
    g.synopsis = if de.trim().is_empty() { en } else { de };
    g
}

/// Deutsche und englische Beschreibung eines eingelesenen Spiels (`texts` vor `synopsis`).
pub fn texts_of(g: &SharedGame) -> (Option<String>, Option<String>) {
    let clean = |s: &str| Some(s.trim().to_string()).filter(|s| !s.is_empty());
    let en = g.texts.get("en").and_then(|s| clean(s));
    let de = g
        .texts
        .get("de")
        .and_then(|s| clean(s))
        .or_else(|| clean(&g.synopsis).filter(|s| Some(s) != en.as_ref()));
    (de, en)
}

/// Ein zu teilendes Spiel mit seinen Bildern (Bildart, Datei im Bilderordner).
pub type Shareable = (SharedGame, Vec<(String, String)>);

/// Die eigenen Angaben, die geteilt werden: selbst geschrieben (`own`), nicht bearbeitete ScreenScraper-Angaben.
pub fn shareable(conn: &Connection) -> Result<Vec<Shareable>> {
    shareable_where(conn, None)
}

/// Wie [`shareable`], mit `only` nur dieser eine Inhalt.
fn shareable_where(conn: &Connection, only: Option<&str>) -> Result<Vec<Shareable>> {
    let mut st = conn.prepare(
        "SELECT c.sha1, c.md5, c.crc32, c.size, c.format, m.title, m.year, m.publisher, m.developer,
                m.genres, m.players, m.synopsis, m.game_id, m.synopsis_en, m.kind, m.grp, m.party, m.place,
                c.platform, m.requires, c.model
         FROM metadata m JOIN contents c ON c.sha1 = m.sha1
         WHERE m.provider = ?1 AND m.status = 'ok' AND (?2 IS NULL OR m.sha1 = ?2)
         ORDER BY c.sha1",
    )?;
    let opt = |s: Option<String>| s.unwrap_or_default();
    let games: Vec<SharedGame> = st
        .query_map(params![PROVIDER_OWN, only], |r| {
            Ok(SharedGame {
                version: VERSION,
                sha1: r.get(0)?,
                md5: r.get(1)?,
                crc32: r.get(2)?,
                size: r.get(3)?,
                format: r.get(4)?,
                title: opt(r.get(5)?),
                year: opt(r.get(6)?),
                publisher: opt(r.get(7)?),
                developer: opt(r.get(8)?),
                genres: crate::metadata::normalize_genres(&opt(r.get(9)?))
                    .split(',')
                    .map(str::trim)
                    .filter(|g| !g.is_empty())
                    .map(String::from)
                    .collect(),
                players: opt(r.get(10)?),
                screenscraper_id: opt(r.get(12)?),
                kind: opt(r.get(14)?),
                group: opt(r.get(15)?),
                party: opt(r.get(16)?),
                place: r
                    .get::<_, Option<i64>>(17)?
                    .and_then(|p| u32::try_from(p).ok()),
                platform: platform_field(&opt(r.get(18)?)),
                requires: requires_list(r.get::<_, Option<String>>(19)?.as_deref()),
                model: r.get(20)?,
                ..texts_fields(opt(r.get(11)?), opt(r.get(13)?))
            })
        })?
        .collect::<rusqlite::Result<_>>()?;

    let mut names = conn.prepare(
        "SELECT DISTINCT CASE WHEN member <> '' THEN member ELSE path END FROM files WHERE sha1 = ? ORDER BY 1 LIMIT 10",
    )?;
    // Bilder von ScreenScraper heißen `ss_…` und bleiben draußen.
    let mut media = conn.prepare("SELECT kind, file FROM media WHERE sha1 = ? AND file NOT LIKE 'ss\\_%' ESCAPE '\\' ORDER BY kind")?;
    let mut out = Vec::with_capacity(games.len());
    for mut g in games {
        let mut files: Vec<String> = names
            .query_map([&g.sha1], |r| r.get::<_, String>(0))?
            .collect::<rusqlite::Result<Vec<_>>>()?
            .into_iter()
            .map(|p| p.rsplit(['/', '\\']).next().unwrap_or(&p).to_string())
            .collect();
        files.dedup();
        g.files = files;
        let imgs = media
            .query_map([&g.sha1], |r| Ok((r.get(0)?, r.get(1)?)))?
            .collect::<rusqlite::Result<_>>()?;
        out.push((g, imgs));
    }
    Ok(out)
}

/// Ziel beim Teilen: eine Austauschdatei (ZIP) oder ein Ordner im Aufbau des Repositorys.
trait Sink {
    fn put(&mut self, path: &str, data: &[u8], compress: bool) -> Result<()>;
}

impl<W: Write + std::io::Seek> Sink for zip::ZipWriter<W> {
    fn put(&mut self, path: &str, data: &[u8], compress: bool) -> Result<()> {
        let opts = zip::write::SimpleFileOptions::default();
        let opts = if compress {
            opts
        } else {
            opts.compression_method(zip::CompressionMethod::Stored)
        };
        self.start_file(path, opts)?;
        self.write_all(data)?;
        Ok(())
    }
}

struct DirSink(std::path::PathBuf);

impl Sink for DirSink {
    fn put(&mut self, path: &str, data: &[u8], _compress: bool) -> Result<()> {
        let target = self.0.join(path);
        if let Some(parent) = target.parent() {
            std::fs::create_dir_all(parent)?;
        }
        std::fs::write(&target, data).with_context(|| {
            tr!(
                "{} lässt sich nicht schreiben",
                "Cannot write {}",
                target.display()
            )
        })?;
        Ok(())
    }
}

fn nothing_to_share() -> anyhow::Error {
    anyhow::anyhow!(tr!(
        "Nichts zum Teilen: Es gibt noch keine selbst geschriebenen Angaben.",
        "Nothing to share: there are no details you wrote yourself yet."
    ))
}

/// Schreibt Spiele und Bilder; der Kopf (`breadbin-share.json`) nur, wenn `manifest` gesetzt ist.
fn write_all(
    sink: &mut dyn Sink,
    games: Vec<Shareable>,
    media_dir: &Path,
    manifest: Option<&Manifest>,
) -> Result<usize> {
    let n = games.len();
    if let Some(m) = manifest {
        sink.put(MANIFEST, &serde_json::to_vec_pretty(m)?, true)?;
    }
    let mut written = std::collections::HashSet::new();
    for (mut g, imgs) in games {
        for (kind, file) in imgs {
            // Fehlt ein Bild im Bilderordner, geht das Spiel ohne dieses Bild hinaus.
            let Ok(data) = std::fs::read(media_dir.join(&file)) else {
                continue;
            };
            let ext = file
                .rsplit_once('.')
                .map(|(_, e)| e.to_ascii_lowercase())
                .unwrap_or_default();
            if !IMAGE_EXTS.contains(&ext.as_str()) {
                continue;
            }
            let path = image_path(&data, &ext);
            if written.insert(path.clone()) {
                sink.put(&path, &data, false)?;
            }
            if EXTRA_SCENES.contains(&kind.as_str()) {
                g.more_images.insert(kind, path);
            } else {
                g.images.insert(kind, path);
            }
        }
        let mut json = serde_json::to_vec_pretty(&g)?;
        json.push(b'\n');
        sink.put(&game_path(&g.sha1), &json, true)?;
    }
    Ok(n)
}

/// Fingerabdruck eines zu teilenden Spiels: Angaben und Bilder, ohne die Dateinamen (die ändern sich
/// mit neuen Quellen, ohne dass sich am Beitrag etwas ändert).
pub fn fingerprint((g, imgs): &Shareable) -> String {
    use sha1::Digest;
    let mut g = g.clone();
    g.files.clear();
    let mut h = sha1::Sha1::new();
    h.update(serde_json::to_vec(&g).unwrap_or_default());
    for (kind, file) in imgs {
        h.update(format!("\n{kind}={file}"));
    }
    hex::encode(h.finalize())
}

/// Vergleichsform eines Eintrags: was beim Abgleich mit dem Gemeinschaftsstand zählt. Genres abgebildet, Texte
/// getrimmt, Art ohne „game“, Bilder als Art → Kurzprüfsumme mit Endung (eigene Bilder heißen `own_<16 hex>.<ext>`,
/// Bilder im Austauschformat `images/<ab>/<40 hex>.<ext>`).
#[derive(Debug, Default, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Compare {
    title: String,
    year: String,
    publisher: String,
    developer: String,
    genres: String,
    players: String,
    de: String,
    en: String,
    kind: String,
    group: String,
    party: String,
    place: Option<u32>,
    #[serde(skip_serializing_if = "String::is_empty")]
    platform: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    model: String,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    requires: Vec<String>,
    images: BTreeMap<String, String>,
}

impl Compare {
    fn from_game(g: &SharedGame, images: BTreeMap<String, String>) -> Self {
        let t = |s: &str| s.trim().to_string();
        let (de, en) = texts_of(g);
        Compare {
            title: t(&g.title),
            year: t(&g.year),
            publisher: t(&g.publisher),
            developer: t(&g.developer),
            genres: crate::metadata::normalize_genres(&g.genres.join(", ")),
            players: t(&g.players),
            de: de.unwrap_or_default(),
            en: en.unwrap_or_default(),
            kind: crate::db::normalize_kind(&g.kind).unwrap_or_default(),
            group: t(&g.group),
            party: t(&g.party),
            place: g.place,
            platform: platform_field(&g.platform),
            model: crate::db::normalize_model(&g.platform, &g.model).to_string(),
            requires: requires_list(Some(&g.requires.join(","))),
            images,
        }
    }

    /// Eingelesener Gemeinschaftseintrag (Bildpfade im Austauschformat).
    fn of_shared(g: &SharedGame) -> Self {
        let images = g
            .images
            .iter()
            .chain(&g.more_images)
            .filter_map(|(k, p)| {
                let ext = check_image_path(p)?;
                let hash = p.rsplit('/').next()?.split('.').next()?;
                Some((k.clone(), format!("{}.{ext}", &hash[..16])))
            })
            .collect();
        Self::from_game(g, images)
    }

    /// Eigener Eintrag (Bilder im Bilderordner).
    fn of_own((g, imgs): &Shareable) -> Self {
        let images = imgs
            .iter()
            .map(|(k, f)| (k.clone(), f.strip_prefix("own_").unwrap_or(f).to_string()))
            .collect();
        Self::from_game(g, images)
    }

    /// Steht alles, was hier ausgefüllt ist, genauso in `other`? (Leere Felder zählen nicht.)
    fn covered_by(&self, other: &Compare) -> bool {
        let f = |a: &str, b: &str| a.is_empty() || a == b;
        f(&self.title, &other.title)
            && f(&self.year, &other.year)
            && f(&self.publisher, &other.publisher)
            && f(&self.developer, &other.developer)
            && f(&self.genres, &other.genres)
            && f(&self.players, &other.players)
            && f(&self.de, &other.de)
            && f(&self.en, &other.en)
            && f(&self.kind, &other.kind)
            && f(&self.group, &other.group)
            && f(&self.party, &other.party)
            && (self.place.is_none() || self.place == other.place)
            && self.platform == other.platform
            && f(&self.model, &other.model)
            && (self.requires.is_empty() || self.requires == other.requires)
            && self
                .images
                .iter()
                .all(|(k, v)| other.images.get(k) == Some(v))
    }
}

/// Gemeinschaftsstand eines Inhalts aus dem zuletzt eingelesenen Stand.
fn community_of(conn: &Connection, sha1: &str) -> Result<Option<Compare>> {
    let cmp: Option<String> = conn
        .query_row("SELECT cmp FROM community WHERE sha1 = ?", [sha1], |r| {
            r.get(0)
        })
        .optional()?;
    Ok(cmp.and_then(|c| serde_json::from_str(&c).ok()))
}

/// Lässt Spiele weg, deren eigene Angaben die Gemeinschaftsdaten schon vollständig enthalten (Einsenden brächte
/// nichts Neues). Gibt die übrigen und die Zahl der weggelassenen zurück.
pub fn without_known(conn: &Connection, games: Vec<Shareable>) -> Result<(Vec<Shareable>, usize)> {
    let mut out = Vec::with_capacity(games.len());
    let mut known = 0;
    for s in games {
        match community_of(conn, &s.0.sha1)? {
            Some(c) if Compare::of_own(&s).covered_by(&c) => known += 1,
            _ => out.push(s),
        }
    }
    Ok((out, known))
}

/// Was „Beitrag einsenden“ schickt: nur Neues und Geändertes (oder mit `all` alle eigenen Einträge), jeweils ohne
/// das, was die Gemeinschaftsdaten schon enthalten.
pub fn submittable(conn: &Connection, all: bool) -> Result<Vec<Shareable>> {
    let games = if all {
        shareable(conn)?
    } else {
        pending_submission(conn)?
    };
    Ok(without_known(conn, games)?.0)
}

/// Zu teilende Spiele, die noch nicht oder in anderer Fassung eingesandt wurden.
pub fn pending_submission(conn: &Connection) -> Result<Vec<Shareable>> {
    let mut st = conn.prepare("SELECT fingerprint FROM submitted WHERE sha1 = ?")?;
    let mut out = Vec::new();
    for s in shareable(conn)? {
        let sent: Option<String> = st.query_row([&s.0.sha1], |r| r.get(0)).optional()?;
        if sent.as_deref() != Some(fingerprint(&s).as_str()) {
            out.push(s);
        }
    }
    Ok(out)
}

/// Merkt sich die Spiele als eingesandt (Fingerabdrücke aus [`fingerprint`]).
pub fn mark_submitted(conn: &Connection, prints: &[(String, String)]) -> Result<()> {
    let tx = conn.unchecked_transaction()?;
    for (sha1, fp) in prints {
        tx.execute(
            "INSERT OR REPLACE INTO submitted(sha1, fingerprint, at) VALUES(?, ?, ?)",
            params![sha1, fp, now()],
        )?;
    }
    tx.commit()?;
    Ok(())
}

/// Schreibt die Austauschdatei. Gibt die Zahl der Spiele zurück.
pub fn export(conn: &Connection, media_dir: &Path, out: &Path, app: &str) -> Result<usize> {
    let games = shareable(conn)?;
    ensure!(!games.is_empty(), nothing_to_share());
    export_games(games, media_dir, out, app)
}

/// Schreibt die Austauschdatei mit genau diesen Spielen.
pub fn export_games(
    games: Vec<Shareable>,
    media_dir: &Path,
    out: &Path,
    app: &str,
) -> Result<usize> {
    let tmp = out.with_extension("part");
    let file = std::fs::File::create(&tmp).with_context(|| {
        tr!(
            "{} lässt sich nicht anlegen",
            "Cannot create {}",
            tmp.display()
        )
    })?;
    let mut zip = zip::ZipWriter::new(file);
    let manifest = Manifest {
        format: FORMAT.into(),
        version: VERSION,
        created: now(),
        app: app.into(),
        license: LICENSE.into(),
        games: games.len(),
    };
    let n = write_all(&mut zip, games, media_dir, Some(&manifest))?;
    zip.finish()?;
    std::fs::rename(&tmp, out).with_context(|| {
        tr!(
            "{} lässt sich nicht schreiben",
            "Cannot write {}",
            out.display()
        )
    })?;
    Ok(n)
}

/// „Beitrag vorbereiten“: schreibt `games/` und `images/` in einen Ordner, z. B. die Arbeitskopie
/// eines Forks der Gemeinschaftsdatenbank. Vorhandene Dateien derselben Spiele werden ersetzt, ein
/// vorhandener Kopf bleibt; fehlt er, wird er angelegt. Gibt die Zahl der Spiele zurück.
pub fn export_dir(conn: &Connection, media_dir: &Path, dir: &Path, app: &str) -> Result<usize> {
    let games = shareable(conn)?;
    ensure!(!games.is_empty(), nothing_to_share());
    let manifest = (!dir.join(MANIFEST).exists()).then(|| Manifest {
        format: FORMAT.into(),
        version: VERSION,
        created: now(),
        app: app.into(),
        license: LICENSE.into(),
        games: games.len(),
    });
    write_all(
        &mut DirSink(dir.to_path_buf()),
        games,
        media_dir,
        manifest.as_ref(),
    )
}

/// Antwort des Servers auf einen eingesandten Beitrag (siehe server/public/api/beitrag.php
/// im Daten-Repository).
#[derive(Debug, Default, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct SubmitResult {
    pub ok: bool,
    pub id: u64,
    pub spiele: u64,
    pub fehler: String,
    pub probleme: Vec<String>,
    /// Beim Aufteilen: Zahl der angenommenen Beiträge und ihre Nummern (der Server nennt je Beitrag eine).
    #[serde(default)]
    pub teile: u64,
    #[serde(default)]
    pub ids: Vec<u64>,
    /// Abrufschlüssel für die Statusabfrage (seit Server-Stand 2026-12; ältere Server schicken keinen).
    #[serde(default)]
    pub schluessel: String,
}

// ---- Rückmeldung: Stand eingesandter Beiträge (server/public/api/status.php im Daten-Repository) ----

/// Ein eingesandter Beitrag mit zuletzt bekanntem Stand.
#[derive(Debug, Default, Clone, Serialize)]
pub struct Submission {
    pub url: String,
    pub id: u64,
    pub sent_at: i64,
    pub games: u64,
    pub status: String,
    pub accepted: Option<u64>,
    pub message: String,
    pub decided: String,
    pub in_db: bool,
    pub seen: bool,
}

/// Antwort von status.php je Beitrag.
#[derive(Debug, Default, Clone, Deserialize)]
#[serde(default)]
pub struct StatusItem {
    pub id: u64,
    pub status: String,
    pub spiele: u64,
    pub angenommen: Option<u64>,
    pub nachricht: String,
    pub entschieden: Option<String>,
    pub im_bestand: bool,
}

#[derive(Debug, Default, Deserialize)]
#[serde(default)]
struct StatusAnswer {
    ok: bool,
    beitraege: Vec<StatusItem>,
}

/// Eine Statusabfrage: Statusadresse und die Beiträge (Nummer, Abrufschlüssel).
pub type StatusQuery = (String, Vec<(u64, String)>);

/// Adresse der Statusabfrage zur Einsende-Adresse: `…/beitrag.php` → `…/status.php`.
pub fn status_url(submit_url: &str) -> Option<String> {
    submit_url
        .strip_suffix("beitrag.php")
        .map(|b| format!("{b}status.php"))
}

/// Merkt sich einen angenommenen Beitrag (nur mit Abrufschlüssel).
pub fn record_submission(
    conn: &Connection,
    url: &str,
    id: u64,
    key: &str,
    games: u64,
) -> Result<()> {
    if key.is_empty() || id == 0 {
        return Ok(());
    }
    conn.execute(
        "INSERT OR REPLACE INTO submissions(url, id, key, sent_at, games) VALUES(?, ?, ?, ?, ?)",
        params![url, id as i64, key, now(), games as i64],
    )?;
    Ok(())
}

/// Alle gemerkten Beiträge, neueste zuerst.
pub fn submissions(conn: &Connection) -> Result<Vec<Submission>> {
    let mut st = conn.prepare(
        "SELECT url, id, sent_at, games, status, accepted, message, decided, in_db, seen
         FROM submissions ORDER BY sent_at DESC, id DESC",
    )?;
    let rows = st
        .query_map([], |r| {
            Ok(Submission {
                url: r.get(0)?,
                id: r.get::<_, i64>(1)? as u64,
                sent_at: r.get(2)?,
                games: r.get::<_, i64>(3)? as u64,
                status: r.get(4)?,
                accepted: r.get::<_, Option<i64>>(5)?.map(|n| n as u64),
                message: r.get(6)?,
                decided: r.get(7)?,
                in_db: r.get::<_, i64>(8)? != 0,
                seen: r.get::<_, i64>(9)? != 0,
            })
        })?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    Ok(rows)
}

/// Was abgefragt werden muss: je Adresse (Statusadresse, [(Nummer, Schlüssel)]). Offen sind Beiträge, die noch warten
/// oder angenommen, aber noch nicht in den Gemeinschaftsdaten sind – höchstens 90 Tage nach dem Einsenden.
/// Ohne `force` nur, wenn die letzte Abfrage länger als einen Tag her ist.
pub fn submissions_to_check(conn: &Connection, force: bool) -> Result<Vec<StatusQuery>> {
    let grenze = now() - 90 * 86_400;
    let alt = if force { i64::MAX } else { now() - 86_400 };
    let mut st = conn.prepare(
        "SELECT url, id, key FROM submissions
         WHERE (status = 'neu' OR (status = 'angenommen' AND in_db = 0)) AND sent_at > ? AND checked_at < ?
         ORDER BY url, id",
    )?;
    let mut out: Vec<StatusQuery> = Vec::new();
    for row in st.query_map(params![grenze, alt], |r| {
        Ok((
            r.get::<_, String>(0)?,
            r.get::<_, i64>(1)? as u64,
            r.get::<_, String>(2)?,
        ))
    })? {
        let (url, id, key) = row?;
        let Some(su) = status_url(&url) else { continue };
        match out.last_mut() {
            Some((u, v)) if *u == su => v.push((id, key)),
            _ => out.push((su, vec![(id, key)])),
        }
    }
    Ok(out)
}

/// Fragt den Stand ab (eine Anfrage je Adresse, ohne Datenbank).
pub fn fetch_status(
    status_url: &str,
    items: &[(u64, String)],
    user_agent: &str,
) -> Result<Vec<StatusItem>> {
    let local =
        status_url.starts_with("http://localhost") || status_url.starts_with("http://127.0.0.1");
    ensure!(
        status_url.starts_with("https://") || local,
        tr!(
            "Adresse muss mit https:// beginnen",
            "Address must start with https://"
        )
    );
    let body = serde_json::json!({
        "beitraege": items.iter().take(100).map(|(id, k)| serde_json::json!({"id": id, "schluessel": k})).collect::<Vec<_>>()
    })
    .to_string();
    let agent: ureq::Agent = ureq::Agent::config_builder()
        .http_status_as_error(false)
        .timeout_global(Some(std::time::Duration::from_secs(30)))
        .user_agent(user_agent)
        .build()
        .into();
    let mut resp = agent
        .post(status_url)
        .header("Content-Type", "application/json")
        .send(body.as_bytes())
        .map_err(|e| {
            anyhow::anyhow!(tr!(
                "Server nicht erreichbar: {e}",
                "Server unreachable: {e}"
            ))
        })?;
    let status = resp.status().as_u16();
    let text = resp.body_mut().read_to_string().unwrap_or_default();
    let a: StatusAnswer = serde_json::from_str(&text).with_context(|| {
        tr!(
            "Unerwartete Antwort des Servers (Fehler {status})",
            "Unexpected answer from the server (error {status})"
        )
    })?;
    ensure!(
        a.ok,
        tr!(
            "Server meldet einen Fehler (Fehler {status})",
            "Server reports an error (error {status})"
        )
    );
    Ok(a.beitraege)
}

/// Speichert abgefragte Stände. Eine neue Entscheidung (vorher „neu“) gilt als noch nicht gemeldet (`seen` = 0).
pub fn store_status(conn: &Connection, status_url_: &str, items: &[StatusItem]) -> Result<()> {
    let urls: Vec<String> = {
        let mut st = conn.prepare("SELECT DISTINCT url FROM submissions")?;
        st.query_map([], |r| r.get::<_, String>(0))?
            .collect::<rusqlite::Result<Vec<_>>>()?
    };
    let Some(url) = urls
        .into_iter()
        .find(|u| status_url(u).as_deref() == Some(status_url_))
    else {
        return Ok(());
    };
    for it in items {
        if !["neu", "angenommen", "abgelehnt", "unbekannt"].contains(&it.status.as_str()) {
            continue;
        }
        conn.execute(
            "UPDATE submissions SET
                seen = CASE WHEN status = 'neu' AND ?1 IN ('angenommen', 'abgelehnt') THEN 0 ELSE seen END,
                status = ?1, accepted = ?2, message = ?3, decided = ?4, in_db = ?5, checked_at = ?6
             WHERE url = ?7 AND id = ?8",
            params![
                it.status,
                it.angenommen.map(|n| n as i64),
                it.nachricht.chars().take(2000).collect::<String>(),
                it.entschieden.clone().unwrap_or_default(),
                it.im_bestand as i64,
                now(),
                url,
                it.id as i64
            ],
        )?;
    }
    Ok(())
}

/// Alle Entscheidungen als gemeldet markieren.
pub fn submissions_seen(conn: &Connection) -> Result<()> {
    conn.execute("UPDATE submissions SET seen = 1 WHERE seen = 0", [])?;
    Ok(())
}

/// Grenzen je Beitrag: Der Annahme-Server nimmt höchstens 500 Spiele und 20 MB; mit Abstand darunter bleiben.
const SUBMIT_MAX_GAMES: usize = 400;
const SUBMIT_MAX_BYTES: u64 = 15 * 1024 * 1024;

/// Teilt die einzusendenden Spiele in Beiträge unter den Grenzen des Servers (Bildgrößen grob mitgezählt).
pub fn submission_chunks(games: Vec<Shareable>, media_dir: &Path) -> Vec<Vec<Shareable>> {
    let mut chunks: Vec<Vec<Shareable>> = Vec::new();
    let mut cur: Vec<Shareable> = Vec::new();
    let mut bytes = 0u64;
    for g in games {
        let size = 2048
            + g.1
                .iter()
                .map(|(_, f)| {
                    std::fs::metadata(media_dir.join(f))
                        .map(|m| m.len())
                        .unwrap_or(0)
                })
                .sum::<u64>();
        if !cur.is_empty() && (cur.len() >= SUBMIT_MAX_GAMES || bytes + size > SUBMIT_MAX_BYTES) {
            chunks.push(std::mem::take(&mut cur));
            bytes = 0;
        }
        bytes += size;
        cur.push(g);
    }
    if !cur.is_empty() {
        chunks.push(cur);
    }
    chunks
}

/// „Beitrag einsenden“: eigene Angaben als Austauschdatei an den Server der Gemeinschaftsdatenbank
/// schicken. `name` (für die Namensnennung) und `hinweis` sind freiwillig.
pub fn submit(
    conn: &Connection,
    media_dir: &Path,
    url: &str,
    name: &str,
    hinweis: &str,
    user_agent: &str,
) -> Result<SubmitResult> {
    // http nur für einen Testserver auf diesem Rechner.
    let local = url.starts_with("http://localhost") || url.starts_with("http://127.0.0.1");
    ensure!(
        url.starts_with("https://") || local,
        tr!(
            "Adresse muss mit https:// beginnen",
            "Address must start with https://"
        )
    );
    let games = submittable(conn, false)?;
    ensure!(!games.is_empty(), nothing_new());
    // Große Mengen (z. B. nach dem Ergänzen englischer Texte) in mehrere Beiträge aufteilen; jeder angenommene Teil
    // gilt sofort als eingesandt, ein Fehler später schickt beim nächsten Mal nur den Rest.
    let chunks = submission_chunks(games, media_dir);
    let total = chunks.len();
    let mut done = SubmitResult {
        ok: true,
        ..Default::default()
    };
    for (i, chunk) in chunks.into_iter().enumerate() {
        let prints: Vec<(String, String)> = chunk
            .iter()
            .map(|s| (s.0.sha1.clone(), fingerprint(s)))
            .collect();
        let tmp =
            std::env::temp_dir().join(format!("breadbin-beitrag-{}-{i}.zip", std::process::id()));
        export_games(chunk, media_dir, &tmp, user_agent)?;
        let hint = if total > 1 {
            format!("{} (Teil {}/{total})", hinweis.trim(), i + 1)
                .trim()
                .to_string()
        } else {
            hinweis.to_string()
        };
        let r = submit_file(&tmp, url, name, &hint, user_agent);
        let _ = std::fs::remove_file(&tmp);
        match r {
            Ok(r) if r.ok => {
                mark_submitted(conn, &prints)?;
                record_submission(conn, url, r.id, &r.schluessel, r.spiele)?;
                done.id = r.id;
                done.ids.push(r.id);
                done.spiele += r.spiele;
                done.teile += 1;
            }
            Ok(mut r) => {
                let (n, g) = (done.teile, done.spiele);
                if n > 0 {
                    r.fehler = format!(
                        "{} {}",
                        tr!(
                            "{n} Beiträge mit {g} Spielen sind schon angekommen; der Rest kommt beim nächsten Einsenden.",
                            "{n} contributions with {g} games have already arrived; the rest goes out next time."
                        ),
                        r.fehler
                    );
                }
                return Ok(r);
            }
            Err(e) if done.teile > 0 => {
                let (n, g) = (done.teile, done.spiele);
                return Err(e.context(tr!(
                    "{n} Beiträge mit {g} Spielen sind schon angekommen; der Rest kommt beim nächsten Einsenden.",
                    "{n} contributions with {g} games have already arrived; the rest goes out next time."
                )));
            }
            Err(e) => return Err(e),
        }
    }
    Ok(done)
}

/// Alles schon eingesandt.
pub fn nothing_new() -> anyhow::Error {
    anyhow::anyhow!(tr!(
        "Nichts Neues einzusenden: Alle selbst geschriebenen Angaben sind schon in dieser Fassung eingesandt.",
        "Nothing new to submit: all details you wrote yourself have already been submitted in this form."
    ))
}

/// Ein Eintrag mit Lücken vor dem Einsenden (nur Hinweis, Einsenden bleibt möglich).
#[derive(Debug, Serialize, Default, Clone)]
pub struct GapEntry {
    pub sha1: String,
    pub title: String,
    pub file: String,
    pub no_text: bool,
    pub no_image: bool,
    /// Vermutete Art laut Dateiname/Titel, wenn der Eintrag als Spiel gilt („demo“, „music“ …), sonst leer.
    pub kind_hint: String,
}

/// Übersicht vor dem Einsenden: was fehlt, welche Arten gehen hinaus.
#[derive(Debug, Serialize, Default)]
pub struct GapReport {
    pub total: usize,
    pub no_text: usize,
    pub no_image: usize,
    pub kind_hints: usize,
    /// Art → Anzahl (`game` für Einträge ohne Art).
    pub kinds: BTreeMap<String, usize>,
    pub entries: Vec<GapEntry>,
}

/// Vermutet aus Dateinamen und Titel eine andere Art als Spiel (Wortteile wie „demo“, „intro“, „music“).
pub fn guess_kind(names: &[&str]) -> Option<&'static str> {
    for name in names {
        let lower = name.to_lowercase();
        let stem = match lower.rsplit_once('.') {
            Some((s, ext)) if ext.len() <= 3 => s.to_string(),
            _ => lower.clone(),
        };
        // Zusätze in Klammern (Herausgeber, „Music v1“, „Music by …“) zählen nicht.
        let mut plain = String::with_capacity(stem.len());
        let mut depth = 0u32;
        for c in stem.chars() {
            match c {
                '(' | '[' | '{' => depth += 1,
                ')' | ']' | '}' => depth = depth.saturating_sub(1),
                _ if depth == 0 => plain.push(c),
                _ => {}
            }
        }
        for word in plain.split(|c: char| !c.is_alphanumeric()) {
            let kind = match word {
                "demo" | "demos" | "megademo" | "onefiler" => "demo",
                "intro" | "intros" | "cracktro" => "intro",
                "music" | "musik" | "tune" | "tunes" | "sids" | "musicdisk" | "musicdisc" => {
                    "music"
                }
                "diskmag" | "magazine" | "mag64" => "diskmag",
                "tool" | "tools" | "utility" | "utilities" | "editor" => "tool",
                "gfx" | "graphics" | "pic" | "pics" | "picture" | "koala" | "slideshow" => {
                    "graphics"
                }
                _ => continue,
            };
            return Some(kind);
        }
    }
    None
}

/// Prüft die einzusendenden Einträge auf fehlende Beschreibung, fehlendes Bild und vermutlich falsche Art.
pub fn submission_gaps(games: &[Shareable]) -> GapReport {
    let mut r = GapReport {
        total: games.len(),
        ..Default::default()
    };
    for (g, images) in games {
        let kind = if g.kind.is_empty() {
            "game"
        } else {
            g.kind.as_str()
        };
        *r.kinds.entry(kind.to_string()).or_default() += 1;
        let no_text = g.synopsis.trim().is_empty() && g.texts.values().all(|t| t.trim().is_empty());
        let no_image = images.is_empty();
        let kind_hint = if kind == "game" {
            let mut names: Vec<&str> = g.files.iter().map(String::as_str).collect();
            names.push(&g.title);
            guess_kind(&names).unwrap_or_default().to_string()
        } else {
            String::new()
        };
        r.no_text += no_text as usize;
        r.no_image += no_image as usize;
        r.kind_hints += !kind_hint.is_empty() as usize;
        if no_text || no_image || !kind_hint.is_empty() {
            r.entries.push(GapEntry {
                sha1: g.sha1.clone(),
                title: g.title.clone(),
                file: g.files.first().cloned().unwrap_or_default(),
                no_text,
                no_image,
                kind_hint,
            });
        }
    }
    r.entries.sort_by_key(|a| a.title.to_lowercase());
    r
}

/// Schickt eine schon geschriebene Austauschdatei an den Server (ohne Datenbank, also ohne Sperre).
pub fn submit_file(
    file: &Path,
    url: &str,
    name: &str,
    hinweis: &str,
    user_agent: &str,
) -> Result<SubmitResult> {
    let local = url.starts_with("http://localhost") || url.starts_with("http://127.0.0.1");
    ensure!(
        url.starts_with("https://") || local,
        tr!(
            "Adresse muss mit https:// beginnen",
            "Address must start with https://"
        )
    );
    let data = std::fs::read(file)?;
    let boundary = format!("breadbin{:016x}", now() as u64 ^ std::process::id() as u64);
    let body = crate::screenscraper::multipart(
        &[
            ("name", name.trim().to_string()),
            ("hinweis", hinweis.trim().to_string()),
        ],
        Some(("datei", "beitrag.zip", &data)),
        &boundary,
    );
    let agent: ureq::Agent = ureq::Agent::config_builder()
        .http_status_as_error(false)
        .timeout_global(Some(std::time::Duration::from_secs(120)))
        .user_agent(user_agent)
        .build()
        .into();
    let mut resp = agent
        .post(url)
        .header(
            "Content-Type",
            &format!("multipart/form-data; boundary={boundary}"),
        )
        .send(&body[..])
        .map_err(|e| {
            anyhow::anyhow!(tr!(
                "Server nicht erreichbar: {e}",
                "Server unreachable: {e}"
            ))
        })?;
    let status = resp.status().as_u16();
    let text = resp.body_mut().read_to_string().unwrap_or_default();
    let mut r: SubmitResult = serde_json::from_str(&text).with_context(|| {
        tr!(
            "Unerwartete Antwort des Servers (Fehler {status})",
            "Unexpected answer from the server (error {status})"
        )
    })?;
    r.ok = r.ok && (200..300).contains(&status);
    Ok(r)
}

/// Lädt die Gemeinschaftsdaten (Austauschdatei) von `url` in eine temporäre Datei – ohne die
/// Datenbank zu sperren; danach [`import`] und die Datei löschen.
pub fn download(url: &str, user_agent: &str) -> Result<std::path::PathBuf> {
    download_with(url, user_agent, &mut |_, _| {})
}

/// Wie [`download`], meldet unterwegs `(geladene Bytes, Gesamtgröße falls bekannt)`.
pub fn download_with(
    url: &str,
    user_agent: &str,
    progress: &mut dyn FnMut(u64, Option<u64>),
) -> Result<std::path::PathBuf> {
    // http nur für einen Testserver auf diesem Rechner.
    let local = url.starts_with("http://localhost") || url.starts_with("http://127.0.0.1");
    ensure!(
        url.starts_with("https://") || local,
        tr!(
            "Adresse muss mit https:// beginnen",
            "Address must start with https://"
        )
    );
    let agent: ureq::Agent = ureq::Agent::config_builder()
        .http_status_as_error(false)
        .timeout_global(Some(std::time::Duration::from_secs(300)))
        .user_agent(user_agent)
        .build()
        .into();
    let mut resp = agent.get(url).call().map_err(|e| {
        anyhow::anyhow!(tr!(
            "Gemeinschaftsdaten nicht erreichbar: {e}",
            "Community data unreachable: {e}"
        ))
    })?;
    let status = resp.status().as_u16();
    if status != 200 {
        let msg = tr!(
            "Gemeinschaftsdaten nicht erreichbar (Fehler {status}). Ist das Repository privat, lässt sich die Datei nur im Browser herunterladen und mit „Austauschdatei einlesen“ öffnen.",
            "Community data unreachable (error {status}). If the repository is private, download the file in the browser and open it with “Read exchange file”."
        );
        if status == 404 {
            return Err(NotPublished(msg).into());
        }
        bail!(msg);
    }
    let tmp = std::env::temp_dir().join(format!("breadbin-db-{}.zip", std::process::id()));
    let total = resp
        .headers()
        .get("content-length")
        .and_then(|v| v.to_str().ok())
        .and_then(|v| v.parse::<u64>().ok());
    let mut data = Vec::new();
    let mut reader = resp.body_mut().as_reader().take(MAX_DOWNLOAD + 1);
    let mut buf = vec![0u8; 64 * 1024];
    let mut last = std::time::Instant::now();
    progress(0, total);
    loop {
        let n = reader.read(&mut buf)?;
        if n == 0 {
            break;
        }
        data.extend_from_slice(&buf[..n]);
        if last.elapsed() >= std::time::Duration::from_millis(200) {
            progress(data.len() as u64, total);
            last = std::time::Instant::now();
        }
    }
    progress(data.len() as u64, total);
    ensure!(
        data.len() as u64 <= MAX_DOWNLOAD,
        tr!("Gemeinschaftsdaten zu groß", "Community data too large")
    );
    std::fs::write(&tmp, &data)?;
    Ok(tmp)
}

/// Kurzbeschreibung eines Stands neben der Austauschdatei (`stand.json`, vom Spiegel geschrieben).
#[derive(Debug, Deserialize)]
pub struct Stand {
    pub games: usize,
    /// Erstellungszeit wie im Kopf der Austauschdatei.
    pub created: i64,
}

/// Adresse von `stand.json` zur Adresse einer Austauschdatei `…/breadbin-db.zip` (bzw. `stand-c16.json` zu
/// `…/breadbin-db-c16.zip`), sonst `None`.
pub fn stand_url(zip_url: &str) -> Option<String> {
    let (base, file) = zip_url.rsplit_once('/')?;
    let system = file.strip_prefix("breadbin-db")?.strip_suffix(".zip")?;
    (system.is_empty() || system.starts_with('-')).then(|| format!("{base}/stand{system}.json"))
}

/// Adresse der Gemeinschaftsdaten einer Plattform: je System eine eigene Datei neben der des C64
/// (`breadbin-db.zip` → `breadbin-db-c16.zip`). `None`, wenn die eingestellte Adresse anders heißt.
pub fn community_url_for(c64_url: &str, platform: &str) -> Option<String> {
    if platform == crate::db::DEFAULT_PLATFORM {
        return Some(c64_url.to_string());
    }
    let base = c64_url.strip_suffix("breadbin-db.zip")?;
    Some(format!("{base}breadbin-db-{platform}.zip"))
}

/// Einstellung: Plattformen, deren Gemeinschaftsdaten geladen werden (Kennungen, durch Komma getrennt).
pub const COMMUNITY_SYSTEMS: &str = "community_systems";

/// Gewählte Plattformen in fester Reihenfolge; „-“ = keine. Ohne Einstellung der C64 und jedes System, zu dem die
/// Bibliothek etwas enthält: Wer nur C64 sammelt, lädt nur C64, und ein neuer Amiga-Ordner bringt seine Daten mit.
pub fn community_systems(conn: &Connection) -> Vec<&'static str> {
    let set = crate::db::get_setting(conn, COMMUNITY_SYSTEMS)
        .ok()
        .flatten()
        .unwrap_or_default();
    if set.trim().is_empty() {
        return default_community_systems(conn);
    }
    let set: Vec<&str> = set.split(',').map(str::trim).collect();
    crate::db::PLATFORMS
        .iter()
        .map(|p| p.id)
        .filter(|p| set.contains(p))
        .collect()
}

fn default_community_systems(conn: &Connection) -> Vec<&'static str> {
    let used = crate::db::platforms_in_use(conn).unwrap_or_default();
    crate::db::PLATFORMS
        .iter()
        .map(|p| p.id)
        .filter(|p| *p == crate::db::DEFAULT_PLATFORM || used.contains(p))
        .collect()
}

/// Gibt es ein gewähltes System, dessen Gemeinschaftsdaten noch nie abgefragt wurden? Dann nicht erst nach einer Woche
/// nachsehen.
pub fn community_system_new(conn: &Connection) -> bool {
    community_systems(conn).iter().any(|p| {
        crate::db::get_setting(conn, &community_created_key(p))
            .ok()
            .flatten()
            .is_none()
    })
}

/// Auswahl speichern (siehe [`community_systems`]). Entspricht sie der Vorgabe, bleibt es bei der Vorgabe – sonst
/// hielte jedes Speichern der Einstellungen die Auswahl fest, und später hinzugefügte Systeme kämen nicht dazu.
pub fn save_community_systems(conn: &Connection, systems: &[String]) -> Result<()> {
    let list: Vec<&str> = crate::db::PLATFORMS
        .iter()
        .map(|p| p.id)
        .filter(|p| systems.iter().any(|s| s == p))
        .collect();
    let value = if list == default_community_systems(conn) {
        String::new()
    } else if list.is_empty() {
        "-".to_string()
    } else {
        list.join(",")
    };
    crate::db::set_setting(conn, COMMUNITY_SYSTEMS, &value)
}

/// Einstellung mit dem Zeitstempel des zuletzt geladenen Stands je Plattform.
pub fn community_created_key(platform: &str) -> String {
    if platform == crate::db::DEFAULT_PLATFORM {
        "community_created".into()
    } else {
        format!("community_created.{platform}")
    }
}

/// Die Adresse gibt es (noch) nicht: der Server antwortet mit 404.
#[derive(Debug)]
pub struct NotPublished(String);

impl std::fmt::Display for NotPublished {
    fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for NotPublished {}

/// Kleine JSON-Datei laden (Stand, Versionshinweis): nur https (bzw. localhost), höchstens 64 KB.
pub fn fetch_json<T: serde::de::DeserializeOwned>(url: &str, user_agent: &str) -> Result<T> {
    let local = url.starts_with("http://localhost") || url.starts_with("http://127.0.0.1");
    ensure!(
        url.starts_with("https://") || local,
        tr!(
            "Adresse muss mit https:// beginnen",
            "Address must start with https://"
        )
    );
    let agent: ureq::Agent = ureq::Agent::config_builder()
        .http_status_as_error(false)
        .timeout_global(Some(std::time::Duration::from_secs(15)))
        .user_agent(user_agent)
        .build()
        .into();
    let mut resp = agent.get(url).call()?;
    let status = resp.status().as_u16();
    ensure!(
        status == 200,
        tr!(
            "{url} nicht erreichbar (Fehler {status})",
            "{url} unreachable (error {status})"
        )
    );
    let mut data = Vec::new();
    resp.body_mut()
        .as_reader()
        .take(64 * 1024 + 1)
        .read_to_end(&mut data)?;
    ensure!(
        data.len() <= 64 * 1024,
        tr!("Antwort zu groß", "Response too large")
    );
    Ok(serde_json::from_slice(&data)?)
}

/// Woher eingelesen wird: eine Austauschdatei (ZIP, auch mit äußerem Ordner wie beim Herunterladen
/// eines GitHub-Repositorys als ZIP) oder ein ausgepackter Datenordner (Arbeitskopie des Repositorys).
enum Source {
    Zip {
        zip: zip::ZipArchive<std::io::BufReader<std::fs::File>>,
        prefix: String,
    },
    Dir(std::path::PathBuf),
}

impl Source {
    fn open(path: &Path) -> Result<Source> {
        if path.is_dir() {
            ensure!(
                path.join(MANIFEST).is_file(),
                tr!(
                    "Im Ordner fehlt {MANIFEST} – kein Breadbin-Datenordner",
                    "{MANIFEST} is missing in the folder – not a Breadbin data folder"
                )
            );
            return Ok(Source::Dir(path.to_path_buf()));
        }
        let file = std::fs::File::open(path).with_context(|| {
            tr!(
                "{} lässt sich nicht öffnen",
                "Cannot open {}",
                path.display()
            )
        })?;
        let zip = zip::ZipArchive::new(std::io::BufReader::new(file)).context(tr!(
            "keine gültige Austauschdatei (kein ZIP)",
            "not a valid exchange file (no ZIP)"
        ))?;
        // Kopf ganz oben oder eine Ebene tiefer („breadbin-db-main/breadbin-share.json“).
        let prefix = zip
            .file_names()
            .filter_map(|n| n.ok())
            .filter_map(|n| n.strip_suffix(MANIFEST).map(str::to_string))
            .filter(|p| p.is_empty() || (p.ends_with('/') && p.matches('/').count() == 1))
            .min_by_key(String::len)
            .unwrap_or_default();
        Ok(Source::Zip { zip, prefix })
    }

    /// Spieldateien (`games/…json`), relativ zur Wurzel der Daten.
    fn game_names(&mut self) -> Result<Vec<String>> {
        Ok(match self {
            Source::Zip { zip, prefix } => zip
                .file_names()
                .filter_map(|n| n.ok())
                .filter_map(|n| n.strip_prefix(prefix.as_str()).map(str::to_string))
                .filter(|n| n.starts_with("games/") && n.ends_with(".json"))
                .collect(),
            Source::Dir(root) => {
                let mut out = Vec::new();
                let games = root.join("games");
                if games.is_dir() {
                    for sub in std::fs::read_dir(&games)? {
                        let sub = sub?;
                        if !sub.file_type()?.is_dir() {
                            continue;
                        }
                        for f in std::fs::read_dir(sub.path())? {
                            let f = f?;
                            let name = f.file_name().to_string_lossy().into_owned();
                            if name.ends_with(".json") {
                                out.push(format!(
                                    "games/{}/{name}",
                                    sub.file_name().to_string_lossy()
                                ));
                            }
                        }
                    }
                }
                out.sort();
                out
            }
        })
    }

    fn read(&mut self, name: &str, limit: u64) -> Result<Vec<u8>> {
        match self {
            Source::Zip { zip, prefix } => read_entry(zip, &format!("{prefix}{name}"), limit),
            Source::Dir(root) => {
                // Nur Namen aus dem Datenaufbau, nie Pfade nach oben.
                ensure!(
                    !name.split('/').any(|p| p == ".." || p.is_empty()),
                    "ungültiger Pfad {name}"
                );
                let path = root.join(name);
                let len = std::fs::metadata(&path)
                    .with_context(|| {
                        tr!("{name} fehlt in der Datei", "{name} missing in the file")
                    })?
                    .len();
                ensure!(
                    len <= limit,
                    tr!("{name} ist zu groß", "{name} is too large")
                );
                Ok(std::fs::read(path)?)
            }
        }
    }
}

fn read_entry<R: Read + std::io::Seek>(
    zip: &mut zip::ZipArchive<R>,
    name: &str,
    limit: u64,
) -> Result<Vec<u8>> {
    let f = zip
        .by_name(name)
        .with_context(|| tr!("{name} fehlt in der Datei", "{name} missing in the file"))?;
    ensure!(
        f.size() <= limit,
        tr!("{name} ist zu groß", "{name} is too large")
    );
    let mut data = Vec::new();
    f.take(limit + 1).read_to_end(&mut data)?;
    ensure!(
        data.len() as u64 <= limit,
        tr!("{name} ist zu groß", "{name} is too large")
    );
    Ok(data)
}

/// Prüft ein Spiel aus einer fremden Datei, bevor etwas gespeichert wird.
/// Herkunft zum Speichern: höchstens 50 Einträge, Namen höchstens 100 Zeichen; leer = NULL.
fn history_json(h: &[crate::db::HistoryEntry]) -> Option<String> {
    if h.is_empty() {
        return None;
    }
    let h: Vec<crate::db::HistoryEntry> = h
        .iter()
        .take(50)
        .map(|e| crate::db::HistoryEntry {
            date: e.date.chars().take(10).collect(),
            by: e.by.trim().chars().take(100).collect(),
            action: e.action.chars().take(10).collect(),
            contribution: e.contribution,
            edited_by: e
                .edited_by
                .iter()
                .take(5)
                .map(|n| n.trim().chars().take(100).collect())
                .collect(),
        })
        .collect();
    serde_json::to_string(&h).ok()
}

fn check_game(g: &SharedGame) -> Result<()> {
    ensure!(
        g.version <= VERSION,
        tr!(
            "neueres Format, bitte Breadbin aktualisieren",
            "newer format, please update Breadbin"
        )
    );
    ensure!(
        crate::db::normalize_platform(&g.platform).is_some(),
        tr!(
            "Plattform „{}“ kennt diese Fassung von Breadbin nicht",
            "this version of Breadbin does not know the platform '{}'",
            g.platform
        )
    );
    ensure!(
        is_hex(&g.sha1, 40),
        tr!("ungültige Prüfsumme", "invalid checksum")
    );
    ensure!(
        !g.title.trim().is_empty(),
        tr!("Titel fehlt", "title missing")
    );
    ensure!(
        g.screenscraper_id.bytes().all(|b| b.is_ascii_digit()) && g.screenscraper_id.len() <= 12,
        tr!("ungültige Spielnummer", "invalid game number")
    );
    ensure!(
        g.kind.is_empty()
            || g.kind == "game"
            || crate::db::normalize_kind(&g.kind).as_deref() == Some(g.kind.as_str()),
        tr!("ungültige Art {}", "invalid kind {}", g.kind)
    );
    ensure!(
        g.group.chars().count() <= 200
            && g.party.chars().count() <= 200
            && g.requires.len() <= 10
            && g.requires.iter().all(|r| r.len() <= 30),
        tr!("Gruppe oder Party zu lang", "group or party too long")
    );
    ensure!(
        g.place.is_none_or(|p| (1..=999).contains(&p)),
        tr!("ungültige Platzierung", "invalid place")
    );
    let kinds = g
        .images
        .iter()
        .map(|(k, p)| (k, p, BASE_KINDS.contains(&k.as_str())))
        .chain(
            g.more_images
                .iter()
                .map(|(k, p)| (k, p, EXTRA_SCENES.contains(&k.as_str()))),
        );
    for (kind, path, known) in kinds {
        ensure!(
            known,
            tr!("unbekannte Bildart {kind}", "unknown picture type {kind}")
        );
        ensure!(
            check_image_path(path).is_some(),
            tr!("ungültiger Bildpfad {path}", "invalid picture path {path}")
        );
    }
    Ok(())
}

/// Liest eine Austauschdatei ein. Eigene Angaben und von Hand zugeordnete Spiele bleiben
/// unangetastet, ebenso Angaben von ScreenScraper, wenn ScreenScraper die bevorzugte Quelle ist;
/// früher übernommene werden aktualisiert. Bilder von ScreenScraper bleiben für Bildarten stehen,
/// die die Gemeinschaft nicht liefert. Angaben zu Dateien, die (noch) nicht in der Sammlung liegen,
/// werden mit gespeichert und erscheinen, sobald die Datei gescannt ist.
/// Liest die Bilder eines eingelesenen Spiels (nur die Arten, für die `want` ja sagt) und prüft, dass sie zur Endung
/// passen.
fn read_images(
    src: &mut Source,
    g: &SharedGame,
    want: impl Fn(&str) -> bool,
) -> Result<Vec<(String, Vec<u8>, String)>> {
    let mut images = Vec::new();
    for (kind, p) in g.images.iter().chain(&g.more_images) {
        if !want(kind) {
            continue;
        }
        let ext = check_image_path(p).unwrap_or_default();
        let data = src.read(p, MAX_IMAGE)?;
        let fits = matches!(
            (image::guess_format(&data), ext),
            (Ok(image::ImageFormat::Png), "png")
                | (Ok(image::ImageFormat::Jpeg), "jpg")
                | (Ok(image::ImageFormat::Gif), "gif")
                | (Ok(image::ImageFormat::WebP), "webp")
        );
        ensure!(
            fits,
            tr!(
                "{p} ist kein passendes Bild",
                "{p} is not a matching picture"
            )
        );
        images.push((kind.clone(), data, ext.to_string()));
    }
    Ok(images)
}

/// Eigener Eintrag: leere Felder und fehlende Bildarten aus dem Gemeinschaftseintrag ergänzen; Ausgefülltes bleibt. Gibt zurück, ob sich etwas geändert hat.
fn fill_own(
    conn: &Connection,
    src: &mut Source,
    media_dir: &Path,
    g: &SharedGame,
    own: &Shareable,
) -> Result<bool> {
    let opt = |s: &str| Some(s.trim().to_string()).filter(|s| !s.is_empty());
    let (de, en) = texts_of(g);
    let genres = crate::metadata::normalize_genres(&g.genres.join(", "));
    // Die Art bleibt: leer heißt beim eigenen Eintrag „Spiel“.
    conn.execute(
        "UPDATE metadata SET
            title = COALESCE(NULLIF(TRIM(title), ''), ?2), synopsis = COALESCE(NULLIF(TRIM(synopsis), ''), ?3),
            synopsis_en = COALESCE(NULLIF(TRIM(synopsis_en), ''), ?4), year = COALESCE(NULLIF(TRIM(year), ''), ?5),
            publisher = COALESCE(NULLIF(TRIM(publisher), ''), ?6), developer = COALESCE(NULLIF(TRIM(developer), ''), ?7),
            genres = COALESCE(NULLIF(TRIM(genres), ''), ?8), players = COALESCE(NULLIF(TRIM(players), ''), ?9),
            grp = COALESCE(NULLIF(TRIM(grp), ''), ?10), party = COALESCE(NULLIF(TRIM(party), ''), ?11),
            place = COALESCE(place, ?12), requires = COALESCE(NULLIF(TRIM(requires), ''), ?13)
         WHERE sha1 = ?1",
        params![
            g.sha1,
            opt(&g.title),
            de,
            en,
            opt(&g.year),
            opt(&g.publisher),
            opt(&g.developer),
            opt(&genres),
            opt(&g.players),
            opt(&g.group),
            opt(&g.party),
            g.place,
            crate::db::normalize_requires(&g.requires.join(","))
        ],
    )?;
    let have: std::collections::HashSet<&str> = own.1.iter().map(|(k, _)| k.as_str()).collect();
    for (kind, data, ext) in read_images(src, g, |k| !have.contains(k))? {
        metadata::set_own_image(
            conn,
            std::slice::from_ref(&g.sha1),
            &kind,
            Some((&data, &ext)),
            media_dir,
        )?;
    }
    let after = shareable_where(conn, Some(&g.sha1))?.pop();
    Ok(after.is_some_and(|a| Compare::of_own(&a) != Compare::of_own(own)))
}

pub fn import(conn: &mut Connection, media_dir: &Path, path: &Path) -> Result<ImportReport> {
    import_with(conn, media_dir, path, &mut |_, _| {})
}

/// Wie [`import`], meldet unterwegs `(eingelesene Spiele, Spiele insgesamt)`.
pub fn import_with(
    conn: &mut Connection,
    media_dir: &Path,
    path: &Path,
    progress: &mut dyn FnMut(usize, usize),
) -> Result<ImportReport> {
    let mut src = Source::open(path)?;
    let manifest: Manifest = serde_json::from_slice(&src.read(MANIFEST, MAX_JSON)?).context(
        tr!("keine gültige Austauschdatei", "not a valid exchange file"),
    )?;
    if manifest.format != FORMAT {
        bail!(tr!(
            "keine Breadbin-Austauschdatei",
            "not a Breadbin exchange file"
        ));
    }
    ensure!(
        manifest.version <= VERSION,
        tr!(
            "Die Datei hat ein neueres Format (Version {}). Bitte Breadbin aktualisieren.",
            "The file uses a newer format (version {}). Please update Breadbin.",
            manifest.version
        )
    );

    let names = src.game_names()?;
    ensure!(
        names.len() <= MAX_GAMES,
        tr!("zu viele Einträge", "too many entries")
    );

    let mut report = ImportReport {
        games: names.len(),
        created: manifest.created,
        ..Default::default()
    };
    let prefer = prefer_shared(conn)?;
    let tx = conn.transaction()?;
    let total = names.len();
    let mut last = std::time::Instant::now();
    progress(0, total);
    for (i, name) in names.into_iter().enumerate() {
        if last.elapsed() >= std::time::Duration::from_millis(200) {
            progress(i, total);
            last = std::time::Instant::now();
        }
        let result = (|| -> Result<()> {
            let g: SharedGame = serde_json::from_slice(&src.read(&name, MAX_JSON)?)?;
            check_game(&g)?;
            ensure!(
                name == game_path(&g.sha1),
                tr!(
                    "Dateiname passt nicht zur Prüfsumme",
                    "file name does not match the checksum"
                )
            );
            let cmp = Compare::of_shared(&g);
            tx.execute(
                "INSERT OR REPLACE INTO community(sha1, cmp) VALUES(?, ?)",
                params![g.sha1, serde_json::to_string(&cmp)?],
            )?;
            crate::db::refresh_platforms(&tx, Some(&g.sha1))?;
            let existing: Option<(String, String, Option<String>)> = tx
                .query_row(
                    "SELECT provider, status, game_id FROM metadata WHERE sha1 = ?",
                    [&g.sha1],
                    |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
                )
                .optional()?;
            // „Nicht gefunden“, „falsch“ und früher Übernommenes werden ersetzt.
            if let Some((provider, status, _)) = &existing
                && status == "ok"
            {
                let keep = metadata::is_own(provider)
                    || provider == metadata::PROVIDER_MANUAL
                    || (provider.starts_with("screenscraper") && !prefer);
                if keep {
                    // Eigener Eintrag: leere Felder und fehlende Bilder aus den Gemeinschaftsdaten ergänzen (etwa Texte,
                    // die die Prüfenden dem eigenen Beitrag später gegeben haben). Er bleibt eigen, damit spätere
                    // eigene Bilder und Änderungen weiter eingesandt werden; was danach dem Gemeinschaftsstand
                    // entspricht, lässt das Einsenden weg (`without_known`).
                    if provider == PROVIDER_OWN
                        && let Some(o) = shareable_where(&tx, Some(&g.sha1))?.pop()
                        && fill_own(&tx, &mut src, media_dir, &g, &o)?
                    {
                        report.filled += 1;
                    }
                    report.kept += 1;
                    return Ok(());
                }
            }
            // Spielnummer: aus der Datei, sonst die schon bekannte von ScreenScraper.
            let game_id = Some(g.screenscraper_id.clone())
                .filter(|s| !s.is_empty())
                .or_else(|| {
                    existing
                        .as_ref()
                        .filter(|(p, s, _)| s == "ok" && p.starts_with("screenscraper"))
                        .and_then(|(_, _, id)| id.clone())
                });
            let images = read_images(&mut src, &g, |_| true)?;
            let opt = |s: &str| Some(s.trim().to_string()).filter(|s| !s.is_empty());
            let genres = crate::metadata::normalize_genres(&g.genres.join(", "));
            // Bilder von ScreenScraper (`ss_…`) bleiben, bis die Gemeinschaft eins derselben Art liefert.
            tx.execute(
                "DELETE FROM media WHERE sha1 = ? AND file NOT LIKE 'ss\\_%' ESCAPE '\\'",
                [&g.sha1],
            )?;
            let (de, en) = texts_of(&g);
            tx.execute(
                "INSERT OR REPLACE INTO metadata(sha1, provider, status, game_id, title, synopsis, year, publisher,
                                                 developer, genres, players, rating, fetched_at, synopsis_en, history,
                                                 kind, grp, party, place, requires)
                 VALUES(?, ?, 'ok', ?, ?, ?, ?, ?, ?, ?, ?, NULL, ?, ?, ?, ?, ?, ?, ?, ?)",
                params![
                    g.sha1,
                    PROVIDER_SHARED,
                    game_id,
                    opt(&g.title),
                    de,
                    opt(&g.year),
                    opt(&g.publisher),
                    opt(&g.developer),
                    opt(&genres),
                    opt(&g.players),
                    now(),
                    en,
                    history_json(&g.history),
                    crate::db::normalize_kind(&g.kind),
                    opt(&g.group),
                    opt(&g.party),
                    g.place,
                    crate::db::normalize_requires(&g.requires.join(","))
                ],
            )?;
            for (kind, data, ext) in images {
                metadata::set_own_image(
                    &tx,
                    std::slice::from_ref(&g.sha1),
                    &kind,
                    Some((&data, &ext)),
                    media_dir,
                )?;
            }
            report.imported += 1;
            let have: bool = tx.query_row(
                "SELECT EXISTS(SELECT 1 FROM contents WHERE sha1 = ?)",
                [&g.sha1],
                |r| r.get(0),
            )?;
            if have {
                report.in_library += 1;
            }
            Ok(())
        })();
        if let Err(e) = result {
            report.errors.push(format!("{name}: {e:#}"));
        }
    }
    progress(total, total);
    tx.commit()?;
    Ok(report)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{db, metadata, scan};

    fn library(names: &[&str]) -> (tempfile::TempDir, Connection) {
        let dir = tempfile::tempdir().unwrap();
        let games = dir.path().join("spiele");
        std::fs::create_dir_all(&games).unwrap();
        for (i, n) in names.iter().enumerate() {
            std::fs::write(games.join(n), [0x01, 0x08, i as u8, 0x60]).unwrap();
        }
        let conn = db::open(&dir.path().join("db.sqlite")).unwrap();
        let id = db::add_local_source(&conn, &games).unwrap();
        scan::scan_local(
            &conn,
            id,
            &std::sync::atomic::AtomicBool::new(false),
            &mut |_| {},
        )
        .unwrap();
        (dir, conn)
    }

    fn sha1_of(conn: &Connection, q: &str) -> String {
        db::search(conn, q, None, 10).unwrap()[0].sha1.clone()
    }

    fn png() -> Vec<u8> {
        let mut out = std::io::Cursor::new(Vec::new());
        image::RgbaImage::new(2, 2)
            .write_to(&mut out, image::ImageFormat::Png)
            .unwrap();
        out.into_inner()
    }

    #[test]
    fn zweisprachige_beschreibung() {
        // Ohne Englisch bleibt der Eintrag wie vor 0.8.0 (gleicher Fingerabdruck), mit Englisch kommt `texts` dazu.
        let nur_de = texts_fields("Deutsch".into(), String::new());
        assert_eq!(nur_de.synopsis, "Deutsch");
        assert!(nur_de.texts.is_empty());
        assert!(!serde_json::to_string(&nur_de).unwrap().contains("texts"));
        let beide = texts_fields("Deutsch".into(), "English".into());
        assert_eq!(beide.synopsis, "Deutsch");
        assert_eq!(beide.texts.get("en").map(String::as_str), Some("English"));
        assert_eq!(
            texts_of(&beide),
            (Some("Deutsch".into()), Some("English".into()))
        );
        let nur_en = texts_fields(String::new(), "English".into());
        assert_eq!(
            nur_en.synopsis, "English",
            "ältere Fassungen zeigen wenigstens den englischen Text"
        );
        assert_eq!(texts_of(&nur_en), (None, Some("English".into())));
        // Eintrag einer älteren Fassung: nur `synopsis`.
        let alt = SharedGame {
            synopsis: "Alt".into(),
            ..Default::default()
        };
        assert_eq!(texts_of(&alt), (Some("Alt".into()), None));
    }

    #[test]
    fn zweisprachig_teilen_und_einlesen() {
        let (dir, conn) = library(&["eigen.prg"]);
        let media = dir.path().join("media");
        let own = sha1_of(&conn, "eigen");
        let m = metadata::OwnMeta {
            title: "Space Gun".into(),
            synopsis: "Deutsch".into(),
            synopsis_en: "English".into(),
            ..Default::default()
        };
        metadata::save_own(&conn, std::slice::from_ref(&own), &m, true).unwrap();
        let meta = db::details(&conn, &own).unwrap().meta.unwrap();
        assert_eq!(meta.synopsis_en.as_deref(), Some("English"));
        let out = dir.path().join("teilen.zip");
        assert_eq!(export(&conn, &media, &out, "Breadbin test").unwrap(), 1);
        // In eine frische Bibliothek einlesen: beide Sprachen kommen an.
        let (dir2, mut conn2) = library(&["eigen.prg"]);
        import(&mut conn2, &dir2.path().join("media"), &out).unwrap();
        let meta2 = db::details(&conn2, &own).unwrap().meta.unwrap();
        assert_eq!(meta2.provider, PROVIDER_SHARED);
        assert_eq!(meta2.synopsis.as_deref(), Some("Deutsch"));
        assert_eq!(meta2.synopsis_en.as_deref(), Some("English"));
    }

    #[test]
    fn luecken_vor_dem_einsenden() {
        let game = |sha: &str, title: &str, file: &str, text: &str, kind: &str| SharedGame {
            sha1: sha.into(),
            title: title.into(),
            files: vec![file.into()],
            synopsis: text.into(),
            kind: kind.into(),
            ..Default::default()
        };
        let img = vec![("sstitle".to_string(), "a.png".to_string())];
        let games = vec![
            (
                game("1", "Komplett", "komplett.d64", "Text", ""),
                img.clone(),
            ),
            (game("2", "Ohne Text", "ohne.prg", "", ""), img.clone()),
            (game("3", "Ohne Bild", "bild.prg", "Text", ""), vec![]),
            (
                game("4", "Edge", "edge_of_disgrace-demo.d64", "Text", ""),
                img.clone(),
            ),
            (game("5", "Edge", "edge.d64", "Text", "demo"), img.clone()),
        ];
        let r = submission_gaps(&games);
        assert_eq!((r.total, r.no_text, r.no_image, r.kind_hints), (5, 1, 1, 1));
        assert_eq!(r.kinds.get("game"), Some(&4));
        assert_eq!(r.kinds.get("demo"), Some(&1));
        assert_eq!(r.entries.len(), 3);
        assert!(
            r.entries
                .iter()
                .any(|e| e.sha1 == "4" && e.kind_hint == "demo")
        );
        assert_eq!(guess_kind(&["Hawkeye Music Collection.prg"]), Some("music"));
        assert_eq!(guess_kind(&["Magic Carpet.d64", "Demolition"]), None);
        assert_eq!(
            guess_kind(&["1942 (Music v1).crt", "Skate Crazy (Gremlin Graphics).d64"]),
            None
        );
        assert_eq!(
            guess_kind(&["C64anabalt (Side 1 - Music by Encore) .tap", "Sid"]),
            None
        );
    }

    #[test]
    fn demo_teilen_und_einlesen() {
        let (dir, conn) = library(&["eigen.prg"]);
        let media = dir.path().join("media");
        let own = sha1_of(&conn, "eigen");
        let m = metadata::OwnMeta {
            title: "Edge of Disgrace".into(),
            kind: "Demo".into(),
            group: "Booze Design".into(),
            party: "X'2008".into(),
            place: "1".into(),
            developer: "Code: HCL".into(),
            ..Default::default()
        };
        metadata::save_own(&conn, std::slice::from_ref(&own), &m, true).unwrap();
        let out = dir.path().join("teilen.zip");
        assert_eq!(export(&conn, &media, &out, "Breadbin test").unwrap(), 1);
        let mut zip = zip::ZipArchive::new(std::fs::File::open(&out).unwrap()).unwrap();
        let raw = read_entry(&mut zip, &game_path(&own), MAX_JSON).unwrap();
        let v: serde_json::Value = serde_json::from_slice(&raw).unwrap();
        assert_eq!(v["kind"], "demo");
        assert_eq!(v["group"], "Booze Design");
        assert_eq!(v["place"], 1);
        let (dir2, mut conn2) = library(&["eigen.prg"]);
        import(&mut conn2, &dir2.path().join("media"), &out).unwrap();
        let meta = db::details(&conn2, &own).unwrap().meta.unwrap();
        assert_eq!(meta.kind.as_deref(), Some("demo"));
        assert_eq!(meta.party.as_deref(), Some("X'2008"));
        assert_eq!(meta.place, Some(1));
        // Spiele schreiben das Feld nicht (Fingerabdruck und ältere Fassungen bleiben gleich).
        let spiel = SharedGame::default();
        assert!(!serde_json::to_string(&spiel).unwrap().contains("kind"));
        // Ungültige Art wird abgelehnt.
        let bad = SharedGame {
            kind: "Demo!".into(),
            ..Default::default()
        };
        assert!(check_game(&bad).is_err());
    }

    #[test]
    fn plattform_vorbereitet() {
        let (dir, conn) = library(&["eigen.prg"]);
        let media = dir.path().join("media");
        let own = sha1_of(&conn, "eigen");
        let m = metadata::OwnMeta {
            title: "Paradroid".into(),
            ..Default::default()
        };
        metadata::save_own(&conn, std::slice::from_ref(&own), &m, false).unwrap();
        let platform: String = conn
            .query_row(
                "SELECT platform FROM contents WHERE sha1 = ?",
                [&own],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(platform, "c64", "Standard für alles Bisherige");
        // C64 schreibt das Feld nicht: Datei und Fingerabdruck bleiben wie vor 0.9.9.
        let sh = shareable(&conn).unwrap();
        assert!(sh[0].0.platform.is_empty());
        let json = serde_json::to_string(&sh[0].0).unwrap();
        assert!(!json.contains("platform"), "{json}");
        let without = fingerprint(&sh[0]);
        let mut explicit = sh[0].clone();
        explicit.0.platform = String::new();
        assert_eq!(fingerprint(&explicit), without);
        // Rundweg: einlesen geht, Inhalt bleibt C64.
        let out = dir.path().join("teilen.zip");
        export(&conn, &media, &out, "Breadbin test").unwrap();
        let (dir2, mut conn2) = library(&["eigen.prg"]);
        let r = import(&mut conn2, &dir2.path().join("media"), &out).unwrap();
        assert_eq!((r.imported, r.errors.len()), (1, 0));
        // Noch nicht freigeschaltete Plattformen lehnt das Einlesen ab.
        let fremd = SharedGame {
            platform: "pet".into(),
            ..Default::default()
        };
        let err = check_game(&fremd).unwrap_err().to_string();
        assert!(err.contains("pet"), "{err}");
        assert_eq!(db::normalize_platform("C16"), Some("c16"));
        assert_eq!(db::normalize_platform(""), Some("c64"));
        assert_eq!(db::normalize_platform(" C64 "), Some("c64"));
        assert_eq!(db::normalize_platform("pet"), None);
    }

    #[test]
    fn zusatzhardware() {
        let (dir, conn) = library(&["eigen.prg", "normal.prg"]);
        let media = dir.path().join("media");
        let own = sha1_of(&conn, "eigen");
        let normal = sha1_of(&conn, "normal");
        let save = |sha: &str, req: &str| {
            let m = metadata::OwnMeta {
                title: "Summer Run".into(),
                requires: req.into(),
                ..Default::default()
            };
            metadata::save_own(&conn, &[sha.to_string()], &m, false).unwrap();
        };
        save(&own, "REU, upic reu16m kaffeemaschine");
        save(&normal, "");
        let stored: Option<String> = conn
            .query_row(
                "SELECT requires FROM metadata WHERE sha1 = ?",
                [&own],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(
            stored.as_deref(),
            Some("upic,reu16m"),
            "feste Reihenfolge, reu in reu16m"
        );
        // Mehrfach-Bearbeiten mit leerem Feld lässt den Wert stehen.
        let m = metadata::OwnMeta {
            year: "2026".into(),
            keep_empty: true,
            ..Default::default()
        };
        metadata::save_own(&conn, std::slice::from_ref(&own), &m, false).unwrap();
        let d = db::details(&conn, &own).unwrap();
        assert_eq!(d.meta.unwrap().requires.as_deref(), Some("upic,reu16m"));
        assert_eq!(d.row.requires.as_deref(), Some("upic,reu16m"));
        // Filter
        let find = |req: &str| -> Vec<String> {
            let mut v: Vec<String> = db::search_with(
                &conn,
                &db::Search {
                    requires: req.into(),
                    ..Default::default()
                },
            )
            .unwrap()
            .into_iter()
            .map(|r| r.sha1)
            .collect();
            v.sort();
            v
        };
        assert_eq!(find("ultimate"), vec![own.clone()]);
        assert_eq!(find("reu"), vec![own.clone()]);
        assert_eq!(find("none"), vec![normal.clone()]);
        assert_eq!(find("").len(), 2);
        // Austauschformat: Feld nur, wenn etwas nötig ist.
        let sh = shareable(&conn).unwrap();
        let get = |sha: &str| sh.iter().find(|x| x.0.sha1 == sha).unwrap().clone();
        assert_eq!(get(&own).0.requires, vec!["upic", "reu16m"]);
        let json = serde_json::to_string(&get(&normal).0).unwrap();
        assert!(!json.contains("requires"), "{json}");
        // Rundweg; unbekannte Werte überliest das Einlesen.
        let out = dir.path().join("teilen.zip");
        export(&conn, &media, &out, "Breadbin test").unwrap();
        let (dir2, mut conn2) = library(&["eigen.prg"]);
        let r = import(&mut conn2, &dir2.path().join("media"), &out).unwrap();
        assert_eq!(r.errors.len(), 0, "{:?}", r.errors);
        let got: Option<String> = conn2
            .query_row(
                "SELECT requires FROM metadata WHERE sha1 = ?",
                [&own],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(got.as_deref(), Some("upic,reu16m"));
        let future = SharedGame {
            requires: vec!["turbo_chameleon".into()],
            ..get(&own).0
        };
        assert!(check_game(&future).is_ok());
        assert!(db::needs_ultimate("reu16m,upic"));
        assert!(!db::needs_ultimate("reu"));
        assert_eq!(db::normalize_requires(" ,"), None);
    }

    #[test]
    fn weitere_szenen_teilen() {
        let (dir, conn) = library(&["eigen.prg"]);
        let media = dir.path().join("media");
        let own = sha1_of(&conn, "eigen");
        let m = metadata::OwnMeta {
            title: "Space Gun".into(),
            ..Default::default()
        };
        metadata::save_own(&conn, std::slice::from_ref(&own), &m, false).unwrap();
        for kind in ["ss", "ss2", "ss3"] {
            metadata::set_own_image(
                &conn,
                std::slice::from_ref(&own),
                kind,
                Some((&png(), "png")),
                &media,
            )
            .unwrap();
        }
        let out = dir.path().join("teilen.zip");
        assert_eq!(export(&conn, &media, &out, "Breadbin test").unwrap(), 1);
        let mut zip = zip::ZipArchive::new(std::fs::File::open(&out).unwrap()).unwrap();
        let raw = read_entry(&mut zip, &game_path(&own), MAX_JSON).unwrap();
        let v: serde_json::Value = serde_json::from_slice(&raw).unwrap();
        assert_eq!(
            v["images"].as_object().unwrap().keys().collect::<Vec<_>>(),
            ["ss"],
            "unter images nur Bildarten, die auch ältere Fassungen kennen"
        );
        assert_eq!(
            v["more_images"]
                .as_object()
                .unwrap()
                .keys()
                .collect::<Vec<_>>(),
            ["ss2", "ss3"]
        );

        let (dir2, mut conn2) = library(&["eigen.prg"]);
        let mut seen = Vec::new();
        let r = import_with(&mut conn2, &dir2.path().join("media"), &out, &mut |d, t| {
            seen.push((d, t))
        })
        .unwrap();
        assert_eq!((r.imported, r.errors.len()), (1, 0));
        // Zwischenstand beginnt bei 0 und endet bei „alle eingelesen“.
        assert_eq!(seen.first(), Some(&(0, 1)));
        assert_eq!(seen.last(), Some(&(1, 1)));
        let kinds: Vec<String> = db::details(&conn2, &own)
            .unwrap()
            .media
            .into_iter()
            .map(|(k, _)| k)
            .collect();
        assert_eq!(kinds, ["ss", "ss2", "ss3"], "Reihenfolge Szene 1, 2, 3");

        // Unbekannte Bildart im neuen Feld wird wie bisher abgelehnt.
        let mut g: SharedGame = serde_json::from_slice(&raw).unwrap();
        g.more_images.insert("ss9".into(), g.images["ss"].clone());
        assert!(check_game(&g).is_err());
    }

    #[test]
    fn export_und_import() {
        let (dir, conn) = library(&["eigen.prg", "bekannt.prg", "frisch.prg"]);
        let media = dir.path().join("media");
        let own = sha1_of(&conn, "eigen");
        let known = sha1_of(&conn, "bekannt");
        let fresh = sha1_of(&conn, "frisch");
        let m = metadata::OwnMeta {
            title: "Space Gun".into(),
            year: "2026".into(),
            genres: "Shooter, Action".into(),
            ..Default::default()
        };
        metadata::save_own(&conn, std::slice::from_ref(&own), &m, false).unwrap();
        metadata::set_own_image(
            &conn,
            std::slice::from_ref(&own),
            "ss",
            Some((&png(), "png")),
            &media,
        )
        .unwrap();
        conn.execute(
            "INSERT INTO media(sha1, kind, file) VALUES(?, 'sstitle', 'ss_7_sstitle.png')",
            [&own],
        )
        .unwrap();
        std::fs::write(media.join("ss_7_sstitle.png"), png()).unwrap();
        // Von ScreenScraper beschrieben: bearbeitet → nicht teilbar; „Eigene Fassung“ → teilbar, mit Spielnummer.
        for sha1 in [&known, &fresh] {
            conn.execute(
                "INSERT INTO metadata(sha1, provider, status, game_id, title, fetched_at) VALUES(?, 'screenscraper', 'ok', '42', 'SS', 0)",
                [sha1],
            )
            .unwrap();
        }
        let edit = metadata::OwnMeta {
            title: "Bearbeitet".into(),
            ..Default::default()
        };
        metadata::save_own(&conn, std::slice::from_ref(&known), &edit, false).unwrap();
        let mine = metadata::OwnMeta {
            title: "Frisch".into(),
            ..Default::default()
        };
        conn.execute(
            "INSERT INTO media(sha1, kind, file) VALUES(?, 'ss', 'ss_42_ss.png')",
            [&fresh],
        )
        .unwrap();
        metadata::save_own(&conn, std::slice::from_ref(&fresh), &mine, true).unwrap();
        assert!(
            db::details(&conn, &fresh).unwrap().media.is_empty(),
            "eigene Fassung beginnt ohne ScreenScraper-Bilder"
        );
        let provider = |c: &Connection, s: &str| db::details(c, s).unwrap().meta.unwrap().provider;
        assert_eq!(provider(&conn, &known), metadata::PROVIDER_OWN_EDITED);
        // Erneutes Bearbeiten einer eigenen Fassung bleibt teilbar.
        metadata::save_own(&conn, std::slice::from_ref(&fresh), &mine, false).unwrap();
        assert_eq!(provider(&conn, &fresh), metadata::PROVIDER_OWN);

        let out = dir.path().join("teilen.zip");
        assert_eq!(export(&conn, &media, &out, "Breadbin test").unwrap(), 2);
        let mut zip = zip::ZipArchive::new(std::fs::File::open(&out).unwrap()).unwrap();
        let g: SharedGame =
            serde_json::from_slice(&read_entry(&mut zip, &game_path(&own), MAX_JSON).unwrap())
                .unwrap();
        assert_eq!(
            (g.title.as_str(), g.genres.len(), g.files.as_slice()),
            ("Space Gun", 2, &["eigen.prg".to_string()][..])
        );
        assert_eq!(
            g.images.keys().collect::<Vec<_>>(),
            ["ss"],
            "kein ScreenScraper-Bild"
        );
        assert_eq!(
            zip.file_names()
                .filter_map(Result::ok)
                .filter(|n| n.starts_with("images/"))
                .count(),
            1
        );
        let f: SharedGame =
            serde_json::from_slice(&read_entry(&mut zip, &game_path(&fresh), MAX_JSON).unwrap())
                .unwrap();
        assert_eq!(f.screenscraper_id, "42");
        assert!(
            zip.by_name(&game_path(&known)).is_err(),
            "bearbeitete ScreenScraper-Angaben bleiben draußen"
        );

        // Andere Sammlung: dieselben Dateien, „eigen“ schon von ScreenScraper beschrieben (mit Bild).
        let (dir2, mut conn2) = library(&["eigen.prg", "bekannt.prg", "frisch.prg"]);
        let media2 = dir2.path().join("media");
        conn2
            .execute("INSERT INTO metadata(sha1, provider, status, game_id, title, fetched_at) VALUES(?, 'screenscraper', 'ok', '9', 'SS', 0)", [&own])
            .unwrap();
        conn2
            .execute(
                "INSERT INTO media(sha1, kind, file) VALUES(?, 'box-2D', 'ss_9_box-2D.png')",
                [&own],
            )
            .unwrap();
        db::set_setting(&conn2, PREFERRED_SOURCE, "screenscraper").unwrap();
        let r = import(&mut conn2, &media2, &out).unwrap();
        assert_eq!(
            (r.imported, r.kept),
            (1, 1),
            "ScreenScraper bevorzugt: dessen Angaben bleiben"
        );

        db::set_setting(&conn2, PREFERRED_SOURCE, "community").unwrap();
        let r = import(&mut conn2, &media2, &out).unwrap();
        assert_eq!(
            (r.games, r.imported, r.in_library, r.errors.len()),
            (2, 2, 2, 0),
            "Gemeinschaft geht vor"
        );
        let d = db::details(&conn2, &own).unwrap();
        let meta = d.meta.unwrap();
        assert_eq!(
            (meta.provider.as_str(), meta.game_id.as_deref()),
            (PROVIDER_SHARED, Some("9")),
            "Spielnummer bleibt"
        );
        let mut kinds: Vec<_> = d
            .media
            .iter()
            .map(|(k, f)| (k.as_str(), f.starts_with("ss_")))
            .collect();
        kinds.sort();
        assert_eq!(
            kinds,
            [("box-2D", true), ("ss", false)],
            "fehlende Bildart bleibt von ScreenScraper"
        );
        // Erneut einlesen aktualisiert, statt zu verdoppeln.
        assert_eq!(import(&mut conn2, &media2, &out).unwrap().imported, 2);
        // Übernommenes wird nicht weitergegeben; bearbeitet wird es eigenes (gleiche Lizenz).
        assert!(shareable(&conn2).unwrap().is_empty());
        metadata::save_own(&conn2, std::slice::from_ref(&own), &m, false).unwrap();
        assert_eq!(provider(&conn2, &own), metadata::PROVIDER_OWN);
        // Ein Abruf bei ScreenScraper lässt Gemeinschaftsangaben in Ruhe, solange sie bevorzugt sind.
        let o = metadata::Options {
            sha1s: None,
            force: false,
            retry_notfound: true,
            lang: "de",
            media_dir: &media2,
            name_fallback: false,
        };
        assert!(
            metadata::pending(&conn2, &o)
                .unwrap()
                .iter()
                .all(|q| q.sha1 != fresh)
        );
        db::set_setting(&conn2, PREFERRED_SOURCE, "screenscraper").unwrap();
        assert!(
            metadata::pending(&conn2, &o)
                .unwrap()
                .iter()
                .any(|q| q.sha1 == fresh)
        );
    }

    #[test]
    fn herkunft_wird_eingelesen_aber_nie_mitgeschickt() {
        let (dir, conn) = library(&["eigen.prg"]);
        let media = dir.path().join("media");
        let own = sha1_of(&conn, "eigen");
        let m = metadata::OwnMeta {
            title: "Space Gun".into(),
            ..Default::default()
        };
        metadata::save_own(&conn, std::slice::from_ref(&own), &m, false).unwrap();
        let out = dir.path().join("teilen.zip");
        export(&conn, &media, &out, "test").unwrap();
        let mut zip = zip::ZipArchive::new(std::fs::File::open(&out).unwrap()).unwrap();
        let raw = read_entry(&mut zip, &game_path(&own), MAX_JSON).unwrap();
        assert!(
            !String::from_utf8_lossy(&raw).contains("history"),
            "eigene Einträge schicken keine Herkunft mit (Fingerabdruck bleibt)"
        );

        // So kommt ein Eintrag vom Server zurück: mit Herkunft.
        let repo = dir.path().join("stand");
        zip.extract(&repo).unwrap();
        let path = repo.join(game_path(&own));
        let mut v: serde_json::Value =
            serde_json::from_slice(&std::fs::read(&path).unwrap()).unwrap();
        v["history"] = serde_json::json!([
            {"date": "2026-11-12", "by": "Breadbin", "action": "added"},
            {"date": "2026-11-24", "by": "Rumpelkammer", "action": "changed", "contribution": 25}
        ]);
        std::fs::write(&path, serde_json::to_vec(&v).unwrap()).unwrap();
        let (d2, mut c2) = library(&["eigen.prg"]);
        let r = import(&mut c2, &d2.path().join("media"), &repo).unwrap();
        assert_eq!((r.imported, r.errors.len()), (1, 0), "{:?}", r.errors);
        let h = db::details(&c2, &own).unwrap().meta.unwrap().history;
        assert_eq!(h.len(), 2);
        assert_eq!(
            (h[1].by.as_str(), h[1].action.as_str(), h[1].contribution),
            ("Rumpelkammer", "changed", Some(25))
        );
    }

    #[test]
    fn repository_zip_und_datenordner_einlesen() {
        let (dir, conn) = library(&["eigen.prg"]);
        let media = dir.path().join("media");
        let own = sha1_of(&conn, "eigen");
        let m = metadata::OwnMeta {
            title: "Space Gun".into(),
            ..Default::default()
        };
        metadata::save_own(&conn, std::slice::from_ref(&own), &m, false).unwrap();
        metadata::set_own_image(
            &conn,
            std::slice::from_ref(&own),
            "ss",
            Some((&png(), "png")),
            &media,
        )
        .unwrap();
        let out = dir.path().join("teilen.zip");
        export(&conn, &media, &out, "test").unwrap();

        // Ausgepackt als Arbeitskopie und neu gepackt mit äußerem Ordner (GitHub „Download ZIP“).
        let repo = dir.path().join("breadbin-db-main");
        let mut zip = zip::ZipArchive::new(std::fs::File::open(&out).unwrap()).unwrap();
        zip.extract(&repo).unwrap();
        let gh = dir.path().join("gh.zip");
        let mut w = zip::ZipWriter::new(std::fs::File::create(&gh).unwrap());
        for i in 0..zip.len() {
            let mut f = zip.by_index(i).unwrap();
            let name = format!("breadbin-db-main/{}", f.name().unwrap());
            let mut data = Vec::new();
            f.read_to_end(&mut data).unwrap();
            w.start_file(name, zip::write::SimpleFileOptions::default())
                .unwrap();
            w.write_all(&data).unwrap();
        }
        w.finish().unwrap();

        for source in [&repo, &gh] {
            let (d2, mut c2) = library(&["eigen.prg"]);
            let r = import(&mut c2, &d2.path().join("media"), source).unwrap();
            assert_eq!(
                (r.games, r.imported, r.in_library, r.errors.len()),
                (1, 1, 1, 0),
                "{source:?}: {:?}",
                r.errors
            );
            assert_eq!(db::details(&c2, &own).unwrap().media.len(), 1);
        }
        assert!(
            import(&mut conn_for(&dir), &media, dir.path()).is_err(),
            "Ordner ohne Kopf"
        );
    }

    #[test]
    fn rueckmeldung_zu_eingesandten_beitraegen() {
        let (_dir, conn) = library(&["eigen.prg"]);
        let url = "https://example.org/x/beitrag.php";
        assert_eq!(
            status_url(url).as_deref(),
            Some("https://example.org/x/status.php")
        );
        assert_eq!(status_url("https://example.org/upload"), None);
        record_submission(&conn, url, 37, "", 5).unwrap();
        assert!(
            submissions(&conn).unwrap().is_empty(),
            "ohne Schlüssel (alter Server) nichts merken"
        );
        record_submission(&conn, url, 37, "k37", 5).unwrap();
        record_submission(&conn, url, 38, "k38", 2).unwrap();
        let q = submissions_to_check(&conn, false).unwrap();
        assert_eq!(
            q,
            vec![(
                "https://example.org/x/status.php".to_string(),
                vec![(37, "k37".to_string()), (38, "k38".to_string())]
            )]
        );
        let su = "https://example.org/x/status.php";
        let item = |id, st: &str, ang, im| StatusItem {
            id,
            status: st.into(),
            angenommen: ang,
            nachricht: if st == "abgelehnt" {
                "Nur Demos, bitte als Demo eintragen.".into()
            } else {
                String::new()
            },
            entschieden: Some("2026-12-01T10:00:00Z".into()),
            im_bestand: im,
            ..Default::default()
        };
        store_status(
            &conn,
            su,
            &[
                item(37, "angenommen", Some(4), false),
                item(38, "abgelehnt", None, false),
            ],
        )
        .unwrap();
        let l = submissions(&conn).unwrap();
        let s37 = l.iter().find(|s| s.id == 37).unwrap();
        let s38 = l.iter().find(|s| s.id == 38).unwrap();
        assert_eq!(
            (s37.status.as_str(), s37.accepted, s37.seen),
            ("angenommen", Some(4), false)
        );
        assert_eq!((s38.status.as_str(), s38.seen), ("abgelehnt", false));
        assert!(s38.message.contains("Demo"));
        // Gerade abgefragt → ohne force erst morgen wieder; angenommen, aber noch nicht im Bestand → bleibt offen
        assert!(submissions_to_check(&conn, false).unwrap().is_empty());
        assert_eq!(
            submissions_to_check(&conn, true).unwrap()[0].1,
            vec![(37, "k37".to_string())]
        );
        submissions_seen(&conn).unwrap();
        // Erneute Abfrage derselben Entscheidung meldet nicht noch einmal
        store_status(&conn, su, &[item(37, "angenommen", Some(4), true)]).unwrap();
        let s37 = submissions(&conn)
            .unwrap()
            .into_iter()
            .find(|s| s.id == 37)
            .unwrap();
        assert!(s37.seen && s37.in_db);
        assert!(
            submissions_to_check(&conn, true).unwrap().is_empty(),
            "im Bestand angekommen → fertig"
        );
    }

    /// Eigener Eintrag in `conn`, ausgeführt als Stand (Ordner im Repository-Aufbau); `edit` ändert das JSON wie
    /// später die Prüfseite.
    fn stand_aus_eigenem(
        dir: &tempfile::TempDir,
        conn: &Connection,
        sha1: &str,
        edit: impl Fn(&mut serde_json::Value),
    ) -> std::path::PathBuf {
        let out = dir.path().join("teilen.zip");
        export(conn, &dir.path().join("media"), &out, "test").unwrap();
        let repo = dir.path().join("stand");
        zip::ZipArchive::new(std::fs::File::open(&out).unwrap())
            .unwrap()
            .extract(&repo)
            .unwrap();
        let path = repo.join(game_path(sha1));
        let mut v: serde_json::Value =
            serde_json::from_slice(&std::fs::read(&path).unwrap()).unwrap();
        edit(&mut v);
        std::fs::write(&path, serde_json::to_vec(&v).unwrap()).unwrap();
        repo
    }

    #[test]
    fn eigener_beitrag_bekommt_spaetere_gemeinschaftstexte() {
        // Audit 2026-12-05 (S4, Beitrag 47): ohne Text eingesandt, auf der Prüfseite ergänzt. Beim nächsten Stand
        // bekommt der eigene Eintrag den Text und geht nicht noch einmal hinaus.
        let (dir, mut conn) = library(&["eigen.prg"]);
        let media = dir.path().join("media");
        let own = sha1_of(&conn, "eigen");
        let m = metadata::OwnMeta {
            title: "Space Gun".into(),
            genres: "Platformer, Single Screen".into(),
            ..Default::default()
        };
        metadata::save_own(&conn, std::slice::from_ref(&own), &m, false).unwrap();
        metadata::set_own_image(
            &conn,
            std::slice::from_ref(&own),
            "ss",
            Some((&png(), "png")),
            &media,
        )
        .unwrap();
        assert_eq!(submittable(&conn, false).unwrap().len(), 1);
        let repo = stand_aus_eigenem(&dir, &conn, &own, |v| {
            v["synopsis"] = "Ergänzt auf der Prüfseite".into();
            v["year"] = "1984".into();
        });
        let r = import(&mut conn, &media, &repo).unwrap();
        assert_eq!(
            (r.filled, r.kept, r.errors.len()),
            (1, 1, 0),
            "{:?}",
            r.errors
        );
        let meta = db::details(&conn, &own).unwrap().meta.unwrap();
        assert_eq!(meta.provider, PROVIDER_OWN, "bleibt eigen");
        assert_eq!(meta.synopsis.as_deref(), Some("Ergänzt auf der Prüfseite"));
        assert!(
            submittable(&conn, true).unwrap().is_empty(),
            "nichts Neues zu senden"
        );
        // Später ein eigenes Titelbild: das geht wieder hinaus.
        let mut img = png();
        img.push(0);
        metadata::set_own_image(
            &conn,
            std::slice::from_ref(&own),
            "sstitle",
            Some((&img, "png")),
            &media,
        )
        .unwrap();
        assert_eq!(submittable(&conn, false).unwrap().len(), 1);
    }

    #[test]
    fn eigene_abweichung_bleibt_leeres_wird_ergaenzt() {
        let (dir, mut conn) = library(&["eigen.prg"]);
        let media = dir.path().join("media");
        let own = sha1_of(&conn, "eigen");
        let m = metadata::OwnMeta {
            title: "Space Gun".into(),
            publisher: "Eigen".into(),
            ..Default::default()
        };
        metadata::save_own(&conn, std::slice::from_ref(&own), &m, false).unwrap();
        let repo = stand_aus_eigenem(&dir, &conn, &own, |v| {
            v["publisher"] = "Anders".into();
            v["synopsis"] = "Text der Gemeinschaft".into();
            v["genres"] = serde_json::json!(["Sport"]);
        });
        let r = import(&mut conn, &media, &repo).unwrap();
        assert_eq!((r.kept, r.filled), (1, 1));
        let meta = db::details(&conn, &own).unwrap().meta.unwrap();
        assert_eq!(meta.provider, PROVIDER_OWN);
        assert_eq!(meta.synopsis.as_deref(), Some("Text der Gemeinschaft"));
        let row = db::details(&conn, &own).unwrap().row;
        assert_eq!(
            (row.publisher.as_deref(), row.genres.as_deref()),
            (Some("Eigen"), Some("Sport"))
        );
        assert_eq!(
            submittable(&conn, false).unwrap().len(),
            1,
            "die eigene Abweichung geht hinaus"
        );
    }

    #[test]
    fn bekanntes_wird_nicht_eingesandt() {
        // Gleiche Angaben wie im Gemeinschaftsstand (auch wenn nur die Genre-Abbildung sich geändert hat): nichts senden.
        let (_dir, conn) = library(&["eigen.prg"]);
        let own = sha1_of(&conn, "eigen");
        let m = metadata::OwnMeta {
            title: "Space Gun".into(),
            genres: "Platformer".into(),
            ..Default::default()
        };
        metadata::save_own(&conn, std::slice::from_ref(&own), &m, false).unwrap();
        let s = shareable(&conn).unwrap().pop().unwrap();
        let mut g = s.0.clone();
        g.genres = vec![crate::metadata::normalize_genres("Platformer")];
        g.synopsis = "Mehr Text".into();
        conn.execute(
            "INSERT INTO community(sha1, cmp) VALUES(?, ?)",
            params![own, serde_json::to_string(&Compare::of_shared(&g)).unwrap()],
        )
        .unwrap();
        assert_eq!(pending_submission(&conn).unwrap().len(), 1);
        assert!(submittable(&conn, false).unwrap().is_empty());
        assert!(submittable(&conn, true).unwrap().is_empty());
    }

    #[test]
    fn einsenden_merkt_sich_was_schon_draussen_ist() {
        let (dir, conn) = library(&["eigen.prg", "zweit.prg"]);
        let media = dir.path().join("media");
        let (a, b) = (sha1_of(&conn, "eigen"), sha1_of(&conn, "zweit"));
        let m = metadata::OwnMeta {
            title: "Space Gun".into(),
            ..Default::default()
        };
        metadata::save_own(&conn, &[a.clone(), b.clone()], &m, false).unwrap();
        let pending = pending_submission(&conn).unwrap();
        assert_eq!(pending.len(), 2, "noch nichts eingesandt");
        let prints: Vec<_> = pending
            .iter()
            .map(|s| (s.0.sha1.clone(), fingerprint(s)))
            .collect();
        mark_submitted(&conn, &prints).unwrap();
        assert!(
            pending_submission(&conn).unwrap().is_empty(),
            "alles schon draußen"
        );
        // Bild dazu → nur dieses Spiel ist wieder fällig; Angaben geändert → ebenso.
        metadata::set_own_image(
            &conn,
            std::slice::from_ref(&a),
            "ss",
            Some((&png(), "png")),
            &media,
        )
        .unwrap();
        let again = pending_submission(&conn).unwrap();
        assert_eq!((again.len(), again[0].0.sha1.as_str()), (1, a.as_str()));
        let m2 = metadata::OwnMeta {
            title: "Space Gun".into(),
            year: "2025".into(),
            ..Default::default()
        };
        metadata::save_own(&conn, std::slice::from_ref(&b), &m2, false).unwrap();
        assert_eq!(pending_submission(&conn).unwrap().len(), 2);
        assert_eq!(
            shareable(&conn).unwrap().len(),
            2,
            "Austauschdatei enthält weiter alles"
        );
    }

    #[test]
    fn beitrag_in_ordner_schreiben() {
        let (dir, conn) = library(&["eigen.prg"]);
        let media = dir.path().join("media");
        let own = sha1_of(&conn, "eigen");
        let m = metadata::OwnMeta {
            title: "Space Gun".into(),
            ..Default::default()
        };
        metadata::save_own(&conn, std::slice::from_ref(&own), &m, false).unwrap();
        metadata::set_own_image(
            &conn,
            std::slice::from_ref(&own),
            "ss",
            Some((&png(), "png")),
            &media,
        )
        .unwrap();
        let repo = dir.path().join("fork");
        std::fs::create_dir_all(&repo).unwrap();
        std::fs::write(repo.join(MANIFEST), b"{\"format\":\"breadbin-share\"}").unwrap();
        assert_eq!(export_dir(&conn, &media, &repo, "test").unwrap(), 1);
        assert_eq!(
            std::fs::read(repo.join(MANIFEST)).unwrap(),
            b"{\"format\":\"breadbin-share\"}",
            "vorhandener Kopf bleibt"
        );
        let g: SharedGame =
            serde_json::from_slice(&std::fs::read(repo.join(game_path(&own))).unwrap()).unwrap();
        assert!(repo.join(&g.images["ss"]).is_file());
        // Leerer Ordner bekommt einen Kopf und ist dann selbst einlesbar.
        let fresh = dir.path().join("neu");
        export_dir(&conn, &media, &fresh, "test").unwrap();
        let (d2, mut c2) = library(&["eigen.prg"]);
        assert_eq!(
            import(&mut c2, &d2.path().join("media"), &fresh)
                .unwrap()
                .imported,
            1
        );
    }

    fn conn_for(dir: &tempfile::TempDir) -> Connection {
        db::open(&dir.path().join("db.sqlite")).unwrap()
    }

    #[test]
    fn fremde_dateien_werden_geprueft() {
        let (dir, mut conn) = library(&["a.prg"]);
        let media = dir.path().join("media");
        let sha1 = sha1_of(&conn, "a");
        let write = |files: &[(&str, Vec<u8>)]| {
            let p = dir.path().join("x.zip");
            let mut z = zip::ZipWriter::new(std::fs::File::create(&p).unwrap());
            for (n, d) in files {
                z.start_file(*n, zip::write::SimpleFileOptions::default())
                    .unwrap();
                z.write_all(d).unwrap();
            }
            z.finish().unwrap();
            p
        };
        let manifest = |v: u32| {
            serde_json::to_vec(&Manifest {
                format: FORMAT.into(),
                version: v,
                created: 0,
                app: "x".into(),
                license: LICENSE.into(),
                games: 1,
            })
            .unwrap()
        };
        let game = |g: SharedGame| serde_json::to_vec(&g).unwrap();
        let base = SharedGame {
            version: 1,
            sha1: sha1.clone(),
            title: "A".into(),
            ..Default::default()
        };

        assert!(
            import(&mut conn, &media, &write(&[("x.txt", vec![])])).is_err(),
            "ohne Kopf"
        );
        assert!(
            import(
                &mut conn,
                &media,
                &write(&[(MANIFEST, manifest(VERSION + 1))])
            )
            .is_err(),
            "neueres Format"
        );

        let mut bad_img = base.clone();
        bad_img
            .images
            .insert("ss".into(), "../../etc/passwd".into());
        let mut fake_img = base.clone();
        fake_img.sha1 = "d".repeat(40);
        let fake = format!("images/aa/aa{}.png", "0".repeat(38));
        fake_img.images.insert("ss".into(), fake.clone());
        let mut other = base.clone();
        other.sha1 = "b".repeat(40);
        let r = import(
            &mut conn,
            &media,
            &write(&[
                (MANIFEST, manifest(VERSION)),
                (&game_path(&sha1), game(bad_img)),
                (&game_path(&"c".repeat(40)), game(other)),
                (&format!("games/dd/{}.json", "d".repeat(40)), game(fake_img)),
                (&fake, b"kein Bild".to_vec()),
            ]),
        )
        .unwrap();
        assert_eq!(
            (r.games, r.imported, r.errors.len()),
            (3, 0, 3),
            "{:?}",
            r.errors
        );
        assert!(db::details(&conn, &sha1).unwrap().meta.is_none());

        let r = import(
            &mut conn,
            &media,
            &write(&[
                (MANIFEST, manifest(VERSION)),
                (&game_path(&sha1), game(base)),
            ]),
        )
        .unwrap();
        assert_eq!((r.imported, r.in_library), (1, 1));
    }

    /// Fester C64-Eintrag mit allen Feldern, für den Vergleich mit der Fassung vor den weiteren Plattformen.
    fn golden() -> Shareable {
        (
            SharedGame {
                version: VERSION,
                sha1: "a".repeat(40),
                md5: "b".repeat(32),
                crc32: "cccccccc".into(),
                size: 174848,
                format: "D64".into(),
                title: "Testspiel".into(),
                year: "1986".into(),
                publisher: "Verlag".into(),
                genres: vec!["Arcade".into(), "Puzzle".into()],
                players: "2".into(),
                requires: vec!["reu".into()],
                ..texts_fields("Text".into(), "Text en".into())
            },
            vec![("ss".into(), "own_0123456789abcdef.png".into())],
        )
    }

    #[test]
    fn c64_fingerabdruck_unveraendert() {
        // Vor den weiteren Plattformen (Stand nach 0.9.10) errechnet: ändert er sich, würden alle C64-Einträge
        // neu eingesandt.
        assert_eq!(
            fingerprint(&golden()),
            "6a9c1b6b76ddc320dd2bfa37fcfe468cc46b7f61"
        );
        assert_eq!(
            serde_json::to_string(&golden().0).unwrap(),
            concat!(
                r#"{"version":1,"sha1":"aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa","#,
                r#""md5":"bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb","crc32":"cccccccc","size":174848,"format":"D64","#,
                r#""files":[],"title":"Testspiel","year":"1986","publisher":"Verlag","genres":["Arcade","Puzzle"],"#,
                r#""players":"2","synopsis":"Text","texts":{"de":"Text","en":"Text en"},"requires":["reu"]}"#
            )
        );
    }

    #[test]
    fn c16_austausch_und_einsenden() {
        let (dir, conn) = library(&["eigen.prg", "normal.prg"]);
        let media = dir.path().join("media");
        let (c16, c64) = (sha1_of(&conn, "eigen"), sha1_of(&conn, "normal"));
        for (sha1, title) in [(&c16, "Archon"), (&c64, "Paradroid")] {
            let m = metadata::OwnMeta {
                title: title.into(),
                ..Default::default()
            };
            metadata::save_own(&conn, std::slice::from_ref(sha1), &m, true).unwrap();
        }
        db::set_platform_choice(
            &conn,
            std::slice::from_ref(&c16),
            Some("c16"),
            Some("plus4"),
        )
        .unwrap();
        // Einsenden, „Beitrag vorbereiten“ und Austauschdatei enthalten beide, der C64 ohne die Felder.
        for all in [false, true] {
            let mut out: Vec<_> = submittable(&conn, all)
                .unwrap()
                .into_iter()
                .map(|(g, _)| (g.title, g.platform, g.model))
                .collect();
            out.sort();
            let s = |a: &str, b: &str, c: &str| (a.to_string(), b.to_string(), c.to_string());
            assert_eq!(out, [s("Archon", "c16", "plus4"), s("Paradroid", "", "")]);
        }
        let repo = dir.path().join("repo");
        assert_eq!(export_dir(&conn, &media, &repo, "t").unwrap(), 2);
        let zip = dir.path().join("teilen.zip");
        assert_eq!(export(&conn, &media, &zip, "t").unwrap(), 2);
        // Beim Empfänger, dessen Quelle als C64 gilt, kommen Plattform und Modell mit.
        let (dir2, mut conn2) = library(&["eigen.prg", "normal.prg"]);
        let r = import(&mut conn2, &dir2.path().join("media"), &zip).unwrap();
        assert_eq!((r.imported, r.errors.len()), (2, 0));
        let row = db::details(&conn2, &c16).unwrap().row;
        assert_eq!(
            (row.platform.as_str(), row.model.as_str()),
            ("c16", "plus4")
        );
        assert_eq!(db::details(&conn2, &c64).unwrap().row.platform, "c64");
        // Auch nach dem nächsten Scan und dem Neuberechnen.
        db::refresh_platforms(&conn2, None).unwrap();
        assert_eq!(db::details(&conn2, &c16).unwrap().row.platform, "c16");
    }

    #[test]
    fn gemeinschaftsdaten_je_system() {
        let base = DEFAULT_COMMUNITY_URL;
        assert_eq!(community_url_for(base, "c64").as_deref(), Some(base));
        let c16 = community_url_for(base, "c16").unwrap();
        assert!(c16.ends_with("/breadbin-db-c16.zip"), "{c16}");
        assert!(stand_url(&c16).unwrap().ends_with("/stand-c16.json"));
        assert!(stand_url(base).unwrap().ends_with("/stand.json"));
        assert_eq!(
            community_url_for("https://example.org/meine.zip", "c16"),
            None
        );
        assert_eq!(stand_url("https://example.org/meine.zip"), None);
        let conn = db::open_in_memory().unwrap();
        assert_eq!(community_systems(&conn), ["c64"], "Voreinstellung");
        save_community_systems(&conn, &["c16".into(), "c64".into()]).unwrap();
        assert_eq!(community_systems(&conn), ["c64", "c16"]);
        save_community_systems(&conn, &[]).unwrap();
        assert!(community_systems(&conn).is_empty());
        assert!(!community_system_new(&conn));
    }

    /// Ohne Auswahl von Hand kommen Systeme der Bibliothek dazu; eine Auswahl von Hand bleibt.
    #[test]
    fn gemeinschaftsdaten_folgen_der_bibliothek() {
        let (_dir, conn) = library(&["eigen.prg", "normal.prg"]);
        let c16 = sha1_of(&conn, "eigen");
        // Einstellungen speichern, ohne an den Systemen etwas zu ändern: bleibt die Vorgabe.
        save_community_systems(&conn, &["c64".into()]).unwrap();
        db::set_setting(&conn, &community_created_key("c64"), "1").unwrap();
        assert!(!community_system_new(&conn));
        db::set_platform_choice(&conn, std::slice::from_ref(&c16), Some("c16"), None).unwrap();
        assert_eq!(community_systems(&conn), ["c64", "c16"]);
        assert!(community_system_new(&conn), "C16-Daten noch nie geladen");
        db::set_setting(&conn, &community_created_key("c16"), "0").unwrap();
        assert!(!community_system_new(&conn));
        // Von Hand abgewählt: bleibt abgewählt.
        save_community_systems(&conn, &["c64".into()]).unwrap();
        assert_eq!(community_systems(&conn), ["c64"]);
    }
}
