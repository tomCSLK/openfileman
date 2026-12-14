//! Ordner lesen im Hintergrund-Thread. Lokale Ordner mit `std::fs` (schnell), alles andere über GIO
//! (smb://, sftp://, …). Ergebnisse kommen in Stapeln: der erste sofort, danach gesammelt höchstens alle
//! [`FLUSH`], vorsortiert. Jedes Einfügen kostet in GTK eine Neusortierung; wenige große Stapel sind billiger.

use std::ffi::OsString;
use std::fs::Metadata;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant, UNIX_EPOCH};

use crate::entry::{Entry, HiddenList, Kind};
use crate::sort::presort;

/// So viele Einträge kommen im ersten Stapel (genug für einen vollen Bildschirm, schnell da).
pub const FIRST: usize = 2000;
/// Danach höchstens so oft ein Stapel.
pub const FLUSH: Duration = Duration::from_millis(300);

const GIO_ATTRS: &str = "standard::name,standard::display-name,standard::target-uri,standard::type,standard::size,standard::is-symlink,\
                         standard::fast-content-type,time::modified,trash::orig-path,trash::deletion-date";

#[derive(Clone, Debug)]
pub enum Source {
    Local(PathBuf),
    /// Alles, was GIO öffnen kann
    Uri(String),
}

#[derive(Debug)]
pub enum Event {
    Batch(Vec<Entry>),
    Done { total: usize, elapsed: Duration },
    Failed(String),
}

/// Abbruch eines Ladevorgangs (z. B. weil der Nutzer schon weiter ist).
#[derive(Clone, Debug, Default)]
pub struct Cancel(Arc<AtomicBool>);

impl Cancel {
    pub fn cancel(&self) {
        self.0.store(true, Ordering::Relaxed);
    }

    pub fn is_cancelled(&self) -> bool {
        self.0.load(Ordering::Relaxed)
    }
}

/// Startet das Lesen in einem eigenen Thread; Ergebnisse kommen über `tx`.
pub fn spawn(source: Source, tx: async_channel::Sender<Event>, cancel: Cancel) {
    let tx2 = tx.clone();
    let started = std::thread::Builder::new().name("ordner-lesen".into()).spawn(move || run(source, &tx, &cancel));
    if let Err(e) = started {
        let _ = tx2.send_blocking(Event::Failed(dm_i18n::tr!("error-read-folder", error = e.to_string())));
    }
}

/// Einen Ordner ganz lesen und erst dann zurückkehren (nur in Hintergrund-Threads).
pub fn read(source: Source, cancel: &Cancel) -> Result<Vec<Entry>, String> {
    let (tx, rx) = async_channel::unbounded();
    run(source, &tx, cancel);
    let mut all = Vec::new();
    while let Ok(event) = rx.try_recv() {
        match event {
            Event::Batch(b) => all.extend(b),
            Event::Done { .. } => return Ok(all),
            Event::Failed(e) => return Err(e),
        }
    }
    Err("abgebrochen".into())
}

fn run(source: Source, tx: &async_channel::Sender<Event>, cancel: &Cancel) {
    let t0 = Instant::now();
    let mut batcher = Batcher::new(tx, cancel);
    let result = match &source {
        Source::Local(p) => read_local(p, &mut batcher),
        Source::Uri(u) => read_gio(u, &mut batcher),
    };
    if cancel.is_cancelled() {
        return;
    }
    batcher.flush();
    let total = batcher.total;
    let _ = tx.send_blocking(match result {
        Ok(()) => Event::Done { total, elapsed: t0.elapsed() },
        Err(e) => Event::Failed(e),
    });
}

struct Batcher<'a> {
    tx: &'a async_channel::Sender<Event>,
    cancel: &'a Cancel,
    pending: Vec<Entry>,
    sent_first: bool,
    last: Instant,
    total: usize,
}

impl<'a> Batcher<'a> {
    fn new(tx: &'a async_channel::Sender<Event>, cancel: &'a Cancel) -> Self {
        Self { tx, cancel, pending: Vec::with_capacity(FIRST), sent_first: false, last: Instant::now(), total: 0 }
    }

    /// `false`: aufhören (abgebrochen oder niemand hört mehr zu).
    fn push(&mut self, e: Entry) -> bool {
        self.pending.push(e);
        self.total += 1;
        let due = if self.sent_first {
            self.pending.len().is_multiple_of(512) && self.last.elapsed() >= FLUSH
        } else {
            self.pending.len() >= FIRST
        };
        if due {
            self.flush();
        }
        !self.cancel.is_cancelled() && !self.tx.is_closed()
    }

    fn flush(&mut self) {
        if self.pending.is_empty() || self.cancel.is_cancelled() {
            return;
        }
        let mut batch = std::mem::take(&mut self.pending);
        presort(&mut batch);
        let _ = self.tx.send_blocking(Event::Batch(batch));
        self.sent_first = true;
        self.last = Instant::now();
    }
}

fn read_local(dir: &Path, out: &mut Batcher) -> Result<(), String> {
    let rd = std::fs::read_dir(dir).map_err(|e| e.to_string())?;
    let hidden = HiddenList::read(dir);
    for de in rd {
        let Ok(de) = de else { continue };
        let symlink = de.file_type().is_ok_and(|t| t.is_symlink());
        // Bei Links zählt das Ziel; fehlt es, bleibt es ein „anderer“ Eintrag.
        let meta = if symlink { std::fs::metadata(de.path()) } else { de.metadata() };
        if !out.push(local_entry(de.file_name(), symlink, meta, &hidden)) {
            break;
        }
    }
    Ok(())
}

fn local_entry(name: OsString, symlink: bool, meta: std::io::Result<Metadata>, hidden: &HiddenList) -> Entry {
    let (kind, size, mtime) = match &meta {
        Ok(m) => (
            if m.is_dir() {
                Kind::Dir
            } else if m.is_file() {
                Kind::File
            } else {
                Kind::Other
            },
            m.len(),
            m.modified().ok().and_then(|t| t.duration_since(UNIX_EPOCH).ok()).map_or(0, |d| d.as_secs() as i64),
        ),
        Err(_) => (Kind::Other, 0, 0),
    };
    let listed = hidden.contains(&name);
    Entry::new(name, kind, symlink, size, mtime, listed, None)
}

/// Eintrag aus einer GIO-Dateiinfo (mit den Attributen aus [`GIO_ATTRS`]).
fn gio_entry(info: &gio::FileInfo) -> Entry {
    let kind = match info.file_type() {
        gio::FileType::Directory | gio::FileType::Mountable => Kind::Dir,
        gio::FileType::Regular => Kind::File,
        _ => Kind::Other,
    };
    let mtime = info.modification_date_time().map_or(0, |t| t.to_unix());
    let ct = info.attribute_string("standard::fast-content-type").map(|s| s.to_string());
    let e = Entry::new(
        info.name().into_os_string(),
        kind,
        info.has_attribute("standard::is-symlink") && info.is_symlink(),
        info.attribute_uint64("standard::size"),
        mtime,
        false,
        ct,
    );
    let display = info.display_name().to_string();
    let e = if display.is_empty() || display == e.display { e } else { e.with_display(display) };
    let mut e = e.with_target(info.attribute_string("standard::target-uri").map(|s| s.to_string()));
    e.trashed = crate::trash::trashed(info).map(Box::new);
    e
}

/// Einzelne Einträge eines Ordners neu lesen (Live-Aktualisierung). `None`: gibt es nicht (mehr).
pub fn stat(source: &Source, names: Vec<OsString>) -> Vec<(OsString, Option<Entry>)> {
    match source {
        Source::Local(dir) => {
            let hidden = HiddenList::read(dir);
            names
                .into_iter()
                .map(|name| {
                    let path = dir.join(&name);
                    let e = std::fs::symlink_metadata(&path).ok().map(|lm| {
                        let symlink = lm.file_type().is_symlink();
                        let meta = if symlink { std::fs::metadata(&path) } else { Ok(lm) };
                        local_entry(name.clone(), symlink, meta, &hidden)
                    });
                    (name, e)
                })
                .collect()
        }
        Source::Uri(uri) => {
            use gio::prelude::*;
            let parent = gio::File::for_uri(uri);
            names
                .into_iter()
                .map(|name| {
                    let info = parent
                        .child(&name)
                        .query_info(GIO_ATTRS, gio::FileQueryInfoFlags::NONE, None::<&gio::Cancellable>);
                    (name, info.ok().map(|i| gio_entry(&i)))
                })
                .collect()
        }
    }
}

/// [`stat`] in einem eigenen Thread; das Ergebnis kommt über `tx`. Startet der Thread nicht, wird `tx`
/// fallen gelassen und der Empfänger sieht einen geschlossenen Kanal.
pub fn spawn_stat(source: Source, names: Vec<OsString>, tx: async_channel::Sender<Vec<(OsString, Option<Entry>)>>) {
    let _ = std::thread::Builder::new().name("eintraege-lesen".into()).spawn(move || {
        let _ = tx.send_blocking(stat(&source, names));
    });
}

fn read_gio(uri: &str, out: &mut Batcher) -> Result<(), String> {
    use gio::prelude::*;
    let file = gio::File::for_uri(uri);
    let cancellable = gio::Cancellable::new();
    let en = file
        .enumerate_children(GIO_ATTRS, gio::FileQueryInfoFlags::NONE, Some(&cancellable))
        .map_err(|e| e.message().to_string())?;
    while let Some(info) = en.next_file(Some(&cancellable)).map_err(|e| e.message().to_string())? {
        let e = gio_entry(&info);
        if !out.push(e) {
            cancellable.cancel();
            break;
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn einzelne_eintraege_neu_lesen() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("da.txt"), b"12345").unwrap();
        std::fs::create_dir(dir.path().join("Ordner")).unwrap();
        std::fs::write(dir.path().join(".hidden"), "da.txt\n").unwrap();
        let src = Source::Local(dir.path().to_path_buf());
        let out = stat(&src, vec!["da.txt".into(), "Ordner".into(), "weg.txt".into()]);
        let e = out[0].1.as_ref().expect("da.txt");
        assert_eq!(e.size, 5);
        assert!(e.hidden, ".hidden gilt auch beim Nachlesen");
        assert!(out[1].1.as_ref().expect("Ordner").is_dir());
        assert!(out[2].1.is_none());
        assert_eq!(out[2].0, "weg.txt");
    }

    fn collect(source: Source) -> (Vec<Entry>, Option<String>) {
        let (tx, rx) = async_channel::unbounded();
        spawn(source, tx, Cancel::default());
        let mut all = Vec::new();
        loop {
            match rx.recv_blocking().expect("Ende fehlt") {
                Event::Batch(b) => all.extend(b),
                Event::Done { total, .. } => {
                    assert_eq!(total, all.len());
                    return (all, None);
                }
                Event::Failed(e) => return (all, Some(e)),
            }
        }
    }

    #[test]
    fn lokal_mit_link_und_hidden() {
        let dir = tempfile::tempdir().unwrap();
        let p = dir.path();
        std::fs::create_dir(p.join("unter")).unwrap();
        std::fs::write(p.join("a.txt"), "hallo").unwrap();
        std::fs::write(p.join(".hidden"), "a.txt\n").unwrap();
        std::os::unix::fs::symlink(p.join("unter"), p.join("link")).unwrap();
        std::os::unix::fs::symlink(p.join("fehlt"), p.join("kaputt")).unwrap();
        let (all, err) = collect(Source::Local(p.to_path_buf()));
        assert!(err.is_none());
        let get = |n: &str| all.iter().find(|e| e.display == n).unwrap();
        assert_eq!(all.len(), 5);
        assert!(get("unter").is_dir());
        assert!(get("link").is_dir() && get("link").symlink);
        assert_eq!(get("kaputt").kind, Kind::Other);
        assert!(get("a.txt").hidden && get("a.txt").size == 5);
        assert!(get(".hidden").hidden);
    }

    #[test]
    fn viele_eintraege_in_stapeln() {
        let dir = tempfile::tempdir().unwrap();
        for i in 0..5000 {
            std::fs::write(dir.path().join(format!("f{i}")), "").unwrap();
        }
        let (all, err) = collect(Source::Local(dir.path().to_path_buf()));
        assert!(err.is_none());
        assert_eq!(all.len(), 5000);
    }

    #[test]
    fn gio_liest_lokale_uri() {
        let dir = tempfile::tempdir().unwrap();
        // Mit Inhalt: leere Dateien meldet GIO als application/x-zerosize
        std::fs::write(dir.path().join("x.png"), "xyz").unwrap();
        let uri = format!("file://{}", dir.path().display());
        let (all, err) = collect(Source::Uri(uri));
        assert!(err.is_none(), "{err:?}");
        assert_eq!(all.len(), 1);
        assert_eq!(all[0].content_type, "image/png");
    }

    #[test]
    fn fehlender_ordner_meldet_fehler() {
        let (_, err) = collect(Source::Local("/gibt/es/nicht".into()));
        assert!(err.is_some());
    }
}
