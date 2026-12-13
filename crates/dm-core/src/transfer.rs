//! Kopieren und Verschieben (Schritt 2.2), aufgerufen aus der Warteschlange in `ops.rs`.
//!
//! Ablauf: erst zählen (Einträge, Bytes, voraussichtliche Konflikte), dann arbeiten. Ordner werden angelegt
//! und rekursiv gefüllt, Dateien mit `g_file_copy` (Verknüpfungen als Verknüpfung, Zeiten und Rechte mit).
//! Gibt es einen Ordner im Ziel schon, wird zusammengeführt (wie in jedem Dateimanager); bei Dateien und
//! ungleichen Arten fragt der Auftrag nach (Ersetzen, Beide behalten, Überspringen, auf Wunsch für alle).
//! Verschieben auf demselben Laufwerk ist ein Umbenennen (sofort); über Laufwerksgrenzen hinweg wird kopiert
//! und das Original erst gelöscht, wenn alles darin angekommen ist.

use std::sync::mpsc;
use std::time::{Duration, Instant};

use gio::glib;
use gio::prelude::*;

use crate::ops::{
    Conflict, ConflictAction, Control, CopyItem, JobId, Progress, Report, Resolution, Stat, Undo, Update, delete_tree, file,
    label, unique_name,
};

/// Höchstens so oft eine Fortschrittsmeldung.
const PROGRESS_EVERY: Duration = Duration::from_millis(100);
/// Lokale Dateien in Stücken zwischen diesen Größen (dazwischen Fortschritt, Pause, Abbruch). Die Größe richtet sich nach dem
/// Gerät: auf einem langsamen Stick dauerten 32 MB mehrere Sekunden, so lange stünde die Anzeige still.
const CHUNK: u64 = 32 << 20;
const CHUNK_MIN: u64 = 1 << 20;
const CHUNK_START: u64 = 4 << 20;
/// So lange soll ein Stück etwa dauern.
const CHUNK_TIME: std::ops::Range<Duration> = Duration::from_millis(40)..Duration::from_millis(160);

const ATTRS: &str = "standard::type,standard::size,time::modified";

/// Fehler aus der Standardbibliothek als GIO-Fehler, mit deutscher Meldung des Systems.
pub(crate) fn io_error(e: std::io::Error) -> glib::Error {
    match e.raw_os_error() {
        Some(errno) => {
            // g_strerror liefert die übersetzte Meldung des Systems („Auf dem Gerät ist kein Speicherplatz mehr …“)
            let text = unsafe { std::ffi::CStr::from_ptr(glib::ffi::g_strerror(errno)) }.to_string_lossy().into_owned();
            glib::Error::new(gio::io_error_from_errno(errno), &text)
        }
        None => glib::Error::new(gio::IOErrorEnum::Failed, &e.to_string()),
    }
}

fn cancelled() -> glib::Error {
    glib::Error::new(gio::IOErrorEnum::Cancelled, "abgebrochen")
}

fn stat(f: &gio::File) -> Option<Stat> {
    let info = f.query_info(ATTRS, gio::FileQueryInfoFlags::NOFOLLOW_SYMLINKS, None::<&gio::Cancellable>).ok()?;
    Some(Stat {
        size: info.attribute_uint64("standard::size"),
        mtime: info.modification_date_time().map(|d| d.to_unix()).unwrap_or(0),
        dir: info.file_type() == gio::FileType::Directory,
    })
}

fn same_filesystem(a: &gio::File, b: &gio::File) -> bool {
    let id = |f: &gio::File| {
        f.query_info("id::filesystem", gio::FileQueryInfoFlags::NONE, None::<&gio::Cancellable>)
            .ok()
            .and_then(|i| i.attribute_string("id::filesystem"))
            .map(|s| s.to_string())
    };
    matches!((id(a), id(b)), (Some(x), Some(y)) if x == y)
}

struct Work<'a> {
    id: JobId,
    control: &'a Control,
    updates: &'a async_channel::Sender<Update>,
    p: Progress,
    last: Instant,
    conflicts: usize,
    apply_all: Option<ConflictAction>,
    errors: Vec<String>,
    skipped: usize,
    /// Ohne Fortschritt (den meldet der Aufrufer)
    quiet: bool,
    chunk: u64,
    /// Ordner, in dem der gerade bearbeitete oberste Eintrag liegt, für Meldungen („Belege/Kasse.ods“)
    base: Option<gio::File>,
}

impl Work<'_> {
    fn send(&mut self, force: bool) {
        if !self.quiet && (force || self.last.elapsed() >= PROGRESS_EVERY) {
            self.last = Instant::now();
            let _ = self.updates.send_blocking(Update::Progress(self.p.clone()));
        }
    }

    /// Fehler zu einem Eintrag in einem Unterordner merken, mit dem Weg dorthin.
    fn failed(&mut self, f: &gio::File, e: &glib::Error) {
        let name = self.base.as_ref().and_then(|b| b.relative_path(f)).map(|p| p.display().to_string());
        self.errors.push(format!("{}: {}", name.unwrap_or_else(|| label(f)), e.message()));
    }

    /// Warten, solange pausiert; Abbruch beendet auch die Pause.
    fn checkpoint(&self) -> Result<(), glib::Error> {
        while self.control.paused() && !self.control.cancelled() {
            std::thread::sleep(Duration::from_millis(100));
        }
        if self.control.cancelled() { Err(cancelled()) } else { Ok(()) }
    }

    /// Zählen: Einträge, Bytes und Konflikte (nur dort, wo ein Ordner im Ziel schon existiert, wird tiefer
    /// verglichen; das kostet sonst bei Netzlaufwerken unnötig). Was sich nicht lesen lässt, meldet erst das Kopieren.
    fn scan(&mut self, src: &gio::File, dst: Option<&gio::File>) -> Result<(), glib::Error> {
        self.checkpoint()?;
        let Some(s) = stat(src) else { return Ok(()) };
        let existing = dst.and_then(stat);
        let merge = s.dir && existing.is_some_and(|d| d.dir);
        if existing.is_some() && !merge {
            self.conflicts += 1;
        }
        self.p.items_total += 1;
        if s.dir {
            let flags = gio::FileQueryInfoFlags::NOFOLLOW_SYMLINKS;
            let Ok(children) = src.enumerate_children("standard::name", flags, None::<&gio::Cancellable>) else { return Ok(()) };
            while let Ok(Some(info)) = children.next_file(None::<&gio::Cancellable>) {
                let child_dst = if merge { dst.map(|d| d.child(info.name())) } else { None };
                self.scan(&src.child(info.name()), child_dst.as_ref())?;
            }
        } else {
            self.p.bytes_total += s.size;
        }
        Ok(())
    }

    /// Nachfragen (oder die Antwort „für alle“ nehmen). Wartet, bis die Oberfläche antwortet.
    fn resolve(&mut self, dst: &gio::File, s: Stat, d: Stat) -> Result<ConflictAction, glib::Error> {
        if let Some(a) = self.apply_all {
            return Ok(a);
        }
        let (tx, rx) = mpsc::channel::<Resolution>();
        let conflict = Conflict { name: label(dst), source: s, target: d, count: self.conflicts.max(1) };
        self.send(true);
        let _ = self.updates.send_blocking(Update::Conflict { id: self.id, conflict, reply: tx });
        loop {
            match rx.recv_timeout(Duration::from_millis(200)) {
                Ok(res) => {
                    if res.all {
                        self.apply_all = Some(res.action);
                    }
                    self.conflicts = self.conflicts.saturating_sub(1);
                    return Ok(res.action);
                }
                Err(mpsc::RecvTimeoutError::Timeout) if !self.control.cancelled() => {}
                Err(_) => return Err(cancelled()),
            }
        }
    }

    /// Ziel klären: `Ok(None)` heißt überspringen; sonst Ziel und ob überschrieben werden darf. Bei einem
    /// vorhandenen Ordner und einem Ordner als Quelle wird zusammengeführt (`merge`).
    fn target(&mut self, s: Stat, dst: gio::File) -> Result<Option<Target>, glib::Error> {
        let Some(d) = stat(&dst) else { return Ok(Some(Target { dst, overwrite: false, merge: false })) };
        if s.dir && d.dir {
            return Ok(Some(Target { dst, overwrite: false, merge: true }));
        }
        match self.resolve(&dst, s, d)? {
            ConflictAction::Skip => {
                self.skipped += 1;
                Ok(None)
            }
            ConflictAction::KeepBoth => {
                let parent = dst.parent().expect("Ziel hat einen Ordner");
                let name = unique_name(&parent, &label(&dst));
                Ok(Some(Target { dst: parent.child(name), overwrite: false, merge: false }))
            }
            ConflictAction::Replace => {
                // Ordner wird durch Datei ersetzt oder umgekehrt: das Alte muss erst weg
                if d.dir || s.dir {
                    delete_tree(&dst, self.control)?;
                }
                Ok(Some(Target { dst, overwrite: !d.dir && !s.dir, merge: false }))
            }
        }
    }

    /// Kopiert `src` nach `dst` (Ziel schon geklärt). Gibt zurück, ob alles darin angekommen ist.
    fn copy_tree(&mut self, src: &gio::File, s: Stat, t: &Target) -> Result<bool, glib::Error> {
        self.checkpoint()?;
        self.p.current = label(src);
        if !s.dir {
            self.copy_file(src, &t.dst, t.overwrite)?;
            self.p.items_done += 1;
            self.send(false);
            return Ok(true);
        }
        if !t.merge {
            t.dst.make_directory(None::<&gio::Cancellable>)?;
        }
        self.p.items_done += 1;
        let mut complete = true;
        let children =
            src.enumerate_children("standard::name", gio::FileQueryInfoFlags::NOFOLLOW_SYMLINKS, None::<&gio::Cancellable>)?;
        while let Some(info) = children.next_file(None::<&gio::Cancellable>)? {
            let child = src.child(info.name());
            let Some(cs) = stat(&child) else { continue };
            match self.target(cs, t.dst.child(info.name()))? {
                None => complete = false,
                Some(ct) => match self.copy_tree(&child, cs, &ct) {
                    Ok(c) => complete &= c,
                    Err(e) if e.matches(gio::IOErrorEnum::Cancelled) => return Err(e),
                    Err(e) => {
                        complete = false;
                        self.failed(&child, &e);
                    }
                },
            }
        }
        // Zeiten und Rechte des Ordners zuletzt, sonst ändert das Füllen die Änderungszeit wieder
        let _ = src.copy_attributes(&t.dst, gio::FileCopyFlags::ALL_METADATA, None::<&gio::Cancellable>);
        Ok(complete)
    }

    fn copy_file(&mut self, src: &gio::File, dst: &gio::File, overwrite: bool) -> Result<(), glib::Error> {
        // Lokal und eine gewöhnliche Datei: selbst in Stücken. GIO kopiert lokal per `copy_file_range` in
        // Stücken bis 2 GB und meldet nur dazwischen Fortschritt; Pause und Abbruch greifen dann zu spät.
        if let (Some(sp), Some(dp)) = (src.path(), dst.path())
            && std::fs::symlink_metadata(&sp).is_ok_and(|m| m.file_type().is_file())
        {
            let result = self.local_copy(&sp, &dp, overwrite);
            if result.is_ok() {
                // Zeiten, Rechte und weitere Angaben wie bei g_file_copy
                let _ = src.copy_attributes(dst, gio::FileCopyFlags::ALL_METADATA, None::<&gio::Cancellable>);
            }
            return result;
        }
        let mut flags = gio::FileCopyFlags::NOFOLLOW_SYMLINKS | gio::FileCopyFlags::ALL_METADATA;
        if overwrite {
            flags |= gio::FileCopyFlags::OVERWRITE;
        }
        let cancellable = gio::Cancellable::new();
        let base = self.p.bytes_done;
        let mut last_cur = 0i64;
        let result = {
            let control = self.control;
            let mut progress = |cur: i64, _total: i64| {
                if control.cancelled() {
                    cancellable.cancel();
                }
                // Pause mitten in der Datei: GIO wartet, solange der Rückruf nicht zurückkehrt
                while control.paused() && !control.cancelled() {
                    std::thread::sleep(Duration::from_millis(100));
                }
                if control.cancelled() {
                    cancellable.cancel();
                }
                last_cur = cur;
                self.p.bytes_done = base + cur.max(0) as u64;
                self.send(false);
            };
            src.copy(dst, flags, Some(&cancellable), Some(&mut progress))
        };
        match result {
            Ok(()) => {
                // Bei kleinen Dateien kommt der Rückruf mitunter gar nicht: Größe nachtragen
                if let Some(s) = stat(src) {
                    self.p.bytes_done = base + s.size.max(last_cur.max(0) as u64);
                }
                Ok(())
            }
            Err(e) => {
                // Halb kopiert nicht liegen lassen
                if e.matches(gio::IOErrorEnum::Cancelled) {
                    let _ = dst.delete(None::<&gio::Cancellable>);
                }
                Err(e)
            }
        }
    }

    fn local_copy(&mut self, sp: &std::path::Path, dp: &std::path::Path, overwrite: bool) -> Result<(), glib::Error> {
        use std::io::Read;
        let mut src = std::fs::File::open(sp).map_err(io_error)?;
        // Beim Ersetzen erst in eine Teildatei daneben und am Ende darüber umbenennen: Bricht die Kopie ab,
        // bleibt die alte Datei erhalten; eine Verknüpfung im Ziel wird ersetzt, nicht durchschrieben.
        let part = overwrite.then(|| {
            let mut name = std::ffi::OsString::from(".");
            name.push(dp.file_name().unwrap_or_default());
            name.push(".dm-teil");
            dp.with_file_name(name)
        });
        let write_to = part.as_deref().unwrap_or(dp);
        if let Some(p) = &part {
            // Rest eines früheren Absturzes
            let _ = std::fs::remove_file(p);
        }
        let mut dst = std::fs::OpenOptions::new().write(true).create_new(true).open(write_to).map_err(io_error)?;
        // Ab hier ist die Datei unsere: halb kopiert (Fehler, Abbruch) nicht liegen lassen
        let result = (|| {
            loop {
                self.checkpoint()?;
                // `io::copy` über `Take<File>` nutzt unter Linux `copy_file_range` (Kopie im Kernel)
                let before = Instant::now();
                let n = std::io::copy(&mut (&mut src).take(self.chunk), &mut dst).map_err(io_error)?;
                if n == 0 {
                    return match &part {
                        Some(p) => std::fs::rename(p, dp).map_err(io_error),
                        None => Ok(()),
                    };
                }
                if n == self.chunk {
                    let took = before.elapsed();
                    if took < CHUNK_TIME.start {
                        self.chunk = (self.chunk * 2).min(CHUNK);
                    } else if took > CHUNK_TIME.end {
                        self.chunk = (self.chunk / 2).max(CHUNK_MIN);
                    }
                }
                self.p.bytes_done += n;
                self.send(false);
            }
        })();
        if result.is_err() {
            drop(dst);
            let _ = std::fs::remove_file(write_to);
        }
        result
    }

    /// Verschiebt einen Eintrag. Erst umbenennen (gleiches Laufwerk, sofort), sonst kopieren und das Original
    /// danach löschen, aber nur, wenn alles angekommen ist.
    fn move_tree(&mut self, src: &gio::File, s: Stat, t: &Target) -> Result<bool, glib::Error> {
        self.checkpoint()?;
        self.p.current = label(src);
        if t.merge {
            // Ordner im Ziel vorhanden: Inhalt einzeln hinüber, den leeren Quellordner danach entfernen
            let mut complete = true;
            let children = src.enumerate_children(
                "standard::name",
                gio::FileQueryInfoFlags::NOFOLLOW_SYMLINKS,
                None::<&gio::Cancellable>,
            )?;
            let names: Vec<_> = std::iter::from_fn(|| children.next_file(None::<&gio::Cancellable>).ok().flatten())
                .map(|i| i.name())
                .collect();
            for name in names {
                let child = src.child(&name);
                let Some(cs) = stat(&child) else { continue };
                match self.target(cs, t.dst.child(&name))? {
                    None => complete = false,
                    Some(ct) => match self.move_tree(&child, cs, &ct) {
                        Ok(c) => complete &= c,
                        Err(e) if e.matches(gio::IOErrorEnum::Cancelled) => return Err(e),
                        Err(e) => {
                            complete = false;
                            self.failed(&child, &e);
                        }
                    },
                }
            }
            if complete {
                let _ = src.delete(None::<&gio::Cancellable>);
            }
            self.p.items_done += 1;
            return Ok(complete);
        }
        let mut flags = gio::FileCopyFlags::NOFOLLOW_SYMLINKS
            | gio::FileCopyFlags::NO_FALLBACK_FOR_MOVE
            | gio::FileCopyFlags::ALL_METADATA;
        if t.overwrite {
            flags |= gio::FileCopyFlags::OVERWRITE;
        }
        match src.move_(&t.dst, flags, None::<&gio::Cancellable>, None) {
            Ok(()) => {
                self.p.items_done += 1;
                if !s.dir {
                    self.p.bytes_done += s.size;
                }
                self.send(false);
                Ok(true)
            }
            Err(e)
                if e.matches(gio::IOErrorEnum::WouldRecurse)
                    || e.matches(gio::IOErrorEnum::NotSupported)
                    || e.matches(gio::IOErrorEnum::WouldMerge) =>
            {
                let complete = self.copy_tree(src, s, t)?;
                if complete {
                    delete_tree(src, self.control)?;
                }
                Ok(complete)
            }
            Err(e) => Err(e),
        }
    }
}

struct Target {
    dst: gio::File,
    overwrite: bool,
    merge: bool,
}

/// Kopieren (`moving = false`) oder Verschieben der `sources` in den Ordner `dest`.
pub(crate) fn run(
    id: JobId,
    moving: bool,
    sources: &[String],
    dest: &str,
    control: &Control,
    updates: &async_channel::Sender<Update>,
    r: &mut Report,
) {
    work(id, moving, false, items(sources, dest), control, updates, r);
}

/// Verschieben ohne Fortschrittsmeldungen, als letzter Teil eines anderen Auftrags (Entpacken).
pub(crate) fn move_quiet(
    id: JobId,
    sources: &[String],
    dest: &str,
    control: &Control,
    updates: &async_channel::Sender<Update>,
    r: &mut Report,
) {
    work(id, true, true, items(sources, dest), control, updates, r);
}

/// Kopieren mit eigenem Ziel je Eintrag.
pub(crate) fn run_each(
    id: JobId,
    list: &[CopyItem],
    control: &Control,
    updates: &async_channel::Sender<Update>,
    r: &mut Report,
) {
    let items = list.iter().map(|i| Item { src: file(&i.source), dir: file(&i.dest), replace: i.replace }).collect();
    work(id, false, false, items, control, updates, r);
}

struct Item {
    src: gio::File,
    /// Ordner, in den er soll
    dir: gio::File,
    /// Vorhandene Datei ohne Frage ersetzen
    replace: bool,
}

impl Item {
    fn dst(&self) -> gio::File {
        self.dir.child(self.src.basename().unwrap_or_default())
    }
}

fn items(sources: &[String], dest: &str) -> Vec<Item> {
    sources.iter().map(|u| Item { src: file(u), dir: file(dest), replace: false }).collect()
}

fn work(
    id: JobId,
    moving: bool,
    quiet: bool,
    items: Vec<Item>,
    control: &Control,
    updates: &async_channel::Sender<Update>,
    r: &mut Report,
) {
    let mut w = Work {
        id,
        control,
        updates,
        p: Progress { id, ..Progress::default() },
        last: Instant::now(),
        conflicts: 0,
        apply_all: None,
        errors: Vec::new(),
        skipped: 0,
        quiet,
        chunk: CHUNK_START,
        base: None,
    };

    // Unsinniges gleich abweisen: in sich selbst, oder Verschieben an denselben Ort
    let mut todo = Vec::new();
    for item in items {
        let (src, dir) = (&item.src, &item.dir);
        if dir.equal(src) || dir.has_prefix(src) {
            let verb = if moving { "verschoben" } else { "kopiert" };
            w.errors.push(format!("„{}“ kann nicht in sich selbst {verb} werden.", label(src)));
        } else if moving && src.parent().is_some_and(|p| p.equal(dir)) {
            // liegt schon dort: nichts zu tun
        } else {
            todo.push(item);
        }
    }

    // Zählen. Verschieben auf demselben Laufwerk braucht keinen Rundgang (nur Umbenennen).
    let deep = !moving || todo.first().is_some_and(|i| !same_filesystem(&i.src, &i.dir));
    let scanned = if deep {
        todo.iter().try_for_each(|i| {
            let dst = i.dst();
            w.scan(&i.src, (!i.replace).then_some(&dst))
        })
    } else {
        w.p.items_total = todo.len() as u64;
        w.conflicts = todo
            .iter()
            .filter(|i| i.dst().query_exists(None::<&gio::Cancellable>))
            .count();
        Ok(())
    };
    if let Err(e) = scanned {
        if e.matches(gio::IOErrorEnum::Cancelled) {
            r.cancelled = true;
            return;
        }
        w.errors.push(e.message().to_string());
    }
    w.send(true);

    let mut created = Vec::new();
    let mut pairs = Vec::new();
    for item in todo {
        let mut dst = item.dst();
        let Item { src, dir, replace } = item;
        w.base = src.parent();
        let Some(s) = stat(&src) else {
            w.errors.push(format!("{}: nicht mehr vorhanden", label(&src)));
            continue;
        };
        // Kopie in denselben Ordner: ohne Frage als „Name (2)“
        if !moving && src.equal(&dst) {
            dst = dir.child(unique_name(&dir, &label(&src)));
        }
        // Nur Datei gegen Datei: ein Ordner, der inzwischen dort liegt, verschwindet nicht ohne Frage
        let sure = replace && !s.dir && stat(&dst).is_some_and(|d| !d.dir);
        let target = if sure { Ok(Some(Target { dst, overwrite: true, merge: false })) } else { w.target(s, dst) };
        let outcome = target.and_then(|t| match t {
            None => Ok(None),
            Some(t) => {
                let ok = if moving { w.move_tree(&src, s, &t)? } else { w.copy_tree(&src, s, &t)? };
                Ok(Some((t, ok)))
            }
        });
        match outcome {
            Ok(None) => {}
            Ok(Some((t, complete))) => {
                if moving && complete {
                    crate::trash::forget(&src);
                }
                let uri = t.dst.uri().to_string();
                r.done.push(src.uri().to_string());
                r.results.push(uri.clone());
                // Rückgängig nur für Neues: beim Zusammenführen oder Ersetzen gab es das Ziel schon
                if !t.merge && !t.overwrite && complete {
                    if moving {
                        pairs.push((src.uri().to_string(), uri));
                    } else {
                        created.push(uri);
                    }
                }
            }
            Err(e) if e.matches(gio::IOErrorEnum::Cancelled) => {
                r.cancelled = true;
                break;
            }
            Err(e) => w.errors.push(format!("{}: {}", label(&src), e.message())),
        }
    }
    w.send(true);
    r.errors.append(&mut w.errors);
    r.skipped = w.skipped;
    r.bytes = w.p.bytes_done;
    r.undo = if moving {
        (!pairs.is_empty()).then_some(Undo::Move { pairs })
    } else {
        (!created.is_empty()).then_some(Undo::Copy { uris: created })
    };
}

/// Ergebnis von [`move_exact`] je Eintrag.
pub(crate) struct Landed {
    pub uri: String,
    /// Neu am Ziel (nichts ersetzt oder zusammengeführt, alles angekommen)
    pub fresh: bool,
}

/// Verschieben an genau diese Orte: (Quelle, Ziel), für das Wiederherstellen aus dem Papierkorb. Fragen wie sonst.
/// `None`: übersprungen oder misslungen (steht dann in `r`).
pub(crate) fn move_exact(
    id: JobId,
    pairs: &[(gio::File, gio::File)],
    control: &Control,
    updates: &async_channel::Sender<Update>,
    r: &mut Report,
) -> Vec<Option<Landed>> {
    let mut w = Work {
        id,
        control,
        updates,
        p: Progress { id, items_total: pairs.len() as u64, ..Progress::default() },
        last: Instant::now(),
        conflicts: pairs.iter().filter(|(_, d)| stat(d).is_some_and(|d| !d.dir)).count(),
        apply_all: None,
        errors: Vec::new(),
        skipped: 0,
        quiet: false,
        chunk: CHUNK_START,
        base: None,
    };
    w.send(true);
    let mut out = Vec::new();
    for (src, dst) in pairs {
        let outcome = match stat(src) {
            _ if r.cancelled => Ok(None),
            None => Err(glib::Error::new(gio::IOErrorEnum::NotFound, "nicht mehr vorhanden")),
            Some(s) => w.target(s, dst.clone()).and_then(|t| match t {
                None => Ok(None),
                Some(t) => {
                    let complete = w.move_tree(src, s, &t)?;
                    Ok(Some(Landed { uri: t.dst.uri().to_string(), fresh: complete && !t.merge && !t.overwrite }))
                }
            }),
        };
        out.push(outcome.unwrap_or_else(|e| {
            if e.matches(gio::IOErrorEnum::Cancelled) {
                r.cancelled = true;
            } else {
                w.errors.push(format!("{}: {}", label(dst), e.message()));
            }
            None
        }));
    }
    w.send(true);
    r.errors.append(&mut w.errors);
    r.skipped = w.skipped;
    out
}

/// Rückgängig für Verschieben: jeden Eintrag an seinen alten Ort zurück.
pub(crate) fn move_back(
    id: JobId,
    pairs: &[(String, String)],
    control: &Control,
    updates: &async_channel::Sender<Update>,
    r: &mut Report,
) {
    let mut moved = Vec::new();
    for (old, new) in pairs {
        if r.cancelled {
            break;
        }
        let old_f = file(old);
        let Some(parent) = old_f.parent() else { continue };
        if old_f.query_exists(None::<&gio::Cancellable>) {
            r.errors.push(format!("{}: am alten Ort gibt es schon etwas mit diesem Namen", label(&old_f)));
            continue;
        }
        let mut sub = Report::default();
        run(id, true, std::slice::from_ref(new), &parent.uri(), control, updates, &mut sub);
        // Unter dem alten Namen zurück, falls er beim Verschieben geändert wurde („Beide behalten“)
        if sub.errors.is_empty()
            && let Some(back) = sub.results.first().map(|u| file(u))
            && !back.equal(&old_f)
            && let Err(e) = back.set_display_name(&label(&old_f), None::<&gio::Cancellable>)
        {
            sub.errors.push(e.message().to_string());
        }
        r.cancelled = sub.cancelled;
        if sub.errors.is_empty() && !sub.cancelled {
            r.done.push(new.clone());
            r.results.push(old.clone());
            moved.push((new.clone(), old.clone()));
        }
        r.errors.append(&mut sub.errors);
    }
    if !moved.is_empty() {
        r.undo = Some(Undo::Move { pairs: moved });
    }
}

#[cfg(test)]
mod tests {
    use std::path::Path;

    use super::*;
    use crate::ops::{Job, Queue};

    fn uri(p: &Path) -> String {
        gio::File::for_path(p).uri().to_string()
    }

    /// Auftrag über die Warteschlange; Konflikte beantwortet `answer`.
    fn run_job(job: Job, answer: Option<Resolution>) -> (Report, Vec<Conflict>, Vec<Progress>) {
        let (tx, rx) = async_channel::unbounded();
        let q = Queue::new(tx);
        q.push(job);
        let mut conflicts = Vec::new();
        let mut progress = Vec::new();
        loop {
            match rx.recv_blocking().unwrap() {
                Update::Conflict { conflict, reply, .. } => {
                    conflicts.push(conflict);
                    reply.send(answer.expect("keine Konflikte erwartet")).unwrap();
                }
                Update::Progress(p) => progress.push(p),
                Update::Finished { report, .. } => return (report, conflicts, progress),
                Update::Started { .. } => {}
            }
        }
    }

    fn tree(root: &Path) {
        std::fs::create_dir_all(root.join("ordner/unter")).unwrap();
        std::fs::write(root.join("ordner/a.txt"), "aaaa").unwrap();
        std::fs::write(root.join("ordner/unter/b.bin"), vec![7u8; 100_000]).unwrap();
        std::fs::write(root.join("einzeln.txt"), "123").unwrap();
        std::os::unix::fs::symlink("a.txt", root.join("ordner/link")).unwrap();
    }

    #[test]
    fn kopieren_mit_unterordnern_verknuepfung_und_fortschritt() {
        let src = tempfile::tempdir().unwrap();
        let dst = tempfile::tempdir().unwrap();
        tree(src.path());
        let job = Job::Copy {
            sources: vec![uri(&src.path().join("ordner")), uri(&src.path().join("einzeln.txt"))],
            dest: uri(dst.path()),
        };
        let (r, conflicts, progress) = run_job(job, None);
        assert!(r.errors.is_empty(), "{:?}", r.errors);
        assert!(conflicts.is_empty());
        assert_eq!(std::fs::read(dst.path().join("ordner/unter/b.bin")).unwrap().len(), 100_000);
        assert_eq!(std::fs::read_link(dst.path().join("ordner/link")).unwrap(), Path::new("a.txt"));
        assert!(src.path().join("ordner/a.txt").exists(), "Quelle bleibt");
        let last = progress.last().unwrap();
        // Die Verknüpfung zählt mit der Länge ihres Ziels („a.txt“)
        assert_eq!(last.bytes_total, 100_000 + 4 + 3 + 5, "{last:?}");
        assert_eq!(last.bytes_done, last.bytes_total);
        assert_eq!(r.bytes, last.bytes_total);
        assert!(matches!(r.undo, Some(Undo::Copy { ref uris }) if uris.len() == 2));
    }

    #[test]
    fn konflikt_beide_behalten_und_zusammenfuehren() {
        let src = tempfile::tempdir().unwrap();
        let dst = tempfile::tempdir().unwrap();
        tree(src.path());
        // Im Ziel: Ordner gleichen Namens mit einer gleichnamigen Datei, die neue Datei kommt dazu
        std::fs::create_dir_all(dst.path().join("ordner")).unwrap();
        std::fs::write(dst.path().join("ordner/a.txt"), "alt").unwrap();
        let job = Job::Copy { sources: vec![uri(&src.path().join("ordner"))], dest: uri(dst.path()) };
        let answer = Resolution { action: ConflictAction::KeepBoth, all: false };
        let (r, conflicts, _) = run_job(job, Some(answer));
        assert!(r.errors.is_empty(), "{:?}", r.errors);
        assert_eq!(conflicts.len(), 1);
        assert_eq!(conflicts[0].name, "a.txt");
        assert_eq!(conflicts[0].count, 1);
        assert_eq!(std::fs::read_to_string(dst.path().join("ordner/a.txt")).unwrap(), "alt");
        assert_eq!(std::fs::read_to_string(dst.path().join("ordner/a (2).txt")).unwrap(), "aaaa");
        assert!(dst.path().join("ordner/unter/b.bin").exists());
        // Zusammengeführt: kein Rückgängig für den Ordner (es gab ihn schon)
        assert!(r.undo.is_none());
    }

    #[test]
    fn jeder_eintrag_mit_eigenem_ziel() {
        let dir = tempfile::tempdir().unwrap();
        let (l, r) = (dir.path().join("l"), dir.path().join("r"));
        for side in [&l, &r] {
            std::fs::create_dir_all(side.join("tief/er")).unwrap();
            std::fs::write(side.join("tief/er/geklaert.txt"), side.file_name().unwrap().as_encoded_bytes()).unwrap();
            std::fs::write(side.join("tief/fragen.txt"), side.file_name().unwrap().as_encoded_bytes()).unwrap();
        }
        std::fs::write(l.join("neu.txt"), "neu").unwrap();
        std::fs::write(l.join("art"), "Datei").unwrap();
        std::fs::create_dir_all(r.join("art/inhalt")).unwrap();
        let item = |from: &Path, to: &Path, at: &str, name: &str, replace| CopyItem {
            source: uri(&from.join(at).join(name)),
            dest: uri(&to.join(at)),
            replace,
        };
        let job = Job::CopyEach(vec![
            item(&l, &r, "", "neu.txt", false),
            item(&r, &l, "tief/er", "geklaert.txt", true),
            item(&l, &r, "tief", "fragen.txt", false),
            // Im Ziel liegt ein Ordner: trotz `replace` nicht ohne Frage
            item(&l, &r, "", "art", true),
        ]);
        let (rep, conflicts, _) = run_job(job, Some(Resolution { action: ConflictAction::Skip, all: false }));
        assert!(rep.errors.is_empty(), "{:?}", rep.errors);
        assert_eq!(conflicts.iter().map(|c| c.name.as_str()).collect::<Vec<_>>(), ["fragen.txt", "art"]);
        assert_eq!(std::fs::read_to_string(r.join("neu.txt")).unwrap(), "neu");
        assert_eq!(std::fs::read_to_string(l.join("tief/er/geklaert.txt")).unwrap(), "r", "rechts gilt");
        assert_eq!(std::fs::read_to_string(r.join("tief/fragen.txt")).unwrap(), "r");
        assert!(r.join("art/inhalt").is_dir());
        assert_eq!(rep.skipped, 2);
        assert!(matches!(rep.undo, Some(Undo::Copy { ref uris }) if uris.len() == 1 && uris[0].ends_with("/neu.txt")));
    }

    #[test]
    fn konflikt_ersetzen_und_ueberspringen_fuer_alle() {
        let src = tempfile::tempdir().unwrap();
        let dst = tempfile::tempdir().unwrap();
        for n in ["x.txt", "y.txt"] {
            std::fs::write(src.path().join(n), "neu").unwrap();
            std::fs::write(dst.path().join(n), "alt").unwrap();
        }
        let sources = vec![uri(&src.path().join("x.txt")), uri(&src.path().join("y.txt"))];
        let job = Job::Copy { sources: sources.clone(), dest: uri(dst.path()) };
        let (r, conflicts, _) = run_job(job, Some(Resolution { action: ConflictAction::Skip, all: true }));
        assert_eq!(conflicts.len(), 1, "„für alle“ fragt nur einmal");
        assert_eq!(conflicts[0].count, 2);
        assert_eq!(r.skipped, 2);
        assert_eq!(std::fs::read_to_string(dst.path().join("y.txt")).unwrap(), "alt");

        let job = Job::Copy { sources, dest: uri(dst.path()) };
        let (r, _, _) = run_job(job, Some(Resolution { action: ConflictAction::Replace, all: true }));
        assert!(r.errors.is_empty(), "{:?}", r.errors);
        assert_eq!(std::fs::read_to_string(dst.path().join("x.txt")).unwrap(), "neu");
        assert_eq!(std::fs::read_to_string(dst.path().join("y.txt")).unwrap(), "neu");
        assert!(r.undo.is_none(), "Ersetztes lässt sich nicht zurückholen");
    }

    #[test]
    fn kopie_im_selben_ordner_und_nicht_in_sich_selbst() {
        let dir = tempfile::tempdir().unwrap();
        tree(dir.path());
        let job = Job::Copy { sources: vec![uri(&dir.path().join("einzeln.txt"))], dest: uri(dir.path()) };
        let (r, conflicts, _) = run_job(job, None);
        assert!(conflicts.is_empty() && r.errors.is_empty());
        assert!(dir.path().join("einzeln (2).txt").exists());

        let job = Job::Copy { sources: vec![uri(&dir.path().join("ordner"))], dest: uri(&dir.path().join("ordner/unter")) };
        let (r, _, _) = run_job(job, None);
        assert_eq!(r.errors.len(), 1, "{:?}", r.errors);
        assert!(!dir.path().join("ordner/unter/ordner").exists());
    }

    #[test]
    fn fehler_nennen_den_weg() {
        use std::os::unix::fs::PermissionsExt;
        let src = tempfile::tempdir().unwrap();
        let dst = tempfile::tempdir().unwrap();
        tree(src.path());
        let locked = src.path().join("ordner/zu");
        std::fs::create_dir(&locked).unwrap();
        let file = src.path().join("ordner/unter/b.bin");
        let mode = |p: &Path, m| std::fs::set_permissions(p, std::fs::Permissions::from_mode(m)).unwrap();
        mode(&file, 0o000);
        mode(&locked, 0o000);
        if std::fs::File::open(&file).is_ok() {
            return; // als root gibt es nichts Verbotenes
        }
        let (r, _, p) = run_job(Job::Copy { sources: vec![uri(&src.path().join("ordner"))], dest: uri(dst.path()) }, None);
        mode(&locked, 0o755);
        mode(&dst.path().join("ordner/zu"), 0o755);
        // Jeder Fehler einmal, und das Zählen lief trotz des gesperrten Ordners durch
        let mut names: Vec<_> = r.errors.iter().map(|e| e.split_once(": ").unwrap().0).collect();
        names.sort_unstable();
        assert_eq!(names, ["ordner/unter/b.bin", "ordner/zu"], "{:?}", r.errors);
        let last = p.last().unwrap();
        assert_eq!(last.items_done + 1, last.items_total);
    }

    #[test]
    fn verschieben_und_zurueck() {
        let src = tempfile::tempdir().unwrap();
        let dst = tempfile::tempdir().unwrap();
        tree(src.path());
        let job = Job::Move {
            sources: vec![uri(&src.path().join("ordner")), uri(&src.path().join("einzeln.txt"))],
            dest: uri(dst.path()),
        };
        let (r, _, _) = run_job(job, None);
        assert!(r.errors.is_empty(), "{:?}", r.errors);
        assert!(!src.path().join("ordner").exists() && dst.path().join("ordner/unter/b.bin").exists());
        let (r, _, _) = run_job(Job::Undo(r.undo.unwrap()), None);
        assert!(r.errors.is_empty(), "{:?}", r.errors);
        assert!(src.path().join("ordner/unter/b.bin").exists() && !dst.path().join("ordner").exists());
        assert!(src.path().join("einzeln.txt").exists());
    }

    #[test]
    fn abbrechen_waehrend_pause() {
        let src = tempfile::tempdir().unwrap();
        let dst = tempfile::tempdir().unwrap();
        tree(src.path());
        let (tx, rx) = async_channel::unbounded();
        let q = Queue::new(tx);
        q.pause_all(true);
        let id = q.push(Job::Copy { sources: vec![uri(&src.path().join("ordner"))], dest: uri(dst.path()) });
        std::thread::sleep(Duration::from_millis(300));
        assert!(!dst.path().join("ordner/unter/b.bin").exists(), "pausiert: nichts kopiert");
        q.cancel(id);
        loop {
            if let Update::Finished { report, .. } = rx.recv_blocking().unwrap() {
                assert!(report.cancelled);
                break;
            }
        }
    }

    #[test]
    fn ersetzen_abgebrochen_alte_datei_bleibt() {
        let src = tempfile::tempdir().unwrap();
        let dst = tempfile::tempdir().unwrap();
        std::fs::write(src.path().join("gross.bin"), vec![1u8; 3 * CHUNK as usize]).unwrap();
        std::fs::write(dst.path().join("gross.bin"), "alt").unwrap();
        let (tx, rx) = async_channel::unbounded();
        let q = Queue::new(tx);
        let id = q.push(Job::Copy { sources: vec![uri(&src.path().join("gross.bin"))], dest: uri(dst.path()) });
        loop {
            match rx.recv_blocking().unwrap() {
                Update::Conflict { reply, .. } => {
                    // Anhalten, bevor kopiert wird, dann ersetzen lassen und abbrechen
                    q.pause_all(true);
                    reply.send(Resolution { action: ConflictAction::Replace, all: false }).unwrap();
                    std::thread::sleep(Duration::from_millis(300));
                    assert_eq!(std::fs::read_to_string(dst.path().join("gross.bin")).unwrap(), "alt");
                    q.cancel(id);
                }
                Update::Finished { report, .. } => {
                    assert!(report.cancelled);
                    break;
                }
                _ => {}
            }
        }
        assert_eq!(std::fs::read_to_string(dst.path().join("gross.bin")).unwrap(), "alt");
        let rest: Vec<_> = std::fs::read_dir(dst.path()).unwrap().map(|e| e.unwrap().file_name()).collect();
        assert_eq!(rest.len(), 1, "keine Teildatei übrig: {rest:?}");
    }

    #[test]
    fn grosse_datei_in_stuecken() {
        let src = tempfile::tempdir().unwrap();
        let dst = tempfile::tempdir().unwrap();
        let data: Vec<u8> = (0..(2 * CHUNK + 12345)).map(|i| (i % 251) as u8).collect();
        std::fs::write(src.path().join("g.bin"), &data).unwrap();
        std::fs::write(dst.path().join("g.bin"), "alt").unwrap();
        let job = Job::Copy { sources: vec![uri(&src.path().join("g.bin"))], dest: uri(dst.path()) };
        let (r, _, p) = run_job(job, Some(Resolution { action: ConflictAction::Replace, all: false }));
        assert!(r.errors.is_empty(), "{:?}", r.errors);
        assert_eq!(std::fs::read(dst.path().join("g.bin")).unwrap(), data);
        assert_eq!(p.last().unwrap().bytes_done, data.len() as u64);
        assert_eq!(std::fs::read_dir(dst.path()).unwrap().count(), 1);
    }
}
