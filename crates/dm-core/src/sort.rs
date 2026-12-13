//! Sortierung: natürliche Reihenfolge der Namen („2“ vor „10“), Spalten, Ordner zuerst.

use std::cmp::Ordering;

use crate::Entry;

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

/// Natürliche Sortierung auf Bytes: Ziffernfolgen werden als Zahlen verglichen, führende Nullen zählen nicht.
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
    let by_name = || natural_cmp(a.key.as_bytes(), b.key.as_bytes());
    match column {
        SortColumn::Name => by_name(),
        SortColumn::Size => a.size.cmp(&b.size).then_with(by_name),
        SortColumn::Modified => a.mtime.cmp(&b.mtime).then_with(by_name),
        SortColumn::Type => a.content_type.cmp(&b.content_type).then_with(by_name),
        SortColumn::Origin => {
            let dir = |e: &Entry| e.trashed.as_ref().and_then(|t| t.from.parent()).map(|p| p.to_string_lossy().to_lowercase());
            match (dir(a), dir(b)) {
                (Some(x), Some(y)) => natural_cmp(x.as_bytes(), y.as_bytes()),
                (x, y) => x.is_some().cmp(&y.is_some()),
            }
            .then_with(by_name)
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
