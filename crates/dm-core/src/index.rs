//! Dateinamen-Index für die Sofortsuche (Phase 4): alle Einträge der lokalen Dateisysteme kompakt im Speicher,
//! parallel eingelesen, als Datei zwischengespeichert, in wenigen Millisekunden durchsucht.
//!
//! Aufbau: ein Feld `Node` je Eintrag (24 Byte: Eltern, Name als Ausschnitt aus einem großen Text, Größe,
//! Änderungszeit, Art), dazu die Namen einmal wie geschrieben und einmal kleingeschrieben mit denselben
//! Byte-Positionen (für die Suche ohne Groß-/Kleinschreibung und die markierte Fundstelle).

use std::collections::{HashMap, HashSet};
use std::io::{Read, Write};
use std::os::unix::fs::MetadataExt;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Condvar, Mutex};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use crate::query::{Query, TypeGroup};

pub(crate) const NONE: u32 = u32::MAX;
pub(crate) const DIR: u8 = 1;
/// Der Eintrag oder ein Ordner darüber beginnt mit „.“
pub(crate) const HIDDEN: u8 = 2;
pub(crate) const SYMLINK: u8 = 4;
/// Wurzel eines Dateisystems (Name = voller Pfad), selbst kein Treffer
pub(crate) const ROOT: u8 = 8;
/// Liegt auf einem Netzlaufwerk (nur mit „+ Netzlaufwerke“ gesucht)
pub(crate) const NET: u8 = 16;

/// Bau- und Paketordner: weder überwacht noch nach Inhalten durchsucht.
pub(crate) const SKIP_DIRS: [&str; 6] = ["target", "node_modules", "__pycache__", "venv", "build", ".git"];

#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct Node {
    pub(crate) parent: u32,
    pub(crate) off: u32,
    pub(crate) len: u16,
    pub(crate) flags: u8,
    pub(crate) group: u8,
    pub(crate) mtime: u32,
    pub(crate) size: u64,
}

/// Ein Dateisystem im Index.
#[derive(Clone, Debug)]
pub struct Root {
    pub path: PathBuf,
    pub id: u32,
}

pub struct Index {
    pub(crate) nodes: Vec<Node>,
    names: String,
    pub(crate) lower: String,
    roots: Vec<Root>,
    /// Wann eingelesen (Unix-Sekunden)
    pub built: i64,
    /// Wie lange das Einlesen dauerte
    pub scan_time: Duration,
}

struct Children {
    start: Vec<u32>,
    list: Vec<u32>,
}

impl Children {
    fn of(&self, id: u32) -> &[u32] {
        &self.list[self.start[id as usize] as usize..self.start[id as usize + 1] as usize]
    }
}

/// Neuer Index beim Nachziehen ([`Index::patch`]).
struct Out {
    nodes: Vec<Node>,
    names: String,
    lower: String,
}

impl Out {
    /// Eintrag aus dem alten Index übernehmen.
    fn copy(&mut self, src: &Index, id: u32, parent: u32) -> u32 {
        let n = src.nodes[id as usize];
        let (a, b) = (n.off as usize, n.off as usize + n.len as usize);
        let new = self.nodes.len() as u32;
        self.nodes.push(Node { parent, off: self.names.len() as u32, ..n });
        self.names.push_str(&src.names[a..b]);
        self.lower.push_str(&src.lower[a..b]);
        new
    }

    fn push(&mut self, parent: u32, name: &str, flags: u8, group: u8, mtime: i64, size: u64) -> u32 {
        let id = self.nodes.len() as u32;
        self.nodes.push(Node {
            parent,
            off: self.names.len() as u32,
            len: name.len().min(u16::MAX as usize) as u16,
            flags,
            group,
            mtime: mtime.clamp(0, u32::MAX as i64) as u32,
            size,
        });
        self.names.push_str(name);
        self.lower.push_str(&fold(name));
        id
    }

    /// Neuen Ordner samt allem darunter einlesen (nur dieses Dateisystem).
    fn scan(&mut self, path: &Path, id: u32, flags: u8, dev: u64) {
        let mut stack = vec![(path.to_path_buf(), id, flags)];
        let mut items = Vec::new();
        while let Some((p, id, flags)) = stack.pop() {
            items.clear();
            list_dir(&p, flags & HIDDEN != 0, flags & NET, &mut items);
            for it in items.drain(..) {
                let c = self.push(id, &it.name, it.flags, it.group, it.mtime, it.size);
                if it.flags & DIR != 0 && it.dev == dev {
                    stack.push((p.join(&it.name), c, it.flags));
                }
            }
        }
    }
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
    let mut roots = mounts(&KINDS);
    roots.retain(|p| !p.starts_with("/snap") && !p.starts_with("/var/snap"));
    if roots.is_empty() {
        roots.push(PathBuf::from("/"));
    }
    roots
}

/// Netz-Dateisysteme des Kernels
const NET_KINDS: [&str; 8] = ["cifs", "smb3", "nfs", "nfs4", "fuse.sshfs", "fuse.rclone", "davfs", "fuse.davfs"];

/// Liegt der Pfad auf einem Netzlaufwerk (gvfs oder Netz-Dateisystem)? Fragt nur die Liste der Einhängepunkte.
pub fn on_network(path: &Path) -> bool {
    path.starts_with(gvfs_dir()) || mounts(&NET_KINDS).iter().any(|m| path.starts_with(m))
}

/// Eingebundene Netzorte für „+ Netzlaufwerke“: die gvfs-Einhängepunkte von Servern (`/run/user/UID/gvfs/
/// smb-share:…`, so bindet der Dateimanager selbst ein) und Netz-Dateisysteme des Kernels (cifs, nfs, sshfs …).
/// Nicht dabei: Cloud-Konten (Google Drive, OneDrive) und Geräte (Handy, Kamera); deren Auflisten ist langsam,
/// und es sind keine Server im Netz.
pub fn net_roots() -> Vec<PathBuf> {
    let mut roots = mounts(&NET_KINDS);
    if let Ok(rd) = std::fs::read_dir(gvfs_dir()) {
        roots.extend(rd.flatten().filter(|e| is_server_mount(&e.file_name().to_string_lossy())).map(|e| e.path()));
    }
    roots.sort();
    roots.dedup();
    roots
}

/// gvfs-Einhängepunkt eines Servers („smb-share:server=…“), nicht Cloud oder Gerät.
pub fn is_server_mount(name: &str) -> bool {
    const SERVER: [&str; 8] = ["smb-share", "sftp", "dav", "davs", "ftp", "ftps", "nfs", "afp-volume"];
    name.split_once(':').is_some_and(|(kind, _)| SERVER.contains(&kind))
}

/// Ordner, unter dem gvfs die Netzorte als Dateien zeigt.
pub fn gvfs_dir() -> PathBuf {
    let uid = std::fs::metadata("/proc/self").map_or(0, |m| m.uid());
    PathBuf::from(format!("/run/user/{uid}/gvfs"))
}

/// Einhängepunkte dieser Dateisystem-Arten aus `/proc/self/mounts`.
fn mounts(kinds: &[&str]) -> Vec<PathBuf> {
    let text = std::fs::read_to_string("/proc/self/mounts").unwrap_or_default();
    let mut roots: Vec<PathBuf> = text
        .lines()
        .filter_map(|l| {
            let mut f = l.split_whitespace();
            let (_dev, target, kind) = (f.next()?, f.next()?, f.next()?);
            // Leerzeichen sind in /proc/self/mounts als \040 geschrieben
            let target = target.replace("\\040", " ").replace("\\011", "\t").replace("\\134", "\\");
            kinds.contains(&kind).then(|| PathBuf::from(target))
        })
        .collect();
    roots.sort();
    roots.dedup();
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

/// Ein Eintrag beim Lesen eines Ordners.
struct Item {
    name: String,
    flags: u8,
    group: u8,
    mtime: i64,
    size: u64,
    dev: u64,
}

/// Liest einen Ordner (ohne Unterordner); `hidden`: der Ordner ist selbst versteckt, `net`: Netz-Kennzeichen.
fn list_dir(path: &Path, hidden: bool, net: u8, out: &mut Vec<Item>) {
    let Ok(rd) = std::fs::read_dir(path) else { return };
    for e in rd.flatten() {
        // Verknüpfungen werden nicht verfolgt (lstat)
        let Ok(meta) = e.metadata() else { continue };
        let name = e.file_name().to_string_lossy().into_owned();
        let ft = meta.file_type();
        let is_dir = ft.is_dir();
        let mut flags = net;
        if is_dir {
            flags |= DIR;
        }
        if hidden || name.starts_with('.') {
            flags |= HIDDEN;
        }
        if ft.is_symlink() {
            flags |= SYMLINK;
        }
        let group = if is_dir { TypeGroup::Folder } else { TypeGroup::of_name(&name) } as u8;
        let size = if is_dir { 0 } else { meta.len() };
        out.push(Item { name, flags, group, mtime: meta.mtime(), size, dev: meta.dev() });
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
    build_with(roots, false, threads, cancel, progress)
}

/// Wie [`build`]; `net`: alle Einträge als Netz kennzeichnen (Netzlaufwerke, nur auf Wunsch gesucht).
pub fn build_with(
    roots: &[PathBuf],
    net: bool,
    threads: usize,
    cancel: &AtomicBool,
    progress: &(dyn Fn(usize) + Sync),
) -> Option<Index> {
    let net = if net { NET } else { 0 };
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
            let id = b.push(NONE, &r.to_string_lossy(), DIR | ROOT | net, TypeGroup::Folder as u8, meta.mtime(), 0);
            index_roots.push(Root { path: r.clone(), id });
            q.jobs.push(Job { path: r.clone(), id, dev: meta.dev(), hidden: false });
        }
    }
    let threads = threads.max(1);
    std::thread::scope(|s| {
        for _ in 0..threads {
            s.spawn(|| {
                let mut entries: Vec<Item> = Vec::new();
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
                    list_dir(&job.path, job.hidden, net, &mut entries);
                    let mut children = Vec::new();
                    {
                        let mut b = builder.lock().unwrap();
                        for it in entries.drain(..) {
                            let id = b.push(job.id, &it.name, it.flags, it.group, it.mtime, it.size);
                            // nur in Ordner desselben Dateisystems hinabsteigen
                            if it.flags & DIR != 0 && it.dev == job.dev {
                                let hidden = it.flags & HIDDEN != 0;
                                children.push(Job { path: job.path.join(&it.name), id, dev: job.dev, hidden });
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
    /// auch Netzlaufwerke („+ Netzlaufwerke“)
    pub net: bool,
}

impl Default for Options {
    fn default() -> Self {
        Self { scope: Scope::Everywhere, hidden: false, limit: 1000, periods: Periods::default(), home: None, threads: 1, net: false }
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

    /// Liegt auf einem Netzlaufwerk?
    pub fn is_net(&self, id: u32) -> bool {
        self.nodes[id as usize].flags & NET != 0
    }

    /// Enthält Netzlaufwerke?
    pub fn has_net(&self) -> bool {
        self.roots.iter().any(|r| self.is_net(r.id))
    }

    /// Kinder je Ordner (einmal durchgezählt, für Nachziehen und Überwachen).
    fn children(&self) -> Children {
        let n = self.nodes.len();
        let mut start = vec![0u32; n + 1];
        for node in &self.nodes {
            if node.parent != NONE {
                start[node.parent as usize + 1] += 1;
            }
        }
        for i in 0..n {
            start[i + 1] += start[i];
        }
        let mut fill = start.clone();
        let mut list = vec![0u32; start[n] as usize];
        for (i, node) in self.nodes.iter().enumerate() {
            if node.parent != NONE {
                let p = node.parent as usize;
                list[fill[p] as usize] = i as u32;
                fill[p] += 1;
            }
        }
        Children { start, list }
    }

    fn find_in(&self, path: &Path, ch: &Children) -> Option<u32> {
        let root = self.roots.iter().filter(|r| path.starts_with(&r.path)).max_by_key(|r| r.path.as_os_str().len())?;
        let mut cur = root.id;
        for part in path.strip_prefix(&root.path).ok()?.components() {
            let want = part.as_os_str().to_string_lossy();
            cur = *ch.of(cur).iter().find(|&&c| self.name(c) == want)?;
        }
        Some(cur)
    }

    /// Neuer Index aus diesem: Wurzeln, für die `keep(wurzel, netz)` falsch ist, fallen weg; die Ordner in
    /// `dirty` werden neu gelesen (ihr Inhalt; neue Unterordner samt allem darunter), alles andere wird
    /// übernommen, ohne die Platte zu fragen. So bleiben Änderungen in überwachten Ordnern in Sekunden
    /// sichtbar, ohne alles neu einzulesen (1,25 Mio. Einträge: etwa 0,3 s statt 1–2 s und keine Plattenlast).
    pub fn patch(&self, dirty: &[PathBuf], keep: impl Fn(&Root, bool) -> bool) -> Index {
        let ch = self.children();
        let dirty: HashSet<u32> =
            dirty.iter().filter_map(|p| self.find_in(p, &ch)).filter(|&id| self.is_dir(id)).collect();
        let mut out = Out {
            nodes: Vec::with_capacity(self.nodes.len() + 1024),
            names: String::with_capacity(self.names.len() + 4096),
            lower: String::with_capacity(self.names.len() + 4096),
        };
        let mut roots = Vec::new();
        let mut items = Vec::new();
        for r in &self.roots {
            if !keep(r, self.is_net(r.id)) {
                continue;
            }
            let new_root = out.copy(self, r.id, NONE);
            roots.push(Root { path: r.path.clone(), id: new_root });
            let dev = if dirty.is_empty() { 0 } else { std::fs::metadata(&r.path).map_or(0, |m| m.dev()) };
            let mut stack = vec![(r.id, new_root)];
            while let Some((old, new)) = stack.pop() {
                if !dirty.contains(&old) {
                    for &c in ch.of(old) {
                        let id = out.copy(self, c, new);
                        if self.is_dir(c) {
                            stack.push((c, id));
                        }
                    }
                    continue;
                }
                let path = self.path(old);
                let flags = self.nodes[old as usize].flags;
                let kids: HashMap<&str, u32> = ch.of(old).iter().map(|&c| (self.name(c), c)).collect();
                items.clear();
                list_dir(&path, flags & HIDDEN != 0, flags & NET, &mut items);
                for it in items.drain(..) {
                    let id = out.push(new, &it.name, it.flags, it.group, it.mtime, it.size);
                    if it.flags & DIR == 0 || it.dev != dev {
                        continue;
                    }
                    match kids.get(it.name.as_str()) {
                        Some(&c) if self.is_dir(c) => stack.push((c, id)),
                        _ => out.scan(&path.join(&it.name), id, it.flags, dev),
                    }
                }
            }
        }
        Index { nodes: out.nodes, names: out.names, lower: out.lower, roots, built: self.built, scan_time: self.scan_time }
    }

    /// Beide Indexe in einem (die Einträge von `other` hinten an).
    pub fn merge(&self, other: &Index) -> Index {
        let base = self.nodes.len() as u32;
        let noff = self.names.len() as u32;
        let mut nodes = Vec::with_capacity(self.nodes.len() + other.nodes.len());
        nodes.extend_from_slice(&self.nodes);
        nodes.extend(other.nodes.iter().map(|n| Node {
            parent: if n.parent == NONE { NONE } else { n.parent + base },
            off: n.off + noff,
            ..*n
        }));
        let mut roots = self.roots.clone();
        roots.extend(other.roots.iter().map(|r| Root { path: r.path.clone(), id: r.id + base }));
        Index {
            nodes,
            names: format!("{}{}", self.names, other.names),
            lower: format!("{}{}", self.lower, other.lower),
            roots,
            built: self.built,
            scan_time: self.scan_time,
        }
    }

    /// Ordner zum Überwachen: `top` und darunter in die Breite (flache Ebenen zuerst), ohne versteckte,
    /// Verknüpfungen, Netz und Bau- bzw. Paketordner (`target`, `node_modules` …), höchstens `budget`.
    pub fn watch_dirs(&self, top: &Path, budget: usize) -> Vec<PathBuf> {
        let ch = self.children();
        let Some(t) = self.find_in(top, &ch) else { return Vec::new() };
        let mut list = vec![t];
        let mut i = 0;
        while i < list.len() && list.len() < budget {
            let d = list[i];
            i += 1;
            for &c in ch.of(d) {
                let f = self.nodes[c as usize].flags;
                if f & DIR == 0 || f & (HIDDEN | SYMLINK | NET) != 0 || SKIP_DIRS.contains(&self.name(c)) {
                    continue;
                }
                if list.len() >= budget {
                    break;
                }
                list.push(c);
            }
        }
        list.into_iter().map(|id| self.path(id)).collect()
    }

    pub(crate) fn under(&self, mut id: u32, dir: u32) -> bool {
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
    /// Wurzel eines anderen Dateisystems (USB-Stick) bzw. der erste Ordner unter `/` (`/usr`). Dateien, die direkt
    /// im persönlichen Ordner oder unter `/` liegen, gehören zu diesem selbst.
    pub(crate) fn place(&self, id: u32, home: Option<u32>) -> Option<u32> {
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
        // Nächste Ebene unter `pos`; eine Datei dort ist selbst kein Ort
        let below = |pos: usize| chain.get(pos + 1).copied().filter(|&c| self.is_dir(c)).unwrap_or(chain[pos]);
        if let Some(h) = home
            && let Some(pos) = chain.iter().position(|&c| c == h)
        {
            return Some(below(pos));
        }
        let root = chain[0];
        Some(if self.name(root) == "/" { below(0) } else { root })
    }

    /// Sucht nach `q` im Bereich. Gibt höchstens `limit` Treffer (die besten zuerst), zählt aber alle.
    pub fn search(&self, q: &Query, o: Options) -> Results {
        let Options { scope, hidden, limit, periods, home, threads, net } = o;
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
                            if node.flags & ROOT != 0
                                || (!show_hidden && node.flags & HIDDEN != 0)
                                || (!net && node.flags & NET != 0)
                            {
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
                            // Nur wo nötig, sonst dauern Filter wie „typ:video“ spürbar länger
                            let place = if q.within.is_some() || type_ok && date_ok { self.place(id, home) } else { None };
                            let within_ok = q.within.is_none_or(|w| place == Some(w));
                            if date_ok && within_ok {
                                p.types[group as usize] += 1;
                            }
                            if type_ok && date_ok
                                && let Some(pl) = place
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
        let r = idx.search(&q, Options { scope: Scope::Everywhere, hidden: false, limit: 100, periods: p, home: None, threads: 3, net: false });
        // versteckt (.cache) nicht, „Sommerfest 2026“ (Ordner) ja
        assert_eq!(r.total, 4, "{:?}", names(&idx, &r));
        // Name beginnt mit dem Begriff → vor „IMG_4801 sommerfest.jpg“
        assert!(names(&idx, &r).iter().position(|n| n == "IMG_4801 sommerfest.jpg").unwrap() >= 2);
        let h = r.hits.iter().find(|h| idx.name(h.id) == "Plakat Sommerfest.png").unwrap();
        assert_eq!(h.mark, Some((7, 17)));
        assert!(idx.path(h.id).ends_with("Dokumente/Verein/Plakat Sommerfest.png"));
        assert!(idx.path(h.id).starts_with(d.path()));
        // mit versteckten
        let r = idx.search(&q, Options { scope: Scope::Everywhere, hidden: true, limit: 100, periods: p, home: None, threads: 3, net: false });
        assert_eq!(r.total, 5);
        // Bereich
        let verein = idx.find(&d.path().join("Dokumente/Verein")).unwrap();
        let r = idx.search(&q, Options { scope: Scope::Under(verein), hidden: false, limit: 100, periods: p, home: None, threads: 2, net: false });
        assert_eq!(r.total, 2);
        // Kurzsyntax
        let r = idx.search(&Query::parse("*.jpg", p), Options { scope: Scope::Everywhere, hidden: false, limit: 100, periods: p, home: None, threads: 2, net: false });
        assert_eq!(r.total, 2, "Groß/klein egal: {:?}", names(&idx, &r));
        let r = idx.search(&Query::parse("sommerfest größer:1M", p), Options { scope: Scope::Everywhere, hidden: false, limit: 100, periods: p, home: None, threads: 2, net: false });
        assert_eq!(names(&idx, &r), ["Plakat Sommerfest.png"]);
        let r = idx.search(&Query::parse("typ:bilder", p), Options { scope: Scope::Everywhere, hidden: false, limit: 100, periods: p, home: None, threads: 2, net: false });
        assert_eq!(r.total, 3);
        // Umlaut ohne Groß-/Kleinschreibung
        let r = idx.search(&Query::parse("BÜHNE", p), Options { scope: Scope::Everywhere, hidden: false, limit: 100, periods: p, home: None, threads: 2, net: false });
        assert_eq!(names(&idx, &r), ["Bühne.JPG"]);
        // Grenze: zählt alle, liefert die besten
        let r = idx.search(&Query::parse("e", p), Options { scope: Scope::Everywhere, hidden: false, limit: 2, periods: p, home: None, threads: 2, net: false });
        assert_eq!(r.hits.len(), 2);
        assert!(r.total > 2);
    }

    #[test]
    fn eingrenzen() {
        let (d, idx) = sample();
        let p = Periods::default();
        let home = idx.find(d.path());
        let r = idx.search(&Query::parse("sommerfest", p), Options { scope: Scope::Everywhere, hidden: false, limit: 100, periods: p, home, threads: 2, net: false });
        let mut places: Vec<(String, usize)> = r.facets.places.iter().map(|(id, n)| (idx.name(*id).to_string(), *n)).collect();
        places.sort(); // bei Gleichstand zählt die Nummer im Index, und die hängt vom Einlesen ab
        assert_eq!(places, [("Bilder".to_string(), 2), ("Dokumente".to_string(), 2)]);
        assert!(r.facets.types.contains(&(TypeGroup::Image, 2)));
        assert!(r.facets.types.contains(&(TypeGroup::Folder, 1)));
        assert_eq!(r.facets.year, 4, "alle eben angelegt");
        // Mit Typ-Filter: Treffer nur Bilder, die Typ-Zählung zeigt weiter alle Typen (zum Umschalten),
        // Ort und Geändert zählen nur die Bilder
        let q = Query::parse("sommerfest typ:bilder", p);
        let r = idx.search(&q, Options { scope: Scope::Everywhere, hidden: false, limit: 100, periods: p, home, threads: 2, net: false });
        assert_eq!(r.total, 2);
        assert!(r.facets.types.contains(&(TypeGroup::Folder, 1)));
        assert!(r.facets.types.contains(&(TypeGroup::Image, 2)));
        assert_eq!(r.facets.year, 2);
        let mut places: Vec<(String, usize)> = r.facets.places.iter().map(|(id, n)| (idx.name(*id).to_string(), *n)).collect();
        places.sort();
        assert_eq!(places, [("Bilder".to_string(), 1), ("Dokumente".to_string(), 1)]);
        // Mit Ort: Treffer nur dort, die Orte zählen weiter alle
        let mut q = Query::parse("sommerfest", p);
        q.within = idx.find(&d.path().join("Bilder"));
        let r = idx.search(&q, Options { scope: Scope::Everywhere, hidden: false, limit: 100, periods: p, home, threads: 2, net: false });
        assert_eq!(r.total, 2);
        assert_eq!(r.facets.places.len(), 2);
    }

    /// Jeder Ort der Spalte findet beim Anklicken genau so viele Treffer, wie daneben steht.
    #[test]
    fn orte_gehen_auf() {
        let d = tempfile::tempdir().unwrap();
        let h = d.path().join("ich");
        std::fs::create_dir_all(h.join("Notizen/alt")).unwrap();
        for f in ["notiz1.txt", "notiz2.txt", "Notizen/notiz3.txt", "Notizen/alt/notiz4.txt", "../notiz5.txt"] {
            std::fs::write(h.join(f), b"x").unwrap();
        }
        let idx = build(&[d.path().to_path_buf()], 2, &AtomicBool::new(false), &|_| {}).unwrap();
        let p = Periods::default();
        let home = idx.find(&h);
        let o = || Options { scope: Scope::Everywhere, hidden: false, limit: 100, periods: p, home, threads: 2, net: false };
        let mut q = Query::parse("notiz", p);
        let r = idx.search(&q, o());
        assert_eq!(r.total, 6);
        let mut places: Vec<(PathBuf, usize)> = r.facets.places.iter().map(|&(id, n)| (idx.path(id), n)).collect();
        places.sort();
        // die Dateien direkt in „ich“ zusammen, der Ordner „Notizen“ zählt zu sich selbst
        assert_eq!(places, [(d.path().to_path_buf(), 1), (h.clone(), 2), (h.join("Notizen"), 3)]);
        for &(id, n) in &r.facets.places {
            q.within = Some(id);
            assert_eq!(idx.search(&q, o()).total, n, "{}", idx.path(id).display());
        }
    }

    #[test]
    fn nachziehen() {
        let (d, idx) = sample();
        let r = d.path();
        let p = Periods::default();
        let o = Options { scope: Scope::Everywhere, hidden: false, limit: 100, periods: p, home: None, threads: 2, net: false };
        // Datei neu, Datei weg, neuer Ordner mit Inhalt, in einem nicht gemeldeten Ordner auch etwas neu
        std::fs::write(r.join("Dokumente/Verein/Sommerfest-Programm.pdf"), b"x").unwrap();
        std::fs::remove_file(r.join("Dokumente/Verein/Sommerfest-Einladung.pdf")).unwrap();
        std::fs::create_dir_all(r.join("Dokumente/Verein/Sommerfest 2027/Fotos")).unwrap();
        std::fs::write(r.join("Dokumente/Verein/Sommerfest 2027/Fotos/sommerfest_1.jpg"), b"x").unwrap();
        std::fs::write(r.join("Bilder/sommerfest-neu.png"), b"x").unwrap();
        let new = idx.patch(&[r.join("Dokumente/Verein"), r.join("gibt/es/nicht")], |_, _| true);
        let found = |i: &Index| {
            let mut v = names(i, &i.search(&Query::parse("sommerfest", p), o));
            v.sort();
            v
        };
        assert_eq!(
            found(&new),
            [
                "IMG_4801 sommerfest.jpg",
                "Plakat Sommerfest.png",
                "Sommerfest 2026",
                "Sommerfest 2027",
                "Sommerfest-Programm.pdf",
                "sommerfest_1.jpg"
            ]
        );
        let h = new.search(&Query::parse("sommerfest_1", p), o).hits[0].id;
        assert_eq!(new.path(h), r.join("Dokumente/Verein/Sommerfest 2027/Fotos/sommerfest_1.jpg"));
        // versteckte bleiben versteckt, Ungemeldetes kommt erst beim nächsten Melden bzw. Einlesen
        assert_eq!(new.search(&Query::parse("sommerfest", p), Options { hidden: true, ..o }).total, 7);
        let new2 = new.patch(&[r.join("Bilder")], |_, _| true);
        assert!(found(&new2).contains(&"sommerfest-neu.png".to_string()));
        // ohne Meldung: gleicher Inhalt
        assert_eq!(idx.patch(&[], |_, _| true).len(), idx.len());
        assert!(idx.patch(&[], |_, _| false).is_empty());
    }

    #[test]
    fn netzlaufwerke() {
        let (_d, idx) = sample();
        let n = tempfile::tempdir().unwrap();
        std::fs::create_dir_all(n.path().join("Verein")).unwrap();
        std::fs::write(n.path().join("Verein/Sommerfest Kasse.ods"), b"x").unwrap();
        let net = build_with(&[n.path().to_path_buf()], true, 2, &AtomicBool::new(false), &|_| {}).unwrap();
        let all = idx.merge(&net);
        assert!(all.has_net() && !idx.has_net());
        let p = Periods::default();
        let o = Options { scope: Scope::Everywhere, hidden: false, limit: 100, periods: p, home: None, threads: 2, net: false };
        let q = Query::parse("kasse", p);
        assert_eq!(all.search(&q, o).total, 0, "ohne „+ Netzlaufwerke“ nicht");
        let r = all.search(&q, Options { net: true, ..o });
        assert_eq!(r.total, 1);
        assert!(all.is_net(r.hits[0].id));
        assert_eq!(all.path(r.hits[0].id), n.path().join("Verein/Sommerfest Kasse.ods"));
        // lokaler Teil wieder heraus, Netz gemeldet nachziehen
        let local = all.patch(&[], |_, net| !net);
        assert_eq!(local.len(), idx.len());
        std::fs::write(n.path().join("Verein/Kasse 2.ods"), b"x").unwrap();
        let all2 = all.patch(&[n.path().join("Verein")], |_, _| true);
        assert_eq!(all2.search(&q, Options { net: true, ..o }).total, 2);
    }

    #[test]
    fn netzorte() {
        assert!(is_server_mount("smb-share:server=nas,share=daten"));
        assert!(is_server_mount("sftp:host=server,user=ich"));
        assert!(is_server_mount("dav:host=127.0.0.1,port=8766,ssl=false"));
        assert!(!is_server_mount("google-drive:host=example.org,user=ich"));
        assert!(!is_server_mount("onedrive:host=example.org,user=ich"));
        assert!(!is_server_mount("mtp:host=Handy"));
        assert!(!is_server_mount("smb-share"));
    }

    #[test]
    fn ueberwachen() {
        let (d, idx) = sample();
        std::fs::create_dir_all(d.path().join("Code/target/debug")).unwrap();
        let idx2 = idx.patch(&[d.path().to_path_buf()], |_, _| true);
        let w = idx2.watch_dirs(d.path(), 100);
        let rel: Vec<String> =
            w.iter().map(|p| p.strip_prefix(d.path()).unwrap().to_string_lossy().into_owned()).collect();
        // flach zuerst, ohne versteckte und Bauordner
        assert_eq!(rel[0], "");
        assert!(rel.contains(&"Bilder/Sommerfest 2026".to_string()));
        assert!(rel.contains(&"Code".to_string()));
        assert!(!rel.iter().any(|r| r.starts_with(".cache") || r.contains("target")));
        assert_eq!(idx2.watch_dirs(d.path(), 3).len(), 3);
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
        let a = idx.search(&q, Options { scope: Scope::Everywhere, hidden: false, limit: 10, periods: p, home: None, threads: 1, net: false });
        let b = back.search(&q, Options { scope: Scope::Everywhere, hidden: false, limit: 10, periods: p, home: None, threads: 1, net: false });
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
        let h = std::env::home_dir().unwrap();
        let t = Instant::now();
        let w = back.watch_dirs(&h, 4000);
        eprintln!("{} Ordner zum Überwachen bestimmt in {} ms", w.len(), t.elapsed().as_millis());
        let t = Instant::now();
        let patched = back.patch(&w[..20.min(w.len())], |_, _| true);
        eprintln!("nachgezogen (20 Ordner) in {} ms, {} Einträge", t.elapsed().as_millis(), patched.len());
        drop(patched);
        std::fs::remove_file(&f).unwrap();
        let p = Periods::now();
        let home = back.find(&std::env::home_dir().unwrap());
        for text in ["readme", "e", "*.jpg", "größer:100M", "geändert:heute", "typ:video"] {
            let r = back.search(&Query::parse(text, p), Options { scope: Scope::Everywhere, hidden: false, limit: 1000, periods: p, home, threads, net: false });
            eprintln!("„{text}“: {} Treffer in {} ms", r.total, r.elapsed.as_millis());
        }
    }
}
