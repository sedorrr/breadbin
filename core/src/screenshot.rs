//! Bildschirmfoto von einem Ultimate (Ultimate 64, C64 Ultimate) über seinen Videostrom.
//!
//! Der Ultimate schickt das VIC-Bild per UDP: 780 Byte je Paket, 12 Byte Kopf
//! (`<HHHHBBH`: Folge, Bildnummer, Zeile mit Bit 15 = letztes Paket, Breite, Zeilen je Paket,
//! Bits je Punkt, Kodierung) und 4 Zeilen à 384 Punkte mit 4 Bit (unteres Halbbyte zuerst).
//! Die Werte sind VIC-Farbnummern; die Farben selbst stehen nicht im Strom. Hat ein Spiel eine eigene
//! Palette gesetzt, liest [`device_palette`] sie vom Gerät. Der Ultimate streamt nur an ein Ziel: Ein Bildschirmfoto
//! nimmt anderen Empfängern den Strom weg.

use crate::launch::Rest;
use crate::tr;
use anyhow::{Result, bail};
use std::net::{IpAddr, UdpSocket};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

const WIDTH: usize = 384;
const HEADER: usize = 12;
const PACKET: usize = HEADER + WIDTH / 2 * 4;

/// 16 Farben (VIC-Farbnummer → RGB).
pub type Palette = [[u8; 3]; 16];

/// Pepto-Palette: Farben für alles, was keine eigene Palette setzt.
pub const PALETTE: Palette = [
    [0x00, 0x00, 0x00],
    [0xFF, 0xFF, 0xFF],
    [0x68, 0x37, 0x2B],
    [0x70, 0xA4, 0xB2],
    [0x6F, 0x3D, 0x86],
    [0x58, 0x8D, 0x43],
    [0x35, 0x28, 0x79],
    [0xB8, 0xC7, 0x6F],
    [0x6F, 0x4F, 0x25],
    [0x43, 0x39, 0x00],
    [0x9A, 0x67, 0x59],
    [0x44, 0x44, 0x44],
    [0x6C, 0x6C, 0x6C],
    [0x9A, 0xD2, 0x84],
    [0x6C, 0x5E, 0xB5],
    [0x95, 0x95, 0x95],
];

/// Werkseinstellung des Ultimate (Firmware 3.15, so meldet sie GET_PALETTE). Steht sie noch, hat das Spiel
/// keine eigene Palette – dann bleibt es bei [`PALETTE`], damit Bilder untereinander gleich aussehen.
const FACTORY: Palette = [
    [0x00, 0x00, 0x00],
    [0xF7, 0xF7, 0xF7],
    [0x8D, 0x2F, 0x34],
    [0x6A, 0xD4, 0xCD],
    [0x98, 0x35, 0xA4],
    [0x4C, 0xB4, 0x42],
    [0x2C, 0x29, 0xB1],
    [0xEF, 0xEF, 0x5D],
    [0x98, 0x4E, 0x20],
    [0x5B, 0x38, 0x00],
    [0xD1, 0x67, 0x6D],
    [0x4A, 0x4A, 0x4A],
    [0x7B, 0x7B, 0x7B],
    [0x9F, 0xEF, 0x93],
    [0x6D, 0x6A, 0xEF],
    [0xB2, 0xB2, 0xB2],
];

/// Ein Bild aus VIC-Farbnummern, 384 Punkte breit, 272 (PAL) oder 240 (NTSC) Zeilen hoch.
#[derive(Debug, Clone, PartialEq)]
pub struct Frame {
    pub height: usize,
    pub pixels: Vec<u8>,
}

/// Sammelt die Pakete eines Bildes; fertig, sobald ein Bild mit Endmarke lückenlos vorliegt.
#[derive(Default)]
pub struct Collector {
    frame: Option<u16>,
    rows: Vec<Option<[u8; WIDTH / 2]>>,
    last_line: Option<usize>,
}

impl Collector {
    /// Nimmt ein Paket auf; gibt das fertige Bild zurück, wenn es vollständig ist.
    pub fn push(&mut self, pkt: &[u8]) -> Option<Frame> {
        if pkt.len() != PACKET {
            return None;
        }
        let u16_at = |i: usize| u16::from_le_bytes([pkt[i], pkt[i + 1]]);
        let (frame, line_raw, width, lines, bits) = (
            u16_at(2),
            u16_at(4),
            u16_at(6) as usize,
            pkt[8] as usize,
            pkt[9],
        );
        if width != WIDTH || lines != 4 || bits != 4 {
            return None;
        }
        if self.frame != Some(frame) {
            *self = Collector {
                frame: Some(frame),
                ..Default::default()
            };
        }
        let line = (line_raw & 0x7FFF) as usize;
        if line + lines > 400 {
            return None;
        }
        if self.rows.len() < line + lines {
            self.rows.resize(line + lines, None);
        }
        for (i, row) in pkt[HEADER..]
            .as_chunks::<{ WIDTH / 2 }>()
            .0
            .iter()
            .enumerate()
        {
            self.rows[line + i] = Some(*row);
        }
        if line_raw & 0x8000 != 0 {
            self.last_line = Some(line + lines);
        }
        let height = self.last_line?;
        if self.rows.len() < height || self.rows[..height].iter().any(Option::is_none) {
            return None;
        }
        let mut pixels = Vec::with_capacity(WIDTH * height);
        for row in self.rows[..height].iter().flatten() {
            for b in row {
                pixels.push(b & 0x0F);
                pixels.push(b >> 4);
            }
        }
        Some(Frame { height, pixels })
    }
}

/// Absenderport der Bildpakete (am C64 Ultimate, FW 1.2.1, gemessen: bei jedem Strom derselbe).
const STREAM_PORT: u16 = 53248;

/// Empfangssocket für den Videostrom und seine Adresse, wie das Gerät sie braucht („ip:port“).
fn stream_socket(host: &str) -> Result<(UdpSocket, String)> {
    let sock = UdpSocket::bind("0.0.0.0:0")?;
    // Eigene Adresse in Richtung des Geräts (`connect` sendet nichts).
    let probe = UdpSocket::bind("0.0.0.0:0")?;
    probe.connect((host.trim(), 64))?;
    let IpAddr::V4(ip) = probe.local_addr()?.ip() else {
        bail!("keine IPv4-Adresse")
    };
    let target = format!("{ip}:{}", sock.local_addr()?.port());
    open_firewall(&sock, host);
    Ok((sock, target))
}

/// Ein Byte an den Absenderport des Stroms: Firewalls wie die von Windows lassen die Bildpakete danach als
/// Antwort durch, auch ohne Freigabe für Breadbin. Das Gerät verwirft das Paket.
fn open_firewall(sock: &UdpSocket, host: &str) {
    let _ = sock.send_to(&[0], (host.trim(), STREAM_PORT));
}

/// Fehler beim Empfang, nach denen einfach weiter gewartet wird. `ConnectionReset` meldet Windows, wenn das
/// Gerät das Paket aus `open_firewall` mit „Port nicht erreichbar“ beantwortet.
fn no_data_yet(kind: std::io::ErrorKind) -> bool {
    use std::io::ErrorKind::*;
    matches!(kind, WouldBlock | TimedOut | ConnectionReset)
}

/// Schaltet den Videostrom ein, wartet auf ein vollständiges Bild und schaltet ihn wieder aus.
pub fn capture(host: &str, password: &str, timeout: Duration) -> Result<Frame> {
    let rest = Rest::new(host, password);
    let (sock, target) = stream_socket(host)?;
    // Ein alter Strom blockiert sonst den Start.
    let _ = rest.video_stop();
    start_stream(&rest, &target)?;
    let result = receive(&sock, host, timeout);
    let _ = rest.video_stop();
    result
}

/// Bildschirmfoto als PNG in den Farben, die das Gerät gerade zeigt.
pub fn capture_png(host: &str, password: &str, timeout: Duration, crop: bool) -> Result<Vec<u8>> {
    let frame = capture(host, password, timeout)?;
    let palette = device_palette(&Rest::new(host, password)).unwrap_or(PALETTE);
    to_png(&frame, crop, &palette)
}

/// Register des Command Interface (UCI), von außen über `readmem`/`writemem` erreichbar.
trait Uci {
    fn read(&self, address: u16) -> Result<u8>;
    fn write(&self, address: u16, value: u8) -> Result<()>;
}

impl Uci for Rest {
    fn read(&self, address: u16) -> Result<u8> {
        self.readmem(address, 1)?
            .first()
            .copied()
            .ok_or_else(|| anyhow::anyhow!("readmem leer"))
    }
    fn write(&self, address: u16, value: u8) -> Result<()> {
        self.writemem(address, &[value])
    }
}

/// Eigene Palette des laufenden Programms (UCI-Befehl GET_PALETTE); `None` = Werkseinstellung oder nicht
/// lesbar (Command Interface aus, gerade vom Spiel belegt, Firmware ohne Palettenbefehle).
///
/// Das Gerät hält dafür einen Augenblick an, damit das Spiel nicht gleichzeitig eigene Befehle schickt.
/// Eine Palette, die ein Spiel innerhalb eines Bildes umschaltet, gibt es so nur im Stand des Anhaltens.
pub fn device_palette(rest: &Rest) -> Option<Palette> {
    for tries in 0..4 {
        if tries > 0 {
            // Das Spiel war mitten in einem eigenen Befehl: kurz weiterlaufen lassen.
            std::thread::sleep(Duration::from_millis(70));
        }
        let paused = rest.pause(true);
        let r = match paused {
            Ok(()) => read_palette(rest),
            Err(e) => Err(e),
        };
        // Immer weiterlaufen lassen, auch wenn das Anhalten nur scheinbar misslang.
        if rest.pause(false).is_err() {
            let _ = rest.pause(false);
        }
        match r {
            Ok(PaletteAnswer::Colors(p)) => return (p != FACTORY).then_some(p),
            Ok(PaletteAnswer::Busy) => continue,
            Ok(PaletteAnswer::Unsupported) | Err(_) => return None,
        }
    }
    None
}

#[derive(Debug, PartialEq)]
enum PaletteAnswer {
    Colors(Palette),
    Busy,
    Unsupported,
}

/// GET_PALETTE (`$04 $51`) über die UCI-Register: +0 Steuerung/Zustand, +1 Befehl/Kennung, +2 Daten, +3 Status.
fn read_palette(uci: &impl Uci) -> Result<PaletteAnswer> {
    const STATE: u8 = 0x30;
    // Bei laufendem EasyFlash liegt die UCI je nach Gerät bei $DE1C. Die Kennung $C9 steht nur im Leerlauf da.
    let mut base = None;
    let mut busy = false;
    for b in [0xDF1Cu16, 0xDE1C] {
        if uci.read(b + 1)? == 0xC9 {
            // Zustand, Daten/Status, „beschäftigt“, Annehmen, Abbrechen: nichts davon darf offen sein.
            if uci.read(b)? & 0xF7 == 0 {
                base = Some(b);
                break;
            }
            busy = true;
        } else if b == 0xDF1C {
            // Nicht im Leerlauf (oder abgeschaltet): noch einmal versuchen.
            busy = uci.read(b)? & STATE != 0;
        }
    }
    let Some(base) = base else {
        return Ok(if busy {
            PaletteAnswer::Busy
        } else {
            PaletteAnswer::Unsupported
        });
    };
    uci.write(base + 1, 0x04)?;
    uci.write(base + 1, 0x51)?;
    uci.write(base, 0x01)?;
    let mut state = 0;
    for _ in 0..50 {
        state = uci.read(base)?;
        if state & 0x20 != 0 {
            break;
        }
        std::thread::sleep(Duration::from_millis(2));
    }
    let answered = state & 0x20 != 0;
    let mut data = Vec::with_capacity(48);
    // Lesen darf scheitern, das Annehmen danach nicht ausfallen – sonst hängt die UCI des Spiels.
    let read = (|| -> Result<()> {
        if answered && state & 0x80 != 0 {
            while data.len() < 48 {
                data.push(uci.read(base + 2)?);
            }
        }
        Ok(())
    })();
    // Ohne Antwort abbrechen, sonst annehmen; dann ist die UCI wieder frei.
    let done = if answered { 0x02 } else { 0x04 };
    if uci.write(base, done).is_err() {
        uci.write(base, done)?;
    }
    for _ in 0..20 {
        if uci.read(base)? & 0x37 == 0 {
            break;
        }
        std::thread::sleep(Duration::from_millis(2));
    }
    read?;
    if data.len() < 48 {
        return Ok(PaletteAnswer::Unsupported);
    }
    let mut p = PALETTE;
    for (c, rgb) in p.iter_mut().zip(data.as_chunks::<3>().0) {
        *c = *rgb;
    }
    Ok(PaletteAnswer::Colors(p))
}

/// Startet den Videostrom. Der Ultimate lehnt Stream-Starts zeitweise mit „Network Host Resolve Error“
/// ab und nimmt sie nach einigen Sekunden wieder an – so lange erneut anfragen.
fn start_stream(rest: &Rest, target: &str) -> Result<()> {
    let mut tries = 0;
    loop {
        match rest.video_start(target) {
            Ok(()) => return Ok(()),
            Err(e) if format!("{e:#}").contains("Resolve") => {
                tries += 1;
                if tries == 6 {
                    bail!(tr!(
                        "Der Ultimate lehnt den Videostrom gerade ab („Network Host Resolve Error“). Später erneut versuchen; hilft das nicht, das Gerät aus- und wieder einschalten.",
                        "The Ultimate is refusing the video stream right now (“Network Host Resolve Error”). Try again later; if that does not help, switch the device off and on again."
                    ));
                }
                std::thread::sleep(Duration::from_secs(2));
            }
            Err(e) => return Err(e),
        }
    }
}

fn receive(sock: &UdpSocket, host: &str, timeout: Duration) -> Result<Frame> {
    sock.set_read_timeout(Some(Duration::from_millis(250)))?;
    let start = Instant::now();
    let mut buf = [0u8; 2048];
    let mut collector = Collector::default();
    // Das erste Bild kann mittendrin beginnen; der Sammler verwirft es von selbst.
    while start.elapsed() < timeout {
        match sock.recv(&mut buf) {
            Ok(n) => {
                if let Some(f) = collector.push(&buf[..n]) {
                    return Ok(f);
                }
            }
            Err(e) if no_data_yet(e.kind()) => open_firewall(sock, host),
            Err(e) => return Err(e.into()),
        }
    }
    bail!(tr!(
        "Kein vollständiges Bild vom Gerät empfangen. Der Ultimate schickt den Videostrom nur über Ethernet – ist er per Netzwerkkabel verbunden? Sonst blockiert womöglich eine Firewall eingehende UDP-Pakete.",
        "No complete picture received from the device. The Ultimate sends the video stream over Ethernet only – is it connected with a network cable? Otherwise a firewall may be blocking incoming UDP packets."
    ))
}

/// Laufender Videostrom eines Ultimate für eine Fernbedienung: Der Strom bleibt an, solange Bilder
/// abgefragt werden, und geht nach [`LIVE_IDLE`] ohne Abfrage von selbst aus. So kostet ein Bild nur
/// das Warten auf das nächste vollständige Bild statt Start und Stopp des Stroms.
pub struct Live {
    latest: Mutex<Option<(Frame, Instant)>>,
    last_use: Mutex<Instant>,
    error: Mutex<Option<String>>,
    running: AtomicBool,
}

/// Ohne Abfrage so lange weiterstreamen.
pub const LIVE_IDLE: Duration = Duration::from_secs(8);

static LIVE: Mutex<Vec<(String, Arc<Live>)>> = Mutex::new(Vec::new());

/// Neuestes Bild vom Gerät `host`; startet den Strom bei Bedarf. Wartet höchstens `timeout` auf ein
/// Bild, das jünger als `max_age` ist.
pub fn live_frame(
    host: &str,
    password: &str,
    timeout: Duration,
    max_age: Duration,
) -> Result<Frame> {
    let live = {
        let mut all = LIVE.lock().unwrap();
        all.retain(|(_, l)| l.running.load(Ordering::Relaxed));
        match all.iter().find(|(h, _)| h == host.trim()) {
            Some((_, l)) => l.clone(),
            None => {
                let l = Arc::new(Live {
                    latest: Mutex::new(None),
                    last_use: Mutex::new(Instant::now()),
                    error: Mutex::new(None),
                    running: AtomicBool::new(true),
                });
                all.push((host.trim().to_string(), l.clone()));
                let (h, p, l2) = (host.trim().to_string(), password.to_string(), l.clone());
                std::thread::spawn(move || live_loop(&h, &p, &l2));
                l
            }
        }
    };
    *live.last_use.lock().unwrap() = Instant::now();
    let start = Instant::now();
    loop {
        if let Some((f, at)) = live.latest.lock().unwrap().as_ref()
            && at.elapsed() <= max_age
        {
            return Ok(f.clone());
        }
        if let Some(e) = live.error.lock().unwrap().clone() {
            bail!(e);
        }
        if start.elapsed() > timeout {
            bail!(tr!(
                "Kein vollständiges Bild vom Gerät empfangen. Der Ultimate schickt den Videostrom nur über Ethernet – ist er per Netzwerkkabel verbunden? Sonst blockiert womöglich eine Firewall eingehende UDP-Pakete.",
                "No complete picture received from the device. The Ultimate sends the video stream over Ethernet only – is it connected with a network cable? Otherwise a firewall may be blocking incoming UDP packets."
            ));
        }
        std::thread::sleep(Duration::from_millis(30));
    }
}

/// Strom des Geräts `host` sofort beenden (z. B. beim Schließen der Fernbedienung).
pub fn live_stop(host: &str) {
    let all = LIVE.lock().unwrap();
    for (h, l) in all.iter() {
        if h == host.trim() {
            *l.last_use.lock().unwrap() = Instant::now() - LIVE_IDLE * 2;
        }
    }
}

fn live_loop(host: &str, password: &str, live: &Live) {
    let r = (|| -> Result<()> {
        let rest = Rest::new(host, password);
        let (sock, target) = stream_socket(host)?;
        let _ = rest.video_stop();
        start_stream(&rest, &target)?;
        sock.set_read_timeout(Some(Duration::from_millis(250)))?;
        let mut buf = [0u8; 2048];
        let mut collector = Collector::default();
        let mut last_frame = Instant::now();
        while live.last_use.lock().unwrap().elapsed() < LIVE_IDLE {
            match sock.recv(&mut buf) {
                Ok(n) => {
                    if let Some(f) = collector.push(&buf[..n]) {
                        *live.latest.lock().unwrap() = Some((f, Instant::now()));
                        last_frame = Instant::now();
                    }
                }
                Err(e) if no_data_yet(e.kind()) => open_firewall(&sock, host),
                Err(e) => {
                    let _ = rest.video_stop();
                    return Err(e.into());
                }
            }
            // Strom abgerissen (z. B. von anderer Stelle umgeleitet): neu starten.
            if last_frame.elapsed() > Duration::from_secs(3) {
                let _ = start_stream(&rest, &target);
                last_frame = Instant::now();
            }
        }
        let _ = rest.video_stop();
        Ok(())
    })();
    if let Err(e) = r {
        *live.error.lock().unwrap() = Some(format!("{e:#}"));
    }
    live.running.store(false, Ordering::Relaxed);
}

/// Wandelt das Bild mit `palette` in ein PNG; `crop` schneidet den Rahmen ab (320 × 200, nur der Bildschirm).
pub fn to_png(frame: &Frame, crop: bool, palette: &Palette) -> Result<Vec<u8>> {
    // Sichtbarer Bildschirm im Strom: PAL ab (32, 35), NTSC ab (32, 20).
    let (x0, y0, w, h) = if crop {
        (32, if frame.height >= 272 { 35 } else { 20 }, 320, 200)
    } else {
        (0, 0, WIDTH, frame.height)
    };
    anyhow::ensure!(y0 + h <= frame.height, "Bild zu klein");
    let mut img = image::RgbImage::new(w as u32, h as u32);
    for (y, row) in img.rows_mut().enumerate() {
        for (x, px) in row.enumerate() {
            let c = frame.pixels[(y0 + y) * WIDTH + x0 + x] as usize;
            *px = image::Rgb(palette[c & 15]);
        }
    }
    let mut out = std::io::Cursor::new(Vec::new());
    img.write_to(&mut out, image::ImageFormat::Png)?;
    Ok(out.into_inner())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn packet(frame: u16, line: u16, last: bool, color: u8) -> Vec<u8> {
        let mut p = Vec::with_capacity(PACKET);
        for v in [
            0u16,
            frame,
            line | if last { 0x8000 } else { 0 },
            WIDTH as u16,
        ] {
            p.extend_from_slice(&v.to_le_bytes());
        }
        p.extend_from_slice(&[4, 4, 0, 0]);
        p.extend(std::iter::repeat_n(color | (color << 4), WIDTH / 2 * 4));
        p
    }

    #[test]
    fn eigenes_paket_geht_vom_empfangsport_aus() {
        let (sock, target) = stream_socket("127.0.0.1").unwrap();
        assert_eq!(
            target,
            format!("127.0.0.1:{}", sock.local_addr().unwrap().port())
        );
        assert!(no_data_yet(std::io::ErrorKind::ConnectionReset));
        assert!(!no_data_yet(std::io::ErrorKind::PermissionDenied));
        // „Port nicht erreichbar“ darf den Empfang nicht abbrechen, erst die Zeit läuft ab.
        let e = receive(&sock, "127.0.0.1", Duration::from_millis(600)).unwrap_err();
        assert!(
            e.to_string().contains("Firewall") || e.to_string().contains("firewall"),
            "{e}"
        );
    }

    #[test]
    fn bild_wird_zusammengesetzt() {
        let mut c = Collector::default();
        // Bild 1 beginnt mittendrin und wird verworfen, Bild 2 ist vollständig (68 Pakete).
        assert!(c.push(&packet(1, 268, true, 1)).is_none());
        let mut done = None;
        for i in 0..68u16 {
            done = c.push(&packet(2, i * 4, i == 67, (i % 16) as u8));
        }
        let f = done.expect("vollständiges Bild");
        assert_eq!(f.height, 272);
        assert_eq!(f.pixels.len(), WIDTH * 272);
        assert_eq!(f.pixels[WIDTH * 4], 1, "zweites Paket hat Farbe 1");
        let png = to_png(&f, true, &PALETTE).unwrap();
        let img = image::load_from_memory(&png).unwrap();
        assert_eq!((img.width(), img.height()), (320, 200));
        assert_eq!(
            to_png(&f, false, &PALETTE)
                .map(|p| image::load_from_memory(&p).unwrap().height())
                .unwrap(),
            272
        );
    }

    #[test]
    fn luecke_verhindert_bild() {
        let mut c = Collector::default();
        for i in (0..68u16).filter(|&i| i != 10) {
            assert!(c.push(&packet(3, i * 4, i == 67, 0)).is_none());
        }
        assert!(
            c.push(&packet(3, 40, false, 0)).is_some(),
            "fehlendes Paket kommt nach"
        );
    }

    /// Nachbau der UCI-Register: Leerlauf, Befehl, Antwort, Annahme.
    #[derive(Default)]
    struct FakeUci {
        base: u16,
        answer: Vec<u8>,
        /// Zustand, den das Spiel gerade offen hat (0 = Leerlauf).
        occupied: u8,
        cmd: std::cell::RefCell<Vec<u8>>,
        pending: std::cell::RefCell<Option<std::collections::VecDeque<u8>>>,
        writes: std::cell::RefCell<Vec<(u16, u8)>>,
    }

    impl Uci for FakeUci {
        fn read(&self, address: u16) -> Result<u8> {
            let mut pending = self.pending.borrow_mut();
            Ok(match address.wrapping_sub(self.base) {
                0 if self.occupied != 0 => self.occupied,
                0 => match pending.as_ref() {
                    Some(q) => 0x60 | if q.is_empty() { 0 } else { 0x80 },
                    None => 0,
                },
                1 if self.occupied == 0 && pending.is_none() => 0xC9,
                2 => pending.as_mut().and_then(|q| q.pop_front()).unwrap_or(0),
                _ => 0,
            })
        }
        fn write(&self, address: u16, value: u8) -> Result<()> {
            self.writes.borrow_mut().push((address, value));
            match (address.wrapping_sub(self.base), value) {
                (1, v) => self.cmd.borrow_mut().push(v),
                (0, 1) => {
                    assert_eq!(*self.cmd.borrow(), [0x04, 0x51]);
                    *self.pending.borrow_mut() = Some(self.answer.clone().into());
                }
                (0, 2) => *self.pending.borrow_mut() = None,
                _ => {}
            }
            Ok(())
        }
    }

    #[test]
    fn palette_wird_gelesen_und_angewendet() {
        let farben: Vec<u8> = (0..48).collect();
        for base in [0xDF1C, 0xDE1C] {
            let u = FakeUci {
                base,
                answer: farben.clone(),
                ..Default::default()
            };
            let PaletteAnswer::Colors(p) = read_palette(&u).unwrap() else {
                panic!("keine Palette")
            };
            assert_eq!((p[0], p[15]), ([0, 1, 2], [45, 46, 47]));
            assert!(u.pending.borrow().is_none(), "Antwort angenommen");
            let f = Frame {
                height: 272,
                pixels: vec![15; WIDTH * 272],
            };
            let img = image::load_from_memory(&to_png(&f, true, &p).unwrap()).unwrap();
            assert_eq!(img.to_rgb8().get_pixel(5, 5).0, [45, 46, 47]);
        }
    }

    #[test]
    fn palette_stoert_belegte_uci_nicht() {
        let u = FakeUci {
            base: 0xDF1C,
            occupied: 0x60,
            ..Default::default()
        };
        assert_eq!(read_palette(&u).unwrap(), PaletteAnswer::Busy);
        assert!(u.writes.borrow().is_empty(), "nichts geschrieben");
        // Command Interface abgeschaltet: ebenfalls nichts schreiben.
        let aus = FakeUci::default();
        assert_eq!(read_palette(&aus).unwrap(), PaletteAnswer::Unsupported);
        assert!(aus.writes.borrow().is_empty());
    }

    #[test]
    fn firmware_ohne_palettenbefehl() {
        let u = FakeUci {
            base: 0xDF1C,
            ..Default::default()
        };
        assert_eq!(read_palette(&u).unwrap(), PaletteAnswer::Unsupported);
        assert!(u.pending.borrow().is_none(), "Ablehnung angenommen");
    }

    /// Gegen ein echtes Gerät oder den UE2-Emulator: `BREADBIN_TEST_HOST=<Adresse>[:Port]`, mit
    /// `cargo test -p breadbin-core palette_am_geraet -- --ignored --nocapture`.
    #[test]
    #[ignore]
    fn palette_am_geraet() {
        let rest = Rest::new(&std::env::var("BREADBIN_TEST_HOST").unwrap(), "");
        let t = Instant::now();
        let p = device_palette(&rest);
        println!("Palette in {:?}: {p:02X?}", t.elapsed());
        assert_eq!(rest.read(0xDF1C).unwrap(), 0, "UCI wieder im Leerlauf");
    }
}
