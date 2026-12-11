//! Ordnervergleich (Schritt 2.6): zwei Ordnerinhalte nach Namen abgleichen. Gleich heißt gleiche Größe und
//! gleiche Änderungszeit (bis 2 Sekunden Abstand, wegen FAT, exFAT und mancher SMB-Server); sonst entscheidet
//! die Zeit („neuer“, „älter“). Gleiche Zeit bei anderer Größe ist „anders“. Ordner auf beiden Seiten werden
//! nicht hineinverfolgt und bekommen kein Zeichen.

use std::collections::HashMap;
use std::ffi::OsString;

use crate::entry::{Entry, Kind};

/// Abstand der Änderungszeiten, der noch als gleich gilt (Sekunden).
pub const TOLERANCE: i64 = 2;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mark {
    Same,
    /// Nur auf dieser Seite
    Only,
    Newer,
    Older,
    /// Gleiche Zeit, andere Größe, oder Datei gegen Ordner
    Differs,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Summary {
    pub same: usize,
    pub only_left: usize,
    pub only_right: usize,
    pub newer_left: usize,
    pub newer_right: usize,
    pub differs: usize,
}

impl Summary {
    /// Was von links nach rechts zu kopieren wäre (nur links und links neuer).
    pub fn to_right(&self) -> usize {
        self.only_left + self.newer_left
    }

    pub fn to_left(&self) -> usize {
        self.only_right + self.newer_right
    }

    pub fn differences(&self) -> usize {
        self.only_left + self.only_right + self.newer_left + self.newer_right + self.differs
    }
}

/// Zeichen je Name für beide Seiten und die Zählung.
pub struct Comparison {
    pub left: HashMap<OsString, Mark>,
    pub right: HashMap<OsString, Mark>,
    pub summary: Summary,
}

pub fn compare(left: &[Entry], right: &[Entry]) -> Comparison {
    let by_name: HashMap<&OsString, &Entry> = right.iter().map(|e| (&e.name, e)).collect();
    let mut c = Comparison { left: HashMap::new(), right: HashMap::new(), summary: Summary::default() };
    for l in left {
        let Some(r) = by_name.get(&l.name) else {
            c.left.insert(l.name.clone(), Mark::Only);
            c.summary.only_left += 1;
            continue;
        };
        let (ml, mr) = match (l.kind == Kind::Dir, r.kind == Kind::Dir) {
            (true, true) => continue,
            (true, false) | (false, true) => (Mark::Differs, Mark::Differs),
            _ if (l.mtime - r.mtime).abs() <= TOLERANCE => {
                if l.size == r.size {
                    (Mark::Same, Mark::Same)
                } else {
                    (Mark::Differs, Mark::Differs)
                }
            }
            _ if l.mtime > r.mtime => (Mark::Newer, Mark::Older),
            _ => (Mark::Older, Mark::Newer),
        };
        match ml {
            Mark::Same => c.summary.same += 1,
            Mark::Differs => c.summary.differs += 1,
            Mark::Newer => c.summary.newer_left += 1,
            _ => c.summary.newer_right += 1,
        }
        c.left.insert(l.name.clone(), ml);
        c.right.insert(r.name.clone(), mr);
    }
    let left_names: std::collections::HashSet<&OsString> = left.iter().map(|e| &e.name).collect();
    for r in right {
        if !left_names.contains(&r.name) {
            c.right.insert(r.name.clone(), Mark::Only);
            c.summary.only_right += 1;
        }
    }
    c
}

#[cfg(test)]
mod tests {
    use super::*;

    fn f(name: &str, size: u64, mtime: i64) -> Entry {
        Entry::new(name.into(), Kind::File, false, size, mtime, false, Some("text/plain".into()))
    }

    fn d(name: &str) -> Entry {
        Entry::new(name.into(), Kind::Dir, false, 0, 100, false, None)
    }

    #[test]
    fn abgleich() {
        let left = [f("a", 10, 1000), f("b", 10, 2000), f("c", 10, 1000), f("d", 5, 1000), d("x"), d("y"), f("z", 1, 1)];
        let right = [f("a", 10, 1001), f("b", 10, 1000), f("c", 10, 3000), f("d", 6, 1000), d("x"), f("y", 1, 1), f("r", 1, 1)];
        let c = compare(&left, &right);
        let m = |side: &HashMap<OsString, Mark>, n: &str| side.get(&OsString::from(n)).copied();
        assert_eq!(m(&c.left, "a"), Some(Mark::Same));
        assert_eq!(m(&c.left, "b"), Some(Mark::Newer));
        assert_eq!(m(&c.right, "b"), Some(Mark::Older));
        assert_eq!(m(&c.left, "c"), Some(Mark::Older));
        assert_eq!(m(&c.right, "c"), Some(Mark::Newer));
        assert_eq!(m(&c.left, "d"), Some(Mark::Differs));
        assert_eq!(m(&c.left, "x"), None, "Ordner auf beiden Seiten ohne Zeichen");
        assert_eq!(m(&c.left, "y"), Some(Mark::Differs), "Ordner gegen Datei");
        assert_eq!(m(&c.left, "z"), Some(Mark::Only));
        assert_eq!(m(&c.right, "r"), Some(Mark::Only));
        let s = c.summary;
        assert_eq!((s.same, s.only_left, s.only_right, s.newer_left, s.newer_right, s.differs), (1, 1, 1, 1, 1, 2));
        assert_eq!((s.to_right(), s.to_left(), s.differences()), (2, 2, 6));
    }
}
