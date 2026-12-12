//! Anfang einer Textdatei für die Schnellansicht (Schritt 5.3): erkennt, ob es Text ist, und hält die Anzeige
//! auch bei riesigen Dateien schnell (Grenzen für Größe, Zeilenzahl und Zeilenlänge).

use crate::extract;

/// So viel wird höchstens gelesen.
pub const MAX_BYTES: usize = 2 << 20;
/// Formatiertes Markdown ist aufwendiger, davon weniger.
pub const MAX_MARKDOWN: usize = 512 << 10;
const MAX_LINES: usize = 50_000;
/// Längere Zeilen (zusammengepresstes JavaScript, JSON in einer Zeile) werden gekürzt, sonst hängt die Anzeige.
const MAX_LINE: usize = 4_000;

#[derive(Debug, PartialEq, Eq)]
pub struct Start {
    /// Zeilenenden sind `\n`, keine Nullzeichen
    pub text: String,
    pub lines: usize,
    /// Das Ende der Datei fehlt
    pub cut: bool,
    /// Überlange Zeilen sind gekürzt (Ende „…“)
    pub long_lines: bool,
}

/// `data`: der Anfang der Datei, `whole`: mehr ist nicht drin. `None`: kein Text.
pub fn start(mut data: Vec<u8>, whole: bool) -> Option<Start> {
    let utf16 = data.starts_with(&[0xFF, 0xFE]) || data.starts_with(&[0xFE, 0xFF]);
    if !utf16 && !looks_like_text(&data) {
        return None;
    }
    if !whole && !utf16 {
        // Mitten in einem Zeichen abgeschnitten: sonst hielte man den ganzen Text für Windows-1252
        if let Err(e) = std::str::from_utf8(&data)
            && e.error_len().is_none()
        {
            data.truncate(e.valid_up_to());
        }
    }
    let decoded = extract::decode(data);
    let mut raw = decoded.strip_prefix('\u{feff}').unwrap_or(&decoded);
    if !whole && let Some(end) = raw.rfind('\n') {
        raw = &raw[..end];
    }
    let mut out = Start { text: String::with_capacity(raw.len()), lines: 0, cut: !whole, long_lines: false };
    // `\r\n` und einzelne `\r` (alte Mac-Texte) wie `\n`
    let unified;
    if raw.contains('\r') {
        unified = raw.replace("\r\n", "\n").replace('\r', "\n");
        raw = &unified;
    }
    for line in raw.lines() {
        if out.lines == MAX_LINES {
            out.cut = true;
            break;
        }
        if out.lines > 0 {
            out.text.push('\n');
        }
        out.lines += 1;
        // In Bytes ist nie kürzer als in Zeichen: erst dann genau zählen
        match (line.len() > MAX_LINE).then(|| line.char_indices().nth(MAX_LINE)).flatten() {
            Some((end, _)) => {
                out.text.push_str(&line[..end]);
                out.text.push('…');
                out.long_lines = true;
            }
            None => out.text.push_str(line),
        }
    }
    if out.text.contains('\0') {
        out.text = out.text.replace('\0', "\u{fffd}");
    }
    Some(out)
}

/// Keine Nullbytes und kaum Steuerzeichen (Protokolle mit Farben enthalten ESC).
fn looks_like_text(data: &[u8]) -> bool {
    if memchr::memchr(0, data).is_some() {
        return false;
    }
    let head = &data[..data.len().min(8192)];
    let odd = head.iter().filter(|b| **b < 0x20 && !matches!(**b, b'\t' | b'\n' | b'\r' | 0x0c | 0x1b | 0x08)).count();
    odd * 50 <= head.len()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn text(data: &[u8], whole: bool) -> Start {
        start(data.to_vec(), whole).unwrap()
    }

    #[test]
    fn line_ends_and_encodings() {
        let s = text(b"eins\r\nzwei\rdrei\n", true);
        assert_eq!((s.text.as_str(), s.lines, s.cut), ("eins\nzwei\ndrei", 3, false));
        assert_eq!(text("\u{feff}Grüße".as_bytes(), true).text, "Grüße");
        assert_eq!(text(b"Gr\xfc\xdfe", true).text, "Grüße");
        assert_eq!(text(b"\xff\xfeA\0\xe4\0", true).text, "Aä");
    }

    #[test]
    fn cut_in_the_middle_of_a_character() {
        let data = "erste Zeile ü\nzweite ü".as_bytes();
        let s = text(&data[..data.len() - 1], false);
        assert_eq!((s.text.as_str(), s.cut), ("erste Zeile ü", true));
        // eine einzige lange Zeile bleibt, bis zum letzten ganzen Zeichen
        let one = "xü".as_bytes();
        assert_eq!(text(&one[..2], false).text, "x");
    }

    #[test]
    fn limits() {
        let s = text("ä".repeat(MAX_LINE + 1).as_bytes(), true);
        assert!(s.long_lines && s.text.chars().count() == MAX_LINE + 1 && s.text.ends_with('…'));
        assert!(!text("ä".repeat(MAX_LINE).as_bytes(), true).long_lines);
        let s = text("x\n".repeat(MAX_LINES + 5).as_bytes(), true);
        assert!(s.cut && s.lines == MAX_LINES);
    }

    #[test]
    fn binary_is_not_text() {
        assert_eq!(start(b"\x7fELF\0\0".to_vec(), true), None);
        assert_eq!(start((1..=255).cycle().take(4000).collect(), true), None);
        assert!(start(b"\x1b[31mrot\x1b[0m".to_vec(), true).is_some());
    }
}
