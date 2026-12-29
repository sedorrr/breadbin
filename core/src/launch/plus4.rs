//! Start von C16/Plus4-Spielen auf einem BMC64 (siehe [`crate::bmc64::plus4`]).

use super::*;
use crate::bmc64::plus4::{Setup, is_plus4};

/// Startet dieses Gerät das Spiel als C16/Plus4-Spiel?
pub(super) fn handles(d: &db::Details, dev: &Device) -> bool {
    d.row.platform == "c16" && dev.is_bmc64()
}

/// Ein C64-Spiel liefe auf einem BMC64, der gerade ein Plus/4 ist, ins Leere.
pub(super) fn check_c64_game(st: &bmc64::Status) -> Result<()> {
    if !is_plus4(&st.machine) {
        return Ok(());
    }
    bail!(tr!(
        "BMC64 läuft gerade als Plus/4, dieses Spiel ist für den C64. Einlegen wechselt die Maschine nicht – bitte „Starten“ nehmen.",
        "BMC64 is currently running as a Plus/4, but this game is for the C64. Inserting does not switch the machine – please use “Launch”."
    ))
}

/// Ladeadresse des Programms, das der Autostart lädt (bei Disketten die erste Programmdatei).
fn load_address(format: &str, data: &[u8]) -> Option<u16> {
    let word = |d: &[u8]| Some(u16::from_le_bytes([*d.first()?, *d.get(1)?]));
    match format {
        "PRG" => word(data),
        "P00" => word(&p00_to_prg(data).ok()?),
        _ => crate::formats::first_program(format, data).map(|p| p.0),
    }
}

fn setup(format: &'static str, model: &str, data: &[u8]) -> Setup {
    Setup {
        ram: if model == "c16" { 16 } else { 64 },
        // Nur wer an den BASIC-Anfang lädt, darf ohne „,1“ laden; alles andere landete an der falschen Stelle.
        basic_load: (!matches!(format, "TAP" | "T64"))
            .then(|| load_address(format, data) == Some(db::platform("c16").load_address)),
        fast_load: fast_load(format, data),
        disk: format,
    }
}

/// Bis zu dieser Länge lädt das erste Programm einer Diskette mit dem echten Laufwerk (siehe [`Setup::fast_load`]).
const SHORT_PROGRAM: usize = 8 * 1024;

/// Kurze erste Programme sind meist Startlader mit eigenem Schnelllader; lange brauchen für das `RUN` das schnelle Laden.
fn fast_load(format: &str, data: &[u8]) -> Option<bool> {
    match format {
        "PRG" | "P00" => Some(true),
        "TAP" | "T64" => None,
        _ => Some(crate::formats::first_program(format, data).is_some_and(|p| p.1 > SHORT_PROGRAM)),
    }
}

pub(super) fn launch(
    d: &db::Details,
    sha1: &str,
    dev: &Device,
    password: &str,
    password_for: &dyn Fn(&str) -> String,
    insert_only: bool,
) -> Result<LaunchResult> {
    const FORMATS: [&str; 8] = ["PRG", "P00", "T64", "TAP", "D64", "D71", "D81", "G64"];
    if d.row.format == "CRT" {
        bail!(tr!(
            "C16/Plus4-Module startet Breadbin nur in VICE.",
            "Breadbin launches C16/Plus4 cartridges only in VICE."
        ));
    }
    let Some(format) = FORMATS.into_iter().find(|f| *f == d.row.format) else {
        bail!(tr!(
            "Format {} lässt sich nicht starten.",
            "Format {} cannot be launched.",
            d.row.format
        ));
    };
    let client = Bmc64::new(&dev.host, password);
    let st = client.status()?;
    if insert_only {
        if !matches!(format, "D64" | "D71" | "D81" | "G64") {
            bail!(tr!(
                "Nur Disk-Abbilder lassen sich einlegen.",
                "Only disk images can be inserted."
            ));
        }
        if !is_plus4(&st.machine) {
            bail!(tr!(
                "BMC64 läuft gerade als {}, diese Diskette ist für den Plus/4. Bitte zuerst das Spiel starten.",
                "BMC64 is currently running as {}, but this disk is for the Plus/4. Please launch the game first.",
                st.machine
            ));
        }
        if !st.can_attach() {
            bail!(tr!(
                "BMC64 {} kann keine Diskette ohne Neustart wechseln – das geht ab BMC64 5.5.4.",
                "BMC64 {} cannot swap disks without a restart – BMC64 5.5.4 or later can.",
                st.version
            ));
        }
    }

    let loc = pick_source(&d.locations).context(tr!(
        "Für diesen Eintrag ist kein Speicherort bekannt",
        "No storage location is known for this entry"
    ))?;
    let data = read_location(loc, password_for)?;
    // Liegt die Datei schon unverändert auf diesem Gerät?
    let on_device = d.locations.iter().find_map(|l| {
        let (host, root) = ftp::split_location(&l.source_location)?;
        (l.source_kind == "ultimate"
            && remote::location_kind(&l.source_location) == remote::BMC64
            && host.eq_ignore_ascii_case(dev.host.trim())
            && l.member.is_empty())
        .then(|| format!("{}/{}", root.trim_end_matches('/'), l.path))
    });
    let (device_path, copied) = match on_device {
        Some(p) => (p, false),
        None => {
            let upload_dir = format!("/{}", dev.upload_dir.trim().trim_matches('/'));
            let mut r = Remote::Bmc64(Bmc64::new(&dev.host, password));
            make_dirs(&mut r, &upload_dir).map_err(|e| {
                e.context(tr!(
                    "Startordner in den Geräte-Einstellungen prüfen",
                    "Check the launch folder in the device settings"
                ))
            })?;
            let name = device_file_name(&d.row.title, sha1, &format.to_ascii_lowercase());
            let path = format!("{upload_dir}/{name}");
            // Beim Einlegen eine schon hochgeladene Diskette nicht überschreiben: Darauf kann ein Spielstand liegen.
            let present = insert_only
                && client
                    .list(&upload_dir)
                    .is_ok_and(|l| l.iter().any(|e| !e.is_dir && e.name == name));
            if !present {
                client.upload(&path, &data)?;
            }
            (path, !present)
        }
    };
    let message = if insert_only {
        client.attach_disk(&device_path)?;
        tr!(
            "Diskette in Laufwerk 8 eingelegt (ohne Neustart): {device_path}",
            "Disk inserted into drive 8 (no restart): {device_path}"
        )
    } else if client.start_plus4(setup(format, &d.row.model, &data), &device_path)? {
        tr!(
            "Gestartet: {device_path}. BMC64 startet dafür als Plus/4 neu, das dauert eine halbe bis eine Minute.",
            "Started: {device_path}. BMC64 restarts as a Plus/4 for this, which takes half a minute to a minute."
        )
    } else {
        tr!("Gestartet: {device_path}", "Started: {device_path}")
    };
    Ok(LaunchResult {
        message,
        device_path,
        copied,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ladeart_und_speicher() {
        let basic = [0x01, 0x10, 0, 0];
        let s = setup("PRG", "", &basic);
        assert_eq!((s.ram, s.basic_load), (64, Some(true)));
        assert_eq!(setup("PRG", "c16", &basic).ram, 16);
        assert_eq!(setup("PRG", "", &[0, 0x20, 0]).basic_load, Some(false));
        assert_eq!(setup("PRG", "", &[]).basic_load, Some(false));
        assert_eq!(setup("TAP", "", &basic).basic_load, None);
        let disk = crate::formats::testdata::d64(b"SPIEL", &[(b"LADER", 0x82, 1)]);
        let s = setup("D64", "", &disk);
        assert_eq!((s.disk, s.fast_load), ("D64", Some(false)));
        let blocks = |n| crate::formats::testdata::d64(b"SPIEL", &[(b"SPIEL", 0x82, n)]);
        assert_eq!(fast_load("D64", &blocks(12)), Some(false));
        assert_eq!(fast_load("D64", &blocks(80)), Some(true));
        assert_eq!(setup("PRG", "", &basic).fast_load, Some(true));
        assert_eq!(setup("TAP", "", &basic).fast_load, None);
    }

    #[test]
    fn c64_spiel_nicht_auf_dem_plus4() {
        let st = |m: &str| bmc64::Status {
            machine: m.into(),
            ..Default::default()
        };
        assert!(check_c64_game(&st("C64")).is_ok());
        assert!(check_c64_game(&st("C128")).is_ok());
        assert!(check_c64_game(&st("Plus4")).is_err());
        assert!(check_c64_game(&st("Plus4Emu")).is_err());
    }
}
