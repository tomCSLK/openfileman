//! Text aus Dateien für die Inhaltssuche (Schritt 4b.4): Text und Code direkt (UTF-8, UTF-16 mit Kennung, sonst
//! Windows-1252), Word/Excel/PowerPoint, LibreOffice und EPUB aus dem ZIP-Inhalt, PDF über `pdftotext`
//! (Paket poppler-utils, eigener Prozess mit Zeitgrenze).
//!
//! Der ausgelesene Text von PDF- und Office-Dateien wird gemerkt ([`TextCache`]), weil das Auslesen dauert;
//! Text- und Code-Dateien werden bei jeder Suche frisch gelesen und nirgends abgelegt.

use std::collections::{HashMap, HashSet};
use std::io::{self, Read, Write};
use std::os::unix::fs::{MetadataExt, OpenOptionsExt};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant};

use crate::query::TypeGroup;

/// Text- und Code-Dateien bis zu dieser Größe (darüber sind es Protokolle und Datenabzüge).
pub const MAX_TEXT: u64 = 10 << 20;
/// PDF- und Office-Dateien bis zu dieser Größe.
pub const MAX_DOC: u64 = 100 << 20;
/// So viel Text wird aus einer PDF- oder Office-Datei höchstens übernommen.
const MAX_OUT: u64 = 20 << 20;
/// So viel Text merkt sich der Zwischenspeicher insgesamt.
const MAX_CACHE: usize = 64 << 20;
const PDF_LIMIT: Duration = Duration::from_secs(20);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Source {
    Text,
    Pdf,
    Docx,
    Xlsx,
    Pptx,
    Odf,
    Epub,
}

impl Source {
    /// Wie eine Datei zu lesen ist, nach ihrem Namen; `None`: kein Text (Bilder, Videos, Archive, altes
    /// Office-Format). Unbekannte Endungen gelten als Text, ob es stimmt, zeigt sich beim Lesen (Nullbytes).
    pub fn of_name(name: &str) -> Option<Self> {
        let ext = name.rsplit_once('.').map(|(_, e)| e.to_ascii_lowercase()).unwrap_or_default();
        Some(match ext.as_str() {
            "pdf" => Self::Pdf,
            "docx" | "docm" | "dotx" => Self::Docx,
            "xlsx" | "xlsm" | "xltx" => Self::Xlsx,
            "pptx" | "pptm" | "potx" | "ppsx" => Self::Pptx,
            "odt" | "ods" | "odp" | "odg" | "ott" | "ots" | "otp" => Self::Odf,
            "epub" => Self::Epub,
            "svg" => Self::Text,
            "doc" | "xls" | "ppt" | "djvu" | "xps" | "vsdx" | "pages" | "numbers" | "key" => return None,
            // häufige Binärdateien, die man nicht erst öffnen muss
            "o" | "a" | "so" | "rlib" | "rmeta" | "class" | "pyc" | "exe" | "dll" | "bin" | "woff" | "woff2" | "ttf"
            | "otf" | "eot" | "mo" | "sqlite" | "db" | "jar" | "apk" | "img" | "vdi" | "qcow2" | "wasm" => return None,
            _ => match TypeGroup::of_name(name) {
                TypeGroup::Image | TypeGroup::Video | TypeGroup::Audio | TypeGroup::Archive => return None,
                _ => Self::Text,
            },
        })
    }

    pub fn max_size(self) -> u64 {
        if self == Self::Text { MAX_TEXT } else { MAX_DOC }
    }
}

// ─── Textdateien ───────────────────────────────────────────────────────────────────────────────────

/// Inhalt einer Textdatei; `None`: keine Textdatei, zu groß oder nicht lesbar.
pub fn read_text(path: &Path) -> Option<String> {
    // nur echte Dateien: eine benannte Pipe würde beim Öffnen hängen
    let meta = std::fs::symlink_metadata(path).ok().filter(|m| m.is_file() && m.len() <= MAX_TEXT)?;
    let mut f = std::fs::File::open(path).ok()?;
    let mut data = Vec::with_capacity(meta.len() as usize + 1);
    // erst der Anfang: Binärdateien nicht ganz lesen
    Read::by_ref(&mut f).take(8192).read_to_end(&mut data).ok()?;
    let utf16 = data.starts_with(&[0xFF, 0xFE]) || data.starts_with(&[0xFE, 0xFF]);
    if !utf16 && memchr::memchr(0, &data).is_some() {
        return None;
    }
    f.take(MAX_TEXT).read_to_end(&mut data).ok()?;
    Some(decode(data))
}

pub(crate) fn decode(data: Vec<u8>) -> String {
    let wide = |be: bool| {
        let units: Vec<u16> = data[2..]
            .as_chunks::<2>()
            .0
            .iter()
            .map(|c| if be { u16::from_be_bytes(*c) } else { u16::from_le_bytes(*c) })
            .collect();
        String::from_utf16_lossy(&units)
    };
    if data.starts_with(&[0xFF, 0xFE]) {
        return wide(false);
    }
    if data.starts_with(&[0xFE, 0xFF]) {
        return wide(true);
    }
    match String::from_utf8(data) {
        Ok(s) => s,
        // ältere deutsche Texte: Windows-1252 bzw. Latin-1
        Err(e) => e.into_bytes().into_iter().map(cp1252).collect(),
    }
}

fn cp1252(b: u8) -> char {
    const HIGH: [char; 32] = [
        '€', '\u{81}', '‚', 'ƒ', '„', '…', '†', '‡', 'ˆ', '‰', 'Š', '‹', 'Œ', '\u{8d}', 'Ž', '\u{8f}', '\u{90}', '‘',
        '’', '“', '”', '•', '–', '—', '˜', '™', 'š', '›', 'œ', '\u{9d}', 'ž', 'Ÿ',
    ];
    if (0x80..0xA0).contains(&b) { HIGH[b as usize - 0x80] } else { b as char }
}

// ─── PDF ───────────────────────────────────────────────────────────────────────────────────────────

/// Ist `pdftotext` (poppler-utils) da? Ohne das werden PDF-Dateien ausgelassen.
pub fn has_pdftotext() -> bool {
    static FOUND: OnceLock<bool> = OnceLock::new();
    *FOUND.get_or_init(|| {
        std::env::var_os("PATH").is_some_and(|p| std::env::split_paths(&p).any(|d| d.join("pdftotext").is_file()))
    })
}

/// Text einer PDF-Datei (leer, wenn keiner darin oder die Datei kaputt bzw. verschlüsselt ist); `None`, wenn
/// das Programm nicht startet.
fn pdf_text(path: &Path) -> Option<String> {
    let mut child = Command::new("pdftotext")
        .args(["-q", "-enc", "UTF-8", "-nopgbrk"])
        .arg(path)
        .arg("-")
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .ok()?;
    let out = child.stdout.take()?;
    // Lesen im eigenen Faden, damit die Zeitgrenze auch greift, wenn nichts kommt
    let reader = std::thread::spawn(move || {
        let mut data = Vec::new();
        let _ = out.take(MAX_OUT).read_to_end(&mut data);
        data
    });
    let start = Instant::now();
    let mut pause = Duration::from_millis(1);
    while !reader.is_finished() && start.elapsed() < PDF_LIMIT {
        std::thread::sleep(pause);
        pause = (pause * 2).min(Duration::from_millis(20));
    }
    // beendet auch ein Programm, das noch schreibt, obwohl die Höchstmenge gelesen ist
    let _ = child.kill();
    let _ = child.wait();
    Some(String::from_utf8_lossy(&reader.join().unwrap_or_default()).into_owned())
}

// ─── Office ────────────────────────────────────────────────────────────────────────────────────────

fn office_text(path: &Path, source: Source) -> Option<String> {
    let mut zip = zip::ZipArchive::new(io::BufReader::new(std::fs::File::open(path).ok()?)).ok()?;
    let wanted = |n: &str| match source {
        Source::Docx => {
            let Some(f) = n.strip_prefix("word/") else { return false };
            f == "document.xml"
                || ["header", "footer", "footnotes", "endnotes", "comments"].iter().any(|p| f.starts_with(p))
                    && f.ends_with(".xml")
        }
        Source::Xlsx => n == "xl/sharedStrings.xml" || n.starts_with("xl/worksheets/") && n.ends_with(".xml"),
        Source::Pptx => {
            (n.starts_with("ppt/slides/") || n.starts_with("ppt/notesSlides/")) && n.ends_with(".xml")
        }
        Source::Odf => n == "content.xml",
        Source::Epub => [".xhtml", ".html", ".htm"].iter().any(|e| n.ends_with(e)),
        _ => false,
    };
    let mut names: Vec<String> = zip.file_names().flatten().filter(|n| wanted(n)).map(|n| n.into_owned()).collect();
    names.sort();
    let mut out = String::new();
    for n in names {
        let mut data = Vec::new();
        let Ok(f) = zip.by_name(&n) else { continue };
        // Höchstmenge auch gegen „ZIP-Bomben“
        let _ = f.take(MAX_OUT).read_to_end(&mut data);
        let style = match source {
            Source::Docx | Source::Pptx => Style::OnlyT,
            Source::Xlsx if n.starts_with("xl/worksheets/") => Style::Sheet,
            Source::Xlsx => Style::OnlyT,
            _ => Style::All,
        };
        xml_text(&String::from_utf8_lossy(&data), style, &mut out);
        out.push('\n');
        if out.len() as u64 > MAX_OUT {
            break;
        }
    }
    Some(out)
}

/// Welcher Text aus dem XML zählt.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Style {
    /// aller Text (LibreOffice, EPUB)
    All,
    /// nur `<w:t>`, `<a:t>`, `<t>` (Word, PowerPoint, Excel-Texttabelle)
    OnlyT,
    /// Excel-Blatt: Zahlen und Ergebnisse aus `<v>`, nicht die Verweise auf die Texttabelle (`t="s"`)
    Sheet,
}

/// Text aus XML bzw. XHTML ohne Auszeichnung; Absätze und Zeilen werden zu Zeilen, Zellen zu Tabulatoren.
fn xml_text(xml: &str, style: Style, out: &mut String) {
    let mut rest = xml;
    let mut in_t = false;
    let mut in_v = false;
    let mut reference = false;
    while !rest.is_empty() {
        let Some(lt) = rest.find('<') else {
            if style == Style::All {
                unescape(rest, out);
            }
            break;
        };
        if lt > 0 && (style == Style::All || in_t || in_v && !reference) {
            unescape(&rest[..lt], out);
        }
        rest = &rest[lt..];
        if let Some(r) = rest.strip_prefix("<!--") {
            rest = r.find("-->").map_or("", |e| &r[e + 3..]);
            continue;
        }
        if let Some(r) = rest.strip_prefix("<![CDATA[") {
            let e = r.find("]]>").unwrap_or(r.len());
            if style == Style::All || in_t {
                out.push_str(&r[..e]);
            }
            rest = r.get(e + 3..).unwrap_or("");
            continue;
        }
        let Some(gt) = rest.find('>') else { break };
        let tag = &rest[1..gt];
        rest = &rest[gt + 1..];
        let closing = tag.starts_with('/');
        let empty = tag.ends_with('/');
        let body = tag.trim_start_matches('/').trim_end_matches('/');
        let full = body.split([' ', '\n', '\t', '\r']).next().unwrap_or("");
        let (ns, name) = full.split_once(':').unwrap_or(("", full));
        match name {
            // Skripte und Formatvorlagen in EPUB-Seiten, gelöschter Text und Feldbefehle in Word
            "script" | "style" if style == Style::All && ns.is_empty() && !closing && !empty => {
                let end = format!("</{full}");
                rest = rest.find(&end).map_or("", |e| &rest[e..]);
            }
            "t" if style != Style::All => in_t = !closing && !empty,
            "v" if style == Style::Sheet => in_v = !closing && !empty,
            "c" if style == Style::Sheet => {
                if closing {
                    out.push('\t');
                } else {
                    reference = body.contains(" t=\"s\"") || body.contains(" t=\"b\"") || body.contains(" t=\"e\"");
                }
            }
            "br" | "line-break" => out.push('\n'),
            "p" | "h" | "row" | "si" | "tr" | "table-row" | "li" | "div" | "h1" | "h2" | "h3" | "h4" | "h5" | "h6"
            | "title"
                if closing || empty =>
            {
                if !out.ends_with('\n') {
                    out.push('\n')
                }
            }
            "tab" => out.push('\t'),
            "tc" | "td" | "th" | "table-cell" if closing => out.push('\t'),
            "s" if ns == "text" => out.push(' '),
            _ => {}
        }
    }
}

pub(crate) fn unescape(s: &str, out: &mut String) {
    let mut rest = s;
    while let Some(i) = rest.find('&') {
        out.push_str(&rest[..i]);
        rest = &rest[i..];
        let end = rest.bytes().take(12).position(|b| b == b';');
        let c = end.and_then(|e| match &rest[1..e] {
            "amp" => Some('&'),
            "lt" => Some('<'),
            "gt" => Some('>'),
            "quot" => Some('"'),
            "apos" => Some('\''),
            "nbsp" => Some(' '),
            "auml" => Some('ä'),
            "ouml" => Some('ö'),
            "uuml" => Some('ü'),
            "Auml" => Some('Ä'),
            "Ouml" => Some('Ö'),
            "Uuml" => Some('Ü'),
            "szlig" => Some('ß'),
            n => {
                let n = n.strip_prefix('#')?;
                let v = match n.strip_prefix(['x', 'X']) {
                    Some(h) => u32::from_str_radix(h, 16).ok()?,
                    None => n.parse().ok()?,
                };
                char::from_u32(v)
            }
        });
        match (c, end) {
            (Some(c), Some(e)) => {
                out.push(c);
                rest = &rest[e + 1..];
            }
            _ => {
                out.push('&');
                rest = &rest[1..];
            }
        }
    }
    out.push_str(rest);
}

// ─── Zwischenspeicher ──────────────────────────────────────────────────────────────────────────────

#[derive(Clone)]
struct Cached {
    mtime: (i64, i64),
    size: u64,
    text: Arc<str>,
}

/// Ausgelesener Text von PDF- und Office-Dateien. Gemerkt wird nur, was unter `home` liegt (nichts von
/// USB-Sticks), und nur solange die Datei unverändert da ist; die Datei ist nur für den Benutzer lesbar.
pub struct TextCache {
    file: Option<PathBuf>,
    home: PathBuf,
    map: Mutex<HashMap<PathBuf, Cached>>,
    /// Dateien, die gerade ausgelesen werden
    busy: Mutex<HashSet<PathBuf>>,
    changed: AtomicBool,
}

/// Trägt die Datei nach dem Auslesen wieder aus, auch bei einem Fehler darin.
struct Busy<'a>(&'a TextCache, &'a Path);

impl Drop for Busy<'_> {
    fn drop(&mut self) {
        self.0.busy.lock().unwrap().remove(self.1);
    }
}

const MAGIC: &[u8; 8] = b"DMTEXT01";

impl TextCache {
    /// Leer bzw. aus `file` geladen; Einträge zu gelöschten oder geänderten Dateien fallen dabei weg.
    /// Ohne `file` wird nur im Speicher gemerkt.
    pub fn open(file: Option<PathBuf>, home: &Path) -> Self {
        let mut map = file.as_deref().and_then(load).unwrap_or_default();
        let before = map.len();
        map.retain(|p, c| stamp(p).is_some_and(|s| s == (c.mtime, c.size)));
        let changed = AtomicBool::new(map.len() != before);
        Self { file, home: home.to_path_buf(), map: Mutex::new(map), busy: Mutex::default(), changed }
    }

    pub fn len(&self) -> usize {
        self.map.lock().unwrap().len()
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    /// Text einer PDF- oder Office-Datei, gemerkt oder frisch ausgelesen. Ein begonnenes Auslesen läuft trotz
    /// `cancel` zu Ende und wird gemerkt (sonst finge ein großes PDF bei jedem getippten Zeichen von vorn an);
    /// wer dieselbe Datei inzwischen braucht, wartet darauf.
    pub fn get(&self, path: &Path, source: Source, cancel: &AtomicBool) -> Option<Arc<str>> {
        let (mtime, size) = stamp(path)?;
        if size > MAX_DOC {
            return None;
        }
        let _busy = loop {
            let free = self.busy.lock().unwrap().insert(path.to_path_buf());
            let busy = free.then(|| Busy(self, path));
            if let Some(c) = self.map.lock().unwrap().get(path)
                && (c.mtime, c.size) == (mtime, size)
            {
                return Some(c.text.clone());
            }
            if cancel.load(Ordering::Relaxed) {
                return None;
            }
            if let Some(b) = busy {
                break b;
            }
            std::thread::sleep(Duration::from_millis(5));
        };
        let text = match source {
            Source::Text => return None,
            Source::Pdf if !has_pdftotext() => return None,
            Source::Pdf => pdf_text(path)?,
            _ => office_text(path, source).unwrap_or_default(),
        };
        let text: Arc<str> = text.into();
        if path.starts_with(&self.home) {
            let mut map = self.map.lock().unwrap();
            let total: usize = map.values().map(|c| c.text.len()).sum();
            if total + text.len() <= MAX_CACHE {
                map.insert(path.to_path_buf(), Cached { mtime, size, text: text.clone() });
                self.changed.store(true, Ordering::Relaxed);
            }
        }
        Some(text)
    }

    /// Schreiben, wenn sich etwas geändert hat (erst daneben, dann umbenennen).
    pub fn save(&self) -> io::Result<()> {
        let Some(file) = &self.file else { return Ok(()) };
        if !self.changed.swap(false, Ordering::Relaxed) {
            return Ok(());
        }
        let map = self.map.lock().unwrap().clone();
        if let Some(d) = file.parent() {
            std::fs::create_dir_all(d)?;
        }
        let tmp = file.with_extension("neu");
        let _ = std::fs::remove_file(&tmp);
        let mut raw = std::fs::OpenOptions::new().write(true).create_new(true).mode(0o600).open(&tmp)?;
        raw.write_all(MAGIC)?;
        let mut w = flate2::write::GzEncoder::new(io::BufWriter::new(raw), flate2::Compression::fast());
        for (p, c) in &map {
            // Pfade, die kein UTF-8 sind, werden nicht gemerkt
            let Some(p) = p.to_str() else { continue };
            w.write_all(&(p.len() as u32).to_le_bytes())?;
            w.write_all(p.as_bytes())?;
            w.write_all(&c.mtime.0.to_le_bytes())?;
            w.write_all(&c.mtime.1.to_le_bytes())?;
            w.write_all(&c.size.to_le_bytes())?;
            w.write_all(&(c.text.len() as u32).to_le_bytes())?;
            w.write_all(c.text.as_bytes())?;
        }
        w.finish()?.into_inner().map_err(|e| e.into_error())?.sync_all()?;
        std::fs::rename(&tmp, file)
    }
}

fn stamp(p: &Path) -> Option<((i64, i64), u64)> {
    let m = std::fs::symlink_metadata(p).ok().filter(|m| m.is_file())?;
    Some(((m.mtime(), m.mtime_nsec()), m.len()))
}

/// `None` bei fehlender, fremder oder kaputter Datei (dann wird neu ausgelesen).
fn load(file: &Path) -> Option<HashMap<PathBuf, Cached>> {
    let mut f = std::fs::File::open(file).ok()?;
    let mut magic = [0u8; 8];
    f.read_exact(&mut magic).ok()?;
    if &magic != MAGIC {
        return None;
    }
    let mut d = Vec::new();
    flate2::read::GzDecoder::new(io::BufReader::new(f)).take(2 * MAX_CACHE as u64).read_to_end(&mut d).ok()?;
    let mut o = 0usize;
    let mut take = |n: usize| {
        let s = d.get(o..o.checked_add(n)?)?;
        o += n;
        Some(s)
    };
    let mut map = HashMap::new();
    while let Some(n) = take(4) {
        let n = u32::from_le_bytes(n.try_into().ok()?) as usize;
        let p = String::from_utf8(take(n)?.to_vec()).ok()?;
        let s = i64::from_le_bytes(take(8)?.try_into().ok()?);
        let ns = i64::from_le_bytes(take(8)?.try_into().ok()?);
        let size = u64::from_le_bytes(take(8)?.try_into().ok()?);
        let n = u32::from_le_bytes(take(4)?.try_into().ok()?) as usize;
        let text = std::str::from_utf8(take(n)?).ok()?.into();
        map.insert(PathBuf::from(p), Cached { mtime: (s, ns), size, text });
    }
    Some(map)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn zip_with(path: &Path, files: &[(&str, &str)]) {
        let mut z = zip::ZipWriter::new(std::fs::File::create(path).unwrap());
        for (n, t) in files {
            z.start_file(*n, zip::write::SimpleFileOptions::default()).unwrap();
            z.write_all(t.as_bytes()).unwrap();
        }
        z.finish().unwrap();
    }

    #[test]
    fn arten() {
        assert_eq!(Source::of_name("a.PDF"), Some(Source::Pdf));
        assert_eq!(Source::of_name("README"), Some(Source::Text));
        assert_eq!(Source::of_name("x.rs"), Some(Source::Text));
        assert_eq!(Source::of_name("logo.svg"), Some(Source::Text));
        assert_eq!(Source::of_name("foto.jpg"), None);
        assert_eq!(Source::of_name("alt.doc"), None);
        assert_eq!(Source::of_name("plan.odt"), Some(Source::Odf));
    }

    #[test]
    fn kodierungen() {
        let d = tempfile::tempdir().unwrap();
        let w = |n: &str, b: &[u8]| {
            let p = d.path().join(n);
            std::fs::write(&p, b).unwrap();
            p
        };
        assert_eq!(read_text(&w("u8.txt", "Grüße".as_bytes())).as_deref(), Some("Grüße"));
        assert_eq!(read_text(&w("latin.txt", b"Gr\xfc\xdfe \x84Fest\x93")).as_deref(), Some("Grüße „Fest“"));
        let mut u16le = vec![0xFF, 0xFE];
        u16le.extend("Grüße".encode_utf16().flat_map(u16::to_le_bytes));
        assert_eq!(read_text(&w("u16.txt", &u16le)).as_deref(), Some("Grüße"));
        assert_eq!(read_text(&w("bin.dat", b"abc\0def")), None);
        assert_eq!(read_text(d.path()), None, "Ordner");
        let link = d.path().join("link.txt");
        std::os::unix::fs::symlink(d.path().join("u8.txt"), &link).unwrap();
        assert_eq!(read_text(&link), None, "Verknüpfungen werden nicht verfolgt");
    }

    #[test]
    fn office() {
        let d = tempfile::tempdir().unwrap();
        let p = d.path().join("a.docx");
        zip_with(
            &p,
            &[
                (
                    "word/document.xml",
                    "<w:document>\n <w:p><w:r><w:t>Som</w:t></w:r>\n<w:r><w:t xml:space=\"preserve\">merfest &amp; Tanz</w:t></w:r></w:p>\
                     <w:p><w:r><w:instrText>PAGE</w:instrText><w:delText>weg</w:delText><w:t>Zweiter</w:t></w:r></w:p></w:document>",
                ),
                ("word/styles.xml", "<w:t>nicht</w:t>"),
            ],
        );
        assert_eq!(office_text(&p, Source::Docx).unwrap().trim(), "Sommerfest & Tanz\nZweiter");
        let p = d.path().join("a.xlsx");
        zip_with(
            &p,
            &[
                ("xl/sharedStrings.xml", "<sst><si><t>Kuchen</t></si><si><t>Kaffee</t></si></sst>"),
                (
                    "xl/worksheets/sheet1.xml",
                    "<row><c r=\"A1\" t=\"s\"><v>1</v></c><c r=\"B1\"><v>4711.5</v></c>\
                     <c r=\"C1\" t=\"inlineStr\"><is><t>direkt</t></is></c></row>",
                ),
            ],
        );
        let t = office_text(&p, Source::Xlsx).unwrap();
        assert!(t.contains("Kuchen\nKaffee") && t.contains("4711.5") && t.contains("direkt"), "{t:?}");
        assert!(!t.contains("1\t4711"), "Verweis auf die Texttabelle ist kein Inhalt: {t:?}");
        let p = d.path().join("a.odt");
        zip_with(&p, &[("content.xml", "<office:text><text:h>Plan</text:h><text:p>Auf<text:span>bau</text:span><text:s/>&#252;ber</text:p></office:text>")]);
        assert_eq!(office_text(&p, Source::Odf).unwrap().trim(), "Plan\nAufbau über");
        std::fs::write(d.path().join("kaputt.docx"), b"kein zip").unwrap();
        assert!(office_text(&d.path().join("kaputt.docx"), Source::Docx).is_none());
    }

    #[test]
    fn zwischenspeicher() {
        let d = tempfile::tempdir().unwrap();
        let home = d.path().join("home");
        std::fs::create_dir(&home).unwrap();
        let (a, b, fremd) = (home.join("a.odt"), home.join("b.odt"), d.path().join("stick.odt"));
        for p in [&a, &b, &fremd] {
            zip_with(p, &[("content.xml", "<text:p>Inhalt</text:p>")]);
        }
        let file = d.path().join("cache/texte.bin");
        let no = AtomicBool::new(false);
        let c = TextCache::open(Some(file.clone()), &home);
        for p in [&a, &b, &fremd] {
            assert_eq!(c.get(p, Source::Odf, &no).unwrap().trim(), "Inhalt");
        }
        assert_eq!(c.len(), 2, "nur der persönliche Ordner wird gemerkt");
        c.save().unwrap();
        assert_eq!(std::fs::metadata(&file).unwrap().mode() & 0o777, 0o600);
        assert!(c.busy.lock().unwrap().is_empty());
        // gelöschte Dateien verschwinden beim Laden, geänderte werden neu gelesen
        std::fs::remove_file(&b).unwrap();
        let c = TextCache::open(Some(file.clone()), &home);
        assert_eq!(c.len(), 1);
        zip_with(&a, &[("content.xml", "<text:p>Anderer Inhalt</text:p>")]);
        assert_eq!(c.get(&a, Source::Odf, &no).unwrap().trim(), "Anderer Inhalt");
        std::fs::write(&file, b"DMTEXT01kaputt").unwrap();
        assert!(TextCache::open(Some(file), &home).is_empty());
    }
}
