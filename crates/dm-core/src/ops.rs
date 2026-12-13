//! Dateioperationen (Phase 2): eine Warteschlange, die Aufträge nacheinander in einem eigenen Thread ausführt,
//! damit die Oberfläche nie wartet. Alles über GIO, damit dieselben Wege später für SMB und SFTP gelten.
//! Dateien werden als URI übergeben (`gio::File` ist an keinen Thread gebunden, aber URIs sind schlicht).
//!
//! Schritt 2.1: Papierkorb, endgültig löschen, umbenennen, Ordner und leere Datei anlegen, Rückgängig.
//! Schritt 2.2: Kopieren und Verschieben (`transfer.rs`) mit Fortschritt in Bytes, Pause, Abbruch und
//! Konfliktfrage.

use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, mpsc};

use gio::glib;
use gio::prelude::*;

pub type JobId = u64;

/// Ein Auftrag. Alle Orte als URI.
#[derive(Clone, Debug)]
pub enum Job {
    Trash(Vec<String>),
    Delete(Vec<String>),
    Rename { uri: String, name: String },
    /// Mehrere umbenennen: (URI, neuer Name)
    RenameMany(Vec<(String, String)>),
    CreateFolder { parent: String, name: String },
    CreateFile { parent: String, name: String },
    /// Neue Datei als Kopie einer Vorlage (URI)
    FromTemplate { template: String, parent: String, name: String },
    /// Verknüpfungen auf die Quellen im Ordner `dest` anlegen (nur lokal)
    Link { sources: Vec<String>, dest: String },
    /// In den Ordner `dest` kopieren
    Copy { sources: Vec<String>, dest: String },
    /// Wie `Copy`, mit eigenem Ziel je Eintrag (Ordnervergleich mit Unterordnern)
    CopyEach(Vec<CopyItem>),
    /// In den Ordner `dest` verschieben
    Move { sources: Vec<String>, dest: String },
    /// Quellen in die neue Archivdatei `dest` (URI) packen
    Compress { sources: Vec<String>, dest: String, format: crate::archive::ArchiveFormat },
    /// Archive in den Ordner `dest` entpacken
    Extract { archives: Vec<String>, dest: String, password: Option<String> },
    /// Aus dem Papierkorb (`trash:///…`) an den ursprünglichen Ort zurück
    Restore(Vec<String>),
    EmptyTrash,
    Undo(Undo),
}

/// Ein Eintrag für [`Job::CopyEach`].
#[derive(Clone, Debug, PartialEq)]
pub struct CopyItem {
    pub source: String,
    /// Ordner, in den er soll
    pub dest: String,
    /// Eine Datei gleichen Namens dort ohne Frage ersetzen (schon gefragt)
    pub replace: bool,
}

/// Was nötig ist, um einen Auftrag zurückzunehmen.
#[derive(Clone, Debug, PartialEq)]
pub enum Undo {
    /// Aus dem Papierkorb an den alten Ort zurück. `since`: Unix-Sekunden kurz vor dem Löschen, damit nur die
    /// eigenen Einträge gefunden werden (der Papierkorb kann ältere mit gleichem Pfad enthalten).
    Trash { uris: Vec<String>, since: i64 },
    /// `uri` ist der neue Ort, `name` der alte Name.
    Rename { uri: String, name: String },
    /// Wie `Rename`, für mehrere: (neuer Ort, alter Name)
    RenameMany(Vec<(String, String)>),
    /// Angelegtes wieder entfernen (in den Papierkorb, nicht endgültig).
    Create { uri: String },
    /// Kopien wieder entfernen (in den Papierkorb). Ersetzte Dateien im Ziel kommen nicht zurück.
    Copy { uris: Vec<String> },
    /// Verschobenes zurück: (alter Ort, neuer Ort)
    Move { pairs: Vec<(String, String)> },
    /// Wiederhergestelltes zurück in den Papierkorb; `dirs`: dafür eigens angelegte Ordner
    Restore { uris: Vec<String>, dirs: Vec<String> },
    /// Angelegte Verknüpfungen wieder entfernen (nicht ihr Ziel)
    Link { uris: Vec<String> },
    /// Entfernte Verknüpfungen neu anlegen: (Ort, Ziel)
    Relink { links: Vec<(String, std::path::PathBuf)> },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum JobKind {
    Trash,
    Delete,
    Rename,
    RenameMany,
    CreateFolder,
    CreateFile,
    Link,
    Copy,
    Move,
    Compress,
    Extract,
    Restore,
    EmptyTrash,
    Undo,
}

impl Job {
    pub fn kind(&self) -> JobKind {
        match self {
            Job::Trash(_) => JobKind::Trash,
            Job::Delete(_) => JobKind::Delete,
            Job::Rename { .. } => JobKind::Rename,
            Job::RenameMany(_) => JobKind::RenameMany,
            Job::CreateFolder { .. } => JobKind::CreateFolder,
            Job::CreateFile { .. } | Job::FromTemplate { .. } => JobKind::CreateFile,
            Job::Link { .. } => JobKind::Link,
            Job::Copy { .. } | Job::CopyEach(_) => JobKind::Copy,
            Job::Move { .. } => JobKind::Move,
            Job::Compress { .. } => JobKind::Compress,
            Job::Extract { .. } => JobKind::Extract,
            Job::Restore(_) => JobKind::Restore,
            Job::EmptyTrash => JobKind::EmptyTrash,
            Job::Undo(_) => JobKind::Undo,
        }
    }
}

/// Ergebnis eines Auftrags.
#[derive(Clone, Debug, Default)]
pub struct Report {
    pub id: JobId,
    /// Erledigte Einträge (oberste Ebene)
    pub done: Vec<String>,
    /// Neu entstandene Orte (angelegt, umbenannt, zurückgeholt), zum Markieren
    pub results: Vec<String>,
    /// „Name: Meldung“
    pub errors: Vec<String>,
    /// Hier gibt es keinen Papierkorb (manche Netzlaufwerke, Wechseldatenträger ohne Rechte)
    pub not_trashable: Vec<String>,
    /// Wie es zurückzunehmen ist; bei `Job::Undo` das Gegenstück, also das Wiederholen
    pub undo: Option<Undo>,
    pub cancelled: bool,
    /// Nicht entpackt, weil das Kennwort fehlt oder nicht passt
    pub locked: Vec<String>,
    /// Übersprungen (Konflikt „Überspringen“)
    pub skipped: usize,
    /// Kopierte bzw. verschobene Bytes
    pub bytes: u64,
}

#[derive(Debug)]
pub enum Update {
    Started { id: JobId, kind: JobKind },
    /// Fortschritt. `bytes_total` ist 0, wenn nur Einträge gezählt werden (Papierkorb, Verschieben auf
    /// demselben Laufwerk).
    Progress(Progress),
    /// Im Ziel gibt es den Namen schon; der Auftrag wartet auf die Antwort über `reply`.
    Conflict { id: JobId, conflict: Conflict, reply: mpsc::Sender<Resolution> },
    Finished { kind: JobKind, report: Report },
}

#[derive(Clone, Debug, Default)]
pub struct Progress {
    pub id: JobId,
    pub items_done: u64,
    pub items_total: u64,
    pub bytes_done: u64,
    pub bytes_total: u64,
    /// Name des Eintrags, an dem gerade gearbeitet wird
    pub current: String,
}

#[derive(Clone, Debug)]
pub struct Conflict {
    pub name: String,
    pub source: Stat,
    pub target: Stat,
    /// Geschätzte Zahl der Konflikte in diesem Auftrag (für „Für alle N Konflikte“)
    pub count: usize,
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Stat {
    pub size: u64,
    /// Unix-Sekunden
    pub mtime: i64,
    pub dir: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ConflictAction {
    Replace,
    KeepBoth,
    Skip,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Resolution {
    pub action: ConflictAction,
    /// Für alle weiteren Konflikte dieses Auftrags
    pub all: bool,
}

/// Abbruch und Pause eines Auftrags; `all_paused` gilt für die ganze Warteschlange („Alle pausieren“).
#[derive(Clone, Debug, Default)]
pub(crate) struct Control {
    pub(crate) cancel: Arc<AtomicBool>,
    pub(crate) pause: Arc<AtomicBool>,
    pub(crate) all_paused: Arc<AtomicBool>,
}

impl Control {
    pub(crate) fn cancelled(&self) -> bool {
        self.cancel.load(Ordering::Relaxed)
    }

    pub(crate) fn paused(&self) -> bool {
        self.pause.load(Ordering::Relaxed) || self.all_paused.load(Ordering::Relaxed)
    }
}

/// Die Warteschlange. Ein Auftrag nach dem anderen (wie im Entwurf: „wartet, startet nach der Übertragung
/// darüber“). Rückmeldungen über `updates`.
pub struct Queue {
    tx: mpsc::Sender<(JobId, Job, Control)>,
    next: AtomicU64,
    controls: Arc<Mutex<HashMap<JobId, Control>>>,
    all_paused: Arc<AtomicBool>,
}

impl Queue {
    pub fn new(updates: async_channel::Sender<Update>) -> Self {
        let (tx, rx) = mpsc::channel::<(JobId, Job, Control)>();
        let controls: Arc<Mutex<HashMap<JobId, Control>>> = Arc::default();
        let c2 = controls.clone();
        std::thread::Builder::new()
            .name("dateiauftraege".into())
            .spawn(move || {
                for (id, job, control) in rx {
                    let kind = job.kind();
                    let _ = updates.send_blocking(Update::Started { id, kind });
                    let mut report = run(id, job, &control, &updates);
                    report.id = id;
                    c2.lock().expect("Sperre").remove(&id);
                    let _ = updates.send_blocking(Update::Finished { kind, report });
                }
            })
            .expect("Thread für Dateiaufträge");
        Self { tx, next: AtomicU64::new(1), controls, all_paused: Arc::default() }
    }

    pub fn push(&self, job: Job) -> JobId {
        let id = self.next.fetch_add(1, Ordering::Relaxed);
        let control = Control { all_paused: self.all_paused.clone(), ..Control::default() };
        self.controls.lock().expect("Sperre").insert(id, control.clone());
        let _ = self.tx.send((id, job, control));
        id
    }

    /// Abbrechen; ein wartender Auftrag beginnt dann gar nicht erst, ein laufender hört sofort auf (eine
    /// halb kopierte Datei wird entfernt, Fertiges bleibt).
    pub fn cancel(&self, id: JobId) {
        if let Some(c) = self.controls.lock().expect("Sperre").get(&id) {
            c.cancel.store(true, Ordering::Relaxed);
        }
    }

    pub fn pause(&self, id: JobId, on: bool) {
        if let Some(c) = self.controls.lock().expect("Sperre").get(&id) {
            c.pause.store(on, Ordering::Relaxed);
        }
    }

    pub fn pause_all(&self, on: bool) {
        self.all_paused.store(on, Ordering::Relaxed);
    }

    pub fn all_paused(&self) -> bool {
        self.all_paused.load(Ordering::Relaxed)
    }

    /// Ist noch ein Auftrag offen (laufend oder wartend)?
    pub fn busy(&self) -> bool {
        !self.controls.lock().expect("Sperre").is_empty()
    }

    /// Beim Beenden: alles abbrechen und höchstens `wait` darauf warten, dass halb Kopiertes entfernt ist.
    pub fn cancel_all(&self, wait: std::time::Duration) {
        for c in self.controls.lock().expect("Sperre").values() {
            c.cancel.store(true, Ordering::Relaxed);
        }
        let until = std::time::Instant::now() + wait;
        while self.busy() && std::time::Instant::now() < until {
            std::thread::sleep(std::time::Duration::from_millis(20));
        }
    }
}

/// Einen Auftrag sofort im aufrufenden Thread ausführen (Tests, Kommandozeile).
pub fn run_now(job: Job) -> Report {
    let (tx, _rx) = async_channel::unbounded();
    run(0, job, &Control::default(), &tx)
}

fn run(id: JobId, job: Job, control: &Control, updates: &async_channel::Sender<Update>) -> Report {
    let mut r = Report { id, ..Report::default() };
    // Vor dem Start abgebrochen (wartete noch in der Schlange)
    if control.cancelled() {
        r.cancelled = true;
        return r;
    }
    match job {
        Job::Trash(uris) => trash(id, &uris, control, updates, &mut r),
        Job::Delete(uris) => delete(id, &uris, control, updates, &mut r),
        Job::Rename { uri, name } => rename(&uri, &name, &mut r),
        Job::RenameMany(pairs) => crate::rename::run(id, &pairs, updates, &mut r),
        Job::CreateFolder { parent, name } => create(&parent, &name, true, &mut r),
        Job::CreateFile { parent, name } => create(&parent, &name, false, &mut r),
        Job::FromTemplate { template, parent, name } => from_template(&template, &parent, &name, &mut r),
        Job::Link { sources, dest } => link(&sources, &dest, &mut r),
        Job::Copy { sources, dest } => crate::transfer::run(id, false, &sources, &dest, control, updates, &mut r),
        Job::CopyEach(items) => crate::transfer::run_each(id, &items, control, updates, &mut r),
        Job::Move { sources, dest } => crate::transfer::run(id, true, &sources, &dest, control, updates, &mut r),
        Job::Compress { sources, dest, format } => {
            crate::archive::run(id, &sources, &dest, format, control, updates, &mut r)
        }
        Job::Extract { archives, dest, password } => {
            crate::unpack::run(id, &archives, &dest, password.as_deref(), control, updates, &mut r)
        }
        Job::Restore(uris) => crate::trash::restore(id, &uris, control, updates, &mut r),
        Job::EmptyTrash => crate::trash::empty(id, control, updates, &mut r),
        Job::Undo(u) => undo(id, u, control, updates, &mut r),
    }
    r
}

pub(crate) fn file(uri: &str) -> gio::File {
    gio::File::for_uri(uri)
}

pub(crate) fn label(f: &gio::File) -> String {
    f.basename().map(|b| b.to_string_lossy().into_owned()).unwrap_or_else(|| f.uri().to_string())
}

fn now_unix() -> i64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs() as i64).unwrap_or(0)
}

fn trash(id: JobId, uris: &[String], control: &Control, updates: &async_channel::Sender<Update>, r: &mut Report) {
    // Eine Sekunde Spielraum: das Löschdatum im Papierkorb hat nur Sekunden
    let since = now_unix() - 1;
    let total = uris.len() as u64;
    for (i, uri) in uris.iter().enumerate() {
        if control.cancel.load(Ordering::Relaxed) {
            r.cancelled = true;
            break;
        }
        let f = file(uri);
        let _ = updates.send_blocking(Update::Progress(Progress {
            id,
            items_done: i as u64,
            items_total: total,
            current: label(&f),
            ..Progress::default()
        }));
        match f.trash(None::<&gio::Cancellable>) {
            Ok(()) => r.done.push(uri.clone()),
            Err(e) if e.matches(gio::IOErrorEnum::NotSupported) => r.not_trashable.push(uri.clone()),
            Err(e) => r.errors.push(format!("{}: {}", label(&f), e.message())),
        }
    }
    if !r.done.is_empty() {
        r.undo = Some(Undo::Trash { uris: r.done.clone(), since });
    }
}

fn delete(id: JobId, uris: &[String], control: &Control, updates: &async_channel::Sender<Update>, r: &mut Report) {
    let total = uris.len() as u64;
    for (i, uri) in uris.iter().enumerate() {
        let f = file(uri);
        let _ = updates.send_blocking(Update::Progress(Progress {
            id,
            items_done: i as u64,
            items_total: total,
            current: label(&f),
            ..Progress::default()
        }));
        match delete_tree(&f, control) {
            Ok(()) => {
                crate::trash::forget(&f);
                r.done.push(uri.clone());
            }
            Err(e) if e.matches(gio::IOErrorEnum::Cancelled) => {
                r.cancelled = true;
                break;
            }
            Err(e) => r.errors.push(format!("{}: {}", label(&f), e.message())),
        }
    }
}

/// Ordner samt Inhalt löschen; Verknüpfungen werden nicht verfolgt (nur die Verknüpfung selbst geht).
pub(crate) fn delete_tree(f: &gio::File, control: &Control) -> Result<(), glib::Error> {
    if control.cancel.load(Ordering::Relaxed) {
        return Err(glib::Error::new(gio::IOErrorEnum::Cancelled, "abgebrochen"));
    }
    // Im Papierkorb löscht gvfs einen Eintrag samt Inhalt auf einmal; einzeln geht es dort nicht
    if f.has_uri_scheme("trash") {
        return f.delete(None::<&gio::Cancellable>);
    }
    let kind = f.query_file_type(gio::FileQueryInfoFlags::NOFOLLOW_SYMLINKS, None::<&gio::Cancellable>);
    if kind == gio::FileType::Directory {
        let children = f.enumerate_children(
            "standard::name",
            gio::FileQueryInfoFlags::NOFOLLOW_SYMLINKS,
            None::<&gio::Cancellable>,
        )?;
        while let Some(info) = children.next_file(None::<&gio::Cancellable>)? {
            delete_tree(&f.child(info.name()), control)?;
        }
    }
    f.delete(None::<&gio::Cancellable>)
}

/// Ungültige Namen gleich hier abfangen, mit verständlicher Meldung.
pub fn check_name(name: &str) -> Result<(), &'static str> {
    if name.trim().is_empty() {
        return Err("Der Name darf nicht leer sein.");
    }
    if name.contains('/') {
        return Err("Der Name darf keinen Schrägstrich „/“ enthalten.");
    }
    if name == "." || name == ".." {
        return Err("„.“ und „..“ sind als Name nicht erlaubt.");
    }
    if name.len() > 255 {
        return Err("Der Name ist zu lang.");
    }
    Ok(())
}

fn rename(uri: &str, name: &str, r: &mut Report) {
    let f = file(uri);
    let old = label(&f);
    if let Err(m) = check_name(name) {
        r.errors.push(format!("{old}: {m}"));
        return;
    }
    if old == name {
        return;
    }
    // Lokal benennt GIO per rename(2) um und würde eine vorhandene Datei ersetzen: daher selbst prüfen
    if let Some(parent) = f.parent()
        && parent.child(name).query_exists(None::<&gio::Cancellable>)
    {
        r.errors.push(format!("„{name}“ gibt es hier schon."));
        return;
    }
    match f.set_display_name(name, None::<&gio::Cancellable>) {
        Ok(new) => {
            r.done.push(uri.to_string());
            r.results.push(new.uri().to_string());
            r.undo = Some(Undo::Rename { uri: new.uri().to_string(), name: old });
        }
        Err(e) => r.errors.push(format!("{old}: {}", e.message())),
    }
}

fn create(parent: &str, name: &str, folder: bool, r: &mut Report) {
    if let Err(m) = check_name(name) {
        r.errors.push(m.to_string());
        return;
    }
    let f = file(parent).child(name);
    let result = if folder {
        f.make_directory(None::<&gio::Cancellable>)
    } else {
        f.create(gio::FileCreateFlags::NONE, None::<&gio::Cancellable>)
            .and_then(|s| s.close(None::<&gio::Cancellable>))
    };
    match result {
        Ok(()) => {
            let uri = f.uri().to_string();
            r.done.push(uri.clone());
            r.results.push(uri.clone());
            r.undo = Some(Undo::Create { uri });
        }
        Err(e) if e.matches(gio::IOErrorEnum::Exists) => r.errors.push(format!("„{name}“ gibt es hier schon.")),
        Err(e) => r.errors.push(format!("{name}: {}", e.message())),
    }
}

/// Neue Datei aus einer Vorlage. Eine Verknüpfung im Ordner „Vorlagen“ liefert den Inhalt ihres Ziels.
fn from_template(template: &str, parent: &str, name: &str, r: &mut Report) {
    if let Err(m) = check_name(name) {
        r.errors.push(m.to_string());
        return;
    }
    let f = file(parent).child(name);
    match file(template).copy(&f, gio::FileCopyFlags::NONE, None::<&gio::Cancellable>, None) {
        Ok(()) => {
            // Neu ist die Datei jetzt, nicht so alt wie die Vorlage
            let _ = f.set_attribute_uint64(
                "time::modified",
                now_unix().max(0) as u64,
                gio::FileQueryInfoFlags::NONE,
                None::<&gio::Cancellable>,
            );
            let uri = f.uri().to_string();
            r.done.push(uri.clone());
            r.results.push(uri.clone());
            r.undo = Some(Undo::Create { uri });
        }
        Err(e) if e.matches(gio::IOErrorEnum::Exists) => r.errors.push(format!("„{name}“ gibt es hier schon.")),
        Err(e) if e.matches(gio::IOErrorEnum::NotFound) => {
            r.errors.push(format!("{name}: die Vorlage „{}“ oder der Ordner ist nicht mehr da", label(&file(template))));
        }
        Err(e) => r.errors.push(format!("{name}: {}", e.message())),
    }
}

/// Verknüpfungen anlegen, mit vollem Pfad als Ziel (wie Nautilus). Im selben Ordner heißen sie
/// „Verknüpfung mit NAME“, anderswo wie das Ziel; ist der Name vergeben, mit „(2)“.
fn link(sources: &[String], dest: &str, r: &mut Report) {
    let dir = file(dest);
    for uri in sources {
        let src = file(uri);
        let name = label(&src);
        let (Some(target), true, true) = (src.path(), src.is_native(), dir.is_native()) else {
            r.errors.push(format!("{name}: Verknüpfungen gehen nur auf lokalen Laufwerken"));
            continue;
        };
        let same = src.parent().is_some_and(|p| p.equal(&dir));
        let wanted = if same { format!("Verknüpfung mit {name}") } else { name.clone() };
        let l = dir.child(unique_name(&dir, &wanted));
        match l.make_symbolic_link(&target, None::<&gio::Cancellable>) {
            Ok(()) => {
                r.done.push(uri.clone());
                r.results.push(l.uri().to_string());
            }
            Err(e) if e.matches(gio::IOErrorEnum::NotSupported) => {
                r.errors.push(format!("{name}: dieses Laufwerk kennt keine Verknüpfungen"));
            }
            Err(e) => r.errors.push(format!("{name}: {}", e.message())),
        }
    }
    if !r.results.is_empty() {
        r.undo = Some(Undo::Link { uris: r.results.clone() });
    }
}

/// Angelegte Verknüpfungen entfernen. Liegt dort inzwischen etwas anderes, bleibt es.
fn unlink(uris: &[String], r: &mut Report) {
    let mut links = Vec::new();
    for uri in uris {
        let f = file(uri);
        let result = f
            .path()
            .ok_or_else(|| "nicht lokal".to_string())
            .and_then(|p| std::fs::read_link(&p).map(|t| (p, t)).map_err(|_| "ist keine Verknüpfung mehr".to_string()))
            .and_then(|(p, t)| {
                std::fs::remove_file(p).map(|()| t).map_err(|e| crate::transfer::io_error(e).message().to_string())
            });
        match result {
            Ok(target) => {
                r.done.push(uri.clone());
                links.push((uri.clone(), target));
            }
            Err(e) => r.errors.push(format!("{}: {e}", label(&f))),
        }
    }
    if !links.is_empty() {
        r.undo = Some(Undo::Relink { links });
    }
}

fn relink(links: &[(String, std::path::PathBuf)], r: &mut Report) {
    for (uri, target) in links {
        let f = file(uri);
        match f.make_symbolic_link(target, None::<&gio::Cancellable>) {
            Ok(()) => {
                r.done.push(uri.clone());
                r.results.push(uri.clone());
            }
            Err(e) => r.errors.push(format!("{}: {}", label(&f), e.message())),
        }
    }
    if !r.done.is_empty() {
        r.undo = Some(Undo::Link { uris: r.done.clone() });
    }
}

/// In den Papierkorb als Teil von Rückgängig; zurück geht es über `Undo::Trash`.
pub(crate) fn trash_back(uris: &[String], r: &mut Report) {
    let since = now_unix() - 1;
    for uri in uris {
        let f = file(uri);
        match f.trash(None::<&gio::Cancellable>) {
            Ok(()) => r.done.push(uri.clone()),
            Err(e) => r.errors.push(format!("{}: {}", label(&f), e.message())),
        }
    }
    if !r.done.is_empty() {
        r.undo = Some(Undo::Trash { uris: r.done.clone(), since });
    }
}

/// Zurücknehmen. `r.undo` ist danach das Gegenstück (Wiederholen), für das, was wirklich zurückging.
fn undo(id: JobId, u: Undo, control: &Control, updates: &async_channel::Sender<Update>, r: &mut Report) {
    match u {
        Undo::Copy { uris } => trash_back(&uris, r),
        Undo::Move { pairs } => crate::transfer::move_back(id, &pairs, control, updates, r),
        Undo::Rename { uri, name } => rename(&uri, &name, r),
        Undo::RenameMany(pairs) => crate::rename::run(id, &pairs, updates, r),
        Undo::Create { uri } => trash_back(&[uri], r),
        Undo::Link { uris } => unlink(&uris, r),
        Undo::Relink { links } => relink(&links, r),
        Undo::Trash { uris, since } => restore(&uris, since, r),
        Undo::Restore { uris, dirs } => crate::trash::undo_restore(&uris, &dirs, r),
    }
}

/// Aus dem Papierkorb zurückholen: je ursprünglichem Pfad den jüngsten passenden Eintrag (seit `since`).
fn restore(uris: &[String], since: i64, r: &mut Report) {
    let mut wanted: HashMap<String, &String> = HashMap::new();
    for u in uris {
        if let Some(p) = file(u).path() {
            wanted.insert(p.to_string_lossy().into_owned(), u);
        } else {
            r.errors.push(format!("{}: nur lokale Dateien lassen sich zurückholen", label(&file(u))));
        }
    }
    let trash = gio::File::for_uri("trash:///");
    let found = trash.enumerate_children(
        "standard::name,trash::orig-path,trash::deletion-date",
        gio::FileQueryInfoFlags::NONE,
        None::<&gio::Cancellable>,
    );
    let children = match found {
        Ok(c) => c,
        Err(e) => {
            r.errors.push(format!("Papierkorb nicht lesbar: {}", e.message()));
            return;
        }
    };
    // ursprünglicher Pfad → (Löschzeit, Eintrag im Papierkorb)
    let mut best: HashMap<String, (i64, gio::File)> = HashMap::new();
    while let Ok(Some(info)) = children.next_file(None::<&gio::Cancellable>) {
        let Some(orig) = info.attribute_byte_string("trash::orig-path") else { continue };
        let orig = orig.to_string();
        if !wanted.contains_key(&orig) {
            continue;
        }
        let when = info.deletion_date().map(|d| d.to_unix()).unwrap_or(0);
        if when < since {
            continue;
        }
        if best.get(&orig).is_none_or(|(t, _)| when >= *t) {
            best.insert(orig, (when, trash.child(info.name())));
        }
    }
    let mut made: Vec<std::path::PathBuf> = Vec::new();
    for (orig, uri) in wanted {
        let target = gio::File::for_path(&orig);
        let Some((_, item)) = best.remove(&orig) else {
            r.errors.push(format!("{}: nicht mehr im Papierkorb", label(&target)));
            continue;
        };
        if target.query_exists(None::<&gio::Cancellable>) {
            r.errors.push(format!("{}: am alten Ort gibt es schon etwas mit diesem Namen", label(&target)));
            continue;
        }
        // Der Ordner kann inzwischen fehlen (gelöscht, oder beim Rückgängig eines Wiederherstellens entfernt)
        if let Some(parent) = target.path().as_deref().and_then(std::path::Path::parent) {
            match crate::trash::make_dirs(parent) {
                Ok(new) => made.extend(new),
                Err(e) => {
                    r.errors.push(format!("{}: {}", label(&target), crate::transfer::io_error(e).message()));
                    continue;
                }
            }
        }
        match item.move_(&target, gio::FileCopyFlags::NOFOLLOW_SYMLINKS, None::<&gio::Cancellable>, None) {
            Ok(()) => {
                r.done.push(uri.clone());
                r.results.push(uri.clone());
            }
            Err(e) => r.errors.push(format!("{}: {}", label(&target), e.message())),
        }
    }
    let dirs = crate::trash::keep_used(made);
    if !r.done.is_empty() {
        r.undo = Some(Undo::Restore { uris: r.done.clone(), dirs });
    }
}

/// Freier Name im Ordner: „Neuer Ordner“, „Neuer Ordner (2)“, … ; bei Dateien vor der Endung.
pub fn unique_name(dir: &gio::File, wanted: &str) -> String {
    unique_with(wanted, |n| dir.child(n).query_exists(None::<&gio::Cancellable>))
}

pub fn unique_with(wanted: &str, exists: impl Fn(&str) -> bool) -> String {
    if !exists(wanted) {
        return wanted.to_string();
    }
    let (stem, ext) = split_ext(wanted);
    (2..)
        .map(|i| format!("{stem} ({i}){ext}"))
        .find(|n| !exists(n))
        .expect("irgendwann frei")
}

/// „bericht.pdf“ → („bericht“, „.pdf“); „archiv.tar.gz“ → („archiv“, „.tar.gz“); „.bashrc“ und Ordnernamen
/// ohne Punkt bleiben ganz. Für Umbenennen (nur den Stamm markieren) und „Beide behalten“.
pub fn split_ext(name: &str) -> (&str, &str) {
    for double in [".tar.gz", ".tar.bz2", ".tar.xz", ".tar.zst"] {
        if name.len() > double.len() && name.to_lowercase().ends_with(double) {
            let at = name.len() - double.len();
            return (&name[..at], &name[at..]);
        }
    }
    match name.rfind('.') {
        Some(0) | None => (name, ""),
        Some(i) if i + 1 == name.len() => (name, ""),
        Some(i) => (&name[..i], &name[i..]),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn uri(p: &std::path::Path) -> String {
        gio::File::for_path(p).uri().to_string()
    }

    #[test]
    fn endungen() {
        assert_eq!(split_ext("bericht.pdf"), ("bericht", ".pdf"));
        assert_eq!(split_ext("archiv.tar.gz"), ("archiv", ".tar.gz"));
        assert_eq!(split_ext(".bashrc"), (".bashrc", ""));
        assert_eq!(split_ext("Neuer Ordner"), ("Neuer Ordner", ""));
        assert_eq!(split_ext("punkt."), ("punkt.", ""));
        assert_eq!(split_ext("a.b.c"), ("a.b", ".c"));
    }

    #[test]
    fn freie_namen() {
        let taken = ["Neuer Ordner", "Neuer Ordner (2)", "bild.png"];
        let exists = |n: &str| taken.contains(&n);
        assert_eq!(unique_with("Neuer Ordner", exists), "Neuer Ordner (3)");
        assert_eq!(unique_with("bild.png", exists), "bild (2).png");
        assert_eq!(unique_with("frei", exists), "frei");
    }

    #[test]
    fn namen_pruefen() {
        assert!(check_name("ok.txt").is_ok());
        assert!(check_name("").is_err());
        assert!(check_name("  ").is_err());
        assert!(check_name("a/b").is_err());
        assert!(check_name("..").is_err());
    }

    #[test]
    fn anlegen_umbenennen_rueckgaengig() {
        let dir = tempfile::tempdir().unwrap();
        let parent = uri(dir.path());

        let r = run_now(Job::CreateFolder { parent: parent.clone(), name: "Neuer Ordner".into() });
        assert!(r.errors.is_empty(), "{:?}", r.errors);
        assert!(dir.path().join("Neuer Ordner").is_dir());
        // Zweimal derselbe Name: Fehler, nichts überschrieben
        let r2 = run_now(Job::CreateFolder { parent: parent.clone(), name: "Neuer Ordner".into() });
        assert_eq!(r2.errors.len(), 1);

        let r = run_now(Job::CreateFile { parent: parent.clone(), name: "leer.txt".into() });
        assert!(r.errors.is_empty());
        assert_eq!(std::fs::metadata(dir.path().join("leer.txt")).unwrap().len(), 0);

        // Umbenennen auf einen vorhandenen Namen wird abgelehnt
        let file = uri(&dir.path().join("leer.txt"));
        let r = run_now(Job::Rename { uri: file.clone(), name: "Neuer Ordner".into() });
        assert_eq!(r.errors.len(), 1);
        assert!(dir.path().join("leer.txt").exists());

        let r = run_now(Job::Rename { uri: file, name: "notiz.md".into() });
        assert!(r.errors.is_empty());
        assert!(dir.path().join("notiz.md").exists() && !dir.path().join("leer.txt").exists());
        assert_eq!(r.results, vec![uri(&dir.path().join("notiz.md"))]);

        let r = run_now(Job::Undo(r.undo.expect("Rückgängig möglich")));
        assert!(r.errors.is_empty());
        assert!(dir.path().join("leer.txt").exists() && !dir.path().join("notiz.md").exists());
    }

    #[test]
    fn umbenennen_und_verschieben_wiederholen() {
        let dir = tempfile::tempdir().unwrap();
        let p = |n: &str| dir.path().join(n);
        std::fs::write(p("a.txt"), "a").unwrap();
        std::fs::create_dir(p("ziel")).unwrap();
        let ren = run_now(Job::Rename { uri: uri(&p("a.txt")), name: "b.txt".into() });
        let mv = run_now(Job::Move { sources: vec![uri(&p("b.txt"))], dest: uri(&p("ziel")) });
        // Zweimal zurück, zweimal wieder vor, und noch einmal zurück
        let mv = run_now(Job::Undo(mv.undo.unwrap()));
        let ren = run_now(Job::Undo(ren.undo.unwrap()));
        assert!(p("a.txt").exists() && !p("b.txt").exists());
        let ren = run_now(Job::Undo(ren.undo.unwrap()));
        assert!(p("b.txt").exists());
        let mv = run_now(Job::Undo(mv.undo.unwrap()));
        assert!(mv.errors.is_empty(), "{:?}", mv.errors);
        assert!(p("ziel/b.txt").exists() && !p("b.txt").exists());
        run_now(Job::Undo(mv.undo.unwrap()));
        run_now(Job::Undo(ren.undo.unwrap()));
        assert_eq!(std::fs::read_to_string(p("a.txt")).unwrap(), "a");
    }

    #[test]
    fn verknuepfen_zurueck_und_wieder() {
        let dir = tempfile::tempdir().unwrap();
        let p = |n: &str| dir.path().join(n);
        std::fs::write(p("a.txt"), "a").unwrap();
        std::fs::create_dir(p("ziel")).unwrap();
        let src = vec![uri(&p("a.txt"))];
        // Im selben Ordner mit eigenem Namen, anderswo gleichnamig, beim zweiten Mal „(2)“
        let r = run_now(Job::Link { sources: src.clone(), dest: uri(dir.path()) });
        assert!(r.errors.is_empty(), "{:?}", r.errors);
        assert_eq!(std::fs::read_link(p("Verknüpfung mit a.txt")).unwrap(), p("a.txt"));
        let r = run_now(Job::Link { sources: src.clone(), dest: uri(&p("ziel")) });
        assert_eq!(r.results, vec![uri(&p("ziel/a.txt"))]);
        let r2 = run_now(Job::Link { sources: src, dest: uri(&p("ziel")) });
        assert_eq!(r2.results, vec![uri(&p("ziel/a (2).txt"))]);
        // Zurück entfernt nur die Verknüpfung, nie das Ziel; danach geht es wieder vor
        let back = run_now(Job::Undo(r.undo.unwrap()));
        assert!(std::fs::symlink_metadata(p("ziel/a.txt")).is_err() && p("a.txt").exists());
        let again = run_now(Job::Undo(back.undo.unwrap()));
        assert_eq!(std::fs::read_link(p("ziel/a.txt")).unwrap(), p("a.txt"));
        // Liegt dort inzwischen eine richtige Datei, bleibt sie
        std::fs::remove_file(p("ziel/a.txt")).unwrap();
        std::fs::write(p("ziel/a.txt"), "neu").unwrap();
        let r = run_now(Job::Undo(again.undo.unwrap()));
        assert_eq!(r.errors.len(), 1);
        assert_eq!(std::fs::read_to_string(p("ziel/a.txt")).unwrap(), "neu");
        // Im Netz nicht
        let r = run_now(Job::Link { sources: vec!["sftp://beispiel.test/x".into()], dest: uri(dir.path()) });
        assert_eq!(r.errors.len(), 1);
    }

    #[test]
    fn neu_aus_vorlage() {
        let dir = tempfile::tempdir().unwrap();
        let v = dir.path().join("vorlage.txt");
        std::fs::write(&v, "Kopfzeile").unwrap();
        std::fs::File::options().write(true).open(&v).unwrap().set_modified(std::time::UNIX_EPOCH).unwrap();
        let job = || Job::FromTemplate { template: uri(&v), parent: uri(dir.path()), name: "neu.txt".into() };
        let r = run_now(job());
        assert!(r.errors.is_empty(), "{:?}", r.errors);
        let neu = dir.path().join("neu.txt");
        assert_eq!(std::fs::read_to_string(&neu).unwrap(), "Kopfzeile");
        assert!(std::fs::metadata(&neu).unwrap().modified().unwrap().elapsed().unwrap().as_secs() < 60);
        assert_eq!(r.undo, Some(Undo::Create { uri: uri(&neu) }));
        assert_eq!(run_now(job()).errors, ["„neu.txt“ gibt es hier schon."]);
    }

    #[test]
    fn endgueltig_loeschen_mit_unterordnern_und_verknuepfung() {
        let dir = tempfile::tempdir().unwrap();
        let outside = tempfile::tempdir().unwrap();
        std::fs::write(outside.path().join("bleibt.txt"), "x").unwrap();
        let tree = dir.path().join("baum");
        std::fs::create_dir_all(tree.join("a/b")).unwrap();
        std::fs::write(tree.join("a/b/datei"), "inhalt").unwrap();
        std::os::unix::fs::symlink(outside.path(), tree.join("link")).unwrap();

        let r = run_now(Job::Delete(vec![uri(&tree)]));
        assert!(r.errors.is_empty(), "{:?}", r.errors);
        assert!(!tree.exists());
        // Ziel der Verknüpfung unberührt
        assert!(outside.path().join("bleibt.txt").exists());
        assert!(r.undo.is_none());
    }

    #[test]
    fn warteschlange_meldet_der_reihe_nach() {
        let dir = tempfile::tempdir().unwrap();
        let parent = uri(dir.path());
        let (tx, rx) = async_channel::unbounded();
        let q = Queue::new(tx);
        let a = q.push(Job::CreateFolder { parent: parent.clone(), name: "eins".into() });
        let b = q.push(Job::CreateFile { parent, name: "zwei".into() });
        let mut finished = Vec::new();
        while finished.len() < 2 {
            if let Update::Finished { report, .. } = rx.recv_blocking().unwrap() {
                finished.push(report.id);
            }
        }
        assert_eq!(finished, vec![a, b]);
        assert!(dir.path().join("eins").is_dir() && dir.path().join("zwei").is_file());
    }

    /// Benutzt den echten Papierkorb des Nutzers (legt eine Probedatei hinein und holt sie zurück).
    /// Nur von Hand: `cargo test -p dm-core -- --ignored papierkorb`
    #[test]
    #[ignore]
    fn papierkorb_und_zurueck() {
        let home = glib::home_dir();
        let dir = tempfile::tempdir_in(&home).unwrap();
        let f = dir.path().join("dm-probe-papierkorb.txt");
        std::fs::write(&f, "probe").unwrap();
        let r = run_now(Job::Trash(vec![uri(&f)]));
        assert!(r.errors.is_empty(), "{:?}", r.errors);
        assert!(!f.exists());
        let r = run_now(Job::Undo(r.undo.unwrap()));
        assert!(r.errors.is_empty(), "{:?}", r.errors);
        assert_eq!(std::fs::read_to_string(&f).unwrap(), "probe");
    }
}
