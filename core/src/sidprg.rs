//! SID-Datei (PSID/RSID) als startbares PRG mit eingebautem Abspieler.
//!
//! Für Geräte ohne eigenen SID-Player (BMC64, BMX, TeensyROM, VICE x64sc): deren Autostart lädt eine
//! `.sid` sonst als gewöhnliches Programm. Das PRG besteht aus
//!
//! 1. BASIC-Zeile `10 SYS2061` und einem kurzen Start (zeigt Titel, Autor und Stück an, kopiert den
//!    Abspieler auf eine freie Seite und springt hinein),
//! 2. dem Abspieler (genau eine Seite): verschiebt das Stück bei abgeschalteten ROMs an seine
//!    Ladeadresse (vorwärts oder rückwärts, je nach Überlappung), stellt CIA 1 Timer A auf 50 Hz (bzw. 60 Hz
//!    bei CIA-Stücken), ruft `init` mit der Stücknummer und danach je Interrupt `play` auf,
//! 3. den Daten des Stücks.
//!
//! Die Speicherbelegung ($01) folgt der PSID-Regel: $37 ohne ROM-Überlappung, $36 bis $CFFF, $34 bei
//! Überlappung mit $D000–$DFFF, sonst $35. Stücke ohne `play` (eigener Interrupt, RSID) bekommen nur `init`.
//! Grenzen: RSIDs mit BASIC-Teil, Stücke unter $0400 und Stücke, die neben dem Abspieler keinen Platz
//! lassen oder als PRG über $CFFF hinausreichen würden (rund 50 KB), lehnt Breadbin mit einer Meldung ab.

use anyhow::{Result, bail};

use crate::tr;

/// Angaben aus dem Kopf, die der Abspieler braucht.
#[derive(Debug, Clone, PartialEq)]
pub struct Tune {
    pub rsid: bool,
    pub load: u16,
    pub init: u16,
    pub play: u16,
    pub songs: u16,
    pub speed: u32,
    pub basic: bool,
    /// Freie Seiten laut Kopf (`relocStartPage`, `relocPages`; 0 = alles außerhalb des Stücks, $FF = keine).
    pub reloc: (u8, u8),
    pub title: String,
    pub author: String,
    pub released: String,
    /// Musikdaten ohne Ladeadresse.
    pub data: Vec<u8>,
}

fn text(d: &[u8]) -> String {
    d.iter()
        .take_while(|&&b| b != 0)
        .map(|&b| b as char)
        .collect::<String>()
        .trim()
        .to_string()
}

/// Liest die für das Abspielen nötigen Angaben aus einer PSID/RSID-Datei.
pub fn parse(d: &[u8]) -> Result<Tune> {
    if d.len() < 0x76 || !(d.starts_with(b"PSID") || d.starts_with(b"RSID")) {
        bail!(tr!("keine SID-Datei", "not a SID file"));
    }
    let be = |o: usize| u16::from_be_bytes([d[o], d[o + 1]]);
    let version = be(4);
    let offset = be(6) as usize;
    if offset < 0x76 || offset > d.len() {
        bail!(tr!("SID-Datei beschädigt", "SID file is damaged"));
    }
    let mut data = d[offset..].to_vec();
    let mut load = be(8);
    if load == 0 {
        if data.len() < 2 {
            bail!(tr!("SID-Datei beschädigt", "SID file is damaged"));
        }
        load = u16::from_le_bytes([data[0], data[1]]);
        data.drain(..2);
    }
    let init = match be(0x0A) {
        0 => load,
        a => a,
    };
    let flags = if version >= 2 && d.len() >= 0x7C {
        be(0x76)
    } else {
        0
    };
    let rsid = d.starts_with(b"RSID");
    Ok(Tune {
        rsid,
        load,
        init,
        play: be(0x0C),
        songs: be(0x0E).max(1),
        speed: u32::from_be_bytes([d[0x12], d[0x13], d[0x14], d[0x15]]),
        basic: rsid && flags & 2 != 0,
        reloc: if version >= 2 && d.len() >= 0x7C {
            (d[0x78], d[0x79])
        } else {
            (0, 0)
        },
        title: text(&d[0x16..0x36]),
        author: text(&d[0x36..0x56]),
        released: text(&d[0x56..0x76]),
        data,
    })
}

/// Kleiner 6502-Assembler für die paar Befehle des Abspielers.
struct Asm {
    org: u16,
    b: Vec<u8>,
}

impl Asm {
    fn new(org: u16) -> Asm {
        Asm { org, b: Vec::new() }
    }
    fn pc(&self) -> u16 {
        self.org + self.b.len() as u16
    }
    fn op(&mut self, bytes: &[u8]) {
        self.b.extend_from_slice(bytes);
    }
    fn imm(&mut self, opc: u8, v: u8) {
        self.op(&[opc, v]);
    }
    fn abs(&mut self, opc: u8, a: u16) {
        let [lo, hi] = a.to_le_bytes();
        self.op(&[opc, lo, hi]);
    }
    /// Rückwärtssprung (bedingt) zu `target`.
    fn back(&mut self, opc: u8, target: u16) {
        let off = target as i32 - (self.pc() as i32 + 2);
        debug_assert!((-128..=127).contains(&off));
        self.op(&[opc, off as i8 as u8]);
    }
    fn lda_i(&mut self, v: u8) {
        self.imm(0xA9, v);
    }
    fn sta(&mut self, a: u16) {
        if a < 0x100 {
            self.op(&[0x85, a as u8]);
        } else {
            self.abs(0x8D, a);
        }
    }
    /// Setzt einen 16-Bit-Zeiger in der Zeropage.
    fn ptr(&mut self, zp: u8, v: u16) {
        let [lo, hi] = v.to_le_bytes();
        self.lda_i(lo);
        self.sta(zp as u16);
        self.lda_i(hi);
        self.sta(zp as u16 + 1);
    }
}

const CHROUT: u16 = 0xFFD2;
const BASIC_START: u16 = 0x0801;
/// Zeiger für das Verschieben (nur währenddessen benutzt).
const SRC: u8 = 0xFB;
const DST: u8 = 0xFD;
const LDA_IND_Y: u8 = 0xB1;
const STA_IND_Y: u8 = 0x91;
const INY: u8 = 0xC8;
const DEY: u8 = 0x88;
const INX: u8 = 0xE8;
const DEX: u8 = 0xCA;
const TYA: u8 = 0x98;
const BNE: u8 = 0xD0;
/// Höchstes Ende des PRG: darüber läge der Ladevorgang im E/A-Bereich.
const PRG_LIMIT: u32 = 0xD000;

/// Speicherbelegung ($01) für `init` und `play` nach der PSID-Regel.
fn bank(load: u16, end: u32) -> u8 {
    let start = load as u32;
    if end <= 0xA000 {
        0x37
    } else if end <= 0xD000 {
        0x36
    } else if start < 0xE000 && end > 0xD000 {
        0x34
    } else {
        0x35
    }
}

/// Zeichen für die Bildschirmausgabe (Großbuchstaben, nur druckbare PETSCII-Zeichen).
fn petscii_line(s: &str) -> Vec<u8> {
    s.chars()
        .take(38)
        .map(|c| match c {
            'a'..='z' => c.to_ascii_uppercase() as u8,
            ' '..='Z' => c as u8,
            'ä' | 'Ä' => b'A',
            'ö' | 'Ö' => b'O',
            'ü' | 'Ü' => b'U',
            _ => b'?',
        })
        .collect()
}

/// Startzeile, Start-Code und Text (Adressen von Text und Abspieler-Quelle als Parameter).
fn stub(text: u16, driver_src: u16, page: u8) -> Vec<u8> {
    let mut a = Asm::new(BASIC_START);
    // 10 SYS2061
    a.op(&[
        0x0B, 0x08, 0x0A, 0x00, 0x9E, b'2', b'0', b'6', b'1', 0x00, 0x00, 0x00,
    ]);
    debug_assert_eq!(a.pc(), 2061);
    a.lda_i(0x93); // Bildschirm löschen
    a.abs(0x20, CHROUT);
    a.imm(0xA2, 0); // ldx #0
    let p = a.pc();
    a.abs(0xBD, text); // lda text,x
    a.op(&[0xF0, 6]); // beq fertig
    a.abs(0x20, CHROUT);
    a.op(&[INX]);
    a.back(BNE, p);
    a.op(&[0x78]); // sei
    a.imm(0xA2, 0);
    let c = a.pc();
    a.abs(0xBD, driver_src); // lda abspieler,x
    a.abs(0x9D, (page as u16) << 8); // sta seite,x
    a.op(&[INX]);
    a.back(BNE, c);
    a.abs(0x4C, (page as u16) << 8); // jmp seite
    a.b
}

/// Der Abspieler auf Seite `page`: verschiebt `len` Bytes von `src` nach `t.load` und spielt Stück `song`.
fn driver(t: &Tune, song: u16, page: u8, src: u16) -> Vec<u8> {
    let org = (page as u16) << 8;
    let mut a = Asm::new(org);
    let len = t.data.len() as u32;
    let dst = t.load;
    let pages = (len >> 8) as u8;
    let rest = (len & 0xFF) as u8;
    a.lda_i(0x34);
    a.sta(0x01);
    if dst < src {
        // vorwärts
        a.ptr(SRC, src);
        a.ptr(DST, dst);
        a.imm(0xA0, 0); // ldy #0
        if pages > 0 {
            a.imm(0xA2, pages); // ldx #seiten
            let l = a.pc();
            a.op(&[LDA_IND_Y, SRC, STA_IND_Y, DST, INY]);
            a.back(BNE, l);
            a.op(&[0xE6, SRC + 1, 0xE6, DST + 1, DEX]); // inc, inc, dex
            a.back(BNE, l);
        }
        if rest > 0 {
            let l = a.pc();
            a.op(&[LDA_IND_Y, SRC, STA_IND_Y, DST, INY]);
            a.imm(0xC0, rest); // cpy #rest
            a.back(BNE, l);
        }
    } else if dst > src {
        // rückwärts, zuerst der Rest am Ende, dann ganze Seiten absteigend
        let base = (pages as u16) << 8;
        a.ptr(SRC, src.wrapping_add(base));
        a.ptr(DST, dst.wrapping_add(base));
        if rest > 0 {
            a.imm(0xA0, rest);
            let l = a.pc();
            a.op(&[DEY, LDA_IND_Y, SRC, STA_IND_Y, DST, TYA]);
            a.back(BNE, l);
        }
        if pages > 0 {
            a.imm(0xA2, pages);
            let p = a.pc();
            a.op(&[0xC6, SRC + 1, 0xC6, DST + 1]); // dec, dec
            a.imm(0xA0, 0);
            let l = a.pc();
            a.op(&[DEY, LDA_IND_Y, SRC, STA_IND_Y, DST, TYA]);
            a.back(BNE, l);
            a.op(&[DEX]);
            a.back(BNE, p);
        }
    }
    let end = t.load as u32 + len;
    let bank = bank(t.load, end);
    let has_play = t.play != 0;
    let cia = !t.rsid && t.speed & (1 << (song.clamp(1, 32) - 1)) != 0;
    let (frame_lo, frame_hi) = (0xC7, 0x4C); // PAL: 312 × 63 Takte
    a.lda_i(0x37);
    a.sta(0x01);
    if has_play {
        a.lda_i(0);
        a.sta(0xD01A); // kein Rasterinterrupt
        let (lo, hi) = if cia {
            (0x25, 0x40)
        } else {
            (frame_lo, frame_hi)
        };
        a.lda_i(lo);
        a.sta(0xDC04);
        a.lda_i(hi);
        a.sta(0xDC05);
        a.lda_i(0x81);
        a.sta(0xDC0D);
        a.lda_i(0x11);
        a.sta(0xDC0E);
    }
    a.lda_i(bank);
    a.sta(0x01);
    a.lda_i((song.max(1) - 1) as u8);
    a.imm(0xA2, 0);
    a.imm(0xA0, 0);
    a.abs(0x20, t.init); // jsr init
    if has_play {
        a.lda_i(0x37);
        a.sta(0x01);
        if !cia {
            a.lda_i(frame_lo);
            a.sta(0xDC04);
            a.lda_i(frame_hi);
            a.sta(0xDC05);
        }
        // IRQ-Zeiger: Handler liegt hinter der Warteschleife (cli 1 + jmp 3 + 10 Bytes bis hier).
        let irq = a.pc() + 10 + 1 + 3;
        let [lo, hi] = irq.to_le_bytes();
        a.lda_i(lo);
        a.sta(0x0314);
        a.lda_i(hi);
        a.sta(0x0315);
    }
    a.op(&[0x58]); // cli
    let l = a.pc();
    a.abs(0x4C, l); // jmp *
    if has_play {
        a.op(&[0xA5, 0x01, 0x48]); // lda $01, pha
        a.lda_i(bank);
        a.sta(0x01);
        a.abs(0x20, t.play);
        a.op(&[0x68]); // pla
        a.sta(0x01);
        a.abs(0xAD, 0xDC0D); // lda $dc0d (bestätigen)
        a.abs(0x4C, 0xEA81); // Register zurück, rti
    }
    debug_assert!(a.b.len() <= 256);
    a.b.resize(256, 0);
    a.b
}

/// Freie Seite für den Abspieler: außerhalb des Stücks, des PRG, der ROMs und der unteren 1 KB. Zuerst
/// knapp unter $A000 (manche Stücke kopieren sich bei `init` nach $C000, obwohl der Kopf nichts davon sagt),
/// dann $C000–$CFFF, zuletzt der Bildschirm. Nennt der Kopf freie Seiten, nur dort, wenn es geht.
fn free_page(load: u16, end: u32, prg_end: u32, reloc: (u8, u8)) -> Option<u8> {
    let free = |p: u32| {
        let (s, e) = (p << 8, (p << 8) + 0x100);
        let hit = |a: u32, b: u32| s < b && a < e;
        !hit(load as u32, end) && !hit(BASIC_START as u32, prg_end)
    };
    let order = || {
        (0x08..=0x9F)
            .rev()
            .chain(0xC0..=0xCF)
            .chain((0x04..=0x07).rev())
            .filter(|&p| free(p))
    };
    let (start, pages) = (reloc.0 as u32, reloc.1 as u32);
    if start != 0
        && start != 0xFF
        && pages > 0
        && let Some(p) = order().find(|&p| (start..start + pages).contains(&p))
    {
        return Some(p as u8);
    }
    order().next().map(|p| p as u8)
}

/// Baut aus einer PSID/RSID-Datei ein PRG, das Stück `song` (1-basiert) abspielt.
pub fn to_prg(sid: &[u8], song: u16) -> Result<Vec<u8>> {
    let t = parse(sid)?;
    if t.basic {
        bail!(tr!(
            "Dieses RSID-Stück braucht BASIC und lässt sich auf diesem Gerät nicht abspielen.",
            "This RSID tune needs BASIC and cannot be played on this device."
        ));
    }
    let end = t.load as u32 + t.data.len() as u32;
    if t.load < 0x0400 || end > 0x10000 {
        bail!(tr!(
            "Ladeadresse des Stücks wird nicht unterstützt.",
            "The tune's load address is not supported."
        ));
    }
    let song = song.clamp(1, t.songs);
    let lines = vec![
        petscii_line("BREADBIN SID"),
        Vec::new(),
        petscii_line(&t.title),
        petscii_line(&t.author),
        petscii_line(&t.released),
        Vec::new(),
        petscii_line(&format!("SONG {song}/{}", t.songs)),
    ];
    let mut msg = Vec::new();
    for l in lines {
        msg.extend(l);
        msg.push(13);
    }
    msg.push(0);
    let stub_len = stub(0, 0, 0).len() as u16;
    let text_addr = BASIC_START + stub_len;
    let driver_src = text_addr + msg.len() as u16;
    let data_src = driver_src + 256;
    let prg_end = data_src as u32 + t.data.len() as u32;
    if prg_end > PRG_LIMIT {
        bail!(tr!(
            "Das Stück ist zu groß für den eingebauten Abspieler.",
            "The tune is too large for the built-in player."
        ));
    }
    let Some(page) = free_page(t.load, end, prg_end, t.reloc) else {
        bail!(tr!(
            "Neben diesem Stück ist kein Platz für den Abspieler frei.",
            "There is no free room for the player next to this tune."
        ));
    };
    let mut prg = BASIC_START.to_le_bytes().to_vec();
    prg.extend(stub(text_addr, driver_src, page));
    prg.extend(&msg);
    prg.extend(driver(&t, song, page, data_src));
    prg.extend(&t.data);
    Ok(prg)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn psid(load: u16, init: u16, play: u16, data: &[u8]) -> Vec<u8> {
        let mut d = vec![0u8; 0x7C];
        d[0..4].copy_from_slice(b"PSID");
        d[4..6].copy_from_slice(&2u16.to_be_bytes());
        d[6..8].copy_from_slice(&0x7Cu16.to_be_bytes());
        d[0x0A..0x0C].copy_from_slice(&init.to_be_bytes());
        d[0x0C..0x0E].copy_from_slice(&play.to_be_bytes());
        d[0x0E..0x10].copy_from_slice(&3u16.to_be_bytes());
        d[0x10..0x12].copy_from_slice(&1u16.to_be_bytes());
        d[0x16..0x1A].copy_from_slice(b"Test");
        d.extend(load.to_le_bytes());
        d.extend(data);
        d
    }

    #[test]
    fn kopf_mit_ladeadresse_in_den_daten() {
        let t = parse(&psid(0x1000, 0, 0x1003, &[1, 2, 3])).unwrap();
        assert_eq!(
            (t.load, t.init, t.play, t.songs),
            (0x1000, 0x1000, 0x1003, 3)
        );
        assert_eq!(t.data, vec![1, 2, 3]);
        assert_eq!(t.title, "Test");
    }

    #[test]
    fn prg_aufbau() {
        let data = vec![0xEA; 0x1234];
        let prg = to_prg(&psid(0x1000, 0x1000, 0x1003, &data), 2).unwrap();
        assert_eq!(&prg[0..2], &[0x01, 0x08]);
        assert!(prg.ends_with(&data));
        // SYS 2061 und Sprung auf die Abspielerseite $9F
        assert_eq!(&prg[6..11], &[0x9E, b'2', b'0', b'6', b'1']);
        assert!(prg.windows(3).any(|w| w == [0x4C, 0x00, 0x9F]));
        // Stück 2 → lda #1 vor jsr init
        assert!(
            prg.windows(7)
                .any(|w| w == [0xA9, 1, 0xA2, 0, 0xA0, 0, 0x20])
        );
    }

    #[test]
    fn seite_ausserhalb_des_stuecks() {
        assert_eq!(free_page(0x1000, 0x2000, 0x3000, (0, 0)), Some(0x9F));
        assert_eq!(free_page(0x1000, 0xA000, 0x3000, (0, 0)), Some(0xC0));
        assert_eq!(free_page(0x0800, 0xD000, 0x0900, (0, 0)), Some(0x07));
        // Kopf nennt $0800–$0FFF als frei (unterhalb des PRG-Endes liegt nur $0F)
        assert_eq!(free_page(0x2000, 0x3000, 0x0E80, (0x08, 0x08)), Some(0x0F));
        // Angabe unbrauchbar → wie ohne
        assert_eq!(free_page(0x2000, 0x3000, 0x0E80, (0xA0, 0x10)), Some(0x9F));
        assert_eq!(bank(0x1000, 0x2000), 0x37);
        assert_eq!(bank(0x9000, 0xB000), 0x36);
        assert_eq!(bank(0xC000, 0xD800), 0x34);
        assert_eq!(bank(0xE000, 0xF000), 0x35);
    }

    #[test]
    fn zu_gross_und_basic() {
        let big = vec![0; 0xC800];
        assert!(to_prg(&psid(0x1000, 0, 0x1003, &big), 1).is_err());
        let mut r = psid(0x1000, 0, 0, &[0x60]);
        r[0..4].copy_from_slice(b"RSID");
        r[0x77] = 2;
        assert!(to_prg(&r, 1).is_err());
    }
}
