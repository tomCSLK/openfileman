//! Dateisystem und Datenformate des Prototyps: Ordner lesen, Zwischenablage- und Zieh-Formate,
//! Kopieren/Verschieben. Ohne Oberfläche.

use std::borrow::Cow;
use std::cmp::Ordering;
use std::ffi::OsString;
use std::os::unix::ffi::OsStrExt;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant, UNIX_EPOCH};

use cosmic::iced::clipboard::mime::{AllowedMimeTypes, AsMimeTypes};

const URI_LIST: &str = "text/uri-list";
const GNOME_COPIED: &str = "x-special/gnome-copied-files";
const TEXT: &str = "text/plain;charset=utf-8";

#[derive(Clone, Debug)]
pub struct Item {
    pub name: OsString,
    pub display: String,
    pub key: String,
    pub is_dir: bool,
    pub hidden: bool,
    pub size: u64,
    pub mtime: i64,
}

impl Item {
    /// Grobe Art aus der Endung (der Prototyp rät keinen MIME-Typ).
    pub fn kind(&self) -> &str {
        if self.is_dir {
            return "Ordner";
        }
        match self.display.rsplit_once('.') {
            Some((_, ext)) if !ext.is_empty() && ext.len() <= 6 => ext,
            _ => "Datei",
        }
    }
}

pub type Sender = tokio::sync::mpsc::UnboundedSender<(Vec<Item>, bool, Option<String>)>;

/// Liest `dir` mit `std::fs`, schickt den ersten Stapel sofort und danach gesammelt höchstens alle `flush`.
pub fn read_dir(dir: &Path, batch: usize, flush: Duration, tx: Sender) {
    let rd = match std::fs::read_dir(dir) {
        Ok(rd) => rd,
        Err(e) => {
            let _ = tx.send((Vec::new(), true, Some(format!("{}: {e}", dir.display()))));
            return;
        }
    };
    let mut pending = Vec::with_capacity(batch);
    let mut sent_first = false;
    let mut last = Instant::now();
    for entry in rd.flatten() {
        let name = entry.file_name();
        let display = name.to_string_lossy().into_owned();
        // Wie GIO: Symlinks auf Ordner zählen als Ordner, Größe und Zeit vom Ziel
        let meta = std::fs::metadata(entry.path()).or_else(|_| entry.metadata());
        let (is_dir, size, mtime) = match &meta {
            Ok(m) => (
                m.is_dir(),
                m.len(),
                m.modified().ok().and_then(|t| t.duration_since(UNIX_EPOCH).ok()).map_or(0, |d| d.as_secs() as i64),
            ),
            Err(_) => (false, 0, 0),
        };
        pending.push(Item {
            hidden: display.starts_with('.'),
            key: display.to_lowercase(),
            display,
            name,
            is_dir,
            size,
            mtime,
        });
        if pending.len() >= batch && (!sent_first || last.elapsed() >= flush) {
            if tx.send((std::mem::take(&mut pending), false, None)).is_err() {
                return;
            }
            sent_first = true;
            last = Instant::now();
        }
    }
    let _ = tx.send((pending, true, None));
}

/// Natürliche Sortierung: „datei-2“ vor „datei-10“ (wie im GTK-Prototyp).
pub fn natural_cmp(a: &[u8], b: &[u8]) -> Ordering {
    fn trim(s: &[u8]) -> &[u8] {
        let k = s.iter().position(|&c| c != b'0').unwrap_or(s.len());
        &s[k..]
    }
    let (mut i, mut j) = (0, 0);
    while i < a.len() && j < b.len() {
        if a[i].is_ascii_digit() && b[j].is_ascii_digit() {
            let (si, sj) = (i, j);
            while i < a.len() && a[i].is_ascii_digit() {
                i += 1;
            }
            while j < b.len() && b[j].is_ascii_digit() {
                j += 1;
            }
            let (na, nb) = (trim(&a[si..i]), trim(&b[sj..j]));
            let o = na.len().cmp(&nb.len()).then_with(|| na.cmp(nb));
            if o != Ordering::Equal {
                return o;
            }
        } else {
            let o = a[i].cmp(&b[j]);
            if o != Ordering::Equal {
                return o;
            }
            i += 1;
            j += 1;
        }
    }
    (a.len() - i).cmp(&(b.len() - j))
}

pub fn format_size(n: u64) -> String {
    const UNITS: [&str; 5] = ["Bytes", "kB", "MB", "GB", "TB"];
    let mut v = n as f64;
    let mut u = 0;
    while v >= 1000.0 && u < UNITS.len() - 1 {
        v /= 1000.0;
        u += 1;
    }
    if u == 0 { format!("{n} Bytes") } else { format!("{v:.1} {}", UNITS[u]) }
}

/// Datum ohne Zeitzonen-Bibliothek: UTC, für den Prototyp genügt das.
pub fn format_time(secs: i64) -> String {
    if secs <= 0 {
        return String::new();
    }
    let days = secs.div_euclid(86_400);
    let rem = secs.rem_euclid(86_400);
    // Tage seit 1970 → Datum (Algorithmus von H. Hinnant)
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = yoe + era * 400 + i64::from(m <= 2);
    format!("{d:02}.{m:02}.{y} {:02}:{:02} UTC", rem / 3600, rem % 3600 / 60)
}

// ─── URIs ─────────────────────────────────────────────────────────────────────

fn path_to_uri(p: &Path) -> String {
    let mut s = String::from("file://");
    for &b in p.as_os_str().as_bytes() {
        if b.is_ascii_alphanumeric() || b"/-_.~".contains(&b) {
            s.push(b as char);
        } else {
            s.push_str(&format!("%{b:02X}"));
        }
    }
    s
}

fn uri_to_path(uri: &str) -> Option<PathBuf> {
    let rest = uri.strip_prefix("file://")?;
    let rest = rest.strip_prefix("localhost").unwrap_or(rest);
    let bytes = rest.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%' && i + 2 < bytes.len() {
            let hex = std::str::from_utf8(&bytes[i + 1..i + 3]).ok()?;
            out.push(u8::from_str_radix(hex, 16).ok()?);
            i += 3;
        } else {
            out.push(bytes[i]);
            i += 1;
        }
    }
    Some(PathBuf::from(<OsString as std::os::unix::ffi::OsStringExt>::from_vec(out)))
}

fn parse_uri_list(text: &str) -> Vec<PathBuf> {
    text.lines()
        .map(str::trim)
        .filter(|l| !l.is_empty() && !l.starts_with('#'))
        .filter_map(uri_to_path)
        .collect()
}

// ─── Zwischenablage: Kopieren/Ausschneiden ────────────────────────────────────

/// Inhalt der Zwischenablage: Dateien und ob ausgeschnitten.
#[derive(Clone, Debug)]
pub struct Clip {
    pub paths: Vec<PathBuf>,
    pub cut: bool,
}

impl AsMimeTypes for Clip {
    fn available(&self) -> Cow<'static, [String]> {
        Cow::Owned(vec![GNOME_COPIED.into(), URI_LIST.into(), TEXT.into()])
    }

    fn as_bytes(&self, mime: &str) -> Option<Cow<'static, [u8]>> {
        let uris: Vec<String> = self.paths.iter().map(|p| path_to_uri(p)).collect();
        let s = match mime {
            GNOME_COPIED => format!("{}\n{}", if self.cut { "cut" } else { "copy" }, uris.join("\n")),
            URI_LIST => uris.join("\r\n") + "\r\n",
            TEXT => self.paths.iter().map(|p| p.display().to_string()).collect::<Vec<_>>().join("\n"),
            _ => return None,
        };
        Some(Cow::Owned(s.into_bytes()))
    }
}

impl AllowedMimeTypes for Clip {
    fn allowed() -> Cow<'static, [String]> {
        Cow::Owned(vec![GNOME_COPIED.into(), URI_LIST.into()])
    }
}

impl TryFrom<(Vec<u8>, String)> for Clip {
    type Error = ();

    fn try_from((data, mime): (Vec<u8>, String)) -> Result<Self, ()> {
        let text = String::from_utf8_lossy(&data);
        let (cut, paths) = if mime == GNOME_COPIED {
            let mut lines = text.lines();
            let cut = lines.next().map(str::trim) == Some("cut");
            (cut, parse_uri_list(&lines.collect::<Vec<_>>().join("\n")))
        } else {
            (false, parse_uri_list(&text))
        };
        if paths.is_empty() { Err(()) } else { Ok(Clip { paths, cut }) }
    }
}

// ─── Ziehen und Ablegen ───────────────────────────────────────────────────────

/// Dateiliste beim Ziehen (`text/uri-list`).
#[derive(Clone, Debug)]
pub struct FileList(pub Vec<PathBuf>);

impl AsMimeTypes for FileList {
    fn available(&self) -> Cow<'static, [String]> {
        Cow::Owned(vec![URI_LIST.into(), TEXT.into()])
    }

    fn as_bytes(&self, mime: &str) -> Option<Cow<'static, [u8]>> {
        Clip { paths: self.0.clone(), cut: false }.as_bytes(mime)
    }
}

impl AllowedMimeTypes for FileList {
    fn allowed() -> Cow<'static, [String]> {
        Cow::Owned(vec![URI_LIST.into()])
    }
}

impl TryFrom<(Vec<u8>, String)> for FileList {
    type Error = ();

    fn try_from((data, _): (Vec<u8>, String)) -> Result<Self, ()> {
        let paths = parse_uri_list(&String::from_utf8_lossy(&data));
        if paths.is_empty() { Err(()) } else { Ok(FileList(paths)) }
    }
}

// ─── Kopieren/Verschieben ─────────────────────────────────────────────────────

/// Überschreibt nie; Ordner werden nur verschoben (rename), nicht kopiert.
pub fn transfer(paths: &[PathBuf], dest: &Path, cut: bool) -> String {
    let (mut done, mut errors) = (0, Vec::new());
    for src in paths {
        let Some(name) = src.file_name() else { continue };
        let target = dest.join(name);
        if target.exists() {
            errors.push(format!("{}: gibt es schon", name.to_string_lossy()));
            continue;
        }
        let r = if cut {
            std::fs::rename(src, &target)
        } else if src.is_dir() {
            errors.push(format!("{}: Ordner kopieren kann der Prototyp nicht", name.to_string_lossy()));
            continue;
        } else {
            std::fs::copy(src, &target).map(|_| ())
        };
        match r {
            Ok(()) => done += 1,
            Err(e) => errors.push(format!("{}: {e}", name.to_string_lossy())),
        }
    }
    let mut s = format!("{done} {}", if cut { "verschoben" } else { "kopiert" });
    if !errors.is_empty() {
        s.push_str(&format!(", {} Fehler ({})", errors.len(), errors[0]));
    }
    s
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn uri_hin_und_zurueck() {
        let p = PathBuf::from("/tmp/a b/ä#1.txt");
        assert_eq!(uri_to_path(&path_to_uri(&p)).as_deref(), Some(p.as_path()));
    }

    #[test]
    fn gnome_format_lesen() {
        let c = Clip::try_from((b"cut\nfile:///tmp/x\nfile:///tmp/y%20z".to_vec(), GNOME_COPIED.to_string())).unwrap();
        assert!(c.cut);
        assert_eq!(c.paths, vec![PathBuf::from("/tmp/x"), PathBuf::from("/tmp/y z")]);
    }

    #[test]
    fn datum() {
        assert_eq!(format_time(86_400 + 3_661), "02.01.1970 01:01 UTC");
    }
}
