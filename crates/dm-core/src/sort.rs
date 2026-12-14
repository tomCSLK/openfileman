//! Sortierung: Namen nach der Region des Systems („Äpfel“ bei A) und in natürlicher Reihenfolge („2“ vor „10“), Spalten,
//! Ordner zuerst.

use std::cell::RefCell;
use std::cmp::Ordering;
use std::collections::HashMap;
use std::ffi::CStr;

use gio::glib::ffi;
use gio::glib::translate::ToGlibPtr;

use crate::Entry;

/// Vergleichsschlüssel eines Namens, byteweise zu vergleichen
pub type Order = Box<[u8]>;

/// Schlüssel für die Namen: Zeichen zuerst (nach ihrem Code, „_Archiv“ steht also oben), dann Zahlen nach ihrem Wert, dann
/// Buchstaben in der Reihenfolge der Region (`LC_COLLATE`). Groß- und Kleinschreibung zählt nicht.
///
/// Nicht `g_utf8_collate_key_for_filename` für den ganzen Namen: die übergeht Zeichen, „_Archiv“ stünde dann unter A.
pub fn order(name: &str) -> Order {
    let mut out = Vec::with_capacity(name.len() * 3);
    // Zerlegte Umlaute (macOS) gehören zum Buchstaben davor
    let letter = |c: char| c.is_alphabetic() || ('\u{300}'..='\u{36f}').contains(&c);
    let name = name.to_lowercase();
    let mut rest = name.as_str();
    while let Some(c) = rest.chars().next() {
        let until = |f: &dyn Fn(char) -> bool| rest.find(|c| !f(c)).unwrap_or(rest.len());
        let len = if c.is_ascii_digit() {
            let len = until(&|c| c.is_ascii_digit());
            let number = rest[..len].trim_start_matches('0').as_bytes();
            out.extend([2, number.len().min(255) as u8]);
            out.extend(number);
            len
        } else if letter(c) {
            let len = until(&letter);
            out.push(3);
            letters(&rest[..len], &mut out);
            out.push(0);
            len
        } else {
            out.push(1);
            out.extend(&rest.as_bytes()[..c.len_utf8()]);
            c.len_utf8()
        };
        rest = &rest[len..];
    }
    out.into()
}

/// Schlüssel eines Worts aus Buchstaben. Wörter wiederholen sich in einem Ordner („img“, „jpg“), deshalb gemerkt.
fn letters(word: &str, out: &mut Vec<u8>) {
    const KEEP: usize = 4096;
    thread_local!(static KNOWN: RefCell<HashMap<String, Box<[u8]>>> = RefCell::default());
    KNOWN.with_borrow_mut(|known| {
        if let Some(k) = known.get(word) {
            return out.extend(k);
        }
        // Sicher: der Text ist gültiges UTF-8 mit Länge, das Ergebnis endet mit 0 und gehört uns
        let key: Box<[u8]> = unsafe {
            let p = ffi::g_utf8_collate_key(word.to_glib_none().0, -1);
            let k = CStr::from_ptr(p).to_bytes().into();
            ffi::g_free(p.cast());
            k
        };
        out.extend(&key);
        if known.len() >= KEEP {
            known.clear();
        }
        known.insert(word.to_string(), key);
    });
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SortColumn {
    Name,
    Size,
    Modified,
    Type,
    /// Nur im Papierkorb: Ursprungsort und Löschdatum
    Origin,
    Deleted,
}

/// Natürliche Sortierung auf Bytes: Ziffernfolgen werden als Zahlen verglichen, führende Nullen zählen nicht. Für Namen, die
/// niemand liest (Teile in Office-Dateien); sonst [`order`].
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

/// Ordner vor allem anderen.
pub fn dirs_first(a: &Entry, b: &Entry) -> Ordering {
    b.is_dir().cmp(&a.is_dir())
}

/// Vergleich nach einer Spalte (aufsteigend, ohne „Ordner zuerst“); bei Gleichstand nach Namen.
pub fn compare(a: &Entry, b: &Entry, column: SortColumn) -> Ordering {
    let by_name = || a.order.cmp(&b.order);
    match column {
        SortColumn::Name => by_name(),
        SortColumn::Size => a.size.cmp(&b.size).then_with(by_name),
        SortColumn::Modified => a.mtime.cmp(&b.mtime).then_with(by_name),
        SortColumn::Type => a.content_type.cmp(&b.content_type).then_with(by_name),
        SortColumn::Origin => {
            let dir = |e: &Entry| e.trashed.as_ref().and_then(|t| t.from.parent()).map(|p| order(&p.to_string_lossy()));
            dir(a).cmp(&dir(b)).then_with(by_name)
        }
        SortColumn::Deleted => {
            let when = |e: &Entry| e.trashed.as_ref().map_or(0, |t| t.when);
            when(a).cmp(&when(b)).then_with(by_name)
        }
    }
}

/// Sortiert so, wie die Oberfläche es standardmäßig zeigt (Ordner zuerst, dann Name). Vorsortierte Stapel
/// machen GTKs Sortierung fast linear.
pub fn presort(entries: &mut [Entry]) {
    entries.sort_unstable_by(|a, b| dirs_first(a, b).then_with(|| compare(a, b, SortColumn::Name)));
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Kind;
    use Ordering::*;

    #[test]
    fn natuerlich() {
        assert_eq!(natural_cmp(b"datei-2", b"datei-10"), Less);
        assert_eq!(natural_cmp(b"datei-010", b"datei-10"), Equal);
        assert_eq!(natural_cmp(b"a", b"a1"), Less);
        assert_eq!(natural_cmp(b"b", b"a10"), Greater);
        assert_eq!(natural_cmp(b"v1.9", b"v1.10"), Less);
    }

    #[test]
    fn namen() {
        assert!(order("datei-2") < order("datei-10"));
        assert!(order("alpha") < order("Zeta"));
        assert!(order("Plan.txt") < order("Planung.txt"));
        assert!(order("bild (2).png") < order("bild.png"));
        assert!(order("datei-010") == order("datei-10"));
        assert!(order("v1.9") < order("v1.10"));
        assert!(order("_Archiv") < order("2026") && order("2026") < order("Archiv"));
        assert!(order("A") < order("A 1") && order("A 1") < order("AB"));
    }

    /// Nach der Region des Systems; nur von Hand, weil `setlocale` für alle Tests gilt (mit Zeiten für 100.000 Namen):
    /// `cargo test --release -p dm-core region -- --ignored --nocapture`
    #[test]
    #[ignore]
    fn region() {
        unsafe extern "C" {
            fn setlocale(category: i32, locale: *const std::ffi::c_char) -> *const std::ffi::c_char;
        }
        unsafe { setlocale(6, c"".as_ptr()) };
        let mut v = vec!["Zebra", "Äpfel", "apfel", "Birne", "über", "Uhr", "Straße 10", "strasse 2", "_x", ".conf", "a b", "a-b", "ab"];
        v.sort_by_cached_key(|n| order(n));
        println!("{v:?}");
        let at = |n| v.iter().position(|x| *x == n);
        assert!(at("Äpfel") < at("Birne") && at("über") < at("Zebra"));
        let start = std::time::Instant::now();
        let mut e: Vec<Entry> =
            (0..100_000u32).map(|i| Entry::new(format!("Urlaub Übersicht {}_{i}.jpg", i.reverse_bits() % 977).into(), Kind::File, false, 0, 0, false, Some(String::new()))).collect();
        println!("anlegen {:?}", start.elapsed());
        let start = std::time::Instant::now();
        presort(&mut e);
        println!("sortieren {:?}", start.elapsed());
    }

    #[test]
    fn ordner_zuerst_dann_name() {
        let f = |n: &str, k| Entry::new(n.into(), k, false, 0, 0, false, None);
        let mut v = vec![f("b.txt", Kind::File), f("Zeta", Kind::Dir), f("a.txt", Kind::File), f("alpha", Kind::Dir)];
        presort(&mut v);
        let names: Vec<_> = v.iter().map(|e| e.display.as_str()).collect();
        assert_eq!(names, ["alpha", "Zeta", "a.txt", "b.txt"]);
    }

    #[test]
    fn groesse_mit_name_bei_gleichstand() {
        let f = |n: &str, s| Entry::new(n.into(), Kind::File, false, s, 0, false, None);
        assert_eq!(compare(&f("a", 5), &f("b", 5), SortColumn::Size), Less);
        assert_eq!(compare(&f("a", 9), &f("b", 5), SortColumn::Size), Greater);
    }
}
