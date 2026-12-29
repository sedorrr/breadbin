//! Sicherung der ganzen Bibliothek: Datenbank (Quellen, Geräte, eigene Angaben, Listen, Notizen,
//! Einstellungen), die SID-Musik (eigene Datei, samt Favoriten) und alle Bilder als eine ZIP-Datei – zum
//! Zurückspielen nach einem Rechnerwechsel. Ältere Fassungen von Breadbin überlesen die SID-Datei.
//! Passwörter liegen im Schlüsselbund und gehören nicht dazu.

use crate::tr;
use anyhow::{Context, Result, ensure};
use rusqlite::Connection;
use serde::{Deserialize, Serialize};
use std::io::{Read, Write};
use std::path::{Path, PathBuf};

pub const FORMAT: &str = "breadbin-backup";
pub const VERSION: u32 = 1;
const MANIFEST: &str = "breadbin-backup.json";
const DB_NAME: &str = "spiele.sqlite";
const SID_NAME: &str = "spiele.sids.sqlite";
const MAX_DB: u64 = 4 * 1024 * 1024 * 1024;
const MAX_IMAGE: u64 = 16 * 1024 * 1024;

#[derive(Debug, Serialize, Deserialize)]
pub struct Manifest {
    pub format: String,
    pub version: u32,
    pub created: i64,
    pub app: String,
    pub images: usize,
}

#[derive(Debug, Default, Serialize)]
pub struct BackupInfo {
    pub images: usize,
    pub bytes: u64,
}

fn now() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_secs() as i64)
}

/// Bibliothek sichern. Die Datenbank wird mit `VACUUM INTO` kopiert, also auch bei laufender App
/// in einem stimmigen Zustand.
pub fn backup(conn: &Connection, media_dir: &Path, out: &Path, app: &str) -> Result<BackupInfo> {
    // Eindeutiger Name je Aufruf, damit sich zwei Sicherungen nicht in die Quere kommen.
    static NR: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
    let tmp = std::env::temp_dir().join(format!(
        "breadbin-sicherung-{}-{}.sqlite",
        std::process::id(),
        NR.fetch_add(1, std::sync::atomic::Ordering::Relaxed)
    ));
    let tmp_sid = crate::sid::db_path_for(&tmp);
    let clean = || {
        let _ = std::fs::remove_file(&tmp);
        let _ = std::fs::remove_file(&tmp_sid);
    };
    clean();
    let result = (|| -> Result<BackupInfo> {
        conn.execute("VACUUM INTO ?", [tmp.to_string_lossy()])?;
        conn.execute("VACUUM sid INTO ?", [tmp_sid.to_string_lossy()])?;
        let mut images: Vec<std::path::PathBuf> = match std::fs::read_dir(media_dir) {
            Ok(rd) => rd
                .filter_map(|e| e.ok())
                .map(|e| e.path())
                .filter(|p| p.is_file())
                .collect(),
            Err(_) => Vec::new(),
        };
        images.sort();
        let part = out.with_extension("part");
        let mut zip = zip::ZipWriter::new(std::fs::File::create(&part)?);
        let opts = zip::write::SimpleFileOptions::default()
            .compression_method(zip::CompressionMethod::Deflated);
        let stored = zip::write::SimpleFileOptions::default()
            .compression_method(zip::CompressionMethod::Stored);
        let manifest = Manifest {
            format: FORMAT.into(),
            version: VERSION,
            created: now(),
            app: app.into(),
            images: images.len(),
        };
        zip.start_file(MANIFEST, opts)?;
        zip.write_all(&serde_json::to_vec_pretty(&manifest)?)?;
        zip.start_file(DB_NAME, opts)?;
        std::io::copy(&mut std::fs::File::open(&tmp)?, &mut zip)?;
        zip.start_file(SID_NAME, opts)?;
        std::io::copy(&mut std::fs::File::open(&tmp_sid)?, &mut zip)?;
        for p in &images {
            let name = p
                .file_name()
                .and_then(|n| n.to_str())
                .context("Dateiname")?;
            // Bilder sind schon gepackt (PNG, JPG): nicht noch einmal komprimieren.
            zip.start_file(format!("media/{name}"), stored)?;
            std::io::copy(&mut std::fs::File::open(p)?, &mut zip)?;
        }
        zip.finish()?;
        std::fs::rename(&part, out)?;
        Ok(BackupInfo {
            images: images.len(),
            bytes: std::fs::metadata(out)?.len(),
        })
    })();
    clean();
    result
}

/// Prüft eine Sicherung und packt die Datenbank nach `db_out` aus (noch nicht an ihren Platz), die SID-Datei
/// daneben (`sid::db_path_for`). Sicherungen vor 0.9.10 haben keine; dann liegt dort auch keine.
pub fn unpack_db(path: &Path, db_out: &Path) -> Result<Manifest> {
    let mut zip = zip::ZipArchive::new(std::fs::File::open(path)?)
        .context(tr!("keine gültige Sicherung", "not a valid backup"))?;
    let manifest: Manifest = {
        let mut f = zip
            .by_name(MANIFEST)
            .context(tr!("keine Breadbin-Sicherung", "not a Breadbin backup"))?;
        let mut data = Vec::new();
        (&mut f).take(64 * 1024).read_to_end(&mut data)?;
        serde_json::from_slice(&data)
            .context(tr!("keine Breadbin-Sicherung", "not a Breadbin backup"))?
    };
    ensure!(
        manifest.format == FORMAT,
        tr!("keine Breadbin-Sicherung", "not a Breadbin backup")
    );
    ensure!(
        manifest.version <= VERSION,
        tr!(
            "Die Sicherung stammt aus einer neueren Fassung von Breadbin.",
            "The backup comes from a newer version of Breadbin."
        )
    );
    let mut f = zip
        .by_name(DB_NAME)
        .context(tr!("Sicherung ohne Datenbank", "backup without database"))?;
    let mut out = std::fs::File::create(db_out)?;
    std::io::copy(&mut (&mut f).take(MAX_DB), &mut out)?;
    drop(out);
    drop(f);
    // Lässt sie sich öffnen und hat sie die Tabellen?
    let conn = Connection::open(db_out)?;
    let n: i64 = conn
        .query_row("SELECT COUNT(*) FROM sqlite_master WHERE type = 'table' AND name IN ('sources', 'files', 'contents')", [], |r| r.get(0))
        .context(tr!("Datenbank in der Sicherung ist beschädigt", "database in the backup is damaged"))?;
    ensure!(
        n == 3,
        tr!(
            "Datenbank in der Sicherung ist unvollständig",
            "database in the backup is incomplete"
        )
    );
    ensure!(
        crate::db::schema_version(&conn)? <= crate::db::SCHEMA_VERSION,
        tr!(
            "Die Sicherung stammt aus einer neueren Fassung von Breadbin.",
            "The backup comes from a newer version of Breadbin."
        )
    );
    drop(conn);
    let sid_out = crate::sid::db_path_for(db_out);
    let _ = std::fs::remove_file(&sid_out);
    if zip.index_for_name(SID_NAME).is_some() {
        let mut f = zip.by_name(SID_NAME)?;
        let mut out = std::fs::File::create(&sid_out)?;
        std::io::copy(&mut (&mut f).take(MAX_DB), &mut out)?;
        drop(out);
        let n: i64 = Connection::open(&sid_out)?
            .query_row(
                "SELECT COUNT(*) FROM sqlite_master WHERE type = 'table'
                 AND name IN ('sids', 'sid_files', 'sid_favorites')",
                [],
                |r| r.get(0),
            )
            .context(tr!(
                "SID-Datei in der Sicherung ist beschädigt",
                "SID file in the backup is damaged"
            ))?;
        ensure!(
            n == 3,
            tr!(
                "SID-Datei in der Sicherung ist unvollständig",
                "SID file in the backup is incomplete"
            )
        );
    }
    Ok(manifest)
}

/// Datei mit angehängter Endung (`x.sqlite` → `x.sqlite-wal`).
fn with_suffix(p: &Path, suffix: &str) -> PathBuf {
    let mut s = p.as_os_str().to_os_string();
    s.push(suffix);
    s.into()
}

/// Entfernt eine Datenbankdatei samt Begleitdateien (WAL).
pub fn remove_db(p: &Path) {
    for suffix in ["", "-wal", "-shm"] {
        let _ = std::fs::remove_file(with_suffix(p, suffix));
    }
}

/// Verschiebt eine Datenbankdatei samt noch nicht übernommener Änderungen (WAL). Das Ziel wird ersetzt.
fn move_db(from: &Path, to: &Path) -> Result<()> {
    remove_db(to);
    if from.exists() {
        std::fs::rename(from, to)?;
        let wal = with_suffix(from, "-wal");
        if wal.exists() {
            std::fs::rename(wal, with_suffix(to, "-wal"))?;
        }
    }
    let _ = std::fs::remove_file(with_suffix(from, "-shm"));
    Ok(())
}

/// Tauscht die Bibliothek gegen die mit [`unpack_db`] ausgepackte aus und öffnet sie. Spiele- und SID-Datei
/// gehören zusammen (die SID-Datei verweist auf die Nummern der Quellen) und werden gemeinsam getauscht; die
/// bisherigen bleiben als `….vor-wiederherstellung.sqlite` und `….vor-wiederherstellung.sids.sqlite` liegen.
/// Bei einem Fehler liegt wieder alles wie vorher. Alle Verbindungen zur Bibliothek müssen geschlossen sein.
///
/// Fehlt die SID-Datei in der Sicherung (vor 0.9.10), bleiben SID-Favoriten, Songlängen und STIL erhalten; die
/// eingelesenen SIDs fallen weg, weil ihre Quellen-Nummern nicht zur alten Datenbank passen müssen.
///
/// Mit `keep_devices` bleibt die Geräteliste der bisherigen Bibliothek statt der aus der Sicherung.
pub fn swap_in(db_path: &Path, staged: &Path, keep_devices: bool) -> Result<Connection> {
    let keep = db_path.with_extension("vor-wiederherstellung.sqlite");
    let sid = crate::sid::db_path_for;
    let had_sid = sid(db_path).exists();
    // Kopien eines früheren Zurückspielens zuerst weg: Was danach dort liegt, ist der jetzige Stand.
    remove_db(&keep);
    remove_db(&sid(&keep));
    let result = (|| -> Result<Connection> {
        move_db(db_path, &keep)?;
        move_db(&sid(db_path), &sid(&keep))?;
        std::fs::rename(staged, db_path)?;
        let has_sids = sid(staged).exists();
        if has_sids {
            std::fs::rename(sid(staged), sid(db_path))?;
        } else if sid(&keep).exists() {
            // Über SQLite kopieren, damit auch Änderungen im WAL mitkommen.
            Connection::open(sid(&keep))?
                .execute("VACUUM INTO ?", [sid(db_path).to_string_lossy()])?;
        }
        let conn = crate::db::open(db_path)?;
        if !has_sids {
            conn.execute_batch("DELETE FROM sid.sid_files; DELETE FROM sid.sids;")?;
        }
        if keep_devices {
            let mine = crate::launch::list_devices(&Connection::open(&keep)?)?;
            crate::launch::keep_devices(&conn, &mine)?;
        }
        Ok(conn)
    })();
    if result.is_err() {
        if !had_sid {
            remove_db(&sid(db_path));
        }
        // Nur zurückholen, was schon beiseitegelegt war.
        for (old, live) in [
            (keep.clone(), db_path.to_path_buf()),
            (sid(&keep), sid(db_path)),
        ] {
            if old.exists() {
                let _ = move_db(&old, &live);
            }
        }
        remove_db(staged);
        remove_db(&sid(staged));
    }
    result
}

/// Bilder aus der Sicherung in den Bilderordner (vorhandene gleichen Namens werden ersetzt).
pub fn restore_media(path: &Path, media_dir: &Path) -> Result<usize> {
    let mut zip = zip::ZipArchive::new(std::fs::File::open(path)?)?;
    std::fs::create_dir_all(media_dir)?;
    let mut n = 0;
    for i in 0..zip.len() {
        let mut f = zip.by_index(i)?;
        let full = f.name()?.to_string();
        let Some(name) = full.strip_prefix("media/").map(str::to_string) else {
            continue;
        };
        // Nur einfache Dateinamen – nichts außerhalb des Bilderordners.
        if name.is_empty() || name.contains(['/', '\\']) || name.starts_with('.') {
            continue;
        }
        let mut data = Vec::new();
        (&mut f).take(MAX_IMAGE + 1).read_to_end(&mut data)?;
        if data.len() as u64 > MAX_IMAGE {
            continue;
        }
        std::fs::write(media_dir.join(&name), &data)?;
        n += 1;
    }
    Ok(n)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sichern_und_zurueckspielen() {
        let dir = std::env::temp_dir().join(format!("breadbin-backup-test-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let media = dir.join("media");
        std::fs::create_dir_all(&media).unwrap();
        std::fs::write(media.join("own_1.png"), b"bild").unwrap();
        let db_path = dir.join("spiele.sqlite");
        let conn = crate::db::open(&db_path).unwrap();
        crate::db::create_list(&conn, "Partyspiele").unwrap();
        let out = dir.join("sicherung.zip");
        let info = backup(&conn, &media, &out, "test").unwrap();
        assert_eq!(info.images, 1);

        let restored = dir.join("neu.sqlite");
        let m = unpack_db(&out, &restored).unwrap();
        assert_eq!((m.format.as_str(), m.images), (FORMAT, 1));
        let conn2 = crate::db::open(&restored).unwrap();
        assert_eq!(crate::db::lists(&conn2).unwrap()[0].name, "Partyspiele");
        let media2 = dir.join("media2");
        assert_eq!(restore_media(&out, &media2).unwrap(), 1);
        assert_eq!(std::fs::read(media2.join("own_1.png")).unwrap(), b"bild");

        // Fremde ZIP-Datei wird abgelehnt.
        let fremd = dir.join("fremd.zip");
        let mut z = zip::ZipWriter::new(std::fs::File::create(&fremd).unwrap());
        z.start_file("x.txt", zip::write::SimpleFileOptions::default())
            .unwrap();
        z.write_all(b"x").unwrap();
        z.finish().unwrap();
        assert!(unpack_db(&fremd, &dir.join("x.sqlite")).is_err());
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Bibliothek mit einer SID-Quelle, einem eingelesenen Stück und Favorit.
    fn mit_sid(db_path: &Path, title: &str) -> Connection {
        let conn = crate::db::open(db_path).unwrap();
        conn.execute_batch(&format!(
            "INSERT INTO sid.sids VALUES('{title}','s',1,'PSID',2,'{title}','a','r',NULL,1,1,'',1,'');
             INSERT INTO sid.sid_files VALUES(1,'{title}.sid',1,1,'{title}',1);
             INSERT INTO sid.sid_lengths VALUES('{title}','60',NULL);"
        ))
        .unwrap();
        crate::sid::set_favorite(&conn, title, true).unwrap();
        conn
    }

    fn eine(conn: &Connection, sql: &str) -> String {
        conn.query_row(sql, [], |r| r.get(0)).unwrap()
    }

    #[test]
    fn sid_datei_gehoert_dazu() {
        let dir = tempfile::tempdir().unwrap();
        let d = dir.path();
        let alt = mit_sid(&d.join("alt.sqlite"), "gesichert");
        let zip = d.join("sicherung.zip");
        backup(&alt, &d.join("media"), &zip, "test").unwrap();

        // Auf einem anderen Rechner mit eigener Bibliothek zurückspielen.
        let live = d.join("spiele.sqlite");
        drop(mit_sid(&live, "bisher"));
        let staged = live.with_extension("wiederherstellung.sqlite");
        unpack_db(&zip, &staged).unwrap();
        let conn = swap_in(&live, &staged, false).unwrap();
        assert_eq!(
            eine(&conn, "SELECT group_concat(title) FROM sid.sids"),
            "gesichert"
        );
        assert_eq!(
            eine(&conn, "SELECT group_concat(md5) FROM sid.sid_favorites"),
            "gesichert"
        );
        assert!(!staged.exists() && !crate::sid::db_path_for(&staged).exists());
        // Die bisherige Bibliothek liegt vollständig daneben.
        let vorher = crate::db::open(&live.with_extension("vor-wiederherstellung.sqlite")).unwrap();
        assert_eq!(
            eine(&vorher, "SELECT group_concat(title) FROM sid.sids"),
            "bisher"
        );
    }

    #[test]
    fn sicherung_ohne_sid_datei() {
        // Wie von 0.9.9: ausgepackt liegt nur die Spieledatenbank da.
        let dir = tempfile::tempdir().unwrap();
        let live = dir.path().join("spiele.sqlite");
        drop(mit_sid(&live, "bisher"));
        let staged = live.with_extension("wiederherstellung.sqlite");
        drop(crate::db::open(&staged).unwrap());
        remove_db(&crate::sid::db_path_for(&staged));
        let conn = swap_in(&live, &staged, false).unwrap();
        assert_eq!(
            eine(&conn, "SELECT CAST(COUNT(*) AS TEXT) FROM sid.sids"),
            "0"
        );
        assert_eq!(
            eine(&conn, "SELECT CAST(COUNT(*) AS TEXT) FROM sid.sid_files"),
            "0"
        );
        assert_eq!(eine(&conn, "SELECT md5 FROM sid.sid_favorites"), "bisher");
        assert_eq!(eine(&conn, "SELECT md5 FROM sid.sid_lengths"), "bisher");
    }

    #[test]
    fn fehler_beim_tausch_laesst_alles_wie_es_war() {
        let dir = tempfile::tempdir().unwrap();
        let live = dir.path().join("spiele.sqlite");
        let conn = mit_sid(&live, "bisher");
        crate::db::create_list(&conn, "Partyspiele").unwrap();
        drop(conn);
        // Rest eines früheren Zurückspielens: darf nicht als bisheriger Stand zurückkommen.
        drop(mit_sid(
            &live.with_extension("vor-wiederherstellung.sqlite"),
            "uralt",
        ));
        // Ausgepackte Datei fehlt …
        let staged = live.with_extension("wiederherstellung.sqlite");
        assert!(swap_in(&live, &staged, false).is_err());
        // … oder ist keine Datenbank.
        std::fs::write(&staged, vec![b'x'; 8192]).unwrap();
        assert!(swap_in(&live, &staged, false).is_err());
        let conn = crate::db::open(&live).unwrap();
        assert_eq!(crate::db::lists(&conn).unwrap()[0].name, "Partyspiele");
        assert_eq!(eine(&conn, "SELECT title FROM sid.sids"), "bisher");
        assert_eq!(eine(&conn, "SELECT md5 FROM sid.sid_favorites"), "bisher");
    }

    /// Gerät mit fester Nummer eintragen.
    fn geraet(conn: &Connection, id: i64, name: &str, host: &str, unique_id: &str) {
        conn.execute(
            "INSERT INTO devices(id, name, host, product, upload_dir, wifi_mac, unique_id)
             VALUES(?, ?, ?, 'U64', '/USB0/Breadbin', 'AA', ?)",
            rusqlite::params![id, name, host, unique_id],
        )
        .unwrap();
    }

    /// Sicherung mit drei Geräten (1 und 2 auch hier, 3 nur dort) samt Quelle, Auftrag und Journal; hier dazu ein
    /// eigenes Gerät, dessen Nummer in der Sicherung einem anderen gehört.
    fn mit_geraeten(d: &Path, keep_devices: bool) -> Connection {
        let live = d.join("spiele.sqlite");
        let hier = crate::db::open(&live).unwrap();
        geraet(&hier, 1, "Nur hier", "192.0.2.9", "");
        geraet(&hier, 5, "Elite hier", "192.0.2.77", "KENNUNG");
        geraet(&hier, 6, "Pi hier", "192.0.2.2", "");
        drop(hier);
        let staged = live.with_extension("wiederherstellung.sqlite");
        let dort = crate::db::open(&staged).unwrap();
        geraet(&dort, 1, "Elite dort", "192.0.2.1", "KENNUNG");
        geraet(&dort, 2, "Pi dort", "192.0.2.2", "");
        geraet(&dort, 3, "Nur dort", "192.0.2.3", "");
        dort.execute_batch(
            "INSERT INTO sources(kind, label, location) VALUES('ultimate', 'Stick', 'ftp://192.0.2.1/USB0/Spiele');
             INSERT INTO plugin_jobs(plugin, action, device_id) VALUES('p', 'a', 1), ('p', 'b', 3), ('p', 'c', 8);",
        )
        .unwrap();
        drop(dort);
        swap_in(&live, &staged, keep_devices).unwrap()
    }

    const GERAETE: &str = "SELECT group_concat(id || ' ' || name || ' ' || host, ', ') FROM (SELECT * FROM devices ORDER BY id)";

    #[test]
    fn geraete_kommen_aus_der_sicherung() {
        let dir = tempfile::tempdir().unwrap();
        let conn = mit_geraeten(dir.path(), false);
        assert_eq!(
            eine(&conn, GERAETE),
            "1 Elite dort 192.0.2.1, 2 Pi dort 192.0.2.2, 3 Nur dort 192.0.2.3"
        );
    }

    #[test]
    fn geraete_dieses_rechners_behalten() {
        let dir = tempfile::tempdir().unwrap();
        let conn = mit_geraeten(dir.path(), true);
        // Bekannte Geräte tragen die Nummern der Sicherung, das eigene eine dort nie benutzte.
        assert_eq!(
            eine(&conn, GERAETE),
            "1 Elite hier 192.0.2.77, 2 Pi hier 192.0.2.2, 9 Nur hier 192.0.2.9"
        );
        assert_eq!(
            eine(
                &conn,
                "SELECT unique_id || wifi_mac FROM devices WHERE id = 1"
            ),
            "KENNUNGAA"
        );
        // Die Quelle auf dem umgezogenen Gerät folgt der Adresse.
        assert_eq!(
            eine(&conn, "SELECT location FROM sources"),
            "ftp://192.0.2.77/USB0/Spiele"
        );
    }

    #[test]
    fn geraete_mit_getauschten_adressen() {
        let dir = tempfile::tempdir().unwrap();
        let live = dir.path().join("spiele.sqlite");
        let hier = crate::db::open(&live).unwrap();
        geraet(&hier, 1, "A", "192.0.2.2", "KA");
        geraet(&hier, 2, "B", "192.0.2.1", "KB");
        drop(hier);
        let staged = live.with_extension("wiederherstellung.sqlite");
        let dort = crate::db::open(&staged).unwrap();
        geraet(&dort, 1, "A", "192.0.2.1", "KA");
        geraet(&dort, 2, "B", "192.0.2.2", "KB");
        drop(dort);
        let conn = swap_in(&live, &staged, true).unwrap();
        assert_eq!(eine(&conn, GERAETE), "1 A 192.0.2.2, 2 B 192.0.2.1");
    }
}
