//! Dateinamen-Index für die Sofortsuche (Phase 4): alle Einträge der lokalen Dateisysteme kompakt im Speicher,
//! parallel eingelesen, als Datei zwischengespeichert, in wenigen Millisekunden durchsucht.
//!
//! Aufbau: ein Feld `Node` je Eintrag (24 Byte: Eltern, Name als Ausschnitt aus einem großen Text, Größe,
//! Änderungszeit, Art), dazu die Namen einmal wie geschrieben und einmal kleingeschrieben mit denselben
//! Byte-Positionen (für die Suche ohne Groß-/Kleinschreibung und die markierte Fundstelle).

use std::collections::HashMap;
use std::io::{Read, Write};
use std::os::unix::fs::MetadataExt;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Condvar, Mutex};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use crate::query::{Query, TypeGroup};

const NONE: u32 = u32::MAX;
const DIR: u8 = 1;
/// Der Eintrag oder ein Ordner darüber beginnt mit „.“
const HIDDEN: u8 = 2;
const SYMLINK: u8 = 4;
/// Wurzel eines Dateisystems (Name = voller Pfad), selbst kein Treffer
const ROOT: u8 = 8;

#[derive(Clone, Copy, Debug, Default)]
struct Node {
    parent: u32,
    off: u32,
    len: u16,
    flags: u8,
    group: u8,
    mtime: u32,
    size: u64,
}

/// Ein Dateisystem im Index.
#[derive(Clone, Debug)]
pub struct Root {
    pub path: PathBuf,
    pub id: u32,
}

pub struct Index {
    nodes: Vec<Node>,
    names: String,
    lower: String,
    roots: Vec<Root>,
    /// Wann eingelesen (Unix-Sekunden)
    pub built: i64,
    /// Wie lange das Einlesen dauerte
    pub scan_time: Duration,
}

/// Kleinschreibung, die jede Zeichen-Länge in Bytes erhält (sonst passen die Positionen nicht mehr):
/// Zeichen, deren Kleinbuchstabe anders lang ist (selten, z. B. „İ“), bleiben, wie sie sind.
pub fn fold(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for c in s.chars() {
        if c.is_ascii() {
            out.push(c.to_ascii_lowercase());
            continue;
        }
        let mut l = c.to_lowercase();
        match (l.next(), l.next()) {
            (Some(x), None) if x.len_utf8() == c.len_utf8() => out.push(x),
            _ => out.push(c),
        }
    }
    out
}

/// Dateisysteme, die in den Index gehören: lokale Datenträger aus `/proc/self/mounts` (keine Pseudo-,
/// Netz- oder Snap-Dateisysteme).
pub fn local_roots() -> Vec<PathBuf> {
    const KINDS: [&str; 12] =
        ["ext4", "ext3", "ext2", "btrfs", "xfs", "f2fs", "vfat", "exfat", "ntfs3", "ntfs", "fuseblk", "zfs"];
    let text = std::fs::read_to_string("/proc/self/mounts").unwrap_or_default();
    let mut roots: Vec<PathBuf> = text
        .lines()
        .filter_map(|l| {
            let mut f = l.split_whitespace();
            let (_dev, target, kind) = (f.next()?, f.next()?, f.next()?);
            // Leerzeichen sind in /proc/self/mounts als \040 geschrieben
            let target = target.replace("\\040", " ").replace("\\011", "\t").replace("\\134", "\\");
            KINDS.contains(&kind).then(|| PathBuf::from(target))
        })
        .filter(|p| !p.starts_with("/snap") && !p.starts_with("/var/snap"))
        .collect();
    roots.sort();
    roots.dedup();
    if roots.is_empty() {
        roots.push(PathBuf::from("/"));
    }
    roots
}

// ─── Einlesen ──────────────────────────────────────────────────────────────────────────────────────

struct Builder {
    nodes: Vec<Node>,
    names: String,
}

impl Builder {
    fn push(&mut self, parent: u32, name: &str, flags: u8, group: u8, mtime: i64, size: u64) -> u32 {
        // Namen über 65535 Bytes gibt es unter Linux nicht (höchstens 255)
        let name = &name[..name.len().min(u16::MAX as usize)];
        let id = self.nodes.len() as u32;
        self.nodes.push(Node {
            parent,
            off: self.names.len() as u32,
            len: name.len() as u16,
            flags,
            group,
            mtime: mtime.clamp(0, u32::MAX as i64) as u32,
            size,
        });
        self.names.push_str(name);
        id
    }
}

struct Job {
    path: PathBuf,
    id: u32,
    dev: u64,
    hidden: bool,
}

struct Queue {
    jobs: Vec<Job>,
    busy: usize,
}

/// Liest die Dateisysteme parallel ein (je Dateisystem nur dieses, wie `find -xdev`). `progress` bekommt
/// laufend die Zahl der Einträge; `cancel` bricht ab (dann `None`).
pub fn build(roots: &[PathBuf], threads: usize, cancel: &AtomicBool, progress: &(dyn Fn(usize) + Sync)) -> Option<Index> {
    let start = Instant::now();
    let builder = Mutex::new(Builder { nodes: Vec::with_capacity(1 << 20), names: String::with_capacity(24 << 20) });
    let queue = Mutex::new(Queue { jobs: Vec::new(), busy: 0 });
    let wake = Condvar::new();
    let count = AtomicUsize::new(0);
    let mut index_roots = Vec::new();
    {
        let mut b = builder.lock().unwrap();
        let mut q = queue.lock().unwrap();
        for r in roots {
            let Ok(meta) = std::fs::metadata(r) else { continue };
            let id = b.push(NONE, &r.to_string_lossy(), DIR | ROOT, TypeGroup::Folder as u8, meta.mtime(), 0);
            index_roots.push(Root { path: r.clone(), id });
            q.jobs.push(Job { path: r.clone(), id, dev: meta.dev(), hidden: false });
        }
    }
    let threads = threads.max(1);
    std::thread::scope(|s| {
        for _ in 0..threads {
            s.spawn(|| {
                let mut entries: Vec<(String, u8, u8, i64, u64, bool, u64)> = Vec::new();
                loop {
                    let job = {
                        let mut q = queue.lock().unwrap();
                        loop {
                            if cancel.load(Ordering::Relaxed) {
                                q.jobs.clear();
                            }
                            if let Some(j) = q.jobs.pop() {
                                q.busy += 1;
                                break Some(j);
                            }
                            if q.busy == 0 {
                                break None;
                            }
                            q = wake.wait(q).unwrap();
                        }
                    };
                    let Some(job) = job else {
                        wake.notify_all();
                        return;
                    };
                    entries.clear();
                    if let Ok(rd) = std::fs::read_dir(&job.path) {
                        for e in rd.flatten() {
                            let Ok(meta) = e.metadata() else { continue };
                            let name = e.file_name().to_string_lossy().into_owned();
                            let ft = meta.file_type();
                            let is_dir = ft.is_dir();
                            let hidden = job.hidden || name.starts_with('.');
                            let mut flags = 0;
                            if is_dir {
                                flags |= DIR;
                            }
                            if hidden {
                                flags |= HIDDEN;
                            }
                            if ft.is_symlink() {
                                flags |= SYMLINK;
                            }
                            let group = if is_dir { TypeGroup::Folder } else { TypeGroup::of_name(&name) } as u8;
                            let size = if is_dir { 0 } else { meta.len() };
                            // nur in Ordner desselben Dateisystems hinabsteigen
                            let descend = is_dir && meta.dev() == job.dev;
                            entries.push((name, flags, group, meta.mtime(), size, descend, meta.dev()));
                        }
                    }
                    let mut children = Vec::new();
                    {
                        let mut b = builder.lock().unwrap();
                        for (name, flags, group, mtime, size, descend, _) in entries.drain(..) {
                            let id = b.push(job.id, &name, flags, group, mtime, size);
                            if descend {
                                children.push(Job { path: job.path.join(&name), id, dev: job.dev, hidden: flags & HIDDEN != 0 });
                            }
                        }
                        count.store(b.nodes.len(), Ordering::Relaxed);
                    }
                    progress(count.load(Ordering::Relaxed));
                    let mut q = queue.lock().unwrap();
                    q.busy -= 1;
                    let more = !children.is_empty();
                    q.jobs.extend(children);
                    drop(q);
                    if more {
                        wake.notify_all();
                    } else {
                        wake.notify_one();
                    }
                }
            });
        }
    });
    if cancel.load(Ordering::Relaxed) {
        return None;
    }
    let b = builder.into_inner().unwrap();
    let lower = fold(&b.names);
    Some(Index {
        nodes: b.nodes,
        names: b.names,
        lower,
        roots: index_roots,
        built: now(),
        scan_time: start.elapsed(),
    })
}

fn now() -> i64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_secs() as i64)
}

// ─── Abfragen ──────────────────────────────────────────────────────────────────────────────────────

/// Ein Treffer: Eintrag und Fundstelle im Namen (Byte-Bereich).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Hit {
    pub id: u32,
    pub mark: Option<(usize, usize)>,
}

/// Zählungen für die Spalte „Eingrenzen“.
#[derive(Clone, Debug, Default)]
pub struct Facets {
    pub types: Vec<(TypeGroup, usize)>,
    /// Ort (Ordner-Eintrag) und Zahl, absteigend
    pub places: Vec<(u32, usize)>,
    pub today: usize,
    pub week: usize,
    pub year: usize,
    pub older: usize,
}

#[derive(Clone, Debug, Default)]
pub struct Results {
    pub hits: Vec<Hit>,
    pub total: usize,
    pub facets: Facets,
    pub elapsed: Duration,
}

/// Zeitgrenzen für „Geändert“ (Unix-Sekunden, Ortszeit): Beginn von heute, dieser Woche (Montag), diesem Jahr.
#[derive(Clone, Copy, Debug, Default)]
pub struct Periods {
    pub today: i64,
    pub week: i64,
    pub year: i64,
}

impl Periods {
    pub fn now() -> Self {
        let Ok(n) = gio::glib::DateTime::now_local() else { return Self::default() };
        let day = gio::glib::DateTime::from_local(n.year(), n.month(), n.day_of_month(), 0, 0, 0.0)
            .map_or(0, |d| d.to_unix());
        let week = day - (n.day_of_week() as i64 - 1) * 86_400;
        let year = gio::glib::DateTime::from_local(n.year(), 1, 1, 0, 0, 0.0).map_or(0, |d| d.to_unix());
        Self { today: day, week, year }
    }
}

/// Einstellungen einer Suche.
#[derive(Clone, Copy, Debug)]
pub struct Options {
    pub scope: Scope,
    /// versteckte Dateien zeigen
    pub hidden: bool,
    /// höchstens so viele Treffer liefern (gezählt werden alle)
    pub limit: usize,
    pub periods: Periods,
    /// persönlicher Ordner (für die Orte `~/…` der Spalte „Eingrenzen“)
    pub home: Option<u32>,
    pub threads: usize,
}

impl Default for Options {
    fn default() -> Self {
        Self { scope: Scope::Everywhere, hidden: false, limit: 1000, periods: Periods::default(), home: None, threads: 1 }
    }
}

/// Treffer beim Sammeln: Güte, umgekehrte Änderungszeit (neueste zuerst), Eintrag, Fundstelle.
type Found = (u8, u32, u32, Option<(usize, usize)>);

/// Wo gesucht wird.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Scope {
    /// unter diesem Ordner (Eintrag)
    Under(u32),
    Everywhere,
}

impl Index {
    pub fn len(&self) -> usize {
        self.nodes.len()
    }

    pub fn is_empty(&self) -> bool {
        self.nodes.is_empty()
    }

    pub fn roots(&self) -> &[Root] {
        &self.roots
    }

    pub fn name(&self, id: u32) -> &str {
        let n = &self.nodes[id as usize];
        &self.names[n.off as usize..n.off as usize + n.len as usize]
    }

    pub fn is_dir(&self, id: u32) -> bool {
        self.nodes[id as usize].flags & DIR != 0
    }

    pub fn size(&self, id: u32) -> u64 {
        self.nodes[id as usize].size
    }

    pub fn mtime(&self, id: u32) -> i64 {
        self.nodes[id as usize].mtime as i64
    }

    pub fn group(&self, id: u32) -> TypeGroup {
        TypeGroup::from_u8(self.nodes[id as usize].group)
    }

    pub fn parent(&self, id: u32) -> Option<u32> {
        let p = self.nodes[id as usize].parent;
        (p != NONE).then_some(p)
    }

    /// Voller Pfad eines Eintrags.
    pub fn path(&self, id: u32) -> PathBuf {
        let mut parts = Vec::new();
        let mut cur = id;
        loop {
            let n = &self.nodes[cur as usize];
            if n.flags & ROOT != 0 {
                let mut p = PathBuf::from(self.name(cur));
                for part in parts.iter().rev() {
                    p.push(part);
                }
                return p;
            }
            parts.push(self.name(cur));
            cur = n.parent;
            if cur == NONE {
                return parts.iter().rev().collect();
            }
        }
    }

    /// Eintrag zu einem Pfad (z. B. „Dieser Ordner“), über die passende Wurzel und dann Name für Name.
    pub fn find(&self, path: &Path) -> Option<u32> {
        let root = self.roots.iter().filter(|r| path.starts_with(&r.path)).max_by_key(|r| r.path.as_os_str().len())?;
        let rest = path.strip_prefix(&root.path).ok()?;
        let mut cur = root.id;
        // Kinder eines Ordners stehen nicht zusammenhängend; einmal Eltern → Kinder aufbauen wäre teuer, daher
        // je Stufe einmal durchsuchen (nur beim Wechsel des Bereichs)
        for part in rest.components() {
            let want = part.as_os_str().to_string_lossy();
            cur = (0..self.nodes.len() as u32).find(|&i| self.nodes[i as usize].parent == cur && self.name(i) == want)?;
        }
        Some(cur)
    }

    fn under(&self, mut id: u32, dir: u32) -> bool {
        loop {
            let p = self.nodes[id as usize].parent;
            if p == dir {
                return true;
            }
            if p == NONE {
                return false;
            }
            id = p;
        }
    }

    /// Ort für die Spalte „Eingrenzen“: im persönlichen Ordner dessen Unterordner (`~/Bilder`), sonst die
    /// Wurzel eines anderen Dateisystems (USB-Stick) bzw. der erste Ordner unter `/` (`/usr`).
    fn place(&self, id: u32, home: Option<u32>) -> Option<u32> {
        let mut chain: Vec<u32> = Vec::with_capacity(16);
        let mut cur = id;
        loop {
            chain.push(cur);
            let n = &self.nodes[cur as usize];
            if n.flags & ROOT != 0 || n.parent == NONE {
                break;
            }
            cur = n.parent;
        }
        chain.reverse(); // Wurzel zuerst
        if let Some(h) = home
            && let Some(pos) = chain.iter().position(|&c| c == h)
        {
            return chain.get(pos + 1).copied().or(Some(h));
        }
        let root = chain[0];
        if self.name(root) == "/" { chain.get(1).copied() } else { Some(root) }
    }

    /// Sucht nach `q` im Bereich. Gibt höchstens `limit` Treffer (die besten zuerst), zählt aber alle.
    pub fn search(&self, q: &Query, o: Options) -> Results {
        let Options { scope, hidden, limit, periods, home, threads } = o;
        let start = Instant::now();
        let n = self.nodes.len();
        let threads = threads.clamp(1, 32);
        let chunk = n.div_ceil(threads).max(1);
        let show_hidden = hidden || q.wants_hidden();
        struct Part {
            found: Vec<Found>,
            types: [usize; TypeGroup::COUNT],
            places: HashMap<u32, usize>,
            today: usize,
            week: usize,
            year: usize,
            older: usize,
        }
        let parts: Vec<Part> = std::thread::scope(|s| {
            let handles: Vec<_> = (0..threads)
                .map(|t| {
                    s.spawn(move || {
                        let mut p = Part {
                            found: Vec::new(),
                            types: [0; TypeGroup::COUNT],
                            places: HashMap::new(),
                            today: 0,
                            week: 0,
                            year: 0,
                            older: 0,
                        };
                        let lo = (t * chunk).min(n);
                        let hi = ((t + 1) * chunk).min(n);
                        for i in lo..hi {
                            let node = &self.nodes[i];
                            if node.flags & ROOT != 0 || (!show_hidden && node.flags & HIDDEN != 0) {
                                continue;
                            }
                            let name = &self.lower[node.off as usize..node.off as usize + node.len as usize];
                            let Some((score, mark)) = q.match_name(name) else { continue };
                            let group = TypeGroup::from_u8(node.group);
                            let is_dir = node.flags & DIR != 0;
                            let m = node.mtime as i64;
                            if !q.size_ok(node.size, is_dir) {
                                continue;
                            }
                            let id = i as u32;
                            if let Scope::Under(dir) = scope
                                && !self.under(id, dir)
                            {
                                continue;
                            }
                            // Jede Gruppe der Spalte „Eingrenzen“ zählt ohne ihren eigenen Filter,
                            // damit man dort umschalten kann (wie im Entwurf: Bilder an, Dokumente daneben)
                            let type_ok = q.type_ok(group, is_dir);
                            let date_ok = q.date_ok(m);
                            let within_ok = q.within.is_none_or(|w| self.under(id, w));
                            if date_ok && within_ok {
                                p.types[group as usize] += 1;
                            }
                            if type_ok && date_ok
                                && let Some(pl) = self.place(id, home)
                            {
                                *p.places.entry(pl).or_default() += 1;
                            }
                            if type_ok && within_ok {
                                if m >= periods.today {
                                    p.today += 1;
                                }
                                if m >= periods.week {
                                    p.week += 1;
                                }
                                if m >= periods.year {
                                    p.year += 1;
                                } else {
                                    p.older += 1;
                                }
                            }
                            if !(type_ok && date_ok && within_ok) {
                                continue;
                            }
                            p.found.push((score, u32::MAX - node.mtime, id, mark));
                        }
                        p
                    })
                })
                .collect();
            handles.into_iter().map(|h| h.join().unwrap()).collect()
        });
        let mut found = Vec::new();
        let mut f = Facets::default();
        let mut types = [0usize; TypeGroup::COUNT];
        let mut places: HashMap<u32, usize> = HashMap::new();
        for p in parts {
            found.extend(p.found);
            for (a, b) in types.iter_mut().zip(p.types) {
                *a += b;
            }
            for (k, v) in p.places {
                *places.entry(k).or_default() += v;
            }
            f.today += p.today;
            f.week += p.week;
            f.year += p.year;
            f.older += p.older;
        }
        let total = found.len();
        // die besten `limit`: Güte der Fundstelle, dann zuletzt geändert zuerst
        if found.len() > limit {
            found.select_nth_unstable_by_key(limit, |(s, m, id, _)| (*s, *m, *id));
            found.truncate(limit);
        }
        found.sort_unstable_by_key(|(s, m, id, _)| (*s, *m, *id));
        f.types = TypeGroup::ALL.iter().map(|g| (*g, types[*g as usize])).filter(|(_, c)| *c > 0).collect();
        let mut places: Vec<(u32, usize)> = places.into_iter().collect();
        places.sort_unstable_by(|a, b| b.1.cmp(&a.1).then(a.0.cmp(&b.0)));
        f.places = places;
        Results {
            hits: found.into_iter().map(|(_, _, id, mark)| Hit { id, mark }).collect(),
            total,
            facets: f,
            elapsed: start.elapsed(),
        }
    }

    // ─── Zwischenspeicher ──────────────────────────────────────────────────────────────────────────

    const MAGIC: &'static [u8; 8] = b"DMINDEX1";

    /// Als Datei speichern (erst daneben, dann umbenennen).
    pub fn save(&self, path: &Path) -> std::io::Result<()> {
        if let Some(d) = path.parent() {
            std::fs::create_dir_all(d)?;
        }
        let tmp = path.with_extension("neu");
        let mut w = std::io::BufWriter::new(std::fs::File::create(&tmp)?);
        w.write_all(Self::MAGIC)?;
        w.write_all(&self.built.to_le_bytes())?;
        w.write_all(&(self.scan_time.as_millis() as u64).to_le_bytes())?;
        w.write_all(&(self.roots.len() as u32).to_le_bytes())?;
        for r in &self.roots {
            let p = r.path.to_string_lossy();
            w.write_all(&(p.len() as u32).to_le_bytes())?;
            w.write_all(p.as_bytes())?;
            w.write_all(&r.id.to_le_bytes())?;
        }
        w.write_all(&(self.nodes.len() as u64).to_le_bytes())?;
        for n in &self.nodes {
            w.write_all(&n.parent.to_le_bytes())?;
            w.write_all(&n.off.to_le_bytes())?;
            w.write_all(&n.len.to_le_bytes())?;
            w.write_all(&[n.flags, n.group])?;
            w.write_all(&n.mtime.to_le_bytes())?;
            w.write_all(&n.size.to_le_bytes())?;
        }
        w.write_all(&(self.names.len() as u64).to_le_bytes())?;
        w.write_all(self.names.as_bytes())?;
        w.into_inner().map_err(|e| e.into_error())?.sync_all()?;
        std::fs::rename(&tmp, path)
    }

    /// Gespeicherten Index laden; `None` bei fehlender oder fremder Datei.
    pub fn load(path: &Path) -> Option<Index> {
        let mut data = Vec::new();
        std::fs::File::open(path).ok()?.read_to_end(&mut data).ok()?;
        let mut r = Reader { d: &data, o: 0 };
        if r.take(8)? != Self::MAGIC {
            return None;
        }
        let built = r.u64()? as i64;
        let scan_time = Duration::from_millis(r.u64()?);
        let nroots = r.u32()? as usize;
        let mut roots = Vec::with_capacity(nroots);
        for _ in 0..nroots {
            let len = r.u32()? as usize;
            let p = String::from_utf8(r.take(len)?.to_vec()).ok()?;
            roots.push(Root { path: PathBuf::from(p), id: r.u32()? });
        }
        let count = r.u64()? as usize;
        if count > data.len() / 24 {
            return None;
        }
        let mut nodes = Vec::with_capacity(count);
        for _ in 0..count {
            let parent = r.u32()?;
            let off = r.u32()?;
            let len = u16::from_le_bytes(r.take(2)?.try_into().ok()?);
            let fg = r.take(2)?;
            let (flags, group) = (fg[0], fg[1]);
            let mtime = r.u32()?;
            let size = r.u64()?;
            nodes.push(Node { parent, off, len, flags, group, mtime, size });
        }
        let nlen = r.u64()? as usize;
        let names = String::from_utf8(r.take(nlen)?.to_vec()).ok()?;
        // Prüfen, damit ein kaputter Zwischenspeicher nie zu falschen Zugriffen führt
        let ok = nodes.iter().all(|n| {
            let end = n.off as usize + n.len as usize;
            end <= names.len()
                && names.is_char_boundary(n.off as usize)
                && names.is_char_boundary(end)
                && (n.parent == NONE || (n.parent as usize) < count)
        }) && roots.iter().all(|r| (r.id as usize) < count);
        if !ok {
            return None;
        }
        let lower = fold(&names);
        Some(Index { nodes, names, lower, roots, built, scan_time })
    }
}

struct Reader<'a> {
    d: &'a [u8],
    o: usize,
}

impl<'a> Reader<'a> {
    fn take(&mut self, n: usize) -> Option<&'a [u8]> {
        let s = self.d.get(self.o..self.o.checked_add(n)?)?;
        self.o += n;
        Some(s)
    }
    fn u32(&mut self) -> Option<u32> {
        Some(u32::from_le_bytes(self.take(4)?.try_into().ok()?))
    }
    fn u64(&mut self) -> Option<u64> {
        Some(u64::from_le_bytes(self.take(8)?.try_into().ok()?))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample() -> (tempfile::TempDir, Index) {
        let d = tempfile::tempdir().unwrap();
        let r = d.path();
        std::fs::create_dir_all(r.join("Bilder/Sommerfest 2026")).unwrap();
        std::fs::create_dir_all(r.join("Dokumente/Verein")).unwrap();
        std::fs::create_dir_all(r.join(".cache/x")).unwrap();
        std::fs::write(r.join("Bilder/Sommerfest 2026/IMG_4801 sommerfest.jpg"), vec![0u8; 3000]).unwrap();
        std::fs::write(r.join("Bilder/Sommerfest 2026/Bühne.JPG"), b"x").unwrap();
        std::fs::write(r.join("Dokumente/Verein/Sommerfest-Einladung.pdf"), b"x").unwrap();
        std::fs::write(r.join("Dokumente/Verein/Plakat Sommerfest.png"), vec![0u8; 2_000_000]).unwrap();
        std::fs::write(r.join(".cache/x/sommerfest.tmp"), b"x").unwrap();
        let idx = build(&[r.to_path_buf()], 4, &AtomicBool::new(false), &|_| {}).unwrap();
        (d, idx)
    }

    fn names(idx: &Index, r: &Results) -> Vec<String> {
        r.hits.iter().map(|h| idx.name(h.id).to_string()).collect()
    }

    #[test]
    fn einlesen_und_suchen() {
        let (d, idx) = sample();
        assert_eq!(idx.len(), 1 + 3 + 3 + 5); // Wurzel, 3 Ordner oben, 3 Unterordner (inkl. x), 5 Dateien
        let p = Periods::default();
        let q = Query::parse("sommerfest", p);
        let r = idx.search(&q, Options { scope: Scope::Everywhere, hidden: false, limit: 100, periods: p, home: None, threads: 3 });
        // versteckt (.cache) nicht, „Sommerfest 2026“ (Ordner) ja
        assert_eq!(r.total, 4, "{:?}", names(&idx, &r));
        // Name beginnt mit dem Begriff → vor „IMG_4801 sommerfest.jpg“
        assert!(names(&idx, &r).iter().position(|n| n == "IMG_4801 sommerfest.jpg").unwrap() >= 2);
        let h = r.hits.iter().find(|h| idx.name(h.id) == "Plakat Sommerfest.png").unwrap();
        assert_eq!(h.mark, Some((7, 17)));
        assert!(idx.path(h.id).ends_with("Dokumente/Verein/Plakat Sommerfest.png"));
        assert!(idx.path(h.id).starts_with(d.path()));
        // mit versteckten
        let r = idx.search(&q, Options { scope: Scope::Everywhere, hidden: true, limit: 100, periods: p, home: None, threads: 3 });
        assert_eq!(r.total, 5);
        // Bereich
        let verein = idx.find(&d.path().join("Dokumente/Verein")).unwrap();
        let r = idx.search(&q, Options { scope: Scope::Under(verein), hidden: false, limit: 100, periods: p, home: None, threads: 2 });
        assert_eq!(r.total, 2);
        // Kurzsyntax
        let r = idx.search(&Query::parse("*.jpg", p), Options { scope: Scope::Everywhere, hidden: false, limit: 100, periods: p, home: None, threads: 2 });
        assert_eq!(r.total, 2, "Groß/klein egal: {:?}", names(&idx, &r));
        let r = idx.search(&Query::parse("sommerfest größer:1M", p), Options { scope: Scope::Everywhere, hidden: false, limit: 100, periods: p, home: None, threads: 2 });
        assert_eq!(names(&idx, &r), ["Plakat Sommerfest.png"]);
        let r = idx.search(&Query::parse("typ:bilder", p), Options { scope: Scope::Everywhere, hidden: false, limit: 100, periods: p, home: None, threads: 2 });
        assert_eq!(r.total, 3);
        // Umlaut ohne Groß-/Kleinschreibung
        let r = idx.search(&Query::parse("BÜHNE", p), Options { scope: Scope::Everywhere, hidden: false, limit: 100, periods: p, home: None, threads: 2 });
        assert_eq!(names(&idx, &r), ["Bühne.JPG"]);
        // Grenze: zählt alle, liefert die besten
        let r = idx.search(&Query::parse("e", p), Options { scope: Scope::Everywhere, hidden: false, limit: 2, periods: p, home: None, threads: 2 });
        assert_eq!(r.hits.len(), 2);
        assert!(r.total > 2);
    }

    #[test]
    fn eingrenzen() {
        let (d, idx) = sample();
        let p = Periods::default();
        let home = idx.find(d.path());
        let r = idx.search(&Query::parse("sommerfest", p), Options { scope: Scope::Everywhere, hidden: false, limit: 100, periods: p, home, threads: 2 });
        let places: Vec<(String, usize)> = r.facets.places.iter().map(|(id, n)| (idx.name(*id).to_string(), *n)).collect();
        assert_eq!(places, [("Bilder".to_string(), 2), ("Dokumente".to_string(), 2)]);
        assert!(r.facets.types.contains(&(TypeGroup::Image, 2)));
        assert!(r.facets.types.contains(&(TypeGroup::Folder, 1)));
        assert_eq!(r.facets.year, 4, "alle eben angelegt");
        // Mit Typ-Filter: Treffer nur Bilder, die Typ-Zählung zeigt weiter alle Typen (zum Umschalten),
        // Ort und Geändert zählen nur die Bilder
        let q = Query::parse("sommerfest typ:bilder", p);
        let r = idx.search(&q, Options { scope: Scope::Everywhere, hidden: false, limit: 100, periods: p, home, threads: 2 });
        assert_eq!(r.total, 2);
        assert!(r.facets.types.contains(&(TypeGroup::Folder, 1)));
        assert!(r.facets.types.contains(&(TypeGroup::Image, 2)));
        assert_eq!(r.facets.year, 2);
        let places: Vec<(String, usize)> = r.facets.places.iter().map(|(id, n)| (idx.name(*id).to_string(), *n)).collect();
        assert_eq!(places, [("Bilder".to_string(), 1), ("Dokumente".to_string(), 1)]);
        // Mit Ort: Treffer nur dort, die Orte zählen weiter alle
        let mut q = Query::parse("sommerfest", p);
        q.within = idx.find(&d.path().join("Bilder"));
        let r = idx.search(&q, Options { scope: Scope::Everywhere, hidden: false, limit: 100, periods: p, home, threads: 2 });
        assert_eq!(r.total, 2);
        assert_eq!(r.facets.places.len(), 2);
    }

    #[test]
    fn speichern_und_laden() {
        let (d, idx) = sample();
        let f = d.path().join("index.bin");
        idx.save(&f).unwrap();
        let back = Index::load(&f).unwrap();
        assert_eq!(back.len(), idx.len());
        let p = Periods::default();
        let q = Query::parse("plakat", p);
        let a = idx.search(&q, Options { scope: Scope::Everywhere, hidden: false, limit: 10, periods: p, home: None, threads: 1 });
        let b = back.search(&q, Options { scope: Scope::Everywhere, hidden: false, limit: 10, periods: p, home: None, threads: 1 });
        assert_eq!(a.hits, b.hits);
        assert_eq!(back.path(b.hits[0].id), idx.path(a.hits[0].id));
        // kaputte Datei: kein Absturz, kein Index
        let mut bytes = std::fs::read(&f).unwrap();
        bytes.truncate(bytes.len() - 5);
        std::fs::write(&f, &bytes).unwrap();
        assert!(Index::load(&f).is_none());
    }

    #[test]
    fn kleinschreibung_behaelt_laenge() {
        assert_eq!(fold("ÄÖÜ Straße İx"), "äöü straße İx");
        assert_eq!(fold("ÄÖÜ Straße İx").len(), "ÄÖÜ Straße İx".len());
    }

    /// Ganze Platte einlesen und suchen; nur von Hand (`cargo test --release -p dm-core platte -- --ignored --nocapture`).
    #[test]
    #[ignore]
    fn platte() {
        let roots = local_roots();
        let threads = std::thread::available_parallelism().map_or(4, |n| n.get());
        let idx = build(&roots, threads, &AtomicBool::new(false), &|_| {}).unwrap();
        eprintln!("{} Dateisysteme, {} Einträge in {} ms", roots.len(), idx.len(), idx.scan_time.as_millis());
        let f = std::env::temp_dir().join(format!("dm-index-test-{}.bin", std::process::id()));
        let t = Instant::now();
        idx.save(&f).unwrap();
        let size = std::fs::metadata(&f).unwrap().len();
        eprintln!("gespeichert in {} ms, {} MB", t.elapsed().as_millis(), size / 1_000_000);
        let t = Instant::now();
        let back = Index::load(&f).unwrap();
        eprintln!("geladen in {} ms", t.elapsed().as_millis());
        std::fs::remove_file(&f).unwrap();
        let p = Periods::now();
        let home = back.find(&std::env::home_dir().unwrap());
        for text in ["readme", "e", "*.jpg", "größer:100M", "geändert:heute", "typ:video"] {
            let r = back.search(&Query::parse(text, p), Options { scope: Scope::Everywhere, hidden: false, limit: 1000, periods: p, home, threads });
            eprintln!("„{text}“: {} Treffer in {} ms", r.total, r.elapsed.as_millis());
        }
    }
}
