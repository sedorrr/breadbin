//! Fernsteuerung von Geräten und dem von Breadbin gestarteten VICE: Bild, Eingaben, Text, Reset,
//! Pause, Spiel starten, Ausschalten. Genutzt von Plugins (Recht `device.control`) und dem
//! Fernbedienungs-Fenster.
//!
//! Was je Geräteart geht, sagt [`caps`]; alles andere meldet einen verständlichen Fehler.
//! - Ultimate 64 / C64 Ultimate: alles (Bild über den Videostrom, Eingaben über `machine:input`).
//!   1541 Ultimate II(+): kein Bild, keine Eingaben über die Matrix (nur Tastaturpuffer per DMA).
//! - BMC64: Bild (ab 5.6.1), Reset, Spiel beenden, starten.
//! - BMX: Bild, Spiel beenden, starten.
//! - TeensyROM: zurück ins Menü, starten.
//! - VICE: Bild, Tasten und Text nur über den Tastaturpuffer, Reset. Kein Joystick: Breadbin startet
//!   VICE mit dem normalen Joystick des Nutzers, der Monitor erreicht ihn nicht.

use crate::launch::{self, Device, Rest};
use crate::plugin::sdk::{Caps, InputEvent, TargetInfo};
use crate::{bmc64::Bmc64, bmx::Bmx, db, power, screenshot, tr, vicemon};
use anyhow::{Result, bail};
use rusqlite::Connection;
use std::time::{Duration, Instant};

/// Kennung des von Breadbin gestarteten VICE.
pub const VICE: &str = "vice";

pub enum Target {
    Device(Box<Device>),
    Vice,
}

impl Target {
    pub fn id(&self) -> String {
        match self {
            Target::Device(d) => format!("device:{}", d.id),
            Target::Vice => VICE.into(),
        }
    }
}

/// Ziel aus seiner Kennung (`device:<n>` oder `vice`).
pub fn target(conn: &Connection, id: &str) -> Result<Target> {
    if id == VICE {
        return Ok(Target::Vice);
    }
    let n: i64 = id
        .strip_prefix("device:")
        .and_then(|n| n.parse().ok())
        .ok_or_else(|| anyhow::anyhow!(tr!("Unbekanntes Ziel {id}", "Unknown target {id}")))?;
    Ok(Target::Device(Box::new(launch::get_device(conn, n)?)))
}

pub fn caps(t: &Target) -> Caps {
    match t {
        Target::Vice => Caps {
            screen: true,
            keyboard: true,
            text: true,
            reset: true,
            stop: true,
            ..Caps::default()
        },
        Target::Device(d) if d.is_bmc64() => Caps {
            screen: true,
            reset: true,
            stop: true,
            launch: true,
            ..Caps::default()
        },
        Target::Device(d) if d.is_bmx() => Caps {
            screen: true,
            stop: true,
            launch: true,
            ..Caps::default()
        },
        Target::Device(d) if d.is_teensyrom() => Caps {
            stop: true,
            launch: true,
            ..Caps::default()
        },
        Target::Device(d) => {
            let cart = launch::is_cartridge_ultimate(&d.product);
            Caps {
                screen: !cart,
                joystick: !cart,
                keyboard: !cart,
                text: true,
                reset: true,
                stop: true,
                pause: true,
                launch: true,
                power_off: power::can_power_off(&d.product),
            }
        }
    }
}

/// Alle Geräte, dazu VICE, wenn Breadbin eines gestartet hat.
pub fn targets(conn: &Connection) -> Result<Vec<TargetInfo>> {
    let mut out: Vec<TargetInfo> = launch::list_devices(conn)?
        .into_iter()
        .map(|d| {
            let t = Target::Device(Box::new(d));
            let Target::Device(d) = &t else {
                unreachable!()
            };
            TargetInfo {
                id: t.id(),
                name: d.name.clone(),
                kind: crate::remote::kind_of(&d.kind).to_string(),
                caps: caps(&t),
            }
        })
        .collect();
    if vicemon::has_session() {
        out.push(TargetInfo {
            id: VICE.into(),
            name: "VICE".into(),
            kind: VICE.into(),
            caps: caps(&Target::Vice),
        });
    }
    Ok(out)
}

fn not_supported(t: &Target, what: &str) -> anyhow::Error {
    let name = match t {
        Target::Device(d) => d.name.clone(),
        Target::Vice => "VICE".into(),
    };
    anyhow::anyhow!(tr!(
        "{name} kann das nicht: {what}",
        "{name} cannot do this: {what}"
    ))
}

/// Bildschirmfoto als PNG. Beim Ultimate bleibt der Videostrom dafür einige Sekunden an
/// ([`screenshot::live_frame`]), damit schnell hintereinander abgefragte Bilder flüssig kommen.
pub fn screen(t: &Target, password: &str, crop: bool) -> Result<Vec<u8>> {
    if !caps(t).screen {
        return Err(not_supported(t, &tr!("Bildschirmfoto", "screenshot")));
    }
    match t {
        Target::Vice => vicemon::screenshot_png(crop),
        Target::Device(d) if d.is_bmc64() => Bmc64::new(&d.host, password).screenshot_png(crop),
        Target::Device(d) if d.is_bmx() => Bmx::new(&d.host, password).screenshot_png(crop),
        Target::Device(d) => {
            let f = screenshot::live_frame(
                &d.host,
                password,
                Duration::from_secs(6),
                Duration::from_millis(300),
            )?;
            // Livebild in Standardfarben: Die Palette zu lesen hielte das Spiel bei jedem Bild kurz an.
            screenshot::to_png(&f, crop, &screenshot::PALETTE)
        }
    }
}

/// Videostrom eines Ultimate sofort beenden (Fenster geschlossen).
pub fn screen_done(t: &Target) {
    if let Target::Device(d) = t
        && !d.is_bmc64()
        && !d.is_bmx()
        && !d.is_teensyrom()
    {
        screenshot::live_stop(&d.host);
    }
}

/// Eingaben schicken. Ultimate: direkt; VICE: Tastendrücke über den Tastaturpuffer (Loslassen wird
/// übergangen, Joystick geht nicht).
pub fn input(t: &Target, password: &str, events: &[InputEvent]) -> Result<()> {
    for e in events {
        e.check().map_err(|m| anyhow::anyhow!(m))?;
    }
    match t {
        Target::Vice => {
            let mut bytes = Vec::new();
            for e in events {
                match e {
                    InputEvent::Keyboard { transition, inputs } if transition != "release" => {
                        match key_petscii(inputs) {
                            Some(b) => bytes.push(b),
                            None => bail!(tr!(
                                "Diese Taste kann VICE über den Monitor nicht bekommen: {}",
                                "VICE cannot receive this key through the monitor: {}",
                                inputs.join("+")
                            )),
                        }
                    }
                    InputEvent::Keyboard { .. } | InputEvent::ReleaseAll => {}
                    InputEvent::Joystick { .. } => {
                        return Err(not_supported(t, "Joystick"));
                    }
                }
            }
            if bytes.is_empty() {
                return Ok(());
            }
            vicemon::keybuf(&bytes)
        }
        Target::Device(_) if !caps(t).keyboard => Err(not_supported(
            t,
            &tr!("Tasten und Joystick", "keys and joystick"),
        )),
        Target::Device(d) => {
            let v = serde_json::to_value(events)?;
            Rest::new(&d.host, password).input(&v)
        }
    }
}

/// Text in den Tastaturpuffer tippen; `\n` = RETURN. Buchstaben kommen ungeshiftet an (wie getippt).
pub fn text(t: &Target, password: &str, text: &str) -> Result<()> {
    let bytes = text_petscii(text);
    if bytes.is_empty() {
        return Ok(());
    }
    match t {
        Target::Vice => vicemon::keybuf(&bytes),
        Target::Device(_) if !caps(t).text => {
            Err(not_supported(t, &tr!("Text tippen", "typing text")))
        }
        Target::Device(d) => {
            let rest = Rest::new(&d.host, password);
            // KERNAL-Puffer: $0277, 10 Zeichen; $C6 = Anzahl. Vor jedem Stück warten, bis er leer ist.
            for chunk in bytes.chunks(10) {
                wait_keybuf_empty(&rest)?;
                rest.writemem(0x0277, chunk)?;
                rest.writemem(0x00C6, &[chunk.len() as u8])?;
            }
            Ok(())
        }
    }
}

fn wait_keybuf_empty(rest: &Rest) -> Result<()> {
    let start = Instant::now();
    loop {
        let n = rest.readmem(0x00C6, 1)?.first().copied().unwrap_or(0);
        if n == 0 {
            return Ok(());
        }
        if start.elapsed() > Duration::from_secs(3) {
            bail!(tr!(
                "Das laufende Programm liest den Tastaturpuffer nicht.",
                "The running program does not read the keyboard buffer."
            ));
        }
        std::thread::sleep(Duration::from_millis(100));
    }
}

pub fn reset(t: &Target, password: &str) -> Result<()> {
    match t {
        Target::Vice => vicemon::reset(),
        Target::Device(d) if d.is_bmc64() => Bmc64::new(&d.host, password).reset(),
        Target::Device(d) if d.is_bmx() || d.is_teensyrom() => Err(not_supported(t, "Reset")),
        Target::Device(d) => Rest::new(&d.host, password).reset(),
    }
}

/// Laufendes Spiel beenden (wie „Spiel beenden“).
pub fn stop(t: &Target, password: &str) -> Result<()> {
    match t {
        Target::Vice => vicemon::reset(),
        Target::Device(d) => launch::stop_game(d, password),
    }
}

pub fn pause(t: &Target, password: &str, on: bool) -> Result<()> {
    match t {
        Target::Device(d) if caps(t).pause => Rest::new(&d.host, password).pause(on),
        _ => Err(not_supported(t, &tr!("Pause", "pause"))),
    }
}

/// Inhalt aus der Bibliothek auf dem Gerät starten. Gibt Breadbins Meldung zurück.
pub fn launch(
    conn: &Connection,
    t: &Target,
    sha1: &str,
    password_for: &dyn Fn(&str) -> String,
) -> Result<String> {
    match t {
        Target::Device(d) => {
            let r = launch::launch(conn, sha1, d, &password_for(&d.host), password_for, false)?;
            let _ = db::record_launch(conn, sha1, &d.name);
            Ok(r.message)
        }
        Target::Vice => Err(not_supported(
            t,
            &tr!(
                "Spiel starten (dafür „Im Emulator starten“ nehmen)",
                "starting a game (use “Run in emulator” instead)"
            ),
        )),
    }
}

pub fn power_off(t: &Target, password: &str) -> Result<()> {
    match t {
        Target::Device(d) if caps(t).power_off => power::power_off(&d.host, password).map(|_| ()),
        _ => Err(not_supported(t, &tr!("Ausschalten", "power off"))),
    }
}

/// Text → PETSCII für den Tastaturpuffer. Groß- und Kleinbuchstaben werden zu ungeshifteten
/// Buchstaben (so sieht man sie nach dem Einschalten), Zeilenende zu RETURN; Unbekanntes fällt weg.
pub fn text_petscii(text: &str) -> Vec<u8> {
    let mut out = Vec::new();
    let mut chars = text.chars().peekable();
    while let Some(c) = chars.next() {
        let b = match c {
            '\r' => {
                if chars.peek() == Some(&'\n') {
                    chars.next();
                }
                0x0D
            }
            '\n' => 0x0D,
            'a'..='z' => c as u8 - 0x20,
            'A'..='Z' | ' '..='@' | '[' | ']' => c as u8,
            '£' => 0x5C,
            '^' | '↑' => 0x5E,
            '_' | '←' => 0x5F,
            _ => continue,
        };
        out.push(b);
    }
    out
}

/// Taste (mit Umschalttaste) → PETSCII, für Ziele ohne echte Tastaturmatrix (VICE-Monitor).
pub fn key_petscii(keys: &[String]) -> Option<u8> {
    let shift = keys.iter().any(|k| k == "left_shift" || k == "right_shift");
    let rest: Vec<&str> = keys
        .iter()
        .map(String::as_str)
        .filter(|k| *k != "left_shift" && *k != "right_shift")
        .collect();
    let [key] = rest.as_slice() else {
        return None;
    };
    let plain: u8 = match *key {
        "return" => 0x0D,
        "space" => 0x20,
        "inst_del" => return Some(if shift { 0x94 } else { 0x14 }),
        "clr_home" => return Some(if shift { 0x93 } else { 0x13 }),
        "cursor_up_down" => return Some(if shift { 0x91 } else { 0x11 }),
        "cursor_left_right" => return Some(if shift { 0x9D } else { 0x1D }),
        "f1" => return Some(if shift { 0x89 } else { 0x85 }),
        "f3" => return Some(if shift { 0x8A } else { 0x86 }),
        "f5" => return Some(if shift { 0x8B } else { 0x87 }),
        "f7" => return Some(if shift { 0x8C } else { 0x88 }),
        "run_stop" => 0x03,
        "plus" => b'+',
        "minus" => b'-',
        "period" => b'.',
        "comma" => b',',
        "colon" => b':',
        "semicolon" => b';',
        "at" => b'@',
        "star" => b'*',
        "slash" => b'/',
        "equals" => b'=',
        "pound" => 0x5C,
        "arrow_up" => 0x5E,
        "arrow_left" => 0x5F,
        k if k.len() == 1 && k.as_bytes()[0].is_ascii_lowercase() => {
            let b = k.as_bytes()[0] - 0x20;
            return Some(if shift { b + 0x80 } else { b });
        }
        k if k.len() == 1 && k.as_bytes()[0].is_ascii_digit() => {
            let d = k.as_bytes()[0];
            if !shift {
                return Some(d);
            }
            if d == b'0' {
                return None;
            }
            return b"!\"#$%&'()".get((d - b'1') as usize).copied();
        }
        _ => return None,
    };
    if shift {
        return match plain {
            b',' => Some(b'<'),
            b'.' => Some(b'>'),
            b'/' => Some(b'?'),
            b':' => Some(b'['),
            b';' => Some(b']'),
            0x0D => Some(0x8D),
            0x20 => Some(0xA0),
            _ => None,
        };
    }
    Some(plain)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn k(keys: &[&str]) -> Option<u8> {
        key_petscii(&keys.iter().map(|s| s.to_string()).collect::<Vec<_>>())
    }

    #[test]
    fn text_und_tasten() {
        assert_eq!(text_petscii("load\"*\",8,1\n"), b"LOAD\"*\",8,1\r");
        assert_eq!(text_petscii("Ab\r\nä"), b"AB\r");
        assert_eq!(k(&["a"]), Some(0x41));
        assert_eq!(k(&["left_shift", "a"]), Some(0xC1));
        assert_eq!(k(&["f1"]), Some(0x85));
        assert_eq!(k(&["right_shift", "f7"]), Some(0x8C));
        assert_eq!(k(&["left_shift", "1"]), Some(b'!'));
        assert_eq!(k(&["left_shift", "0"]), None);
        assert_eq!(k(&["ctrl", "a"]), None);
        assert_eq!(k(&["commodore"]), None);
    }

    #[test]
    fn ziele_und_faehigkeiten() {
        let conn = db::open_in_memory().unwrap();
        let mut d = Device {
            id: 0,
            name: "Elite".into(),
            host: "192.0.2.1".into(),
            product: "Ultimate 64 Elite".into(),
            upload_dir: "USB0/Breadbin".into(),
            wifi_mac: String::new(),
            kind: "ultimate".into(),
            unique_id: String::new(),
            mac: String::new(),
        };
        let id = launch::save_device(&conn, &d).unwrap();
        d.product = "Ultimate II+".into();
        d.name = "Modul".into();
        d.host = "192.0.2.2".into();
        launch::save_device(&conn, &d).unwrap();
        let list = targets(&conn).unwrap();
        assert_eq!(list.len(), 2);
        assert_eq!(list[0].id, format!("device:{id}"));
        assert!(list[0].caps.joystick && list[0].caps.screen && list[0].caps.power_off);
        assert!(!list[1].caps.joystick && !list[1].caps.screen && list[1].caps.text);
        assert!(target(&conn, "vice").is_ok());
        assert!(target(&conn, "device:x").is_err());
        assert!(target(&conn, "quatsch").is_err());
        // VICE: Joystick abgelehnt, ehe etwas gesendet wird.
        let e = input(
            &Target::Vice,
            "",
            &[InputEvent::Joystick {
                port: 2,
                transition: "press".into(),
                inputs: vec!["fire".into()],
            }],
        )
        .unwrap_err();
        assert!(e.to_string().contains("Joystick"));
    }
}
