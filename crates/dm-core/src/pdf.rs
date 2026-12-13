//! PDF-Seiten für die Schnellansicht (Schritt 5.4): Seitenzahl und -größen über `pdfinfo`, einzelne Seiten als Bild
//! über `pdftoppm`, beide aus poppler-utils und in der [`sandbox`]. Eigene Programme statt der Bibliothek, weil
//! Poppler unter der GPL steht.

use std::path::Path;
use std::sync::atomic::AtomicBool;
use std::time::Duration;

use crate::sandbox;

/// Mehr Seiten werden nicht gezeigt.
pub const MAX_PAGES: usize = 3_000;
const INPUT: &str = "/tmp/datei.pdf";
const LIMIT: Duration = Duration::from_secs(20);

#[derive(Debug, Default, PartialEq)]
pub struct Info {
    /// Breite und Höhe je Seite in Punkt (1/72 Zoll), schon gedreht
    pub pages: Vec<(f64, f64)>,
    /// So viele hat das Dokument insgesamt
    pub total: usize,
}

#[derive(Debug, PartialEq, Eq)]
pub enum Problem {
    /// Nur mit Kennwort lesbar
    Locked,
    Unreadable,
    /// Siehe [`sandbox::blocked`]
    Blocked,
}

pub fn info(file: &Path, cancel: &AtomicBool) -> Result<Info, Problem> {
    let mut cmd = sandbox::command("pdfinfo", file, INPUT, None).ok_or(Problem::Unreadable)?;
    cmd.args(["-enc", "UTF-8", "-f", "1", "-l", &MAX_PAGES.to_string(), INPUT]);
    let out = sandbox::output(cmd, LIMIT, 4 << 20, cancel).ok_or(Problem::Unreadable)?;
    if !out.success {
        if out.stdout.is_empty() && sandbox::blocked() {
            return Err(Problem::Blocked);
        }
        let locked = String::from_utf8_lossy(&out.stderr).contains("password");
        return Err(if locked { Problem::Locked } else { Problem::Unreadable });
    }
    let info = parse_info(&String::from_utf8_lossy(&out.stdout));
    if info.pages.is_empty() { Err(Problem::Unreadable) } else { Ok(info) }
}

/// `Page    3 size:  595.28 x 841.89 pts (A4)` und `Page    3 rot:   90`
fn parse_info(text: &str) -> Info {
    let mut out = Info::default();
    for line in text.lines() {
        if let Some(n) = line.strip_prefix("Pages:") {
            out.total = n.trim().parse().unwrap_or(0);
            continue;
        }
        let Some(rest) = line.strip_prefix("Page ") else { continue };
        let Some((head, value)) = rest.split_once(':') else { continue };
        let mut head = head.split_whitespace();
        // „Page size:“ und „Page rot:“ ohne Nummer kommen bei nur einer Seite nicht vor, wenn -f/-l angegeben ist
        let (Some(Ok(page)), Some(what)) = (head.next().map(str::parse::<usize>), head.next()) else { continue };
        let mut words = value.split_whitespace();
        match what {
            "size" if page == out.pages.len() + 1 => {
                let w = words.next().and_then(|w| w.parse::<f64>().ok());
                let h = words.nth(1).and_then(|h| h.parse::<f64>().ok());
                let sane = |v: Option<f64>, or: f64| v.filter(|v| v.is_finite() && *v >= 1.0).map_or(or, |v| v.min(20_000.0));
                out.pages.push((sane(w, 595.0), sane(h, 842.0)));
            }
            "rot" if matches!(words.next(), Some("90" | "270")) => {
                if let Some(p) = out.pages.get_mut(page.wrapping_sub(1)) {
                    *p = (p.1, p.0);
                }
            }
            _ => {}
        }
    }
    out.total = out.total.max(out.pages.len());
    out
}

/// Pixel einer Seite, je drei Bytes RGB.
pub struct Page {
    pub width: i32,
    pub height: i32,
    pub rgb: Vec<u8>,
}

/// Seite `number` (ab 1) in genau dieser Größe zeichnen.
pub fn page(file: &Path, number: usize, (width, height): (i32, i32), cancel: &AtomicBool) -> Option<Page> {
    let mut cmd = sandbox::command("pdftoppm", file, INPUT, None)?;
    let n = number.to_string();
    cmd.args(["-q", "-cropbox", "-f", &n, "-l", &n]);
    cmd.args(["-scale-to-x", &width.to_string(), "-scale-to-y", &height.to_string(), INPUT]);
    let max = width.max(1) as u64 * height.max(1) as u64 * 3 + 4096;
    let out = sandbox::output(cmd, LIMIT, max, cancel)?;
    parse_ppm(out.stdout)
}

/// Binäres PPM: `P6`, Breite, Höhe, 255, danach die Pixel.
fn parse_ppm(mut data: Vec<u8>) -> Option<Page> {
    let mut numbers = [0usize; 3];
    let mut at = data.starts_with(b"P6").then_some(2)?;
    for n in &mut numbers {
        while data.get(at)?.is_ascii_whitespace() {
            at += 1;
        }
        while data.get(at)?.is_ascii_digit() {
            *n = n.checked_mul(10)?.checked_add((data[at] - b'0') as usize)?;
            at += 1;
        }
    }
    at += 1;
    let [w, h, depth] = numbers;
    let len = w.checked_mul(h)?.checked_mul(3)?;
    if depth != 255 || len == 0 || data.len() < at + len {
        return None;
    }
    data.drain(..at);
    data.truncate(len);
    Some(Page { width: w.try_into().ok()?, height: h.try_into().ok()?, rgb: data })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn page_sizes() {
        let t = "Title:  Page 1 size: 3\nPages:           9\nPage    1 size:  595.28 x 841.89 pts (A4)\nPage    1 rot:   0\n\
                 Page    2 size:  100 x 200 pts\nPage    2 rot:   90\nFile size: 12 bytes\n";
        assert_eq!(parse_info(t), Info { pages: vec![(595.28, 841.89), (200.0, 100.0)], total: 9 });
        assert!(parse_info("Page 1 size: nan x 0 pts\n").pages[0] == (595.0, 842.0));
    }

    #[test]
    fn ppm() {
        let p = parse_ppm(b"P6\n2 1\n255\n\x01\x02\x03\x04\x05\x06".to_vec()).unwrap();
        assert_eq!((p.width, p.height, p.rgb), (2, 1, vec![1, 2, 3, 4, 5, 6]));
        assert!(parse_ppm(b"P6\n2 1\n255\n\x01".to_vec()).is_none());
        assert!(parse_ppm(b"P6\n99999999999 99999999999\n255\n".to_vec()).is_none());
        assert!(parse_ppm(Vec::new()).is_none());
    }
}
