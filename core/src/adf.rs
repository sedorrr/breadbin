//! Amiga-Disketten (ADF, auch erweitertes ADF) erkennen und auslesen.
//!
//! Ein ADF ist der reine Sektorinhalt einer Diskette ohne Kopf: 80 Zylinder × 2 Seiten × 11 Sektoren
//! zu 512 Byte (HD: 22 Sektoren). Die Endung oder die Größe allein beweist deshalb nichts; [`read`]
//! lehnt Abbilder ab, die nach Größe passen, aber einen FAT-Startsektor tragen (PC, Atari ST).
//!
//! Viele Spiele laden an AmigaDOS vorbei (Trackloader): Der Startblock ist gültig, ein Verzeichnis
//! gibt es nicht. Das ist kein Schaden und wird als eigener Zustand gemeldet ([`Contents`]).
//!
//! Wie in `formats.rs` arbeitet alles auf dem Dateiinhalt im Speicher; bei kaputten Daten kommt so
//! viel zurück, wie lesbar ist. Noch nicht an das Einlesen angeschlossen (das kommt mit der
//! Plattform Amiga); [`Adf::file_info`] liefert dafür schon die gemeinsame Form.

use crate::formats::{DirEntry, FileInfo};
use std::collections::HashSet;

const BLOCK: usize = 512;
/// Köpfe des erweiterten ADF: neue Fassung (mit Spurtypen) und alte (mit Sync-Wörtern).
const EXT2: &[u8] = b"UAE-1ADF";
const EXT1: &[u8] = b"UAE--ADF";
/// Zylinder: 80 sind üblich, manche Kopien enthalten bis zu vier mehr.
const CYLINDERS: std::ops::RangeInclusive<usize> = 80..=84;
/// So viele Spuren wertet ein erweitertes ADF höchstens aus (wie WinUAE: 2 × 84, etwas Luft).
const MAX_TRACKS: usize = 2 * 84;

/// AmigaDOS-Dateisystem laut viertem Byte des Startblocks (`DOS\0` … `DOS\7`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct FileSystem {
    /// Fast File System (sonst Old File System).
    pub ffs: bool,
    /// Vergleicht Namen auch bei Umlauten ohne Groß/Klein (International Mode).
    pub international: bool,
    /// Verzeichnis-Zwischenspeicher.
    pub dir_cache: bool,
    /// Lange Dateinamen (bis 107 Zeichen).
    pub long_names: bool,
}

impl FileSystem {
    fn from_type(t: u8) -> Option<FileSystem> {
        (t <= 7).then_some(FileSystem {
            ffs: t & 1 != 0,
            international: t >= 2,
            dir_cache: matches!(t, 4 | 5),
            long_names: matches!(t, 6 | 7),
        })
    }

    pub fn label(self) -> &'static str {
        if self.ffs { "FFS" } else { "OFS" }
    }
}

/// Was auf der Diskette zu finden war.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Contents {
    /// AmigaDOS-Verzeichnis gelesen.
    Dos,
    /// Gültiger Startblock, aber kein AmigaDOS-Verzeichnis: Das Spiel lädt selbst (Trackloader).
    TrackLoader,
    /// Weder Startblock noch Verzeichnis: eigenes Format, meist Disk 2 und weitere.
    Unknown,
    /// Startblock und Wurzelblock leer – unbeschriebene Diskette.
    Blank,
}

/// Datei oder Ordner; `path` mit `/` ab der Wurzel.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AdfEntry {
    pub path: String,
    pub kind: EntryKind,
    /// Dateigröße in Bytes (Ordner und Verweise: 0).
    pub size: u32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EntryKind {
    File,
    Dir,
    /// Harter oder symbolischer Verweis.
    Link,
}

/// Ergebnis von [`read`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Adf {
    pub contents: Contents,
    /// Diskettenname aus dem Wurzelblock.
    pub name: Option<String>,
    /// Laut Startblock; auch bei Trackloadern gesetzt, wenn dort `DOS` steht (sagt dann nichts aus).
    pub file_system: Option<FileSystem>,
    /// Kickstart startet von dieser Diskette (`DOS`-Kennung und gültige Prüfsumme). Bei Spielen mit
    /// mehreren Disketten trifft das in der Regel nur auf die erste zu.
    pub bootable: bool,
    pub high_density: bool,
    /// Erweitertes ADF (enthält meist kopiergeschützte Spuren).
    pub extended: bool,
    /// Alle Einträge, Ordner jeweils vor ihrem Inhalt, je Ordner nach Namen sortiert.
    pub entries: Vec<AdfEntry>,
    /// Teile des Verzeichnisses waren unlesbar oder widersprüchlich.
    pub damaged: bool,
}

/// Sektorzugriff, gleich für einfaches und erweitertes ADF.
struct Disk<'a> {
    data: &'a [u8],
    sectors: usize,
    blocks: usize,
    /// Nur erweitertes ADF: Lage der AmigaDOS-Spuren in der Datei (`None` = Rohdaten oder leer).
    tracks: Option<Vec<Option<usize>>>,
}

impl<'a> Disk<'a> {
    fn block(&self, n: usize) -> Option<&'a [u8; BLOCK]> {
        if n >= self.blocks {
            return None;
        }
        let off = match &self.tracks {
            None => n * BLOCK,
            Some(t) => (*t.get(n / self.sectors)?)? + n % self.sectors * BLOCK,
        };
        self.data.get(off..off + BLOCK)?.try_into().ok()
    }
}

fn be16(d: &[u8], o: usize) -> usize {
    u16::from_be_bytes([d[o], d[o + 1]]) as usize
}

fn be32(d: &[u8], o: usize) -> u32 {
    u32::from_be_bytes([d[o], d[o + 1], d[o + 2], d[o + 3]])
}

/// FAT-Startsektor (PC- oder Atari-ST-Diskette mit 11 Sektoren ist genauso groß wie ein ADF).
fn is_fat(d: &[u8], total: usize) -> bool {
    let le = |o: usize| u16::from_le_bytes([d[o], d[o + 1]]) as usize;
    le(0x0B) == BLOCK
        && d[0x0D].is_power_of_two()
        && matches!(d[0x10], 1 | 2)
        && le(0x13) == total
        && matches!(le(0x1A), 1 | 2)
}

fn open(d: &[u8]) -> Option<Disk<'_>> {
    if d.starts_with(EXT2) || d.starts_with(EXT1) {
        return open_extended(d);
    }
    // Manche Kopierprogramme hängen ein paar Byte an. Weniger als eine Spur Überhang zählt nicht,
    // aber nur mit DOS-Kennung: Ohne sie ist die genaue Größe der einzige Hinweis.
    let is_dos = d.starts_with(b"DOS");
    let (sectors, blocks) = [11usize, 22]
        .into_iter()
        .flat_map(|s| CYLINDERS.map(move |c| (s, s * c * 2)))
        .find(|(s, blocks)| {
            d.len()
                .checked_sub(blocks * BLOCK)
                .is_some_and(|rest| rest == 0 || (is_dos && rest < s * BLOCK))
        })?;
    let d = &d[..blocks * BLOCK];
    if !is_dos && is_fat(d, blocks) {
        return None;
    }
    Some(Disk {
        data: d,
        sectors,
        blocks,
        tracks: None,
    })
}

fn open_extended(d: &[u8]) -> Option<Disk<'_>> {
    // (AmigaDOS-Spur?, Länge) je Spur; danach folgen die Spurdaten lückenlos.
    let mut list: Vec<(bool, usize)> = Vec::new();
    let mut off;
    if d.starts_with(EXT2) {
        let count = be16(d.get(..12)?, 10);
        off = 12 + count * 12;
        for h in d.get(12..off)?.as_chunks::<12>().0.iter().take(MAX_TRACKS) {
            // Byte 2 zählt Umdrehungen, die Art steht nur in Byte 3 (0 = AmigaDOS, 1 = roh).
            list.push((h[3] == 0, be32(h, 4) as usize));
        }
    } else {
        off = 8 + 160 * 4;
        for h in d.get(8..off)?.as_chunks::<4>().0 {
            list.push((be16(h, 0) == 0, be16(h, 2)));
        }
    }
    let sectors = if list.iter().any(|(dos, len)| *dos && *len >= 22 * BLOCK) {
        22
    } else {
        11
    };
    let mut tracks = Vec::with_capacity(list.len());
    for (dos, len) in list {
        tracks.push((dos && len >= sectors * BLOCK).then_some(off));
        off = off.checked_add(len)?;
    }
    Some(Disk {
        data: d,
        sectors,
        blocks: tracks.len() * sectors,
        tracks: Some(tracks),
    })
}

/// Prüfsumme des Startblocks: 256 Langwörter mit Übertrag addiert ergeben `$FFFFFFFF`.
fn boot_checksum_ok(boot: &[u8]) -> bool {
    boot.as_chunks::<4>().0.iter().fold(0u32, |sum, w| {
        let (s, carry) = sum.overflowing_add(u32::from_be_bytes(*w));
        s.wrapping_add(carry as u32)
    }) == u32::MAX
}

/// Prüfsumme aller Verwaltungsblöcke: Die Summe der 128 Langwörter ist 0.
fn block_checksum_ok(b: &[u8; BLOCK]) -> bool {
    b.as_chunks::<4>()
        .0
        .iter()
        .fold(0u32, |sum, w| sum.wrapping_add(u32::from_be_bytes(*w)))
        == 0
}

/// Zeichenkette mit vorangestellter Länge, in Latin-1; Steuerzeichen werden zu `?`.
fn bstr(b: &[u8], off: usize, max: usize) -> String {
    let len = (b[off] as usize).min(max);
    b[off + 1..off + 1 + len]
        .iter()
        .map(|&c| {
            let c = c as char;
            if c.is_control() { '?' } else { c }
        })
        .collect()
}

fn is_root(b: &[u8; BLOCK]) -> bool {
    be32(b, 0) == 2 && be32(b, 508) == 1 && be32(b, 12) == 72
}

/// Liest ein ADF. `None`, wenn es keines ist (falsche Größe, FAT-Diskette, kaputter Kopf).
pub fn read(data: &[u8]) -> Option<Adf> {
    let disk = open(data)?;
    let mut boot = Vec::with_capacity(2 * BLOCK);
    for n in 0..2 {
        if let Some(b) = disk.block(n) {
            boot.extend_from_slice(b);
        }
    }
    let has_dos_id = boot.starts_with(b"DOS");
    let file_system = has_dos_id.then(|| FileSystem::from_type(boot[3])).flatten();
    let bootable = has_dos_id && boot.len() == 2 * BLOCK && boot_checksum_ok(&boot);

    // AmigaDOS legt den Wurzelblock in die Mitte von 80 Zylindern; bei Abbildern mit mehr
    // Zylindern kann er auch in deren Mitte liegen.
    let middle = 80 * disk.sectors;
    let root_no = [middle, disk.blocks / 2].into_iter().find(|&n| {
        disk.block(n).is_some_and(|b| {
            // Ohne DOS-Kennung zählt nur ein einwandfreier Block, sonst könnten es Spieldaten sein.
            is_root(b) && (has_dos_id || block_checksum_ok(b))
        })
    });

    let mut adf = Adf {
        contents: Contents::Unknown,
        name: None,
        file_system,
        bootable,
        high_density: disk.sectors == 22,
        extended: disk.tracks.is_some(),
        entries: Vec::new(),
        damaged: false,
    };
    if let Some((n, root)) = root_no.and_then(|n| Some((n, disk.block(n)?))) {
        adf.contents = Contents::Dos;
        adf.name = Some(bstr(root, 432, 30)).filter(|s| !s.trim().is_empty());
        adf.damaged = !block_checksum_ok(root);
        let long_names = file_system.is_some_and(|f| f.long_names);
        let mut visited = HashSet::from([n]);
        read_dir(&disk, root, long_names, &mut visited, &mut adf);
    } else if bootable {
        adf.contents = Contents::TrackLoader;
    } else if !boot.is_empty()
        && boot.iter().all(|b| *b == 0)
        && disk
            .block(middle)
            .is_some_and(|b| b.iter().all(|x| *x == 0))
    {
        adf.contents = Contents::Blank;
    }
    Some(adf)
}

/// Liest das Verzeichnis ab dem Wurzelblock `root`. Jeder Block wird höchstens einmal besucht; das
/// schützt vor Schleifen, die manche Spiele absichtlich eingebaut haben.
fn read_dir(
    disk: &Disk,
    root: &[u8; BLOCK],
    long_names: bool,
    visited: &mut HashSet<usize>,
    adf: &mut Adf,
) {
    // Noch offene Ordner: (Kopfblock, Pfad davor). Die Einträge eines Ordners werden gesammelt,
    // sortiert und direkt hinter ihrem Ordner eingereiht.
    let mut stack: Vec<(&[u8; BLOCK], String, usize)> = vec![(root, String::new(), 0)];
    while let Some((dir, prefix, at)) = stack.pop() {
        let mut found: Vec<(AdfEntry, Option<&[u8; BLOCK]>)> = Vec::new();
        for slot in 0..72 {
            let mut n = be32(dir, 24 + slot * 4) as usize;
            while n != 0 {
                let Some(b) = disk.block(n).filter(|b| {
                    // Kopfblock mit Verweis auf sich selbst – sonst zeigt die Kette ins Leere.
                    be32(*b, 0) == 2 && be32(*b, 4) as usize == n
                }) else {
                    adf.damaged = true;
                    break;
                };
                if !visited.insert(n) {
                    adf.damaged = true;
                    break;
                }
                if !block_checksum_ok(b) {
                    adf.damaged = true;
                }
                let kind = match be32(b, 508) as i32 {
                    -3 => Some(EntryKind::File),
                    2 => Some(EntryKind::Dir),
                    3 | 4 | -4 => Some(EntryKind::Link),
                    _ => None,
                };
                let name = if long_names {
                    bstr(b, 328, 107)
                } else {
                    bstr(b, 432, 30)
                };
                match kind {
                    Some(kind) if !name.is_empty() => found.push((
                        AdfEntry {
                            path: format!("{prefix}{name}"),
                            kind,
                            size: if kind == EntryKind::File {
                                be32(b, 324)
                            } else {
                                0
                            },
                        },
                        (kind == EntryKind::Dir).then_some(b),
                    )),
                    _ => adf.damaged = true,
                }
                n = be32(b, 496) as usize;
            }
        }
        found.sort_by_cached_key(|(e, _)| (e.path.to_lowercase(), e.path.clone()));
        // Von oben nach unten auf den Stapel: Der hinterste Ordner kommt zuerst dran, dann
        // verschieben spätere Einfügungen die Stellen der noch offenen Ordner nicht.
        for (i, (e, block)) in found.iter().enumerate() {
            if let Some(b) = block {
                stack.push((b, format!("{}/", e.path), at + i + 1));
            }
        }
        adf.entries
            .splice(at..at, found.into_iter().map(|(e, _)| e));
    }
}

impl Adf {
    /// Gemeinsame Form für die Datenbank (wie die C64-Formate): Name, technische Angabe und
    /// Einträge, Größen in 512-Byte-Blöcken aufgerundet.
    pub fn file_info(&self) -> FileInfo {
        let mut detail = vec![match self.contents {
            Contents::Dos => self
                .file_system
                .map_or("AmigaDOS", FileSystem::label)
                .to_string(),
            Contents::TrackLoader => "eigenes Format".into(),
            Contents::Unknown => "eigenes Format oder unlesbar".into(),
            Contents::Blank => "leer".into(),
        }];
        if self.bootable {
            detail.push("startfähig".into());
        }
        if self.high_density {
            detail.push("HD".into());
        }
        if self.extended {
            detail.push("erweitertes ADF".into());
        }
        if self.damaged {
            detail.push("Verzeichnis beschädigt".into());
        }
        FileInfo {
            image_name: self.name.clone(),
            platform: Some("amiga"),
            detail: Some(detail.join(", ")),
            entries: self
                .entries
                .iter()
                .map(|e| DirEntry {
                    name: e.path.clone(),
                    kind: match e.kind {
                        EntryKind::File => "FILE",
                        EntryKind::Dir => "DIR",
                        EntryKind::Link => "LINK",
                    }
                    .into(),
                    blocks: e.size.div_ceil(BLOCK as u32),
                })
                .collect(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const DD: usize = 1760 * BLOCK;
    const ROOT: usize = 880;

    fn put32(d: &mut [u8], o: usize, v: u32) {
        d[o..o + 4].copy_from_slice(&v.to_be_bytes());
    }

    /// Baut Abbilder Block für Block nach der AmigaDOS-Beschreibung.
    struct Builder {
        d: Vec<u8>,
        next: usize,
        long_names: bool,
    }

    impl Builder {
        fn new(size: usize, root: usize, dos_type: u8, name: &[u8]) -> Builder {
            let mut b = Builder {
                d: vec![0; size],
                next: root + 2,
                long_names: dos_type >= 6,
            };
            b.d[..4].copy_from_slice(&[b'D', b'O', b'S', dos_type]);
            let r = root * BLOCK;
            put32(&mut b.d, r, 2);
            put32(&mut b.d, r + 12, 72);
            put32(&mut b.d, r + 508, 1);
            b.d[r + 432] = name.len() as u8;
            b.d[r + 433..r + 433 + name.len()].copy_from_slice(name);
            b.seal(root);
            b
        }

        fn seal(&mut self, n: usize) {
            let b = &mut self.d[n * BLOCK..(n + 1) * BLOCK];
            put32(b, 20, 0);
            let sum = b
                .as_chunks::<4>()
                .0
                .iter()
                .fold(0u32, |s, w| s.wrapping_add(u32::from_be_bytes(*w)));
            put32(b, 20, sum.wrapping_neg());
        }

        /// Legt einen Eintrag im Ordner `dir` an (Platz `slot`, bei Belegung vorn in die Kette).
        fn add(&mut self, dir: usize, slot: usize, name: &[u8], sec: i32, size: u32) -> usize {
            let n = self.next;
            self.next += 1;
            let o = n * BLOCK;
            let link = dir * BLOCK + 24 + slot * 4;
            let chain = be32(&self.d, link);
            put32(&mut self.d, o, 2);
            put32(&mut self.d, o + 4, n as u32);
            put32(&mut self.d, o + 324, size);
            let at = if self.long_names { 328 } else { 432 };
            self.d[o + at] = name.len() as u8;
            self.d[o + at + 1..o + at + 1 + name.len()].copy_from_slice(name);
            put32(&mut self.d, o + 496, chain);
            put32(&mut self.d, o + 500, dir as u32);
            put32(&mut self.d, o + 508, sec as u32);
            put32(&mut self.d, link, n as u32);
            self.seal(n);
            self.seal(dir);
            n
        }

        fn bootable(mut self) -> Builder {
            make_bootable(&mut self.d);
            self
        }
    }

    fn make_bootable(d: &mut [u8]) {
        d[..3].copy_from_slice(b"DOS");
        d[12..16].copy_from_slice(&[0x43, 0xFA, 0x00, 0x18]);
        // Ein Wort nahe dem Überlauf, damit der Übertrag mitgeprüft wird.
        put32(d, 16, 0xFFFF_FFF0);
        put32(d, 4, 0);
        let sum = d[..1024].as_chunks::<4>().0.iter().fold(0u32, |s, w| {
            let (x, c) = s.overflowing_add(u32::from_be_bytes(*w));
            x + c as u32
        });
        put32(d, 4, !sum);
    }

    fn paths(a: &Adf) -> Vec<&str> {
        a.entries.iter().map(|e| e.path.as_str()).collect()
    }

    fn sample(dos_type: u8) -> Builder {
        let mut b = Builder::new(DD, ROOT, dos_type, b"Testdisk");
        let s = b.add(ROOT, 5, b"s", 2, 0);
        b.add(s, 1, b"startup-sequence", -3, 14);
        let c = b.add(ROOT, 5, b"C", 2, 0); // gleicher Platz: Kette
        b.add(c, 7, b"List", -3, 600);
        let sub = b.add(c, 8, b"tief", 2, 0);
        b.add(sub, 0, b"unten", -3, 0);
        b.add(ROOT, 71, b"Spiel", -3, 100_000);
        b
    }

    #[test]
    fn ofs_diskette_mit_ordnern() {
        let a = read(&sample(0).bootable().d).unwrap();
        assert_eq!(a.contents, Contents::Dos);
        assert_eq!(a.name.as_deref(), Some("Testdisk"));
        assert!(a.bootable && !a.damaged && !a.high_density && !a.extended);
        assert_eq!(a.file_system.unwrap().label(), "OFS");
        assert_eq!(
            paths(&a),
            [
                "C",
                "C/List",
                "C/tief",
                "C/tief/unten",
                "s",
                "s/startup-sequence",
                "Spiel"
            ]
        );
        let game = a.entries.last().unwrap();
        assert_eq!((game.kind, game.size), (EntryKind::File, 100_000));

        let info = a.file_info();
        assert_eq!(info.image_name.as_deref(), Some("Testdisk"));
        assert_eq!(info.detail.as_deref(), Some("OFS, startfähig"));
        assert_eq!(info.entries[1].blocks, 2);
        assert_eq!(info.entries[0].kind, "DIR");
    }

    #[test]
    fn alle_dateisysteme() {
        for t in 0..=7u8 {
            let a = read(&sample(t).d).unwrap();
            let f = a.file_system.unwrap();
            assert_eq!(f.ffs, t % 2 == 1, "DOS\\{t}");
            assert_eq!(f.international, t >= 2);
            assert_eq!(f.dir_cache, t == 4 || t == 5);
            assert_eq!(f.long_names, t >= 6);
            assert_eq!(a.entries.len(), 7, "DOS\\{t}");
            assert!(!a.bootable && !a.damaged);
        }
        let mut b = sample(0);
        b.d[3] = 9;
        assert_eq!(read(&b.d).unwrap().file_system, None);
    }

    #[test]
    fn lange_namen_und_umlaute() {
        let mut b = Builder::new(DD, ROOT, 7, b"Gr\xfc\xdfe");
        b.add(ROOT, 0, &[b'x'; 100], -3, 1);
        let a = read(&b.d).unwrap();
        assert_eq!(a.name.as_deref(), Some("Grüße"));
        assert_eq!(a.entries[0].path.len(), 100);
    }

    #[test]
    fn hd_und_zusatzspuren() {
        let mut hd = Builder::new(2 * DD, 1760, 1, b"HD");
        hd.add(1760, 0, b"a", -3, 1);
        let a = read(&hd.d).unwrap();
        assert!(a.high_density);
        assert_eq!(paths(&a), ["a"]);

        // 82 Zylinder: Wurzelblock an der üblichen Stelle oder in der Mitte.
        for root in [ROOT, 82 * 11] {
            let b = Builder::new(82 * 22 * BLOCK, root, 0, b"lang");
            assert_eq!(read(&b.d).unwrap().name.as_deref(), Some("lang"), "{root}");
        }
    }

    #[test]
    fn trackloader_ist_kein_schaden() {
        let mut d = vec![0x5A; DD];
        make_bootable(&mut d);
        let a = read(&d).unwrap();
        assert_eq!(a.contents, Contents::TrackLoader);
        assert!(a.bootable && !a.damaged && a.entries.is_empty() && a.name.is_none());
        assert_eq!(
            a.file_info().detail.as_deref(),
            Some("eigenes Format, startfähig")
        );
    }

    #[test]
    fn datendiskette_ohne_dos_und_leere_diskette() {
        let a = read(&vec![0x5A; DD]).unwrap();
        assert_eq!(a.contents, Contents::Unknown);
        assert!(!a.bootable && a.file_system.is_none());
        assert_eq!(read(&vec![0; DD]).unwrap().contents, Contents::Blank);

        // Ohne DOS-Kennung zählt ein Wurzelblock nur mit richtiger Prüfsumme.
        let mut b = sample(0);
        b.d[..4].copy_from_slice(b"XYZ\0");
        assert_eq!(read(&b.d).unwrap().contents, Contents::Dos);
        b.d[ROOT * BLOCK + 433] ^= 1;
        assert_eq!(read(&b.d).unwrap().contents, Contents::Unknown);
    }

    #[test]
    fn falsche_startblock_pruefsumme_startet_nicht() {
        let mut b = sample(0).bootable();
        b.d[1000] ^= 1;
        let a = read(&b.d).unwrap();
        assert!(!a.bootable);
        assert_eq!(a.contents, Contents::Dos);
    }

    #[test]
    fn beschaedigtes_verzeichnis_liefert_den_rest() {
        // Kette im Kreis.
        let mut b = sample(0);
        let last = b.next - 1;
        put32(&mut b.d, last * BLOCK + 496, last as u32);
        b.seal(last);
        let a = read(&b.d).unwrap();
        assert!(a.damaged);
        assert_eq!(a.entries.len(), 7);

        // Ordner, der sich selbst enthält.
        let mut b = Builder::new(DD, ROOT, 0, b"Kreis");
        let dir = b.add(ROOT, 0, b"dir", 2, 0);
        put32(&mut b.d, dir * BLOCK + 24, dir as u32);
        b.seal(dir);
        let a = read(&b.d).unwrap();
        assert!(a.damaged);
        assert_eq!(paths(&a), ["dir"]);

        // Zeiger hinter das Ende und auf einen fremden Block; falsche Prüfsumme der Wurzel.
        let mut b = sample(0);
        put32(&mut b.d, ROOT * BLOCK + 24, u32::MAX);
        put32(&mut b.d, ROOT * BLOCK + 28, 3);
        let a = read(&b.d).unwrap();
        assert!(a.damaged);
        assert_eq!(a.entries.len(), 7);
        assert!(
            a.file_info()
                .detail
                .unwrap()
                .ends_with("Verzeichnis beschädigt")
        );
    }

    #[test]
    fn fremdes_wird_abgelehnt() {
        assert_eq!(read(&[]), None);
        assert_eq!(read(b"DOS\0"), None);
        assert_eq!(read(&vec![0; DD - 1]), None);
        assert_eq!(read(&vec![0; 819_200]), None, "D81 bzw. Atari ST");
        assert_eq!(read(b"UAE-1ADF"), None);
        assert_eq!(read(b"UAE--ADF\0\0"), None);
        // Atari-ST-Diskette mit 11 Sektoren: gleiche Größe, aber FAT.
        let mut st = vec![0; DD];
        st[0x0B..0x0D].copy_from_slice(&512u16.to_le_bytes());
        st[0x0D] = 2;
        st[0x10] = 2;
        st[0x13..0x15].copy_from_slice(&1760u16.to_le_bytes());
        st[0x1A] = 2;
        assert_eq!(read(&st), None);
    }

    /// Verpackt ein Abbild als erweitertes ADF; `raw` = Spuren, die als Rohdaten abgelegt werden.
    fn extended(plain: &[u8], raw: &[usize]) -> Vec<u8> {
        let mut head = EXT2.to_vec();
        head.extend_from_slice(&[0, 0, 0, 160]);
        let mut body = Vec::new();
        for (i, t) in plain.as_chunks::<{ 11 * BLOCK }>().0.iter().enumerate() {
            let is_raw = raw.contains(&i);
            // Rohspuren mit abweichender Länge verschieben alles Folgende.
            let data = if is_raw {
                vec![0xAA; 12_700]
            } else {
                t.to_vec()
            };
            head.extend_from_slice(&[0, 0, 0, is_raw as u8]);
            head.extend_from_slice(&(data.len() as u32).to_be_bytes());
            head.extend_from_slice(&(data.len() as u32 * 8).to_be_bytes());
            body.extend(data);
        }
        head.extend(body);
        head
    }

    #[test]
    fn erweitertes_adf() {
        let b = sample(0).bootable();
        let a = read(&extended(&b.d, &[2, 159])).unwrap();
        assert!(a.extended && a.bootable && !a.damaged);
        assert_eq!(a.entries.len(), 7);

        // Verzeichnisspur (Block 880 = Spur 80) geschützt: startfähig, aber nicht lesbar.
        let a = read(&extended(&b.d, &[80])).unwrap();
        assert_eq!(a.contents, Contents::TrackLoader);

        // Startspur geschützt: kein Absturz, nicht als leer gemeldet.
        let a = read(&extended(&vec![0; DD], &[0])).unwrap();
        assert_eq!(a.contents, Contents::Unknown);

        // Alte Fassung: 160 Einträge aus Sync-Wort (0 = AmigaDOS) und Länge.
        let mut old = EXT1.to_vec();
        for _ in 0..160 {
            old.extend_from_slice(&[0, 0, 0x16, 0x00]);
        }
        old.extend_from_slice(&b.d);
        let a = read(&old).unwrap();
        assert!(a.extended && a.bootable);
        assert_eq!(a.entries.len(), 7);
    }

    #[test]
    fn angehaengte_bytes_stoeren_nicht() {
        let good = sample(0).bootable().d;
        for extra in [1, 1208, 11 * BLOCK - 1] {
            let mut d = good.clone();
            d.resize(DD + extra, 0xAA);
            let a = read(&d).unwrap();
            assert_eq!((a.entries.len(), a.damaged), (7, false), "+{extra}");
        }
        let mut d = good.clone();
        d.resize(DD + 11 * BLOCK, 0);
        assert!(
            read(&d).is_none(),
            "eine ganze Spur mehr ist keine bekannte Größe"
        );
        assert!(read(&good[..DD - 1]).is_none(), "abgeschnitten");
        assert!(
            read(&vec![0; DD + 1]).is_none(),
            "ohne DOS-Kennung zählt nur die genaue Größe"
        );
    }

    #[test]
    fn zufaellige_fehler_stuerzen_nicht_ab() {
        let good = extended(&sample(0).bootable().d, &[3]);
        let plain = sample(7).bootable().d;
        let mut x = 0x1234_5678u32;
        let mut rnd = |n: usize| {
            x ^= x << 13;
            x ^= x >> 17;
            x ^= x << 5;
            x as usize % n
        };
        for round in 0..300 {
            let mut d = if round % 2 == 0 {
                plain.clone()
            } else {
                good.clone()
            };
            let start = if round % 2 == 0 { ROOT * BLOCK } else { 8 };
            for _ in 0..40 {
                let i = start + rnd(5000);
                d[i] = rnd(256) as u8;
            }
            if round % 5 == 1 {
                d.truncate(rnd(d.len()));
            }
            let _ = read(&d).map(|a| a.file_info());
        }
    }
}
