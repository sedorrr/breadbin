//! VC20: Speicherstufe und Modulart vorschlagen, Aufruf für `xvic` bilden.
//!
//! Alles hier ist ein *Vorschlag*: `$1001` ist auch die Ladeadresse von C16/Plus/4,
//! und wie viel Speicher ein Programm zur Laufzeit braucht, steht nicht in der Datei. Die Angabe des
//! Nutzers geht immer vor.
//!
//! Verhalten von VICE 3.9 (`xvic`, nachgemessen, siehe Test `gegen_echtes_xvic`):
//! - `-memory` kennt none/3k/8k/16k/24k/all (= 35 KB) oder einzelne Blöcke; +32K ist `1,2,3,5`.
//! - Der Autostart lädt mit `,8`, also an den BASIC-Anfang der eingestellten Speicherstufe. Bei
//!   anderen Ladeadressen (z. B. `$1000`) braucht es `+basicload` (lädt mit `,8,1`).
//! - Moduldateien startet `-autostart` nicht (nur CRT), sie brauchen `-cart2/4/6/A/B`.
//! - Rohe Module ohne Ladeadresse landen immer bei `$A000`, egal welche Option, und krumme Größen
//!   lehnt VICE ab. Deshalb gibt [`module_parts`] immer PRG-Teile in passender Größe zurück.
//!
//! In Sammlungen wie TOSEC heißen auch rohe Module `.crt`, mit oder ohne Ladeadresse; der Block steht
//! dann im Namen (`[6000]`), ebenso ein nötiger Startbefehl (`[SYS 32592]`).

use crate::db::{Details, Location};
use crate::tr;
use anyhow::{Context, Result, bail};
use rusqlite::Connection;
use std::path::Path;

/// Speichererweiterung.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Memory {
    /// Ohne Erweiterung.
    None,
    K3,
    K8,
    K16,
    K24,
    /// 24 KB und Block 5 (`$A000`).
    K32,
    /// Alles: 32 KB und die 3 KB ab `$0400`.
    K35,
    /// Nur Block 5 (8 KB ab `$A000`): Programme, die ein Modul in den Speicher laden. Der BASIC-Anfang bleibt bei `$1001`.
    B5,
}

impl Memory {
    pub const ALL: [Memory; 8] = [
        Memory::None,
        Memory::K3,
        Memory::K8,
        Memory::K16,
        Memory::K24,
        Memory::K32,
        Memory::K35,
        Memory::B5,
    ];

    /// Kennung zum Speichern.
    pub fn key(self) -> &'static str {
        match self {
            Memory::None => "none",
            Memory::K3 => "3k",
            Memory::K8 => "8k",
            Memory::K16 => "16k",
            Memory::K24 => "24k",
            Memory::K32 => "32k",
            Memory::K35 => "35k",
            Memory::B5 => "b5",
        }
    }

    pub fn from_key(key: &str) -> Option<Memory> {
        let k = key.trim().to_ascii_lowercase();
        Self::ALL.into_iter().find(|m| m.key() == k)
    }

    /// Wert für `xvic -memory`.
    pub fn vice(self) -> &'static str {
        match self {
            Memory::K32 => "1,2,3,5",
            Memory::K35 => "all",
            Memory::B5 => "5",
            m => m.key(),
        }
    }

    /// Bezeichnung für Meldungen, wie in [`crate::db::PLATFORMS`].
    pub fn label(self) -> &'static str {
        let models = crate::db::platform("vc20").models;
        models
            .iter()
            .find(|m| m.0 == self.key())
            .map_or("", |m| m.1)
    }

    /// Belegte RAM-Blöcke (0 = 3 KB ab `$0400`, 1–3 = je 8 KB ab `$2000`, 5 = 8 KB ab `$A000`).
    pub fn blocks(self) -> &'static [u8] {
        match self {
            Memory::None => &[],
            Memory::K3 => &[0],
            Memory::K8 => &[1],
            Memory::K16 => &[1, 2],
            Memory::K24 => &[1, 2, 3],
            Memory::K32 => &[1, 2, 3, 5],
            Memory::K35 => &[0, 1, 2, 3, 5],
            Memory::B5 => &[5],
        }
    }

    /// BASIC-Anfang bei dieser Stufe (mit 8 KB und mehr zählen die 3 KB ab `$0400` nicht mehr).
    pub fn basic_start(self) -> u16 {
        match self {
            Memory::None | Memory::B5 => 0x1001,
            Memory::K3 => 0x0401,
            _ => 0x1201,
        }
    }
}

/// Speicherbereich, in den ein Modul eingeblendet wird.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Block {
    B2000,
    B4000,
    B6000,
    BA000,
    BB000,
}

impl Block {
    pub const ALL: [Block; 5] = [
        Block::B2000,
        Block::B4000,
        Block::B6000,
        Block::BA000,
        Block::BB000,
    ];

    pub fn address(self) -> u16 {
        match self {
            Block::B2000 => 0x2000,
            Block::B4000 => 0x4000,
            Block::B6000 => 0x6000,
            Block::BA000 => 0xA000,
            Block::BB000 => 0xB000,
        }
    }

    pub fn from_address(addr: u16) -> Option<Block> {
        Self::ALL.into_iter().find(|b| b.address() == addr)
    }

    /// Block zu einer Dateiendung roher Module (`.20`, `.40`, `.60`, `.a0`, `.b0`).
    pub fn from_ext(ext: &str) -> Option<Block> {
        Some(match ext.to_ascii_lowercase().as_str() {
            "20" => Block::B2000,
            "40" => Block::B4000,
            "60" => Block::B6000,
            "a0" => Block::BA000,
            "b0" => Block::BB000,
            _ => return None,
        })
    }

    fn option(self) -> &'static str {
        match self {
            Block::B2000 => "-cart2",
            Block::B4000 => "-cart4",
            Block::B6000 => "-cart6",
            Block::BA000 => "-cartA",
            Block::BB000 => "-cartB",
        }
    }

    /// Größter Teil, der hier hineinpasst.
    fn max(self) -> usize {
        if self == Block::BB000 { 0x1000 } else { 0x2000 }
    }

    /// Wohin ein Modul weitergeht, das größer als dieser Block ist (nach `$6000` folgt `$A000`).
    fn next(self) -> Option<Block> {
        match self {
            Block::B2000 => Some(Block::B4000),
            Block::B4000 => Some(Block::B6000),
            Block::B6000 => Some(Block::BA000),
            Block::BA000 | Block::BB000 => None,
        }
    }
}

// ---------------------------------------------------------------- Erkennen

/// CRT-Datei für den VC20 (eigene Kennung im Kopf, anders als beim C64).
pub fn is_crt(data: &[u8]) -> bool {
    data.starts_with(b"VIC20 CARTRIDGE ")
}

/// TAP mit Rechnerbyte „VC20“ im Kopf. Viele Aufnahmen tragen dort trotzdem 0 (C64).
pub fn is_tap(data: &[u8]) -> bool {
    data.len() >= 20 && data.starts_with(b"C64-TAPE-RAW") && data[13] == 1
}

/// Was in der Datei steckt.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    /// Programm mit dieser Ladeadresse.
    Program { load: u16 },
    /// Modul ohne CRT-Kopf. `autostart`: trägt die Kennung `A0CBM`. Ohne sie ist es ein Teil eines
    /// größeren Moduls oder braucht einen SYS-Befehl.
    Module { block: Block, autostart: bool },
    /// CRT-Datei, VICE liest alles Nötige selbst.
    Crt,
}

/// Worauf die vorgeschlagene Speicherstufe beruht.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Basis {
    /// Angabe im Dateinamen, z. B. „(+8K)“.
    Name,
    /// Ladeadresse und Länge des Programms.
    LoadAddress,
    /// Module laufen in der Regel ohne Erweiterung.
    Module,
    /// Ladeadresse und Länge passen zu keiner Stufe – womöglich kein VC20-Programm.
    Guess,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Suggestion {
    pub kind: Kind,
    pub memory: Memory,
    pub basis: Basis,
}

/// Vorschlag für eine PRG-, Modul- oder CRT-Datei. `None` bei anderen Dateien (Disketten, Bänder)
/// und bei leeren.
pub fn suggest(name: &str, data: &[u8]) -> Option<Suggestion> {
    let from_name = memory_from_name(name);
    let ext = extension(name);
    let kind = if is_crt(data) {
        Kind::Crt
    } else if let Some(block) = raw_module_block(name, data) {
        module_kind(block, body(block, data, false))?
    } else if ext == "prg" && data.len() > 2 {
        let load = u16::from_le_bytes([data[0], data[1]]);
        match Block::from_address(load) {
            Some(block) if looks_like_module(block, &data[2..]) => module_kind(block, &data[2..])?,
            _ => Kind::Program { load },
        }
    } else {
        return None;
    };
    let (memory, basis) = match (from_name, kind) {
        (Some(m), _) => (m, Basis::Name),
        (None, Kind::Program { load }) => memory_for_program(load, data.len() - 2),
        (None, _) => (Memory::None, Basis::Module),
    };
    Some(Suggestion {
        kind,
        memory,
        basis,
    })
}

/// Block einer rohen Moduldatei (`.20` … `.b0` oder `.crt` ohne CRT-Kopf). Bei `.crt` zählt zuerst die
/// Angabe im Namen, dann die Startkennung, dann die Ladeadresse.
pub fn raw_module_block(name: &str, data: &[u8]) -> Option<Block> {
    let ext = extension(name);
    if ext != "crt" {
        return Block::from_ext(&ext);
    }
    if is_crt(data) || data.starts_with(b"C64 CARTRIDGE") {
        return None;
    }
    let load = load_block(data);
    let body = if load.is_some() { &data[2..] } else { data };
    // Ohne Angabe liegen die Teile vor `$A000` lückenlos davor.
    let by_signature = || match signature_part(body)? {
        0 if load == Some(Block::BB000) => None,
        0 => Some(Block::BA000),
        1 => Some(Block::B6000),
        2 => Some(Block::B4000),
        _ => Some(Block::B2000),
    };
    block_tag(name)
        .map(|(b, _)| b)
        .or_else(by_signature)
        .or(load)
}

/// Blockangabe in Klammern im Dateinamen, z. B. `[A000]`, samt Fundstelle.
fn block_tag(name: &str) -> Option<(Block, std::ops::Range<usize>)> {
    let n = name.to_ascii_lowercase();
    Block::ALL.into_iter().find_map(|b| {
        let tag = format!("[{:04x}]", b.address());
        n.find(&tag).map(|at| (b, at..at + tag.len()))
    })
}

/// Startbefehl im Dateinamen: `[SYS 32592]`. Module ohne Startkennung brauchen ihn.
pub fn sys_from_name(name: &str) -> Option<u16> {
    let n = name.to_ascii_lowercase();
    let (_, rest) = n.split_once("[sys")?;
    rest.split_once(']')?.0.trim().parse().ok()
}

fn extension(name: &str) -> String {
    name.rsplit_once('.')
        .map(|(_, e)| e.to_ascii_lowercase())
        .unwrap_or_default()
}

/// `A0CBM` ab `$A004`: Der KERNAL startet das Modul beim Einschalten.
const SIGNATURE: [u8; 5] = [0x41, 0x30, 0xC3, 0xC2, 0xCD];

/// Der wievielte 8-KB-Teil trägt die Startkennung? Er gehört nach `$A000`. `data` ohne Ladeadresse.
fn signature_part(data: &[u8]) -> Option<usize> {
    data.chunks(0x2000)
        .take(4)
        .position(|c| c.get(4..9) == Some(&SIGNATURE[..]))
}

/// Startet das Modul von selbst? `$B000` prüft der KERNAL nicht.
fn has_signature(block: Block, data: &[u8]) -> bool {
    block != Block::BB000 && signature_part(data).is_some()
}

fn module_kind(block: Block, body: &[u8]) -> Option<Kind> {
    (!body.is_empty()).then(|| Kind::Module {
        block,
        autostart: has_signature(block, body),
    })
}

/// PRG an einer Moduladresse: bei `$A000`/`$B000` immer ein Modul (dort liegt sonst kein RAM), darunter
/// nur mit Startkennung oder in ganzen 4-KB-Schritten – sonst ist es eher ein Programm für 8 KB und mehr.
fn looks_like_module(block: Block, body: &[u8]) -> bool {
    matches!(block, Block::BA000 | Block::BB000)
        || has_signature(block, body)
        || (!body.is_empty() && body.len().is_multiple_of(0x1000))
}

/// Kleinste Stufe, in der ein Programm mit dieser Ladeadresse und Länge Platz hat.
fn memory_for_program(load: u16, len: usize) -> (Memory, Basis) {
    let end = load as usize + len;
    let by_end = match end {
        0..=0x4000 => Memory::K8,
        0x4001..=0x6000 => Memory::K16,
        0x6001..=0x8000 => Memory::K24,
        _ => Memory::K32,
    };
    match load {
        // Das eingebaute RAM reicht bis $1FFF (Bildschirm ab $1E00, den manche Spiele mitladen).
        0x0400..=0x0FFF if end <= 0x2000 => (Memory::K3, Basis::LoadAddress),
        0x1000..=0x11FF if end <= 0x2000 => (Memory::None, Basis::LoadAddress),
        0x1200..=0x7FFF if end <= 0x8000 => (by_end, Basis::LoadAddress),
        // $1001 und länger als das RAM: eher C16/Plus/4. $0801: C64.
        0x0400..=0x0FFF => (Memory::K35, Basis::Guess),
        0x1000..=0x7FFF => (by_end, Basis::Guess),
        _ => (Memory::None, Basis::Guess),
    }
}

/// Speicherangabe im Dateinamen: „+8K“, „(16k)“, „[3K]“, „8K expansion“, „unexpanded“. Eine nackte
/// Größe wie „Spiel 8K“ zählt nicht, sie meint oft die Länge des Programms.
pub fn memory_from_name(name: &str) -> Option<Memory> {
    let n = name.to_ascii_lowercase();
    if n.contains("unexp") {
        return Some(Memory::None);
    }
    // TOSEC: „[use memory setting block 5]“
    if n.contains("memory setting block 5]") {
        return Some(Memory::B5);
    }
    let b = n.as_bytes();
    let mut i = 0;
    while i < b.len() {
        if !b[i].is_ascii_digit() {
            i += 1;
            continue;
        }
        let start = i;
        while i < b.len() && b[i].is_ascii_digit() {
            i += 1;
        }
        if b.get(i) != Some(&b'k') {
            continue;
        }
        let Some(m) = Memory::from_key(&n[start..=i]) else {
            continue;
        };
        let before = n[..start].trim_end();
        let after = n[i + 1..].strip_prefix('b').unwrap_or(&n[i + 1..]);
        // „+8Kleine Spiele“ ist keine Angabe
        if after.starts_with(|c: char| c.is_alphanumeric()) {
            continue;
        }
        let plus = before.ends_with('+');
        let bracket = before.ends_with(['(', '[']) && after.starts_with([')', ']']);
        let rest = after.trim_start_matches([' ', '-', '_']);
        let word = ["exp", "ram", "erw"].iter().any(|w| rest.starts_with(w));
        if plus || bracket || word {
            return Some(m);
        }
    }
    None
}

/// Teil eines auf mehrere Dateien verteilten Moduls: gemeinsamer Name (klein) und Block, z. B.
/// „Omega Race-6000.prg“ und „Omega Race-a000.prg“ oder „Spiel.60“ und „Spiel.a0“. So lassen sich die
/// Teile im selben Ordner zusammenfinden.
pub fn module_part_name(name: &str) -> Option<(String, Block)> {
    let (stem, ext) = name.rsplit_once('.')?;
    let ext = ext.to_ascii_lowercase();
    let stem = stem.to_lowercase();
    let clean = |s: &str| s.trim_end_matches([' ', '-', '_', '.', '$']).to_string();
    if (ext == "crt" || ext == "prg")
        && let Some((b, at)) = block_tag(name)
    {
        let rest = format!("{}{}", &name[..at.start], &name[at.end..name.len() - 4]);
        let base = clean(&rest.to_lowercase());
        return Some((base, b)).filter(|(s, _)| !s.is_empty());
    }
    if let Some(b) = Block::from_ext(&ext) {
        return Some((clean(&stem), b)).filter(|(s, _)| !s.is_empty());
    }
    if ext != "prg" {
        return None;
    }
    let inner = stem.trim_end_matches([')', ']']);
    for b in Block::ALL {
        let Some(rest) = inner.strip_suffix(&format!("{:04x}", b.address())) else {
            continue;
        };
        // Davor muss ein Trenner stehen, sonst ist es ein Titel wie „spiel2000“.
        let base = rest.trim_end_matches(['(', '[', '$']);
        if (base.len() < rest.len() || rest.ends_with(['-', '_', ' ', '.']))
            && !clean(base).is_empty()
        {
            return Some((clean(base), b));
        }
    }
    None
}

// ---------------------------------------------------------------- Aufruf

/// Blockadresse in den ersten zwei Bytes, sofern dort nicht schon das Modul selbst beginnt (dann steht die
/// Startkennung vier Bytes nach dem Dateianfang).
fn load_block(data: &[u8]) -> Option<Block> {
    if data.get(4..9) == Some(&SIGNATURE[..]) {
        return None;
    }
    Block::from_address(u16::from_le_bytes([*data.first()?, *data.get(1)?]))
}

/// Inhalt ohne Ladeadresse. Ein PRG hat immer eine, rohe Dateien nur manchmal. Weicht sie vom Block ab
/// (kommt bei falsch benannten Kopien vor), zählt sie nur, wenn die Länge für zwei Extrabytes spricht.
fn body(block: Block, data: &[u8], prg: bool) -> &[u8] {
    let has = match load_block(data) {
        // Genau volle Bausteine tragen keine Ladeadresse, auch wenn sie zufällig so anfangen (Lunar Leeper), es sei
        // denn, die Startkennung liegt zwei Bytes weiter hinten.
        Some(_) if data.len().is_multiple_of(0x1000) => data.get(6..11) == Some(&SIGNATURE[..]),
        Some(b) => b == block || data.len() % 0x100 == 2,
        None => false,
    };
    if data.len() >= 2 && (prg || has) {
        &data[2..]
    } else {
        data
    }
}

/// Dateien „[for sd-cart]“ sind mitsamt Ladeadresse auf volle Bausteine gekürzt, anders als andere rohe Module dieser Größe.
pub fn sd_cart_file(name: &str, data: &[u8]) -> bool {
    name.to_ascii_lowercase().contains("[for sd-cart]") && load_block(data).is_some()
}

/// So viel darf hinter dem Modul noch stehen: Reste aufgerundeter Diskettenblöcke (254 Bytes).
const MAX_TAIL: usize = 253;

/// Zerlegt eine Moduldatei in Teile, die `xvic` richtig einblendet: je Block ein PRG mit
/// Ladeadresse, mit `$FF` auf 2, 4 oder 8 KB aufgefüllt. `prg`: Die Datei ist ein PRG, die ersten zwei
/// Bytes sind also die Ladeadresse. Steht die Startkennung vorn und folgt noch ein Teil, gehört der nach
/// `$6000` (so liegen 16-KB-Module in manchen Sammlungen). Kleine Reste am Ende fallen weg. `None`, wenn das Modul leer ist oder nicht hineinpasst.
pub fn module_parts(block: Block, data: &[u8], prg: bool) -> Option<Vec<(Block, Vec<u8>)>> {
    let mut rest = body(block, data, prg);
    if rest.is_empty() {
        return None;
    }
    let signed = signature_part(rest).filter(|_| block != Block::BB000);
    let mut out: Vec<(Block, Vec<u8>)> = Vec::new();
    let mut at = Some(block);
    while !rest.is_empty() && (out.is_empty() || rest.len() > MAX_TAIL) {
        // Der Teil mit der Startkennung gehört nach $A000, auch wenn davor eine Lücke bleibt
        // (Atari-Module: $2000 und $A000).
        let b = if signed == Some(out.len()) {
            Block::BA000
        } else {
            at?
        };
        if out.iter().any(|(x, _)| *x == b) {
            return None;
        }
        let (part, tail) = rest.split_at(rest.len().min(b.max()));
        let size = part.len().next_power_of_two().max(0x0800);
        let mut file = b.address().to_le_bytes().to_vec();
        file.extend_from_slice(part);
        file.resize(size + 2, 0xFF);
        // Ein 4-KB-Baustein erscheint in seinem 8-KB-Block zweimal, manche Spiele springen in das zweite Bild
        // (Cannonball Blitz). Bei $A000 nicht: Dort kann ein eigener Teil für $B000 folgen.
        if size == 0x1000 && !matches!(b, Block::BA000 | Block::BB000) {
            file.extend_from_within(2..);
        }
        out.push((b, file));
        rest = tail;
        at = match b {
            Block::BA000 if signed == Some(0) => Some(Block::B6000),
            _ => b.next(),
        };
    }
    Some(out)
}

/// Was `xvic` starten soll.
#[derive(Debug, Clone, Copy)]
pub enum Start<'a> {
    /// PRG, Diskette, Band oder CRT. `load`: Ladeadresse eines PRG.
    Autostart { load: Option<u16> },
    /// Teile eines Moduls aus [`module_parts`], schon als Dateien abgelegt. `sys`: Startbefehl für
    /// Module ohne Startkennung, siehe [`sys_from_name`].
    Module {
        parts: &'a [(Block, &'a Path)],
        sys: Option<u16>,
    },
}

/// Argumente für `xvic`, die vor den Optionen des Nutzers stehen (VICE wertet der Reihe nach aus, das Letzte gilt).
/// Bei [`Start::Autostart`] gehört dahinter noch `-autostart <Datei>`, Module sind damit vollständig.
pub fn xvic_args(memory: Memory, start: Start) -> Vec<String> {
    let mut a = vec!["-memory".to_string(), memory.vice().to_string()];
    match start {
        Start::Autostart { load } => {
            if let Some(load) = load {
                // BASIC-Programme an den BASIC-Anfang schieben lassen, alles andere fest laden.
                let basic = Memory::ALL.iter().any(|m| m.basic_start() == load);
                a.push(if basic { "-basicload" } else { "+basicload" }.into());
            }
        }
        Start::Module { parts, sys } => {
            if let Some(sys) = sys {
                a.push("-keybuf".into());
                a.push(format!("sys{sys}\\x0d"));
            }
            for (block, file) in parts {
                a.push(block.option().into());
                a.push(file.to_string_lossy().into_owned());
            }
        }
    }
    a
}

// ---------------------------------------------------------------- Bibliothek

/// Ursprünglicher Dateiname eines Fundorts (im ZIP der des Mitglieds).
pub fn original_name(loc: &Location) -> &str {
    let p = if loc.member.is_empty() {
        &loc.path
    } else {
        &loc.member
    };
    p.rsplit(['/', '\\']).next().unwrap_or(p)
}

/// Module, deren Startbefehl nicht im Namen steht (in VICE geprüft).
const KNOWN_SYS: [(&str, u16); 1] = [
    // Baldor's Castle [24K][2000][B]: derselbe Inhalt wie „[16K][SYS 20182]“, nur aufgefüllt.
    ("6e7e19b4b1d7d390e400a268d46379e8af4dbb83", 20182),
];

/// Startbefehl eines Moduls ohne Startkennung: aus dem Namen, sonst aus [`KNOWN_SYS`].
pub fn module_sys(sha1: &str, name: &str) -> Option<u16> {
    sys_from_name(name).or_else(|| KNOWN_SYS.iter().find(|k| k.0 == sha1).map(|k| k.1))
}

/// Umgewandelte Bandspiele (Scram 20, Bewitched) beginnen mit `CLI` und erwarten einen fertig eingerichteten Rechner. Beim
/// Einschalten springt der KERNAL aber vor jeder Einrichtung ins Modul, und der Bildschirm bleibt schwarz. Dann wird
/// die Startkennung in der Kopie gelöscht und das Modul per SYS gestartet. Liefert die Einsprungadresse.
pub fn start_after_boot(parts: &mut [(Block, Vec<u8>)]) -> Option<u16> {
    const CLI: u8 = 0x58;
    let (_, d) = parts
        .iter_mut()
        .find(|(b, d)| *b == Block::BA000 && d.get(6..11) == Some(&SIGNATURE[..]))?;
    let entry = u16::from_le_bytes([d[2], d[3]]);
    let at = usize::from(entry.checked_sub(0xA000)?) + 2;
    if d.get(at) != Some(&CLI) {
        return None;
    }
    d[6] = 0;
    Some(entry)
}

/// Startet das zerlegte Modul von selbst (Startkennung bei `$A000`)?
pub fn starts_itself(parts: &[(Block, Vec<u8>)]) -> bool {
    parts
        .iter()
        .any(|(b, d)| *b == Block::BA000 && d.get(6..11) == Some(&SIGNATURE[..]))
}

/// Gehören zwei Namen aus [`module_part_name`] zum selben Modul? Vertippte Klammern wie „(PAL][6000]“ zählen nicht.
fn same_set(a: &str, b: &str) -> bool {
    let plain = |s: &str| s.replace('[', "(").replace(']', ")");
    plain(a) == plain(b)
}

/// Die übrigen Teile eines auf mehrere Dateien verteilten Moduls: Prüfsumme und Dateiname. Sie liegen im selben Ordner
/// derselben Quelle und heißen bis auf die Blockangabe gleich.
pub fn sibling_parts(conn: &Connection, loc: &Location) -> Result<Vec<(String, String)>> {
    let Some((key, block)) = module_part_name(original_name(loc)) else {
        return Ok(Vec::new());
    };
    let folder = |p: &str| p.rfind('/').map_or(String::new(), |i| p[..i].to_string());
    let here = folder(&loc.path);
    let mut st = conn.prepare(
        "SELECT f.sha1, f.path, f.member FROM files f JOIN contents c ON c.sha1 = f.sha1
         WHERE f.source_id = ? AND c.format IN ('CRT', 'PRG') ORDER BY f.path, f.member",
    )?;
    let rows = st.query_map([loc.source_id], |r| {
        Ok((
            r.get::<_, String>(0)?,
            r.get::<_, String>(1)?,
            r.get::<_, String>(2)?,
        ))
    })?;
    let mut out: Vec<(String, String)> = Vec::new();
    let mut seen = vec![block];
    for row in rows {
        let (sha1, path, member) = row?;
        if folder(&path) != here {
            continue;
        }
        let file = if member.is_empty() { &path } else { &member };
        let name = file.rsplit(['/', '\\']).next().unwrap_or(file);
        if let Some((k, b)) = module_part_name(name)
            && same_set(&k, &key)
            && !seen.contains(&b)
        {
            seen.push(b);
            out.push((sha1, name.to_string()));
        }
    }
    Ok(out)
}

/// Ein Modul mit allen Teilen, fertig zum Einblenden.
#[derive(Debug, Clone, PartialEq)]
pub struct Module {
    /// Teile aus [`module_parts`].
    pub parts: Vec<(Block, Vec<u8>)>,
    /// Startbefehl, wenn das Modul nicht von selbst startet.
    pub sys: Option<u16>,
}

/// Sucht zu einem rohen Modul (`data`) alle Teile zusammen; `read` liefert den Inhalt zu einer Prüfsumme. `None`: Die
/// Datei ist kein rohes Modul.
pub fn module(
    conn: &Connection,
    d: &Details,
    data: &[u8],
    read: &dyn Fn(&str) -> Result<Vec<u8>>,
) -> Result<Option<Module>> {
    let format = d.row.format.as_str();
    // Block und Startbefehl stehen im ursprünglichen Namen, die Kopie heißt anders.
    let Some((loc, name, block)) = d.locations.iter().find_map(|l| {
        let name = original_name(l);
        let block = match format {
            "CRT" => raw_module_block(name, data)?,
            "PRG" => match suggest("x.prg", data)?.kind {
                Kind::Module { block, .. } => block,
                _ => return None,
            },
            _ => return None,
        };
        Some((l, name, block))
    }) else {
        return Ok(None);
    };
    let mut parts = module_parts(block, data, format == "PRG" || sd_cart_file(name, data))
        .with_context(damaged)?;
    let mut autostart = starts_itself(&parts);
    for (sha1, name) in sibling_parts(conn, loc)? {
        let prg = crate::db::details(conn, &sha1)?.row.format == "PRG";
        let data = read(&sha1)?;
        let block = if prg {
            module_part_name(&name).map(|x| x.1)
        } else {
            raw_module_block(&name, &data)
        };
        for part in block
            .and_then(|b| module_parts(b, &data, prg || sd_cart_file(&name, &data)))
            .unwrap_or_default()
        {
            if !parts.iter().any(|p| p.0 == part.0) {
                parts.push(part);
            }
        }
        autostart = starts_itself(&parts);
    }
    let sys = if autostart {
        start_after_boot(&mut parts)
    } else {
        module_sys(&d.row.sha1, name)
    };
    if !autostart && sys.is_none() && !parts.iter().any(|p| p.0 == Block::BA000) {
        bail!(tr!(
            "Das ist nur ein Teil eines Moduls. Der andere Teil (meist für $A000) liegt nicht im selben Ordner.",
            "This is only one part of a cartridge. The other part (usually for $A000) is not in the same folder."
        ));
    }
    Ok(Some(Module { parts, sys }))
}

fn damaged() -> String {
    tr!(
        "Das Modul ist beschädigt oder zu groß für den VC20.",
        "The cartridge is damaged or too large for the VIC-20."
    )
}

/// Zerlegt eine CRT-Datei mit VC20-Kopf in Teile wie [`module_parts`]. Das ältere VICE in BMC64 kennt dieses Format nicht.
/// Geht nur bei einfachen Modulen, nicht bei solchen mit umschaltbaren Bänken.
pub fn crt_module(data: &[u8]) -> Result<Module> {
    let word = |at: usize| Some(u16::from_be_bytes([*data.get(at)?, *data.get(at + 1)?]));
    let mut at = data
        .get(0x10..0x14)
        .map(|b| u32::from_be_bytes([b[0], b[1], b[2], b[3]]) as usize)
        .with_context(damaged)?;
    let mut simple = word(0x16) == Some(0);
    let mut parts: Vec<(Block, Vec<u8>)> = Vec::new();
    while simple && data.get(at..at + 4) == Some(b"CHIP") {
        let head = |o: usize| word(at + o).with_context(damaged);
        let (bank, load, size) = (head(10)?, head(12)?, usize::from(head(14)?));
        let body = data.get(at + 16..at + 16 + size).with_context(damaged)?;
        let block = Block::from_address(load).with_context(damaged)?;
        let mut prg = load.to_le_bytes().to_vec();
        prg.extend_from_slice(body);
        let new = module_parts(block, &prg, true).with_context(damaged)?;
        simple = bank == 0 && !new.iter().any(|n| parts.iter().any(|p| p.0 == n.0));
        parts.extend(new);
        at += 16 + size;
    }
    if !simple {
        bail!(tr!(
            "Module dieser Bauart startet Breadbin nur in VICE.",
            "Breadbin launches this type of cartridge only in VICE."
        ));
    }
    if parts.is_empty() {
        bail!(damaged());
    }
    let sys = if starts_itself(&parts) {
        start_after_boot(&mut parts)
    } else {
        None
    };
    Ok(Module { parts, sys })
}

/// Teil eines Moduls für das ältere VICE in BMC64: Es nimmt nur ganze 4 KB, kleinere Bausteine erscheinen mehrfach.
pub fn whole_4k(part: &[u8]) -> Vec<u8> {
    let mut out = part.to_vec();
    while out.len() > 2 && out.len() < 0x1002 {
        out.extend_from_within(2..);
    }
    out
}

/// BASIC-Programm `10 SYS n` für die Speicherstufe: startet Module ohne Startkennung.
pub fn sys_program(memory: Memory, sys: u16) -> Vec<u8> {
    let load = memory.basic_start();
    let mut line = vec![0, 0, 10, 0, 0x9E];
    line.extend_from_slice(sys.to_string().as_bytes());
    line.push(0);
    let next = (load + line.len() as u16).to_le_bytes();
    line[..2].copy_from_slice(&next);
    line.extend_from_slice(&[0, 0]);
    let mut out = load.to_le_bytes().to_vec();
    out.extend(line);
    out
}

/// Technische Angabe für ein rohes Modul beim Einlesen, z. B. „Modul $6000, 8 KB“.
pub fn module_detail(name: &str, data: &[u8]) -> Option<String> {
    let block = raw_module_block(name, data)?;
    let parts = module_parts(block, data, sd_cart_file(name, data))?;
    let kb = body(block, data, false).len().div_ceil(1024);
    let at: Vec<String> = parts
        .iter()
        .map(|p| format!("${:04X}", p.0.address()))
        .collect();
    Some(format!("Modul {}, {kb} KB", at.join("+")))
}

/// Dateien, bei denen Name oder Ladeadresse in die Irre führen (in VICE geprüft).
const KNOWN_MEMORY: [(&str, Memory); 4] = [
    // Perils of Willy (PRG): entpackt sich über 8 KB hinaus.
    ("461ed3dfe47846cf982210d1c966ab7264a0d0f6", Memory::K16),
    // Xeno II (TAP): im Namen steht nichts.
    ("5616db7a55d0b81a59ccd12630637df26cdfbba1", Memory::K16),
    // Chariot Race (TAP): heißt „[8k]“, läuft aber nur ohne Erweiterung.
    ("0e7b7369137e8f3b7ee35b7a76c84200f2949dcf", Memory::None),
    // A.E. (D64): „use memory setting block 3,5“.
    ("66b113953248af4136850bc9e90ae14af622902b", Memory::K35),
];

/// Speicherstufe, die Breadbin ohne Angabe des Nutzers nimmt, soweit sie sich aus dem Bestand ablesen lässt:
/// Dateiname, sonst Ladeadresse und Länge eines PRG. Disketten und Bänder ohne Angabe im Namen: `None`.
pub fn auto_memory(d: &Details) -> Option<Memory> {
    if let Some((_, m)) = KNOWN_MEMORY.iter().find(|k| k.0 == d.row.sha1) {
        return Some(*m);
    }
    if let Some(m) = d
        .locations
        .iter()
        .find_map(|l| memory_from_name(original_name(l)))
    {
        return Some(m);
    }
    match d.row.format.as_str() {
        "PRG" => {
            // Die übliche Ladeadresse steht nicht dabei.
            let load = match d.row.detail.as_deref() {
                None => 0x1001,
                Some(t) => u16::from_str_radix(t.strip_prefix("Ladeadresse $")?, 16).ok()?,
            };
            Some(memory_for_program(load, (d.row.size.max(2) - 2) as usize).0)
        }
        "CRT" => Some(Memory::None),
        _ => None,
    }
}

/// Speicherstufe für den Start: Angabe des Nutzers, sonst Vorschlag aus Name oder Inhalt.
pub fn start_memory(d: &Details, data: &[u8]) -> Memory {
    Memory::from_key(&d.row.model)
        .or_else(|| auto_memory(d))
        .unwrap_or_else(|| memory_for_disk(crate::formats::first_program(&d.row.format, data)))
}

/// Ein PRG so, dass `LOAD"*",8` und `RUN` es starten: Beginnt es ein Byte vor dem BASIC-Anfang (`$1000`, `$1200`, `$0400`
/// mit führender Null), fällt dieses Byte weg. `None`, wenn es woanders hin lädt.
pub fn for_basic_start(prg: &[u8]) -> Option<Vec<u8>> {
    let load = u16::from_le_bytes([*prg.first()?, *prg.get(1)?]);
    let basic = |a: u16| Memory::ALL.iter().any(|m| m.basic_start() == a);
    if basic(load) {
        return Some(prg.to_vec());
    }
    let next = load.checked_add(1)?;
    (basic(next) && prg.get(2) == Some(&0)).then(|| {
        let mut out = next.to_le_bytes().to_vec();
        out.extend_from_slice(&prg[3..]);
        out
    })
}

// ---------------------------------------------------------------- Programme vor dem Start aufbereiten

/// Was statt der Datei selbst gestartet werden soll.
#[derive(Debug, Clone, PartialEq)]
pub enum Prepared {
    /// Geändertes PRG.
    Prg(Vec<u8>),
    /// D64 mit dem Programm und den Teilen, die es nachlädt.
    Disk(Vec<u8>),
}

/// Bereitet ein PRG für den Start auf: ergänzt einen Startbefehl aus dem Namen und legt Programme, die Teile nachladen,
/// mit diesen auf eine Diskette. `None`: Datei unverändert starten.
pub fn prepare(
    d: &Details,
    data: &[u8],
    password_for: &dyn Fn(&str) -> String,
) -> Option<Prepared> {
    if d.row.format != "PRG" || data.len() < 3 {
        return None;
    }
    let mut names = d.locations.iter().map(original_name);
    if let Some(p) = names.find_map(|n| with_sys_line(data, sys_from_name(n)?)) {
        return Some(Prepared::Prg(p));
    }
    d.locations.iter().find_map(|loc| {
        let name = original_name(loc);
        let tagged = name.to_ascii_lowercase().contains("[multipart]");
        // Ein Gerät im Netz nur fragen, wenn es einen Anlass gibt.
        if loc.source_kind == "ultimate" && !tagged && !data.windows(2).any(|w| w == LOAD_QUOTE) {
            return None;
        }
        let near = Neighbours::open(loc, password_for)?;
        let parts = find_parts(data, tagged, &near.names(), |i| near.read(i, password_for));
        if parts.is_empty() {
            return None;
        }
        let title = petscii_name(name.split(['(', '[', '.']).next().unwrap_or(name).trim());
        let mut files = vec![(title.clone(), data.to_vec())];
        files.extend(parts);
        crate::formats::make_d64(&title, &files).map(Prepared::Disk)
    })
}

/// Setzt `10 SYS n` an den Anfang eines Programms, dessen erste BASIC-Zeile ins Leere zeigt (Kassetten-Umsetzungen, deren
/// BASIC-Teil nach dem Laden abgeschnitten ist; `RUN` täte nichts). `None`, wenn das BASIC noch lebt.
fn with_sys_line(prg: &[u8], sys: u16) -> Option<Vec<u8>> {
    let load = u16::from_le_bytes([*prg.first()?, *prg.get(1)?]);
    if *prg.get(3)? != 0 {
        return None;
    }
    let memory = Memory::ALL.into_iter().find(|m| m.basic_start() == load)?;
    let line = sys_program(memory, sys).split_off(2);
    // Der Maschinencode darf nicht überschrieben werden.
    if prg.len() < line.len() + 2 || (sys >= load && sys < load + line.len() as u16) {
        return None;
    }
    let mut out = prg.to_vec();
    out[2..2 + line.len()].copy_from_slice(&line);
    Some(out)
}

/// BASIC-Token `LOAD` mit Anführungszeichen.
const LOAD_QUOTE: [u8; 2] = [0x93, b'"'];
/// Größter nachladbarer Teil: mehr RAM hat kein VC20.
const MAX_PART: u64 = 0x8002;
/// So viele Dateien hat ein Ordner höchstens, der nur zu einem Spiel gehört.
const MAX_OWN_FOLDER: usize = 20;

/// Dateien neben einem Fundort: im selben Ordner oder im selben ZIP.
struct Neighbours<'a> {
    loc: &'a Location,
    /// Pfad bzw. ZIP-Mitglied.
    paths: Vec<String>,
}

impl<'a> Neighbours<'a> {
    fn open(loc: &'a Location, password_for: &dyn Fn(&str) -> String) -> Option<Self> {
        let folder = |p: &str| p.rfind('/').map_or(String::new(), |i| p[..=i].to_string());
        let mut paths: Vec<String> = if !loc.member.is_empty() {
            let raw = Location {
                member: String::new(),
                ..loc.clone()
            };
            let data = crate::launch::read_location(&raw, password_for).ok()?;
            let mut zip = zip::ZipArchive::new(std::io::Cursor::new(data)).ok()?;
            let here = folder(&loc.member);
            (0..zip.len())
                .filter_map(|i| {
                    let f = zip.by_index(i).ok()?;
                    let name = f.name().ok()?.to_string();
                    (!f.is_dir() && f.size() <= MAX_PART && folder(&name) == here).then_some(name)
                })
                .collect()
        } else {
            let here = folder(&loc.path);
            let names: Vec<String> = if loc.source_kind == "ultimate" {
                let (mut f, _, root) =
                    crate::remote::Remote::for_location(&loc.source_location, password_for).ok()?;
                let dir = format!("{}/{here}", root.trim_end_matches('/'));
                let list = f.list(dir.trim_end_matches('/')).ok()?;
                f.quit();
                list.into_iter()
                    .filter(|e| !e.is_dir && e.size <= MAX_PART)
                    .map(|e| e.name)
                    .collect()
            } else {
                std::fs::read_dir(Path::new(&loc.source_location).join(&here))
                    .ok()?
                    .flatten()
                    .filter(|e| {
                        e.metadata()
                            .is_ok_and(|m| m.is_file() && m.len() <= MAX_PART)
                    })
                    .map(|e| e.file_name().to_string_lossy().into_owned())
                    .collect()
            };
            names.into_iter().map(|n| format!("{here}{n}")).collect()
        };
        let own = if loc.member.is_empty() {
            &loc.path
        } else {
            &loc.member
        };
        paths.retain(|p| p != own && may_be_part(file_name(p)));
        paths.sort();
        Some(Neighbours { loc, paths })
    }

    fn names(&self) -> Vec<&str> {
        self.paths.iter().map(|p| file_name(p)).collect()
    }

    fn read(&self, i: usize, password_for: &dyn Fn(&str) -> String) -> Option<Vec<u8>> {
        let mut loc = self.loc.clone();
        if loc.member.is_empty() {
            loc.path = self.paths[i].clone();
        } else {
            loc.member = self.paths[i].clone();
        }
        crate::launch::read_location(&loc, password_for).ok()
    }
}

fn file_name(path: &str) -> &str {
    path.rsplit(['/', '\\']).next().unwrap_or(path)
}

/// Kommt die Datei als nachgeladener Teil in Frage? PRG oder unbekannte Endung (`zzshark1`, `circus.f`).
fn may_be_part(name: &str) -> bool {
    let ext = extension(name);
    const OTHER: [&str; 14] = [
        "txt", "nfo", "diz", "md", "htm", "html", "pdf", "doc", "jpg", "jpeg", "png", "gif", "zip",
        "sid",
    ];
    !name.starts_with('.')
        && !OTHER.contains(&ext.as_str())
        && (ext == "prg"
            || (crate::formats::format_for_ext(&ext).is_none() && Block::from_ext(&ext).is_none()))
}

/// Name auf der Diskette: höchstens 16 Zeichen, Buchstaben ohne SHIFT.
fn petscii_name(name: &str) -> Vec<u8> {
    name.chars()
        .take(16)
        .map(|c| {
            if c.is_ascii() {
                c.to_ascii_uppercase() as u8
            } else {
                b'?'
            }
        })
        .collect()
}

/// Sucht `name` in einem Programm und liefert ihn so, wie er dort steht (manche schreiben ihn mit SHIFT). `quoted`: nur direkt
/// nach `LOAD"`. Sonst zählt auch die Kurzform mit Stern (`ZZSD2*`) und bei kurzen Namen nur mit Anführungszeichen davor.
fn referenced(program: &[u8], name: &[u8], quoted: bool) -> Option<Vec<u8>> {
    let plain = |b: u8| {
        if (0xC1..=0xDA).contains(&b) {
            b & 0x7F
        } else {
            b
        }
    };
    let hit = |len: usize, star: bool| {
        let n = &name[..len];
        (0..program.len().checked_sub(len)? + 1).find(|&i| {
            program[i..i + len]
                .iter()
                .map(|b| plain(*b))
                .eq(n.iter().copied())
                && (!star || program.get(i + len) == Some(&b'*'))
                && (!quoted || (i >= 2 && program[i - 2..i] == LOAD_QUOTE))
                && (len > 3 || (i >= 1 && program[i - 1] == b'"'))
        })
    };
    if name.is_empty() {
        return None;
    }
    if let Some(i) = hit(name.len(), false) {
        return Some(program[i..i + name.len()].to_vec());
    }
    (2..name.len())
        .any(|len| hit(len, true).is_some())
        .then(|| name.to_vec())
}

/// Teile, die ein Programm nachlädt, mit ihrem Namen auf der Diskette: alles, was es selbst oder ein schon gefundener Teil beim Namen
/// nennt. Bei `[multipart]` gehört der ganze (kleine) Ordner dazu, denn der Name kann auch im Maschinencode stecken.
fn find_parts(
    program: &[u8],
    tagged: bool,
    names: &[&str],
    read: impl Fn(usize) -> Option<Vec<u8>>,
) -> Vec<(Vec<u8>, Vec<u8>)> {
    let is_prg = |n: &str| extension(n) == "prg";
    let disk_name = |n: &str| petscii_name(if is_prg(n) { &n[..n.len() - 4] } else { n });
    let mut out: Vec<(Vec<u8>, Vec<u8>)> = Vec::new();
    let mut left: Vec<usize> = (0..names.len()).collect();
    let mut queue = vec![program.to_vec()];
    while let Some(p) = queue.pop() {
        let mut i = 0;
        while i < left.len() {
            let n = names[left[i]];
            // PRG daneben sind meist andere Spiele, die müssen ausdrücklich geladen werden.
            // Manche suchen die Teile mit „.PRG“ im Namen (Cooky).
            let quoted = is_prg(n) && !tagged;
            let hit = referenced(&p, &petscii_name(n), quoted)
                .or_else(|| referenced(&p, &disk_name(n), quoted));
            match hit {
                Some(found) => {
                    if let Some(data) = read(left.remove(i)) {
                        queue.push(data.clone());
                        out.push((found, data));
                    }
                }
                None => i += 1,
            }
        }
    }
    if tagged && names.len() <= MAX_OWN_FOLDER {
        for i in left {
            if let Some(data) = read(i) {
                out.push((disk_name(names[i]), data));
            }
        }
    }
    out
}

/// Vorschlag aus dem ersten Programm einer Diskette (Ladeadresse und Länge).
pub fn memory_for_disk(first: Option<(u16, usize)>) -> Memory {
    first.map_or(Memory::None, |(load, len)| memory_for_program(load, len).0)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn auto_args(m: Memory, extra: &[String], file: &Path, load: Option<u16>) -> Vec<String> {
        let mut a = xvic_args(m, Start::Autostart { load });
        a.extend_from_slice(extra);
        a.push("-autostart".into());
        a.push(file.to_string_lossy().into_owned());
        a
    }

    fn prg(load: u16, len: usize) -> Vec<u8> {
        let mut d = load.to_le_bytes().to_vec();
        d.resize(len + 2, 0xEA);
        d
    }

    /// 8-KB-Modul mit Startkennung, ohne Ladeadresse.
    fn module(code: &[u8]) -> Vec<u8> {
        let mut d = vec![0x09, 0xA0, 0x09, 0xA0];
        d.extend_from_slice(&SIGNATURE);
        d.extend_from_slice(code);
        d.resize(0x2000, 0xEA);
        d
    }

    fn mem(name: &str, d: &[u8]) -> (Memory, Basis) {
        let s = suggest(name, d).unwrap();
        (s.memory, s.basis)
    }

    /// CRT mit VC20-Kopf in Teile zerlegen, kleine Bausteine für das ältere VICE auf 4 KB bringen, Startprogramm.
    #[test]
    fn crt_in_teile_zerlegen() {
        let crt = |hw: u8, chips: &[(u8, u16)]| {
            let mut d = b"VIC20 CARTRIDGE \0\0\0\x40\x01\0\0".to_vec();
            d.push(hw);
            d.resize(0x40, 0);
            for (bank, at) in chips {
                d.extend(b"CHIP\0\0\x20\x10\0\0\0");
                d.push(*bank);
                d.extend(at.to_be_bytes());
                d.extend([0x20, 0]);
                let mut rom = vec![(at >> 8) as u8; 0x2000];
                if *at == 0xA000 {
                    rom[..9].copy_from_slice(b"\x09\xA0\x09\xA0A0\xC3\xC2\xCD");
                }
                d.extend(rom);
            }
            d
        };
        let m = crt_module(&crt(0, &[(0, 0x6000), (0, 0xA000)])).unwrap();
        let at: Vec<_> = m.parts.iter().map(|p| (p.0, p.1.len())).collect();
        assert_eq!(at, [(Block::B6000, 0x2002), (Block::BA000, 0x2002)]);
        assert_eq!((&m.parts[0].1[..3], m.sys), (&[0, 0x60, 0x60][..], None));
        assert!(
            crt_module(&crt(2, &[(0, 0xA000)])).is_err(),
            "andere Bauart"
        );
        assert!(crt_module(&crt(0, &[(0, 0xA000), (1, 0xA000)])).is_err());
        assert!(
            crt_module(&crt(0, &[(0, 0xA000)])[..200]).is_err(),
            "gekürzt"
        );
        assert!(crt_module(&crt(0, &[])).is_err());

        let mut klein = vec![0, 0xB0];
        klein.extend([1; 0x400]);
        klein.extend([2; 0x400]);
        let ganz = whole_4k(&klein);
        assert_eq!((ganz.len(), ganz[0x802], ganz[0x1001]), (0x1002, 1, 2));
        assert_eq!(whole_4k(&ganz), ganz);
        assert_eq!(
            sys_program(Memory::None, 45056),
            b"\x01\x10\x0C\x10\x0A\0\x9E45056\0\0\0"
        );
    }

    #[test]
    fn speicher_aus_ladeadresse_und_laenge() {
        use Basis::*;
        for (load, len, want) in [
            (0x1001, 3000, (Memory::None, LoadAddress)),
            (0x1000, 0x1000, (Memory::None, LoadAddress)),
            (0x0401, 5000, (Memory::K3, LoadAddress)),
            (0x1201, 5000, (Memory::K8, LoadAddress)),
            (0x1201, 0x2DFF, (Memory::K8, LoadAddress)), // endet genau bei $4000
            (0x1201, 0x2E00, (Memory::K16, LoadAddress)),
            (0x1201, 0x6000, (Memory::K24, LoadAddress)),
            (0x1201, 0x8000, (Memory::K32, Guess)),
            (0x1001, 12000, (Memory::K8, Guess)),  // eher C16
            (0x0801, 30000, (Memory::K35, Guess)), // eher C64
            (0xC000, 100, (Memory::None, Guess)),
        ] {
            assert_eq!(mem("x.prg", &prg(load, len)), want, "${load:04X} {len}");
        }
        assert_eq!(suggest("x.prg", &[1, 0x10]), None);
        assert_eq!(suggest("x.d64", &prg(0x1001, 10)), None);
    }

    #[test]
    fn modul_nach_dem_einschalten_starten() {
        let mut d = vec![0x0A, 0xA0, 0x0A, 0xA0];
        d.extend_from_slice(&SIGNATURE);
        d.extend_from_slice(&[0x00, 0x58, 0xA2, 0x00]);
        d.resize(0x1000, 0xEA);
        let mut parts = module_parts(Block::BA000, &d, false).unwrap();
        assert!(starts_itself(&parts));
        assert_eq!(start_after_boot(&mut parts), Some(0xA00A));
        assert!(!starts_itself(&parts));
        // Übliche Module richten den Rechner selbst ein und bleiben, wie sie sind.
        let mut normal = module_parts(Block::BA000, &module(&[0x78]), false).unwrap();
        assert_eq!(start_after_boot(&mut normal), None);
        assert!(starts_itself(&normal));
        // Einsprung außerhalb des Moduls
        d[1] = 0xFF;
        let mut parts = module_parts(Block::BA000, &d, false).unwrap();
        assert_eq!(start_after_boot(&mut parts), None);
    }

    #[test]
    fn nur_block_5() {
        let name = "Draw Poker (1981)(Commodore)[use memory setting block 5].d64";
        let m = memory_from_name(name).unwrap();
        assert_eq!((m, m.vice(), m.basic_start()), (Memory::B5, "5", 0x1001));
        assert_eq!(Memory::from_key("b5"), Some(m));
        assert!(!m.label().is_empty());
        let ae = "AE (1982)(Broderbund)[use memory setting block 3,5].d64";
        assert_eq!(memory_from_name(ae), None);
    }

    #[test]
    fn vertippte_klammer_trennt_die_teile_nicht() {
        let key = |n: &str| module_part_name(n).unwrap().0;
        let a = key("K-razy Antiks (1982)(CBS)(PAL)[A000][multipart].crt");
        let typo = key("K-razy Antiks (1982)(CBS)(PAL][6000][multipart].crt");
        let other = key("K-razy Antiks (1982)(CBS)(PAL)[a][6000][multipart].crt");
        assert!(same_set(&a, &typo) && !same_set(&a, &other));
    }

    #[test]
    fn speicher_aus_dem_namen() {
        for (name, want) in [
            ("Doom (+35K).prg", Some(Memory::K35)),
            ("Spiel +8k.prg", Some(Memory::K8)),
            ("Spiel + 8K.prg", Some(Memory::K8)),
            ("Spiel [16K].prg", Some(Memory::K16)),
            ("Spiel (3kb).d64", Some(Memory::K3)),
            ("Spiel 24K expansion.prg", Some(Memory::K24)),
            ("spiel_8k_ram.prg", Some(Memory::K8)),
            ("Spiel (unexpanded).prg", Some(Memory::None)),
            ("Spiel 8K.prg", None),
            ("Spiel (64K).prg", None),
            ("Trainer +3Kleine.prg", None),
            ("Spiel +5.prg", None),
            ("Müller (8K) ä.prg", Some(Memory::K8)),
        ] {
            assert_eq!(memory_from_name(name), want, "{name}");
        }
        // Der Name geht vor.
        assert_eq!(
            mem("X (+16K).prg", &prg(0x1201, 100)),
            (Memory::K16, Basis::Name)
        );
    }

    #[test]
    fn module_erkennen() {
        let m = module(&[]);
        let mut with_load = vec![0x00, 0xA0];
        with_load.extend_from_slice(&m);
        let auto = |block| Kind::Module {
            block,
            autostart: true,
        };
        let part = |block| Kind::Module {
            block,
            autostart: false,
        };
        for (name, d, want) in [
            ("a.a0", m.clone(), auto(Block::BA000)),
            ("a.A0", with_load.clone(), auto(Block::BA000)),
            ("a.prg", with_load.clone(), auto(Block::BA000)),
            ("a.60", vec![0xEA; 0x2000], part(Block::B6000)),
            ("a.prg", prg(0x6000, 0x2000), part(Block::B6000)),
            ("a.prg", prg(0xB000, 0x700), part(Block::BB000)),
            ("a.prg", prg(0x6000, 0x1234), Kind::Program { load: 0x6000 }),
        ] {
            assert_eq!(suggest(name, &d).unwrap().kind, want, "{name}");
        }
        // 16 KB ab $6000: der zweite Teil liegt bei $A000.
        let mut big = prg(0x6000, 0x2000);
        big.extend_from_slice(&m);
        assert_eq!(suggest("a.prg", &big).unwrap().kind, auto(Block::B6000));
        assert_eq!(mem("a.a0", &m), (Memory::None, Basis::Module));

        assert_eq!(suggest("a.a0", &[]), None);
        assert_eq!(suggest("a.a0", &[0x00, 0xA0]), None);
        let crt = b"VIC20 CARTRIDGE \0\0\0\x40".to_vec();
        assert_eq!(suggest("a.crt", &crt).unwrap().kind, Kind::Crt);
        assert_eq!(suggest("a.crt", b"C64 CARTRIDGE   "), None);
    }

    #[test]
    fn rohe_module_mit_endung_crt() {
        let m = module(&[]);
        let loaded = |load: u16, m: &[u8]| [&load.to_le_bytes()[..], m].concat();
        let auto = |block| Kind::Module {
            block,
            autostart: true,
        };
        let part = |block| Kind::Module {
            block,
            autostart: false,
        };
        let k16 = [vec![0xEA; 0x2000], m.clone()].concat();
        for (name, d, want) in [
            ("AE [A000].crt", m.clone(), auto(Block::BA000)),
            ("AE.crt", m.clone(), auto(Block::BA000)),
            ("AE.crt", loaded(0xA000, &m), auto(Block::BA000)),
            ("AE.crt", k16.clone(), auto(Block::B6000)),
            ("Centipede [2000].crt", k16.clone(), auto(Block::B2000)),
            (
                "AE [6000][multipart].crt",
                vec![1; 0x2000],
                part(Block::B6000),
            ),
            // Name schlägt eine falsche Ladeadresse, die trotzdem wegmuss.
            ("Spiders [A000].crt", loaded(0x4000, &m), auto(Block::BA000)),
            ("Mon.crt", loaded(0xB000, &m[..0x1000]), part(Block::BB000)),
        ] {
            assert_eq!(suggest(name, &d).map(|s| s.kind), Some(want), "{name}");
        }
        assert_eq!(suggest("x.crt", &[1; 0x1000]), None);

        // Kennung vorn, zweiter Teil gehört nach $6000.
        let p = module_parts(Block::BA000, &[m.clone(), vec![7; 0x2000]].concat(), false).unwrap();
        assert_eq!((p[0].0, p[1].0, p.len()), (Block::BA000, Block::B6000, 2));
        assert_eq!(p[1].1[2], 7);
        let p = module_parts(Block::B2000, &k16, false).unwrap();
        assert_eq!((p[0].0, p[1].0, p.len()), (Block::B2000, Block::BA000, 2));
        // Reste aufgerundeter Diskettenblöcke fallen weg.
        let p = module_parts(Block::B4000, &prg(0x4000, 0x2001), false);
        assert_eq!(p.unwrap().len(), 1);
        let p = module_parts(
            Block::BA000,
            &[loaded(0xA000, &m), vec![0; 188]].concat(),
            false,
        );
        assert_eq!(p.unwrap().len(), 1);

        assert_eq!(
            sys_from_name("Adventureland (1981)[b][SYS 32592][4000].crt"),
            Some(32592)
        );
        assert_eq!(sys_from_name("System.crt"), None);
    }

    #[test]
    fn band_mit_rechnerbyte() {
        let mut t = b"C64-TAPE-RAW\x01\x01".to_vec();
        t.resize(20, 0);
        assert!(is_tap(&t));
        t[13] = 0;
        assert!(!is_tap(&t));
        assert!(!is_tap(&t[..13]));
    }

    #[test]
    fn mehrteilige_module_zusammenfinden() {
        let want = |n: &str, b| Some((n.to_string(), b));
        for (name, w) in [
            ("Omega Race-6000.prg", want("omega race", Block::B6000)),
            ("Omega Race-A000.prg", want("omega race", Block::BA000)),
            ("Omega Race [a000].prg", want("omega race", Block::BA000)),
            ("Omega Race ($2000).PRG", want("omega race", Block::B2000)),
            (
                "AE (1982)[a][6000][multipart].crt",
                want("ae (1982)[a][multipart]", Block::B6000),
            ),
            (
                "AE (1982)[a][A000][multipart].crt",
                want("ae (1982)[a][multipart]", Block::BA000),
            ),
            ("Spiel.a0", want("spiel", Block::BA000)),
            ("Spiel.60", want("spiel", Block::B6000)),
            ("Spiel2000.prg", None),
            ("2000.prg", None),
            ("Spiel.prg", None),
            ("ohne", None),
        ] {
            assert_eq!(module_part_name(name), w, "{name}");
        }
    }

    #[test]
    fn module_zerlegen_und_auffuellen() {
        let p = module_parts(Block::BA000, &[1; 6000], false).unwrap();
        assert_eq!(p.len(), 1);
        assert_eq!(p[0].1.len(), 0x2002);
        assert_eq!(&p[0].1[..3], &[0x00, 0xA0, 1]);
        assert_eq!(p[0].1[0x2001], 0xFF);
        assert_eq!(
            module_parts(Block::BA000, &[1; 10], false).unwrap()[0]
                .1
                .len(),
            0x802
        );
        // Ladeadresse nicht verdoppeln, auch wenn eine rohe Datei eine trägt.
        let p = module_parts(Block::B6000, &prg(0x6000, 0x4000), false).unwrap();
        let blocks: Vec<Block> = p.iter().map(|x| x.0).collect();
        assert_eq!(blocks, [Block::B6000, Block::BA000]);
        assert!(p.iter().all(|x| x.1.len() == 0x2002));
        assert_eq!(&p[1].1[..2], &[0x00, 0xA0]);
        // zu groß oder leer
        assert_eq!(module_parts(Block::BA000, &[1; 0x2100], false), None);
        assert_eq!(module_parts(Block::BB000, &[1; 0x1100], false), None);
        assert_eq!(module_parts(Block::BA000, &[0, 0xA0], true), None);
    }

    #[test]
    fn kleiner_baustein_wird_gespiegelt() {
        let mut d = vec![1; 0x1000];
        d[0] = 7;
        let p = module_parts(Block::B2000, &d, false).unwrap();
        assert_eq!((p[0].1.len(), p[0].1[2], p[0].1[0x1002]), (0x2002, 7, 7));
        // Bei $A000 nicht, dort kann ein Teil für $B000 folgen.
        let p = module_parts(Block::BA000, &d, false).unwrap();
        assert_eq!(p[0].1.len(), 0x1002);
        // Volle 4 KB, die zufällig wie eine Ladeadresse anfangen, bleiben ganz; „for sd-cart“ trägt wirklich eine.
        d[..3].copy_from_slice(&[0x00, 0x20, 9]);
        let p = module_parts(Block::B2000, &d, false).unwrap();
        assert_eq!(p[0].1[2..5], [0x00, 0x20, 9]);
        assert!(sd_cart_file("X [2000][for sd-cart].crt", &d));
        let p = module_parts(Block::B2000, &d, true).unwrap();
        assert_eq!(p[0].1[2], 9);
    }

    #[test]
    fn startbefehl_aus_dem_namen() {
        let mut d = prg(0x1201, 100);
        d[2..4].copy_from_slice(&[0, 0]);
        let p = with_sys_line(&d, 8192).unwrap();
        assert_eq!(p.len(), d.len());
        assert_eq!(&p[..14], b"\x01\x12\x0B\x12\x0A\x00\x9E8192\0\0\0");
        assert_eq!(p[14..], d[14..]);
        assert_eq!(with_sys_line(&d, 0x1205), None, "läge in der Zeile");
        d[3] = 0x12;
        assert_eq!(with_sys_line(&d, 8192), None, "BASIC ist heil");
        assert_eq!(with_sys_line(&prg(0x2000, 100), 8192), None);
    }

    #[test]
    fn nachgeladene_teile_finden() {
        let main = b"\x01\x10\x93\"ZZ1\",8\0".to_vec();
        let names = [
            "2",
            "Zz2",
            "anderes.prg",
            "bild",
            "drei.prg",
            "zz1",
            "zzz3x",
        ];
        let data: [&[u8]; 7] = [
            b"zwei",
            b"\x93\"DREI\",8 ZZZ3*",
            b"fremd",
            b"bild",
            b"ende",
            b"\"\xDAZ2\" ANDERES",
            b"stern",
        ];
        let find = |tagged| -> Vec<String> {
            let parts = find_parts(&main, tagged, &names, |i| Some(data[i].to_vec()));
            parts
                .iter()
                .map(|p| String::from_utf8_lossy(&p.0).into_owned())
                .collect()
        };
        assert_eq!(find(false), ["ZZ1", "\u{fffd}Z2", "DREI", "ZZZ3X"]);
        assert_eq!(find(true).len(), 7);
        let parts = find_parts(b"\x93\"COOKY2.PRG\"", false, &["cooky2.prg"], |_| {
            Some(vec![1])
        });
        assert_eq!(parts[0].0, b"COOKY2.PRG");
        assert!(find_parts(b"\x01\x10", false, &names, |_| None).is_empty());

        assert!(may_be_part("circus.f") && may_be_part("zz1") && may_be_part("a.prg"));
        assert!(!may_be_part("a.d64") && !may_be_part("lies.txt") && !may_be_part(".x"));
    }

    #[test]
    fn stufen_passen_zur_plattformliste() {
        let ids: Vec<_> = crate::db::platform("vc20")
            .models
            .iter()
            .map(|m| m.0)
            .collect();
        assert_eq!(ids, Memory::ALL.map(Memory::key));
        assert!(Memory::ALL.iter().all(|m| !m.label().is_empty()));
    }

    #[test]
    fn basic_start_fuer_bmc64() {
        assert_eq!(for_basic_start(&[0x01, 0x12, 5]).unwrap(), [0x01, 0x12, 5]);
        assert_eq!(
            for_basic_start(&[0x00, 0x10, 0, 5]).unwrap(),
            [0x01, 0x10, 5]
        );
        assert_eq!(for_basic_start(&[0x00, 0x10, 1, 5]), None);
        assert_eq!(for_basic_start(&[0x00, 0xA0, 0]), None);
    }

    #[test]
    fn aufruf() {
        let f = Path::new("/tmp/a b.prg");
        let auto = |m, load, extra: &[String]| auto_args(m, extra, f, load).join("|");
        assert_eq!(
            auto(Memory::K8, Some(0x1201), &["-ntsc".into()]),
            "-memory|8k|-basicload|-ntsc|-autostart|/tmp/a b.prg"
        );
        assert_eq!(
            auto(Memory::K32, Some(0x1200), &[]),
            "-memory|1,2,3,5|+basicload|-autostart|/tmp/a b.prg"
        );
        assert_eq!(
            auto(Memory::K35, None, &[]),
            "-memory|all|-autostart|/tmp/a b.prg"
        );
        let parts = [(Block::B6000, f), (Block::BA000, f)];
        assert_eq!(
            xvic_args(
                Memory::None,
                Start::Module {
                    parts: &parts,
                    sys: Some(32592)
                }
            )
            .join("|"),
            "-memory|none|-keybuf|sys32592\\x0d|-cart6|/tmp/a b.prg|-cartA|/tmp/a b.prg"
        );
        for m in Memory::ALL {
            assert_eq!(Memory::from_key(m.key()), Some(m));
        }
        assert_eq!(Memory::from_key("64k"), None);
    }

    /// Startet kleine Prüfprogramme im echten `xvic`; sie melden über `-debugcart` (`$910F`) einen
    /// Rückgabewert. Aufruf: `BREADBIN_XVIC=…/bin/xvic cargo test -p breadbin-core vc20 -- --ignored`
    /// (öffnet kurz Fenster).
    #[test]
    #[ignore = "braucht VICE (Umgebungsvariable BREADBIN_XVIC)"]
    fn gegen_echtes_xvic() {
        let xvic = std::env::var("BREADBIN_XVIC").expect("BREADBIN_XVIC fehlt");
        let dir = tempfile::tempdir().unwrap();
        // Eigener Cache: Alle xvic teilen sich sonst eine Autostart-Diskette.
        std::fs::create_dir_all(dir.path().join("vice")).unwrap();
        let run = |args: Vec<String>| {
            std::process::Command::new(&xvic)
                .env("XDG_CACHE_HOME", dir.path())
                .arg("-config")
                .arg(dir.path().join("vicerc"))
                .args(["-warp", "-sounddev", "dummy", "-debugcart"])
                .args(["-limitcycles", "12000000"])
                .args(args)
                .output()
                .unwrap()
                .status
                .code()
        };
        let write = |name: &str, d: &[u8]| {
            let p = dir.path().join(name);
            std::fs::write(&p, d).unwrap();
            p
        };

        // BASIC-Zeile „SYS“ und Maschinencode mit fester Adresse: JMP hinter sich, 42 melden.
        for load in [0x1001u16, 0x0401, 0x1201, 0x1000, 0x1200] {
            let line = if load & 1 == 1 { load } else { load + 1 };
            let code = line + 12;
            let mut d = load.to_le_bytes().to_vec();
            if line != load {
                d.push(0);
            }
            d.extend_from_slice(&(line + 10).to_le_bytes());
            d.extend_from_slice(&[10, 0, 0x9E]);
            d.extend_from_slice(format!("{code:04}").as_bytes());
            d.extend_from_slice(&[0, 0, 0]);
            assert_eq!(d.len(), 2 + (code - load) as usize);
            let t = (code + 3).to_le_bytes();
            d.extend_from_slice(&[0x4C, t[0], t[1], 0xA9, 42, 0x8D, 0x0F, 0x91]);
            let f = write("p.prg", &d);
            let s = suggest("p.prg", &d).unwrap();
            assert_eq!(s.kind, Kind::Program { load });
            assert_eq!(
                run(auto_args(s.memory, &[], &f, Some(load))),
                Some(42),
                "${load:04X} mit {:?}",
                s.memory
            );
        }

        // Modul, das ein Byte aus jedem weiteren Block addiert: 32 KB ab $2000, roh.
        #[rustfmt::skip]
        let code = [
            0xD8, 0x18, 0xAD, 0x10, 0x20, 0x6D, 0x10, 0x40, 0x6D, 0x10, 0x60, 0x8D, 0x0F, 0x91,
        ];
        let mut big = vec![7u8; 0x2000];
        big.extend_from_slice(&[11; 0x2000]);
        big.extend_from_slice(&[13; 0x2000]);
        big.extend_from_slice(&module(&code));
        let parts = module_parts(Block::B2000, &big, false).unwrap();
        assert_eq!(parts.len(), 4);
        let files: Vec<_> = parts
            .iter()
            .map(|(b, d)| (*b, write(&format!("{:04x}.prg", b.address()), d)))
            .collect();
        let refs: Vec<(Block, &Path)> = files.iter().map(|(b, p)| (*b, p.as_path())).collect();
        assert_eq!(
            run(xvic_args(
                Memory::None,
                Start::Module {
                    parts: &refs,
                    sys: None
                }
            )),
            Some(31)
        );

        // Krumme Größe: aufgefüllt nimmt xvic sie an.
        let parts = module_parts(
            Block::BA000,
            &module(&[0xA9, 43, 0x8D, 0x0F, 0x91])[..3000],
            false,
        );
        let f = write("krumm.prg", &parts.unwrap()[0].1);
        assert_eq!(
            run(xvic_args(
                Memory::K8,
                Start::Module {
                    parts: &[(Block::BA000, &f)],
                    sys: None
                }
            )),
            Some(43)
        );

        // Jede Speicherstufe: Programm prüft RAM bei $0400, $2000, $4000, $6000, $A000 (je ein Bit).
        for (m, bits) in Memory::ALL.into_iter().zip([0u8, 1, 2, 6, 14, 30, 31]) {
            let base = m.basic_start();
            let code = base + 12;
            let mut d = base.to_le_bytes().to_vec();
            d.extend_from_slice(&(base + 10).to_le_bytes());
            d.extend_from_slice(&[10, 0, 0x9E]);
            d.extend_from_slice(format!("{code:04}").as_bytes());
            d.extend_from_slice(&[0, 0, 0]);
            d.extend_from_slice(&[0x78, 0xA9, 0x40, 0x85, 0xFB]); // SEI, Ergebnis = 64
            for (hi, bit) in [(0x04u8, 1u8), (0x20, 2), (0x40, 4), (0x60, 8), (0xA0, 16)] {
                #[rustfmt::skip]
                d.extend_from_slice(&[
                    0xA9, 0x55, 0x8D, 0xF0, hi, 0xA2, 0x00, 0xCD, 0xF0, hi, 0xD0, 14, // $55?
                    0xA9, 0xAA, 0x8D, 0xF0, hi, 0xA2, 0x00, 0xCD, 0xF0, hi, 0xD0, 2, // $AA?
                    0xA2, bit, // vorhanden
                    0x8A, 0x05, 0xFB, 0x85, 0xFB,
                ]);
            }
            d.extend_from_slice(&[0xA5, 0xFB, 0x8D, 0x0F, 0x91]);
            let f = write("ram.prg", &d);
            let load = Some(base);
            assert_eq!(
                run(auto_args(m, &[], &f, load)),
                Some(64 + bits as i32),
                "{m:?}"
            );
        }
    }
}
