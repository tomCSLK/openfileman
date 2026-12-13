//! Inhaltsliste von Archiven für die Schnellansicht (Schritt 5.4), ohne etwas zu entpacken: ZIP, TAR (auch mit gzip,
//! xz, bzip2, zstd) und Debian-Pakete liest das Programm selbst, alles andere (7z, RAR, RPM, ISO, CAB) das Programm
//! `7z` in der [`sandbox`], wenn es installiert ist.

use std::collections::HashMap;
use std::fs::File;
use std::io::{self, BufRead, BufReader, Read, Seek, SeekFrom};
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use gio::glib;

use crate::sandbox;
use crate::sort::natural_cmp;

pub const MAX_ITEMS: usize = 20_000;
/// Gepackte TAR-Archive muss man ganz durchlesen; nach dieser Zeit bleibt es beim Anfang.
const LIMIT: Duration = Duration::from_secs(5);
/// Tiefer verschachtelte Pfade bleiben in einer Zeile.
const MAX_DEPTH: usize = 48;

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Item {
    /// Pfad im Archiv mit „/“
    pub path: String,
    /// `None`: steht nicht im Archiv
    pub size: Option<u64>,
    pub dir: bool,
    /// Unix-Zeit
    pub mtime: Option<i64>,
}

#[derive(Debug, Default, PartialEq, Eq)]
pub struct Contents {
    pub items: Vec<Item>,
    /// Es fehlen Einträge (sehr viele, oder das Lesen dauert zu lange)
    pub cut: bool,
    /// Entpacken braucht ein Kennwort
    pub locked: bool,
}

#[derive(Debug, PartialEq, Eq)]
pub enum Problem {
    /// Kein Archiv, beschädigt oder unbekannt
    Unreadable,
    /// Auch die Namen sind verschlüsselt
    Locked,
    /// Dafür braucht es `7z`
    Need7z,
    /// Siehe [`sandbox::blocked`]
    Blocked,
}

pub fn list(path: &Path, cancel: &AtomicBool) -> Result<Contents, Problem> {
    // Nur echte Dateien: eine benannte Pipe würde beim Öffnen hängen
    if !std::fs::metadata(path).is_ok_and(|m| m.is_file()) {
        return Err(Problem::Unreadable);
    }
    let mut file = File::open(path).map_err(|_| Problem::Unreadable)?;
    let mut head = Vec::new();
    Read::by_ref(&mut file).take(512).read_to_end(&mut head).map_err(|_| Problem::Unreadable)?;
    file.seek(SeekFrom::Start(0)).map_err(|_| Problem::Unreadable)?;
    let name = path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    let limited = Limited { inner: BufReader::with_capacity(256 << 10, file), end: Instant::now() + LIMIT, cancel };
    if head.starts_with(b"PK") {
        zip(limited.inner)
    } else if head.starts_with(b"!<arch>\ndebian-binary") {
        deb(limited)
    } else if is_tar(&head) || compression(&head).is_some() {
        stream(limited, &head, &name)
    } else {
        with_7z(path, cancel)
    }
}

// ─── ZIP ───

fn zip(file: BufReader<File>) -> Result<Contents, Problem> {
    let mut zip = zip::ZipArchive::new(file).map_err(|_| Problem::Unreadable)?;
    let mut out = Contents { cut: zip.len() > MAX_ITEMS, ..Default::default() };
    for i in 0..zip.len().min(MAX_ITEMS) {
        // `raw`: auch verschlüsselte und unbekannt gepackte Einträge lassen sich auflisten
        let Ok(f) = zip.by_index_raw(i) else { continue };
        out.locked |= f.encrypted();
        out.items.push(Item {
            path: f.name().map_or_else(|_| String::from_utf8_lossy(f.name_raw()).into_owned(), |n| n.into_owned()),
            size: (!f.is_dir()).then(|| f.size()),
            dir: f.is_dir(),
            mtime: f.last_modified().and_then(|t| {
                let (y, mo, d) = (t.year() as i32, t.month() as i32, t.day() as i32);
                let t = glib::DateTime::from_local(y, mo, d, t.hour() as i32, t.minute() as i32, t.second() as f64);
                t.ok().map(|t| t.to_unix())
            }),
        });
    }
    Ok(out)
}

// ─── TAR und gepackte einzelne Dateien ───

/// Bricht das Lesen nach der Zeit oder beim Weiterblättern ab.
struct Limited<'a, R> {
    inner: R,
    end: Instant,
    cancel: &'a AtomicBool,
}

impl<R: Read> Read for Limited<'_, R> {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        if self.cancel.load(Ordering::Relaxed) || Instant::now() > self.end {
            return Err(io::Error::from(io::ErrorKind::TimedOut));
        }
        self.inner.read(buf)
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum Packed {
    Gzip,
    Xz,
    Bzip2,
    Zstd,
}

pub(crate) fn compression(head: &[u8]) -> Option<Packed> {
    [
        (&b"\x1f\x8b"[..], Packed::Gzip),
        (b"\xfd7zXZ\0", Packed::Xz),
        (b"BZh", Packed::Bzip2),
        (b"\x28\xb5\x2f\xfd", Packed::Zstd),
    ]
    .iter()
    .find_map(|(m, p)| head.starts_with(m).then_some(*p))
}

/// Kennung `ustar` oder, in alten TARs ohne Kennung (z. B. in manchen Debian-Paketen), die Prüfsumme des Kopfes.
pub(crate) fn is_tar(head: &[u8]) -> bool {
    if head.get(257..262) == Some(b"ustar") {
        return true;
    }
    let Some(head) = head.get(..512) else { return false };
    let sum: u32 = head.iter().enumerate().map(|(i, b)| if (148..156).contains(&i) { 32 } else { *b as u32 }).sum();
    let text = String::from_utf8_lossy(&head[148..156]);
    u32::from_str_radix(text.trim_matches([' ', '\0']), 8) == Ok(sum)
}

pub(crate) fn unpack<'a>(r: impl Read + 'a, how: Packed) -> Option<Box<dyn Read + 'a>> {
    Some(match how {
        Packed::Gzip => Box::new(flate2::read::MultiGzDecoder::new(r)),
        Packed::Xz => Box::new(lzma_rust2::XzReader::new(r, true)),
        Packed::Bzip2 => Box::new(bzip2::read::MultiBzDecoder::new(r)),
        Packed::Zstd => Box::new(Zstd::new(r)?),
    })
}

/// zstd aus mehreren Stücken hintereinander (so schreiben es z. B. Programme, die mit mehreren Kernen packen); der
/// Entpacker selbst hört nach dem ersten auf.
struct Zstd<R: Read> {
    decoder: ruzstd::decoding::FrameDecoder,
    source: BufReader<R>,
}

impl<R: Read> Zstd<R> {
    fn new(r: R) -> Option<Self> {
        let mut z = Self { decoder: ruzstd::decoding::FrameDecoder::new(), source: BufReader::new(r) };
        z.next_frame().ok()?.then_some(z)
    }

    /// Nächstes Stück beginnen; `false` am Ende der Datei.
    fn next_frame(&mut self) -> io::Result<bool> {
        use ruzstd::decoding::errors::{FrameDecoderError, ReadFrameHeaderError};
        while !self.source.fill_buf()?.is_empty() {
            match self.decoder.init(&mut self.source) {
                Ok(()) => return Ok(true),
                // Zusatzangaben ohne Inhalt
                Err(FrameDecoderError::ReadFrameHeaderError(ReadFrameHeaderError::SkipFrame { length, .. })) => {
                    io::copy(&mut Read::by_ref(&mut self.source).take(length.into()), &mut io::sink())?;
                }
                Err(e) => return Err(io::Error::other(e)),
            }
        }
        Ok(false)
    }
}

impl<R: Read> Read for Zstd<R> {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        while self.decoder.can_collect() == 0 && !buf.is_empty() {
            if !self.decoder.is_finished() {
                let one = ruzstd::decoding::BlockDecodingStrategy::UptoBlocks(1);
                self.decoder.decode_blocks(&mut self.source, one).map_err(io::Error::other)?;
            } else if !self.next_frame()? {
                return Ok(0);
            }
        }
        self.decoder.read(buf)
    }
}

/// RAR nach der Kennung.
pub(crate) fn is_rar(path: &Path) -> bool {
    let mut head = [0; 6];
    File::open(path).and_then(|mut f| f.read_exact(&mut head)).is_ok() && &head == b"Rar!\x1a\x07"
}

fn stream(r: impl Read, head: &[u8], name: &str) -> Result<Contents, Problem> {
    let Some(how) = compression(head) else { return Ok(tar(r)) };
    let mut r = unpack(r, how).ok_or(Problem::Unreadable)?;
    let mut start = Vec::new();
    Read::by_ref(&mut r).take(512).read_to_end(&mut start).map_err(|_| Problem::Unreadable)?;
    if is_tar(&start) {
        return Ok(tar(start.as_slice().chain(r)));
    }
    // Eine einzelne gepackte Datei: ihr Name ist der des Archivs ohne die Endung
    let inner = name.rsplit_once('.').map_or(name, |(n, _)| n);
    Ok(Contents { items: vec![Item { path: inner.to_string(), ..Default::default() }], ..Default::default() })
}

fn tar(r: impl Read) -> Contents {
    let mut out = Contents::default();
    let mut archive = tar::Archive::new(r);
    let Ok(entries) = archive.entries() else { return out };
    for e in entries {
        let Ok(e) = e else {
            // abgeschnitten, beschädigt oder zu lange
            out.cut = true;
            break;
        };
        if out.items.len() == MAX_ITEMS {
            out.cut = true;
            break;
        }
        let h = e.header();
        let dir = h.entry_type().is_dir();
        out.items.push(Item {
            path: String::from_utf8_lossy(&e.path_bytes()).into_owned(),
            size: h.entry_type().is_file().then(|| e.size()),
            dir,
            mtime: h.mtime().ok().map(|t| t as i64).filter(|t| *t > 0),
        });
    }
    out
}

/// Debian-Paket: ein `ar`-Archiv, die Dateien stehen in `data.tar.*`.
fn deb(mut r: impl Read) -> Result<Contents, Problem> {
    let bad = |_| Problem::Unreadable;
    r.read_exact(&mut [0; 8]).map_err(bad)?;
    loop {
        let mut head = [0; 60];
        r.read_exact(&mut head).map_err(bad)?;
        let size: u64 = String::from_utf8_lossy(&head[48..58]).trim().parse().map_err(|_| Problem::Unreadable)?;
        if head.starts_with(b"data.tar") {
            let mut data = r.take(size);
            let mut start = Vec::new();
            Read::by_ref(&mut data).take(512).read_to_end(&mut start).map_err(bad)?;
            return stream(start.clone().as_slice().chain(data), &start, "data.tar");
        }
        // Teile beginnen auf geraden Stellen
        io::copy(&mut Read::by_ref(&mut r).take(size + size % 2), &mut io::sink()).map_err(bad)?;
    }
}

// ─── Alles andere über 7z ───

fn with_7z(path: &Path, cancel: &AtomicBool) -> Result<Contents, Problem> {
    const INPUT: &str = "/tmp/archiv";
    let program = ["7z", "7zz", "7za"].into_iter().find(|p| glib::find_program_in_path(p).is_some());
    let mut cmd = sandbox::command(program.ok_or(Problem::Need7z)?, path, INPUT, None).ok_or(Problem::Need7z)?;
    // Leeres Kennwort, damit 7z nicht danach fragt
    cmd.args(["l", "-slt", "-ba", "-p", "-sccUTF-8", "--", INPUT]);
    let out = sandbox::output(cmd, Duration::from_secs(20), 16 << 20, cancel).ok_or(Problem::Unreadable)?;
    let mut c = parse_7z(&String::from_utf8_lossy(&out.stdout));
    c.cut |= out.cut;
    if !c.items.is_empty() {
        return Ok(c);
    }
    let text = String::from_utf8_lossy(&out.stderr) + String::from_utf8_lossy(&out.stdout);
    let locked = text.contains("assword") || text.contains("encrypted");
    Err(match () {
        _ if locked => Problem::Locked,
        _ if !out.success && sandbox::blocked() => Problem::Blocked,
        _ => Problem::Unreadable,
    })
}

/// Je Eintrag ein Absatz mit Zeilen `Path = …`, `Size = …`, `Modified = 2026-12-12 10:00:00`, `Attributes = D…`.
fn parse_7z(text: &str) -> Contents {
    let mut out = Contents::default();
    for block in text.replace('\r', "").split("\n\n") {
        let fields: HashMap<&str, &str> = block.lines().filter_map(|l| l.split_once(" = ")).collect();
        let Some(path) = fields.get("Path").filter(|p| !p.is_empty()) else { continue };
        if out.items.len() == MAX_ITEMS {
            out.cut = true;
            break;
        }
        let dir = fields.get("Folder") == Some(&"+") || fields.get("Attributes").is_some_and(|a| a.starts_with('D'));
        out.locked |= fields.get("Encrypted") == Some(&"+");
        out.items.push(Item {
            path: path.to_string(),
            size: fields.get("Size").and_then(|s| s.trim().parse().ok()).filter(|_| !dir),
            dir,
            mtime: fields.get("Modified").and_then(|t| local_time(t)),
        });
    }
    out
}

fn local_time(t: &str) -> Option<i64> {
    let n: Vec<i32> = t.get(..19)?.split(['-', ' ', ':']).map(|n| n.parse().ok()).collect::<Option<_>>()?;
    let [y, mo, d, h, mi, s] = n[..] else { return None };
    glib::DateTime::from_local(y, mo, d, h, mi, s as f64).ok().map(|t| t.to_unix())
}

// ─── Baum ───

#[derive(Debug, Default, PartialEq, Eq)]
pub struct Node {
    pub name: String,
    /// Bei Ordnern die Summe
    pub size: Option<u64>,
    pub dir: bool,
    pub mtime: Option<i64>,
    pub children: Vec<Node>,
}

#[derive(Debug, Default, PartialEq, Eq)]
pub struct Tree {
    pub roots: Vec<Node>,
    pub files: usize,
    pub dirs: usize,
    pub size: u64,
}

#[derive(Default)]
struct Building {
    item: Option<Item>,
    children: HashMap<String, Building>,
}

/// Aus den Pfaden einen Baum bauen; Ordner ohne eigenen Eintrag entstehen aus den Pfaden darunter.
pub fn tree(items: Vec<Item>) -> Tree {
    let mut root = Building::default();
    for item in items {
        let path = item.path.replace('\\', "/");
        let parts: Vec<&str> = path.split('/').filter(|p| !p.is_empty() && *p != ".").collect();
        if parts.is_empty() {
            continue;
        }
        let (dirs, rest) = parts.split_at(parts.len().min(MAX_DEPTH) - 1);
        let mut at = &mut root;
        for d in dirs {
            at = at.children.entry(d.to_string()).or_default();
        }
        at.children.entry(rest.join("/")).or_default().item = Some(item);
    }
    let mut out = Tree::default();
    out.roots = finish(root.children, &mut out.files, &mut out.dirs);
    out.size = out.roots.iter().filter_map(|n| n.size).sum();
    out
}

fn finish(children: HashMap<String, Building>, files: &mut usize, dirs: &mut usize) -> Vec<Node> {
    let mut nodes: Vec<Node> = children
        .into_iter()
        .map(|(name, b)| {
            let item = b.item.unwrap_or_default();
            let dir = item.dir || !b.children.is_empty();
            *(if dir { &mut *dirs } else { &mut *files }) += 1;
            let children = finish(b.children, files, dirs);
            let size = if dir { Some(children.iter().filter_map(|c| c.size).sum()) } else { item.size };
            Node { name, size, dir, mtime: item.mtime, children }
        })
        .collect();
    nodes.sort_by(|a, b| b.dir.cmp(&a.dir).then_with(|| natural_cmp(a.name.as_bytes(), b.name.as_bytes())));
    nodes
}

#[cfg(test)]
mod tests {
    use std::io::Write;

    use super::*;

    fn no() -> AtomicBool {
        AtomicBool::new(false)
    }

    fn sample_tar() -> Vec<u8> {
        let mut b = tar::Builder::new(Vec::new());
        for (name, data) in [("./a/eins.txt", "eins"), ("./a/zwei.txt", "zwei!"), ("./oben.txt", "")] {
            let mut h = tar::Header::new_gnu();
            h.set_size(data.len() as u64);
            h.set_mode(0o644);
            h.set_mtime(1_000_000_000);
            b.append_data(&mut h, name, data.as_bytes()).unwrap();
        }
        b.into_inner().unwrap()
    }

    fn check(path: &Path) {
        let c = list(path, &no()).unwrap();
        assert!(!c.cut, "{path:?}");
        assert_eq!(c.items[0].mtime, Some(1_000_000_000));
        let t = tree(c.items);
        assert_eq!((t.files, t.dirs, t.size), (3, 1, 9));
        assert_eq!((t.roots[0].name.as_str(), t.roots[0].size, t.roots[0].children.len()), ("a", Some(9), 2));
        assert_eq!(t.roots[1].name, "oben.txt");
    }

    #[test]
    fn tar_in_all_wrappings() {
        let d = tempfile::tempdir().unwrap();
        let tar = sample_tar();
        let p = |n: &str| d.path().join(n);
        std::fs::write(p("x.tar"), &tar).unwrap();
        let mut gz = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::fast());
        gz.write_all(&tar).unwrap();
        std::fs::write(p("x.tar.gz"), gz.finish().unwrap()).unwrap();
        let mut xz = lzma_rust2::XzWriter::new(Vec::new(), lzma_rust2::XzOptions::with_preset(1)).unwrap();
        xz.write_all(&tar).unwrap();
        let xz = xz.finish().unwrap();
        std::fs::write(p("x.txz"), &xz).unwrap();
        let mut bz = bzip2::write::BzEncoder::new(Vec::new(), bzip2::Compression::fast());
        bz.write_all(&tar).unwrap();
        std::fs::write(p("x.tbz2"), bz.finish().unwrap()).unwrap();
        let zst = ruzstd::encoding::compress_to_vec(tar.as_slice(), ruzstd::encoding::CompressionLevel::Fastest);
        std::fs::write(p("x.tar.zst"), zst).unwrap();
        // Debian-Paket mit ungeradem ersten Teil
        let mut deb = b"!<arch>\n".to_vec();
        for (name, data) in [("debian-binary", &b"2.0"[..]), ("control.tar.gz", b"x"), ("data.tar.xz", &xz)] {
            deb.extend(format!("{name:<16}{:<12}{:<6}{:<6}{:<8}{:<10}`\n", 0, 0, 0, 100644, data.len()).bytes());
            deb.extend(data);
            if data.len() % 2 == 1 {
                deb.push(b'\n');
            }
        }
        std::fs::write(p("x.deb"), deb).unwrap();
        for n in ["x.tar", "x.tar.gz", "x.txz", "x.tbz2", "x.tar.zst", "x.deb"] {
            check(&p(n));
        }
        // altes Format ohne Kennung
        let mut old = tar.clone();
        for at in (0..old.len()).step_by(512) {
            if old[at..].len() >= 512 && old[at + 257..].starts_with(b"ustar") {
                old[at + 257..at + 265].fill(0);
                old[at + 148..at + 156].fill(b' ');
                let sum: u32 = old[at..at + 512].iter().map(|b| *b as u32).sum();
                old[at + 148..at + 156].copy_from_slice(format!("{sum:06o}\0 ").as_bytes());
            }
        }
        std::fs::write(p("alt.tar"), old).unwrap();
        check(&p("alt.tar"));
        assert!(!is_tar(&[0; 512]));
        // abgeschnitten: was da ist, mit Hinweis
        std::fs::write(p("halb.tar"), &tar[..1400]).unwrap();
        let c = list(&p("halb.tar"), &no()).unwrap();
        assert!(c.cut && c.items.len() == 1);
    }

    #[test]
    fn single_file_and_zip() {
        let d = tempfile::tempdir().unwrap();
        let mut gz = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::fast());
        gz.write_all(b"nur Text").unwrap();
        let p = d.path().join("brief.txt.gz");
        std::fs::write(&p, gz.finish().unwrap()).unwrap();
        let c = list(&p, &no()).unwrap();
        assert_eq!((c.items.len(), c.items[0].path.as_str(), c.items[0].size), (1, "brief.txt", None));

        let p = d.path().join("x.zip");
        let mut z = zip::ZipWriter::new(File::create(&p).unwrap());
        let t = zip::DateTime::from_date_and_time(2026, 12, 12, 10, 30, 0).unwrap();
        let o = zip::write::SimpleFileOptions::default().last_modified_time(t);
        z.add_directory("leer/", o).unwrap();
        z.start_file("a/ä.txt", o).unwrap();
        z.write_all(b"abc").unwrap();
        z.finish().unwrap();
        let c = list(&p, &no()).unwrap();
        assert_eq!(c.items[1].mtime, local_time("2026-12-12 10:30:00"));
        let t = tree(c.items);
        assert_eq!((t.files, t.dirs, t.size), (1, 2, 3));
        std::fs::write(&p, b"PK kaputt").unwrap();
        assert_eq!(list(&p, &no()), Err(Problem::Unreadable));
    }

    #[test]
    fn output_of_7z() {
        let t = "Path = a\nFolder = +\nAttributes = D_ drwxr-xr-x\n\nPath = a/b = c.txt\nSize = 12\nModified = 2026-12-12 10:00:00.1234\nEncrypted = +\n\n";
        let c = parse_7z(t);
        assert!(c.locked && c.items[0].dir && c.items[0].size.is_none());
        assert_eq!((c.items[1].path.as_str(), c.items[1].size), ("a/b = c.txt", Some(12)));
        assert!(c.items[1].mtime.is_some());
    }

    #[test]
    fn deep_paths_stay_manageable() {
        let path = "x/".repeat(100_000) + "ende";
        let t = tree(vec![Item { path, ..Default::default() }]);
        assert_eq!((t.files, t.dirs), (1, MAX_DEPTH - 1));
    }
}
