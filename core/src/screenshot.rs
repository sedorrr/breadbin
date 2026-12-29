//! Bildschirmfoto von einem Ultimate (Ultimate 64, C64 Ultimate) über seinen Videostrom.
//!
//! Der Ultimate schickt das VIC-Bild per UDP: 780 Byte je Paket, 12 Byte Kopf
//! (`<HHHHBBH`: Folge, Bildnummer, Zeile mit Bit 15 = letztes Paket, Breite, Zeilen je Paket,
//! Bits je Punkt, Kodierung) und 4 Zeilen à 384 Punkte mit 4 Bit (unteres Halbbyte zuerst).
//! Die Werte sind VIC-Farbnummern. Die Farben dazu schickt Firmware ab 3.16 auf Wunsch in eigenen Paketen mit
//! (`stream_palette`); bei allen anderen Geräten liest [`device_palette`] sie fürs Bildschirmfoto vom Gerät.
//! Der Ultimate streamt nur an ein Ziel: Ein Bildschirmfoto nimmt anderen Empfängern den Strom weg.

use crate::launch::{Rest, has_palette_stream};
use crate::tr;
use anyhow::{Result, bail};
use std::net::{IpAddr, UdpSocket};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

const WIDTH: usize = 384;
const HEADER: usize = 12;
const PACKET: usize = HEADER + WIDTH / 2 * 4;
const PALETTE_PACKET: usize = HEADER + 16 * 3;
/// Platz für das größte UDP-Paket: Windows meldet bei einem zu kleinen Puffer einen Fehler.
const MAX_UDP: usize = 65536;
/// So lange nach dem ersten Bild auf die Palette warten; das Gerät schickt sie sofort und dann jede Sekunde.
const PALETTE_WAIT: Duration = Duration::from_millis(1500);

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

/// Palette aus einem Palettenpaket: 60 Byte, Zeile 239, Kodierung 1, dann 16 × R, G, B.
fn stream_palette(pkt: &[u8]) -> Option<Palette> {
    if pkt.len() != PALETTE_PACKET || pkt[4..6] != [239, 0] || pkt[10..12] != [1, 0] {
        return None;
    }
    Some(palette_from(&pkt[HEADER..]))
}

/// 48 Byte R, G, B als Palette.
fn palette_from(data: &[u8]) -> Palette {
    let mut p = PALETTE;
    for (c, rgb) in p.iter_mut().zip(data.as_chunks::<3>().0) {
        *c = *rgb;
    }
    p
}

/// Ein Bild und die Palette, die das Gerät dazu geschickt hat (`None`: keine im Strom).
#[derive(Debug, Clone, PartialEq)]
pub struct Shot {
    pub frame: Frame,
    pub palette: Option<Palette>,
}

impl Shot {
    /// Farben für [`to_png`]: die eigene Palette des Programms, sonst [`PALETTE`].
    pub fn colors(&self) -> Palette {
        self.palette.and_then(own_palette).unwrap_or(PALETTE)
    }
}

/// `None`, wenn es nur die Werkseinstellung ist.
fn own_palette(p: Palette) -> Option<Palette> {
    (p != FACTORY).then_some(p)
}

/// Macht aus den Paketen des Stroms Bilder mit Palette; alles andere überliest er.
#[derive(Default)]
struct Receiver {
    collector: Collector,
    /// Das Gerät soll Palettenpakete schicken.
    with_palette: bool,
    palette: Option<Palette>,
    first_frame: Option<Instant>,
}

impl Receiver {
    fn new(with_palette: bool) -> Receiver {
        Receiver {
            with_palette,
            ..Default::default()
        }
    }

    /// Nimmt ein Paket auf; gibt ein vollständiges Bild zurück. Bilder vor der ersten Palette fallen weg,
    /// höchstens [`PALETTE_WAIT`] lang.
    fn push(&mut self, pkt: &[u8]) -> Option<Shot> {
        if let Some(p) = stream_palette(pkt) {
            if self.with_palette {
                self.palette = Some(p);
            }
            return None;
        }
        let frame = self.collector.push(pkt)?;
        let first = *self.first_frame.get_or_insert_with(Instant::now);
        if self.with_palette && self.palette.is_none() && first.elapsed() < PALETTE_WAIT {
            return None;
        }
        Some(Shot {
            frame,
            palette: self.palette,
        })
    }
}

/// Absenderport der Bildpakete (am C64 Ultimate, FW 1.2.1, gemessen: bei jedem Strom derselbe).
const STREAM_PORT: u16 = 53248;

/// Empfangssocket für den Videostrom und seine Adresse, wie das Gerät sie braucht („ip:port“).
fn stream_socket(host: &str) -> Result<(UdpSocket, String)> {
    let sock = UdpSocket::bind("0.0.0.0:0")?;
    // Eigene Adresse in Richtung des Geräts (`connect` sendet nichts).
    let probe = UdpSocket::bind("0.0.0.0:0")?;
    probe.connect((host_name(host), 64))?;
    let IpAddr::V4(ip) = probe.local_addr()?.ip() else {
        bail!("keine IPv4-Adresse")
    };
    let target = format!("{ip}:{}", sock.local_addr()?.port());
    open_firewall(&sock, host);
    Ok((sock, target))
}

/// Adresse ohne Port („127.0.0.1:8300“, so spricht man den Emulator an).
fn host_name(host: &str) -> &str {
    host.trim().split(':').next().unwrap_or_default()
}

/// Ein Byte an den Absenderport des Stroms: Firewalls wie die von Windows lassen die Bildpakete danach als
/// Antwort durch, auch ohne Freigabe für Breadbin. Das Gerät verwirft das Paket.
fn open_firewall(sock: &UdpSocket, host: &str) {
    let _ = sock.send_to(&[0], (host_name(host), STREAM_PORT));
}

/// Fehler beim Empfang, nach denen einfach weiter gewartet wird. `ConnectionReset` meldet Windows, wenn das
/// Gerät das Paket aus `open_firewall` mit „Port nicht erreichbar“ beantwortet.
fn no_data_yet(kind: std::io::ErrorKind) -> bool {
    use std::io::ErrorKind::*;
    matches!(kind, WouldBlock | TimedOut | ConnectionReset)
}

/// Schaltet den Videostrom ein, wartet auf ein vollständiges Bild und schaltet ihn wieder aus.
pub fn capture(host: &str, password: &str, timeout: Duration) -> Result<Shot> {
    let rest = Rest::new(host, password);
    let (sock, target) = stream_socket(host)?;
    // Ein alter Strom blockiert sonst den Start.
    let _ = rest.video_stop();
    let with_palette = start_stream(&rest, &target, wants_palette(&rest)?)?;
    let result = receive(&sock, host, timeout, with_palette);
    let _ = rest.video_stop();
    result
}

/// Bildschirmfoto als PNG in den Farben, die das Gerät gerade zeigt.
pub fn capture_png(host: &str, password: &str, timeout: Duration, crop: bool) -> Result<Vec<u8>> {
    let shot = capture(host, password, timeout)?;
    let palette = match shot.palette {
        Some(_) => shot.colors(),
        None => device_palette(&Rest::new(host, password)).unwrap_or(PALETTE),
    };
    to_png(&shot.frame, crop, &palette)
}

/// Kann das Gerät seine Palette im Strom mitschicken? Ein Fehler nur, wenn es nicht erreichbar ist.
fn wants_palette(rest: &Rest) -> Result<bool> {
    match rest.info() {
        Ok(i) => Ok(has_palette_stream(&i.product, &i.firmware)),
        Err(e) if crate::i18n::is_unreachable(&e.to_string()) => Err(e),
        Err(_) => Ok(false),
    }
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
            Ok(PaletteAnswer::Colors(p)) => return own_palette(p),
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
    Ok(PaletteAnswer::Colors(palette_from(&data)))
}

/// Startet den Videostrom. Der Ultimate lehnt Stream-Starts zeitweise mit „Network Host Resolve Error“
/// ab und nimmt sie nach einigen Sekunden wieder an – so lange erneut anfragen. Mit `palette` samt
/// Palettenpaketen; lehnt das Gerät das ab, ohne. Gibt zurück, ob Palettenpakete zu erwarten sind.
fn start_stream(rest: &Rest, target: &str, mut palette: bool) -> Result<bool> {
    let mut tries = 0;
    loop {
        match rest.video_start(target, palette) {
            Ok(()) => return Ok(palette),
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
            Err(e) if palette && !crate::i18n::is_unreachable(&e.to_string()) => palette = false,
            Err(e) => return Err(e),
        }
    }
}

fn receive(sock: &UdpSocket, host: &str, timeout: Duration, with_palette: bool) -> Result<Shot> {
    sock.set_read_timeout(Some(Duration::from_millis(250)))?;
    let start = Instant::now();
    let mut buf = vec![0u8; MAX_UDP];
    let mut receiver = Receiver::new(with_palette);
    // Das erste Bild kann mittendrin beginnen; der Sammler verwirft es von selbst.
    while start.elapsed() < timeout {
        match sock.recv(&mut buf) {
            Ok(n) => {
                if let Some(shot) = receiver.push(&buf[..n]) {
                    return Ok(shot);
                }
            }
            Err(e) if no_data_yet(e.kind()) => open_firewall(sock, host),
            Err(e) => return Err(e.into()),
        }
    }
    bail!(tr!(
        "Kein vollständiges Bild vom Gerät empfangen. Der Ultimate schickt den Videostrom nur über Ethernet – ist er per Ethernet verbunden? Sonst blockiert womöglich eine Firewall eingehende UDP-Pakete.",
        "No complete picture received from the device. The Ultimate sends the video stream over Ethernet only – is it connected via Ethernet? Otherwise a firewall may be blocking incoming UDP packets."
    ))
}

/// Laufender Videostrom eines Ultimate für eine Fernbedienung: Der Strom bleibt an, solange Bilder
/// abgefragt werden, und geht nach [`LIVE_IDLE`] ohne Abfrage von selbst aus. So kostet ein Bild nur
/// das Warten auf das nächste vollständige Bild statt Start und Stopp des Stroms.
pub struct Live {
    latest: Mutex<Option<(Shot, Instant)>>,
    last_use: Mutex<Instant>,
    error: Mutex<Option<String>>,
    running: AtomicBool,
}

/// Ohne Abfrage so lange weiterstreamen.
pub const LIVE_IDLE: Duration = Duration::from_secs(8);

static LIVE: Mutex<Vec<(String, Arc<Live>)>> = Mutex::new(Vec::new());

/// Neuestes Bild vom Gerät `host`; startet den Strom bei Bedarf. Wartet höchstens `timeout` auf ein
/// Bild, das jünger als `max_age` ist. Die Palette kommt nur aus dem Strom: Sie wie beim Bildschirmfoto vom
/// Gerät zu lesen, hielte das Spiel bei jedem Bild kurz an.
pub fn live_frame(
    host: &str,
    password: &str,
    timeout: Duration,
    max_age: Duration,
) -> Result<Shot> {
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
        if let Some((shot, at)) = live.latest.lock().unwrap().as_ref()
            && at.elapsed() <= max_age
        {
            return Ok(shot.clone());
        }
        if let Some(e) = live.error.lock().unwrap().clone() {
            bail!(e);
        }
        if start.elapsed() > timeout {
            bail!(tr!(
                "Kein vollständiges Bild vom Gerät empfangen. Der Ultimate schickt den Videostrom nur über Ethernet – ist er per Ethernet verbunden? Sonst blockiert womöglich eine Firewall eingehende UDP-Pakete.",
                "No complete picture received from the device. The Ultimate sends the video stream over Ethernet only – is it connected via Ethernet? Otherwise a firewall may be blocking incoming UDP packets."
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
        let with_palette = start_stream(&rest, &target, wants_palette(&rest)?)?;
        sock.set_read_timeout(Some(Duration::from_millis(250)))?;
        let mut buf = vec![0u8; MAX_UDP];
        let mut receiver = Receiver::new(with_palette);
        let mut last_frame = Instant::now();
        while live.last_use.lock().unwrap().elapsed() < LIVE_IDLE {
            match sock.recv(&mut buf) {
                Ok(n) => {
                    if let Some(shot) = receiver.push(&buf[..n]) {
                        *live.latest.lock().unwrap() = Some((shot, Instant::now()));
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
                let _ = start_stream(&rest, &target, with_palette);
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
        let e = receive(&sock, "127.0.0.1", Duration::from_millis(600), false).unwrap_err();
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

    fn palette_packet(first: u8) -> Vec<u8> {
        // Kopf wie am Elite II mit Firmware 3.16 gemessen.
        let mut p = vec![0x12, 0, 0, 0, 0xEF, 0, 0x80, 1, 1, 4, 1, 0];
        p.extend((0..48).map(|i| first + i));
        p
    }

    /// Alle Pakete eines PAL-Bildes in einer Farbe.
    fn picture(frame: u16, color: u8) -> Vec<Vec<u8>> {
        (0..68u16)
            .map(|i| packet(frame, i * 4, i == 67, color))
            .collect()
    }

    fn feed(r: &mut Receiver, packets: &[Vec<u8>]) -> Option<Shot> {
        let mut shot = None;
        for p in packets {
            shot = r.push(p).or(shot);
        }
        shot
    }

    #[test]
    fn palettenpaket_erkennen() {
        let p = stream_palette(&palette_packet(10)).expect("Palette");
        assert_eq!((p[0], p[15]), ([10, 11, 12], [55, 56, 57]));
        let falsch = |f: fn(&mut Vec<u8>)| {
            let mut p = palette_packet(10);
            f(&mut p);
            stream_palette(&p)
        };
        assert_eq!(falsch(|p| p.truncate(59)), None, "zu kurz");
        assert_eq!(falsch(|p| p.push(0)), None, "zu lang");
        assert_eq!(falsch(|p| p[4] = 238), None, "andere Zeile");
        assert_eq!(falsch(|p| p[10] = 2), None, "andere Art");
        assert_eq!(stream_palette(&packet(1, 0, false, 0)), None, "Bildpaket");
    }

    #[test]
    fn fremde_pakete_stoeren_das_bild_nicht() {
        // Auch ohne eigene Anforderung können Palettenpakete kommen (gilt für das ganze Gerät).
        for with_palette in [false, true] {
            let mut r = Receiver::new(with_palette);
            let mut packets = vec![palette_packet(0)];
            for p in picture(7, 5) {
                packets.push(p);
                for len in [0, 1, 11, 59, 61, 770, 779, 781, 1472] {
                    packets.push(vec![0xFF; len]);
                }
                packets.push(palette_packet(100));
            }
            let shot = feed(&mut r, &packets).expect("Bild trotz fremder Pakete");
            assert_eq!(shot.frame.height, 272);
            assert!(shot.frame.pixels.iter().all(|&c| c == 5));
            assert_eq!(shot.palette.is_some(), with_palette);
            if with_palette {
                assert_eq!(shot.colors()[0], [100, 101, 102], "die neueste gilt");
            }
        }
    }

    #[test]
    fn erstes_bild_wartet_auf_die_palette() {
        let mut r = Receiver::new(true);
        assert_eq!(feed(&mut r, &picture(1, 1)), None, "noch ohne Farben");
        assert_eq!(r.push(&palette_packet(0)), None);
        let shot = feed(&mut r, &picture(2, 1)).expect("Bild mit Palette");
        assert_eq!(shot.colors()[1], [3, 4, 5]);
        // Bleibt die Palette aus, kommt das Bild nach der Wartezeit ohne.
        let mut r = Receiver::new(true);
        r.first_frame = Instant::now().checked_sub(PALETTE_WAIT);
        let shot = feed(&mut r, &picture(1, 1)).expect("Bild ohne Palette");
        assert_eq!((shot.palette, shot.colors()), (None, PALETTE));
    }

    #[test]
    fn werkspalette_im_strom_heisst_standardfarben() {
        let frame = Frame {
            height: 272,
            pixels: Vec::new(),
        };
        let palette = Some(FACTORY);
        assert_eq!(Shot { frame, palette }.colors(), PALETTE);
    }

    /// Schein-Ultimate: REST auf einem freien Port, Bildpakete (Farbe 1) per UDP, UCI-Register mit der Palette
    /// 100, 101, … Im Strom schickt er 0, 1, … – so zeigt die Farbe, welchen Weg das Bild genommen hat.
    struct FakeUltimate {
        host: String,
        calls: Arc<Mutex<Vec<String>>>,
    }

    /// `sends_palette`: Palettenpakete kommen; `refuses`: der Parameter `palette` wird abgelehnt.
    fn fake_ultimate(
        product: &'static str,
        firmware: &'static str,
        sends_palette: bool,
        refuses: bool,
    ) -> FakeUltimate {
        use std::io::{BufRead, BufReader, Write};
        let l = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let host = l.local_addr().unwrap().to_string();
        let calls = Arc::new(Mutex::new(Vec::new()));
        let log = calls.clone();
        std::thread::spawn(move || {
            let uci = FakeUci {
                base: 0xDF1C,
                answer: (100..148).collect(),
                ..Default::default()
            };
            let mut streaming = Arc::new(AtomicBool::new(false));
            for mut s in l.incoming().flatten() {
                let mut r = BufReader::new(s.try_clone().unwrap());
                let mut line = String::new();
                r.read_line(&mut line).unwrap();
                let mut h = String::new();
                while r.read_line(&mut h).unwrap() > 2 {
                    h.clear();
                }
                let target = line.split(' ').nth(1).unwrap_or("").to_string();
                let (path, query) = target.split_once('?').unwrap_or((&target, ""));
                let q = |k: &str| {
                    query
                        .split('&')
                        .find_map(|kv| kv.strip_prefix(&format!("{k}=")))
                        .unwrap_or("")
                        .replace("%3A", ":")
                };
                let address = || u16::from_str_radix(&q("address"), 16).unwrap();
                let path = path.trim_start_matches("/v1/");
                log.lock().unwrap().push(match q("palette").as_str() {
                    "" => path.to_string(),
                    v => format!("{path} palette={v}"),
                });
                let mut code = 200;
                let mut body = b"{\"errors\":[]}".to_vec();
                match path {
                    "info" => {
                        body = serde_json::json!({"product": product, "firmware_version": firmware,
                            "errors": []})
                        .to_string()
                        .into_bytes()
                    }
                    "streams/video:start" if refuses && !q("palette").is_empty() => {
                        code = 400;
                        body = b"{\"errors\":[\"Unknown argument\"]}".to_vec();
                    }
                    "streams/video:start" => {
                        streaming = Arc::new(AtomicBool::new(true));
                        let (on, to) = (streaming.clone(), q("ip"));
                        let palette = sends_palette && q("palette") == "1";
                        std::thread::spawn(move || {
                            let u = UdpSocket::bind("127.0.0.1:0").unwrap();
                            for n in 0..2000u16 {
                                if !on.load(Ordering::Relaxed) {
                                    break;
                                }
                                if palette && n % 20 == 0 {
                                    let _ = u.send_to(&palette_packet(0), &to);
                                }
                                for p in picture(n, 1) {
                                    let _ = u.send_to(&p, &to);
                                }
                                std::thread::sleep(Duration::from_millis(5));
                            }
                        });
                    }
                    "streams/video:stop" => streaming.store(false, Ordering::Relaxed),
                    "machine:readmem" => body = vec![uci.read(address()).unwrap()],
                    "machine:writemem" => {
                        let v = u8::from_str_radix(&q("data"), 16).unwrap();
                        uci.write(address(), v).unwrap();
                    }
                    _ => {}
                }
                let _ = write!(
                    s,
                    "HTTP/1.1 {code} X\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                    body.len()
                );
                let _ = s.write_all(&body);
            }
        });
        FakeUltimate { host, calls }
    }

    impl FakeUltimate {
        fn count(&self, call: &str) -> usize {
            let calls = self.calls.lock().unwrap();
            calls.iter().filter(|c| *c == call).count()
        }
        /// Farbe eines Bildpunkts im Foto.
        fn photo(&self) -> [u8; 3] {
            let png = capture_png(&self.host, "", Duration::from_secs(6), true).unwrap();
            let img = image::load_from_memory(&png).unwrap().to_rgb8();
            img.get_pixel(9, 9).0
        }
    }

    #[test]
    fn foto_mit_palette_aus_dem_strom_haelt_nichts_an() {
        let u = fake_ultimate("Ultimate 64-II", "3.16", true, false);
        assert_eq!(u.photo(), [3, 4, 5]);
        assert_eq!(u.count("streams/video:start palette=1"), 1);
        for call in ["machine:pause", "machine:readmem", "machine:writemem"] {
            assert_eq!(u.count(call), 0, "{call}");
        }
    }

    #[test]
    fn foto_ohne_palettenpakete_nimmt_den_alten_weg() {
        for (product, firmware, asks, refuses) in [
            ("Ultimate 64 Elite", "3.15a", 0, false),
            ("C64 Ultimate", "1.2.1", 0, false),
            // Kann es laut Version, schickt aber nichts bzw. lehnt den Parameter ab.
            ("Ultimate 64-II", "3.16", 1, false),
            ("Ultimate 64-II", "3.16", 1, true),
        ] {
            let u = fake_ultimate(product, firmware, false, refuses);
            let what = format!("{product} {firmware} {refuses}");
            assert_eq!(u.photo(), [103, 104, 105], "{what}");
            assert_eq!(u.count("streams/video:start palette=1"), asks, "{what}");
            assert_eq!(u.count("machine:pause"), 1, "{what}");
            assert_eq!(u.count("machine:resume"), 1, "{what}");
        }
    }

    #[test]
    fn livebild_mit_palette_aus_dem_strom() {
        for (firmware, color) in [("3.16", [3, 4, 5]), ("3.15a", PALETTE[1])] {
            let u = fake_ultimate("Ultimate 64-II", firmware, true, false);
            for _ in 0..3 {
                let shot = live_frame(
                    &u.host,
                    "",
                    Duration::from_secs(6),
                    Duration::from_millis(300),
                )
                .unwrap();
                assert_eq!(shot.colors()[1], color, "{firmware}");
            }
            live_stop(&u.host);
            assert_eq!(u.count("machine:pause"), 0, "Livebild hält nie an");
        }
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

    /// Foto und Livebild gegen ein echtes Gerät oder den Emulator, auf dem
    /// ein Prüfprogramm mit eigener Palette läuft (Aufruf wie oben, `foto_und_livebild_am_geraet`).
    #[test]
    #[ignore]
    fn foto_und_livebild_am_geraet() {
        let host = std::env::var("BREADBIN_TEST_HOST").unwrap();
        let rest = Rest::new(&host, "");
        let info = rest.info().unwrap();
        let from_stream = has_palette_stream(&info.product, &info.firmware);
        println!("{} {}: Strom {from_stream}", info.product, info.firmware);
        assert_eq!(rest.read(0x02AB).unwrap(), 0xA5, "Prüfprogramm läuft");
        let color = |b: bool, i: usize| {
            let (r, g) = (17 * i as u8, 255 - 17 * i as u8);
            let (r, g) = if b { (g, r) } else { (r, g) };
            [r, g, (85 * i) as u8]
        };
        let longest_pause = |what: &str, limit: u8, f: &mut dyn FnMut()| {
            // Der Zähler braucht nach dem Löschen einen Durchlauf.
            rest.writemem(0x02A8, &[0]).unwrap();
            std::thread::sleep(Duration::from_millis(1200));
            let t = Instant::now();
            f();
            let (t, p) = (t.elapsed(), rest.read(0x02A8).unwrap());
            println!("{what}: {t:?}, längste Pause {} ms", p as u32 * 10);
            if from_stream {
                assert!(p <= limit, "{what} hält das Programm nicht an");
            }
        };
        for (wish, b) in [(1u8, true), (2, false)] {
            rest.writemem(0x02AA, &[wish]).unwrap();
            std::thread::sleep(Duration::from_millis(1500));
            let mut png = Vec::new();
            longest_pause("Foto", 3, &mut || {
                png = capture_png(&host, "", Duration::from_secs(6), true).unwrap()
            });
            let img = image::load_from_memory(&png).unwrap().to_rgb8();
            for row in 0..25u32 {
                let got = img.get_pixel(160, row * 8 + 4).0;
                assert_eq!(got, color(b, row as usize & 15), "Zeile {row}, B {b}");
            }
        }
        let live = |max_age| {
            let shot = live_frame(&host, "", Duration::from_secs(6), max_age).unwrap();
            shot.colors()
        };
        let age = Duration::from_millis(300);
        longest_pause("Livebild 3 s", 3, &mut || {
            let t = Instant::now();
            while t.elapsed() < Duration::from_secs(3) {
                assert_eq!(live(age)[1] == color(false, 1), from_stream);
            }
        });
        rest.writemem(0x02AA, &[1]).unwrap();
        let t = Instant::now();
        while from_stream && live(age)[1] != color(true, 1) {
            assert!(t.elapsed() < Duration::from_secs(4), "Wechsel kommt an");
        }
        println!("Palettenwechsel im Livebild nach {:?}", t.elapsed());
        live_stop(&host);
    }
}
