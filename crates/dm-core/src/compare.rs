//! Ordnervergleich (Schritt 2.6): zwei Ordnerinhalte nach Namen abgleichen. Gleich heißt gleiche Größe und
//! gleiche Änderungszeit (bis 2 Sekunden Abstand, wegen FAT, exFAT und mancher SMB-Server); sonst entscheidet
//! die Zeit („neuer“, „älter“). Gleiche Zeit bei anderer Größe ist „anders“. Ordner auf beiden Seiten bekommen hier
//! kein Zeichen; was in ihnen abweicht, findet [`inside`] (7.4), [`folder_mark`] macht daraus ihr Zeichen.
//!
//! Auf Wunsch nach Inhalt (4b.2): gleich große Dateien werden Byte für Byte verglichen ([`same_content`],
//! bricht beim ersten Unterschied ab). Gleicher Inhalt ist dann „gleich“, egal wie alt; anderer Inhalt bei
//! gleicher Zeit „anders“, sonst wieder nach der Zeit. Das Ergebnis je Name geht an [`compare_with`].

use std::collections::HashMap;
use std::ffi::OsString;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, Ordering};

use gio::prelude::*;

use crate::entry::{Entry, Kind};
use crate::listing::{self, Cancel, Source};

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
    /// Ordner auf beiden Seiten, in dem etwas abweicht (zählt darin, siehe [`folder_mark`])
    Inside(Summary),
    /// Ordner auf beiden Seiten, der sich nicht ganz lesen ließ; sonst weicht darin nichts ab
    Unclear,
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

    pub fn add(&mut self, o: &Summary) {
        self.same += o.same;
        self.only_left += o.only_left;
        self.only_right += o.only_right;
        self.newer_left += o.newer_left;
        self.newer_right += o.newer_right;
        self.differs += o.differs;
    }
}

/// Wie ein Unterschied aussieht, von keiner der beiden Seiten aus gesehen.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Diff {
    OnlyLeft,
    OnlyRight,
    NewerLeft,
    NewerRight,
    Differs,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Side {
    pub size: u64,
    pub mtime: i64,
    pub dir: bool,
}

/// Ein Unterschied, mit dem Pfad unter den beiden verglichenen Ordnern.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Found {
    pub path: PathBuf,
    pub diff: Diff,
    pub left: Option<Side>,
    pub right: Option<Side>,
}

impl Found {
    /// „Anders“, und beides sind Dateien: hier lässt sich fragen, welche Seite gilt. Bei Datei gegen Ordner nicht,
    /// dort ginge ein ganzer Ordner verloren.
    pub fn askable(&self) -> bool {
        self.diff == Diff::Differs && [self.left, self.right].iter().all(|s| s.is_some_and(|s| !s.dir))
    }
}

/// Zeichen je Name für beide Seiten und die Zählung.
pub struct Comparison {
    pub left: HashMap<OsString, Mark>,
    pub right: HashMap<OsString, Mark>,
    pub summary: Summary,
}

pub fn compare(left: &[Entry], right: &[Entry]) -> Comparison {
    compare_with(left, right, &HashMap::new())
}

/// Namen, deren Inhalt sich zu vergleichen lohnt: auf beiden Seiten Dateien gleicher Größe.
pub fn content_candidates(left: &[Entry], right: &[Entry]) -> Vec<OsString> {
    let by_name: HashMap<&OsString, &Entry> = right.iter().map(|e| (&e.name, e)).collect();
    left.iter()
        .filter(|l| l.kind != Kind::Dir)
        .filter(|l| by_name.get(&l.name).is_some_and(|r| r.kind != Kind::Dir && r.size == l.size))
        .map(|l| l.name.clone())
        .collect()
}

/// Wie [`compare`], aber mit bekanntem Inhaltsvergleich je Name (`true` = gleicher Inhalt).
pub fn compare_with(left: &[Entry], right: &[Entry], content: &HashMap<OsString, bool>) -> Comparison {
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
            _ if content.get(&l.name) == Some(&true) => (Mark::Same, Mark::Same),
            _ if content.get(&l.name) == Some(&false) && (l.mtime - r.mtime).abs() <= TOLERANCE => {
                (Mark::Differs, Mark::Differs)
            }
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

/// Die Unterschiede einer Ebene als Liste, `at` ist der Pfad bis hierher.
pub fn differences(left: &[Entry], right: &[Entry], c: &Comparison, at: &Path) -> Vec<Found> {
    let side = |e: &Entry| Side { size: e.size, mtime: e.mtime, dir: e.is_dir() };
    let by_name: HashMap<&OsString, &Entry> = right.iter().map(|e| (&e.name, e)).collect();
    let mut out = Vec::new();
    for l in left {
        let diff = match c.left.get(&l.name) {
            Some(Mark::Only) => Diff::OnlyLeft,
            Some(Mark::Newer) => Diff::NewerLeft,
            Some(Mark::Older) => Diff::NewerRight,
            Some(Mark::Differs) => Diff::Differs,
            _ => continue,
        };
        let right = by_name.get(&l.name).map(|r| side(r));
        out.push(Found { path: at.join(&l.name), diff, left: Some(side(l)), right });
    }
    for r in right.iter().filter(|r| c.right.get(&r.name) == Some(&Mark::Only)) {
        out.push(Found { path: at.join(&r.name), diff: Diff::OnlyRight, left: None, right: Some(side(r)) });
    }
    out.sort_by(|a, b| a.path.cmp(&b.path));
    out
}

/// Ordner, die auf beiden Seiten liegen. Verknüpfungen auf Ordner nicht: sie könnten im Kreis führen.
pub fn common_dirs(left: &[Entry], right: &[Entry]) -> Vec<OsString> {
    let real = |e: &&Entry| e.is_dir() && !e.symlink;
    let there: std::collections::HashSet<&OsString> = right.iter().filter(real).map(|e| &e.name).collect();
    left.iter().filter(real).filter(|l| there.contains(&l.name)).map(|l| l.name.clone()).collect()
}

/// Gemerkte Inhaltsvergleiche je Dateipaar ([`content_key`]); `None`: nicht lesbar.
pub type ContentMemory = Mutex<HashMap<String, Option<bool>>>;

pub fn content_key(left: &gio::File, right: &gio::File, l: &Entry, r: &Entry) -> String {
    format!("{}\n{}\n{}\n{}\n{}", left.uri(), right.uri(), l.size, l.mtime, r.mtime)
}

/// Was in einem Ordner abweicht, der auf beiden Seiten liegt, mit allen Ebenen darunter.
#[derive(Clone, Debug, Default)]
pub struct Inside {
    /// Pfade ab dem Ordner
    pub found: Vec<Found>,
    pub summary: Summary,
    /// Ordner und Dateien, die sich nicht lesen ließen
    pub unreadable: usize,
}

/// In `left` und `right` (zwei Ordner) hineinvergleichen, nach denselben Regeln wie oben. Nur einseitig vorhandene
/// Ordner zählen als ein Unterschied. `content`: gleich große Dateien auch nach Inhalt. `None`: abgebrochen.
pub fn inside(left: &gio::File, right: &gio::File, hidden: bool, content: Option<&ContentMemory>, stop: &AtomicBool) -> Option<Inside> {
    let read = |f: &gio::File| {
        let source = match f.path() {
            Some(p) if f.has_uri_scheme("file") => Source::Local(p),
            _ => Source::Uri(f.uri().to_string()),
        };
        let all = listing::read(source, &Cancel::default()).ok()?;
        Some(all.into_iter().filter(|e| hidden || !e.hidden).collect::<Vec<_>>())
    };
    let mut out = Inside::default();
    let mut todo = vec![(PathBuf::new(), left.clone(), right.clone())];
    while let Some((at, l, r)) = todo.pop() {
        if stop.load(Ordering::Relaxed) {
            return None;
        }
        let (Some(le), Some(re)) = (read(&l), read(&r)) else {
            out.unreadable += 1;
            continue;
        };
        let mut known = HashMap::new();
        if let Some(memory) = content {
            let by_l: HashMap<&OsString, &Entry> = le.iter().map(|e| (&e.name, e)).collect();
            let by_r: HashMap<&OsString, &Entry> = re.iter().map(|e| (&e.name, e)).collect();
            for name in content_candidates(&le, &re) {
                let (lf, rf) = (l.child(&name), r.child(&name));
                let key = content_key(&lf, &rf, by_l[&name], by_r[&name]);
                let before = memory.lock().unwrap().get(&key).copied();
                let same = match before {
                    Some(s) => s,
                    None => {
                        let same = same_content(&lf, &rf, stop).ok();
                        if stop.load(Ordering::Relaxed) {
                            return None;
                        }
                        memory.lock().unwrap().insert(key, same);
                        same
                    }
                };
                match same {
                    Some(s) => _ = known.insert(name, s),
                    None => out.unreadable += 1,
                }
            }
        }
        let c = compare_with(&le, &re, &known);
        out.summary.add(&c.summary);
        out.found.extend(differences(&le, &re, &c, &at));
        for name in common_dirs(&le, &re) {
            todo.push((at.join(&name), l.child(&name), r.child(&name)));
        }
    }
    out.found.sort_by(|a, b| a.path.cmp(&b.path));
    Some(out)
}

/// Zeichen für einen Ordner auf beiden Seiten.
pub fn folder_mark(i: &Inside) -> Mark {
    match (i.summary.differences(), i.unreadable) {
        (0, 0) => Mark::Same,
        (0, _) => Mark::Unclear,
        _ => Mark::Inside(i.summary),
    }
}

/// Zwei Dateien Byte für Byte vergleichen; lokal (auch FUSE-Pfade von GVfs) direkt, sonst über GIO.
/// `stop` bricht ab (Ergebnis dann `Err`).
pub fn same_content(a: &gio::File, b: &gio::File, stop: &AtomicBool) -> Result<bool, String> {
    fn open(f: &gio::File) -> Result<Box<dyn Read>, String> {
        match f.path() {
            Some(p) => std::fs::File::open(&p).map(|f| Box::new(f) as Box<dyn Read>).map_err(|e| e.to_string()),
            None => f
                .read(None::<&gio::Cancellable>)
                .map(|s| Box::new(s.into_read()) as Box<dyn Read>)
                .map_err(|e| e.message().to_string()),
        }
    }
    // Bis der Puffer voll oder die Datei zu Ende ist
    fn fill(r: &mut dyn Read, buf: &mut [u8]) -> Result<usize, String> {
        let mut n = 0;
        while n < buf.len() {
            match r.read(&mut buf[n..]) {
                Ok(0) => break,
                Ok(k) => n += k,
                Err(e) if e.kind() == std::io::ErrorKind::Interrupted => {}
                Err(e) => return Err(e.to_string()),
            }
        }
        Ok(n)
    }
    let (mut ra, mut rb) = (open(a)?, open(b)?);
    const CHUNK: usize = 256 * 1024;
    let (mut ba, mut bb) = (vec![0u8; CHUNK], vec![0u8; CHUNK]);
    loop {
        if stop.load(Ordering::Relaxed) {
            return Err("abgebrochen".into());
        }
        let (na, nb) = (fill(&mut *ra, &mut ba)?, fill(&mut *rb, &mut bb)?);
        if na != nb || ba[..na] != bb[..nb] {
            return Ok(false);
        }
        if na == 0 {
            return Ok(true);
        }
    }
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

    #[test]
    fn nach_inhalt() {
        // a: gleiche Größe, andere Zeit, gleicher Inhalt -> gleich; c: gleiche Zeit und Größe, anderer Inhalt
        let left = [f("a", 10, 1000), f("c", 10, 1000), f("e", 10, 5000), f("g", 3, 1)];
        let right = [f("a", 10, 4000), f("c", 10, 1000), f("e", 10, 1000), f("g", 4, 1)];
        let names = content_candidates(&left, &right);
        assert_eq!(names, ["a", "c", "e"].map(OsString::from), "nur gleich große Dateien");
        let content: HashMap<OsString, bool> =
            [("a", true), ("c", false), ("e", false)].into_iter().map(|(n, b)| (n.into(), b)).collect();
        let c = compare_with(&left, &right, &content);
        let m = |n: &str| c.left.get(&OsString::from(n)).copied();
        assert_eq!(m("a"), Some(Mark::Same));
        assert_eq!(m("c"), Some(Mark::Differs));
        assert_eq!(m("e"), Some(Mark::Newer), "anderer Inhalt, andere Zeit: nach der Zeit");
    }

    #[test]
    fn unterordner() {
        let dir = tempfile::tempdir().unwrap();
        let (l, r) = (dir.path().join("l"), dir.path().join("r"));
        let put = |root: &Path, name: &str, text: &str, mtime: u64| {
            let p = root.join(name);
            std::fs::create_dir_all(p.parent().unwrap()).unwrap();
            std::fs::write(&p, text).unwrap();
            let t = std::time::UNIX_EPOCH + std::time::Duration::from_secs(mtime);
            std::fs::File::options().write(true).open(&p).unwrap().set_modified(t).unwrap();
        };
        for side in [&l, &r] {
            put(side, "gleich.txt", "a", 1000);
            put(side, "a/b/tief.txt", "a", 1000);
            put(side, "ruhig/x.txt", "a", 1000);
        }
        put(&l, "a/b/neu.txt", "neu", 5000);
        put(&r, "a/b/neu.txt", "alt", 1000);
        put(&l, "a/nur/eins.txt", "1", 1000);
        put(&l, "a/nur/zwei.txt", "2", 1000);
        put(&l, "a/anders.txt", "123", 1000);
        put(&r, "a/anders.txt", "1234", 1000);
        put(&l, "a/inhalt.txt", "123", 1000);
        put(&r, "a/inhalt.txt", "321", 1000);
        put(&r, "a/.versteckt", "x", 1000);
        put(&l, "a/art", "x", 1000);
        std::fs::create_dir_all(r.join("a/art")).unwrap();
        // führt im Kreis
        std::os::unix::fs::symlink(&l, l.join("a/kreis")).unwrap();
        std::os::unix::fs::symlink(&r, r.join("a/kreis")).unwrap();
        let (lf, rf) = (gio::File::for_path(&l), gio::File::for_path(&r));
        let stop = AtomicBool::new(false);
        let list = |i: &Inside| i.found.iter().map(|f| (f.path.to_string_lossy().into_owned(), f.diff)).collect::<Vec<_>>();
        let i = inside(&lf, &rf, false, None, &stop).unwrap();
        let mut want = vec![
            ("a/anders.txt".to_string(), Diff::Differs),
            ("a/art".into(), Diff::Differs),
            ("a/b/neu.txt".into(), Diff::NewerLeft),
            ("a/nur".into(), Diff::OnlyLeft),
        ];
        assert_eq!(list(&i), want);
        assert_eq!(i.summary.same, 4, "gleich, tief, x, inhalt");
        assert_eq!(i.found.iter().map(Found::askable).collect::<Vec<_>>(), [true, false, false, false], "Datei gegen Ordner nicht");
        assert_eq!((i.summary.to_right(), i.summary.to_left(), i.unreadable), (2, 0, 0));
        assert_eq!(folder_mark(&i), Mark::Inside(i.summary));

        let i = inside(&lf, &rf, true, Some(&ContentMemory::default()), &stop).unwrap();
        want.insert(0, ("a/.versteckt".into(), Diff::OnlyRight));
        want.insert(4, ("a/inhalt.txt".into(), Diff::Differs));
        assert_eq!(list(&i), want);

        let sub = |n: &str| inside(&lf.child(n), &rf.child(n), false, None, &stop).unwrap();
        assert_eq!(folder_mark(&sub("ruhig")), Mark::Same);
        assert_eq!(folder_mark(&sub("fehlt")), Mark::Unclear);
        stop.store(true, Ordering::Relaxed);
        assert!(inside(&lf, &rf, false, None, &stop).is_none());
    }

    #[test]
    fn inhalt_vergleichen() {
        let dir = tempfile::tempdir().unwrap();
        let big: Vec<u8> = (0..600_000u32).map(|i| (i % 251) as u8).collect();
        let mut other = big.clone();
        *other.last_mut().unwrap() ^= 1;
        std::fs::write(dir.path().join("a"), &big).unwrap();
        std::fs::write(dir.path().join("b"), &big).unwrap();
        std::fs::write(dir.path().join("c"), &other).unwrap();
        std::fs::write(dir.path().join("d"), &big[..1000]).unwrap();
        let p = |n: &str| gio::File::for_path(dir.path().join(n));
        let stop = AtomicBool::new(false);
        assert_eq!(same_content(&p("a"), &p("b"), &stop), Ok(true));
        assert_eq!(same_content(&p("a"), &p("c"), &stop), Ok(false), "letztes Byte anders");
        assert_eq!(same_content(&p("a"), &p("d"), &stop), Ok(false));
        assert!(same_content(&p("a"), &p("fehlt"), &stop).is_err());
        stop.store(true, Ordering::Relaxed);
        assert!(same_content(&p("a"), &p("b"), &stop).is_err());
    }
}
