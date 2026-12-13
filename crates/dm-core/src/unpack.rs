//! Entpacken (Schritt 6.2) als Auftrag in der Warteschlange: ZIP und TAR (auch mit gzip, xz, bzip2, zstd) sowie einzeln
//! gepackte Dateien liest das Programm selbst, alles andere (7z, RAR, verschlüsselte ZIPs …) `7z` in der [`sandbox`].
//!
//! Entpackt wird zuerst in einen versteckten Arbeitsordner im Ziel. Erst wenn alles da ist, kommt der Inhalt mit dem
//! Verschieben aus `transfer.rs` an seinen Platz, mit derselben Konfliktfrage wie beim Kopieren. Bei Fehler oder
//! Abbruch bleibt nichts liegen. Enthält das Archiv oben genau einen Eintrag, kommt dieser direkt ins Ziel, sonst
//! alles zusammen in einen Ordner mit dem Namen des Archivs.
//!
//! Einem Archiv ist nicht zu trauen: Pfade mit „..“ werden ausgelassen, Verknüpfungen entstehen erst zum Schluss (kein
//! Schreiben durch sie hindurch), und Gerätedateien oder setuid-Rechte kommen nicht mit.

use std::cell::{Cell, RefCell};
use std::fs::{self, File};
use std::io::{self, BufReader, Read, Seek, SeekFrom, Write};
use std::os::unix::fs::{OpenOptionsExt, PermissionsExt};
use std::path::{Component, Path, PathBuf};
use std::process::Stdio;
use std::time::{Duration, Instant, SystemTime};

use gio::glib;
use gio::prelude::*;

use crate::contents;
use crate::ops::{Control, JobId, Progress, Report, Undo, Update, label};
use crate::sandbox;

/// Höchstens so oft eine Fortschrittsmeldung.
const PROGRESS_EVERY: Duration = Duration::from_millis(100);

/// Arten, für die „Entpacken“ angeboten wird. Bewusst eine feste Liste: Office-Dateien, EPUB und JAR sind der Form nach
/// auch ZIPs, aber keine Archive im Sinn des Nutzers.
const TYPES: [&str; 22] = [
    "application/zip",
    "application/x-tar",
    "application/x-compressed-tar",
    "application/x-bzip-compressed-tar",
    "application/x-bzip2-compressed-tar",
    "application/x-xz-compressed-tar",
    "application/x-zstd-compressed-tar",
    "application/gzip",
    "application/x-bzip",
    "application/x-bzip2",
    "application/x-xz",
    "application/zstd",
    "application/x-7z-compressed",
    "application/vnd.rar",
    "application/x-rar",
    "application/x-rar-compressed",
    "application/vnd.ms-cab-compressed",
    "application/x-lha",
    "application/x-arj",
    "application/x-lzma",
    "application/x-cpio",
    "application/x-cd-image",
];

pub fn is_archive(content_type: &str) -> bool {
    TYPES.contains(&content_type)
}

enum Problem {
    Cancelled,
    /// Kennwort fehlt bzw. ist falsch
    Password,
    Text(String),
}

impl From<io::Error> for Problem {
    fn from(e: io::Error) -> Self {
        Problem::Text(match e.raw_os_error() {
            Some(_) => crate::transfer::io_error(e).message().to_string(),
            None => "Das Archiv ist beschädigt oder unvollständig.".into(),
        })
    }
}

/// Fortschritt, gemessen an den gelesenen Bytes der Archive; hält bei Pause an und bricht ab.
struct Meter<'a> {
    control: &'a Control,
    updates: &'a async_channel::Sender<Update>,
    p: RefCell<Progress>,
    last: Cell<Instant>,
    /// Ende des laufenden Archivs: beim ZIP wird das Verzeichnis doppelt gelesen
    end: Cell<u64>,
}

impl Meter<'_> {
    fn send(&self, force: bool) {
        if force || self.last.get().elapsed() >= PROGRESS_EVERY {
            self.last.set(Instant::now());
            let _ = self.updates.send_blocking(Update::Progress(self.p.borrow().clone()));
        }
    }

    fn checkpoint(&self) -> io::Result<()> {
        while self.control.paused() && !self.control.cancelled() {
            std::thread::sleep(Duration::from_millis(100));
        }
        if self.control.cancelled() { Err(io::Error::other("abgebrochen")) } else { Ok(()) }
    }

    fn add(&self, n: u64) {
        let mut p = self.p.borrow_mut();
        p.bytes_done = (p.bytes_done + n).min(self.end.get());
        drop(p);
        self.send(false);
    }

    fn current(&self, name: &Path) {
        self.p.borrow_mut().current =
            name.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    }
}

struct Metered<'a, R> {
    inner: R,
    meter: &'a Meter<'a>,
}

impl<R: Read> Read for Metered<'_, R> {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        self.meter.checkpoint()?;
        let n = self.inner.read(buf)?;
        self.meter.add(n as u64);
        Ok(n)
    }
}

impl<R: Seek> Seek for Metered<'_, R> {
    fn seek(&mut self, to: SeekFrom) -> io::Result<u64> {
        self.inner.seek(to)
    }
}

/// Schreibt die Einträge unterhalb von `root`. Verknüpfungen, Ordnerzeiten und -rechte erst in `finish`.
struct Writer<'a> {
    root: PathBuf,
    meter: &'a Meter<'a>,
    dirs: Vec<(PathBuf, Option<u32>, Option<SystemTime>)>,
    links: Vec<(PathBuf, PathBuf)>,
    hard: Vec<(PathBuf, PathBuf)>,
    errors: Vec<String>,
}

impl Writer<'_> {
    /// Pfad aus dem Archiv unter `root`; `None` bei „..“ (Ausbruch) oder leerem Pfad.
    fn place(&self, path: &Path) -> Option<PathBuf> {
        let mut out = self.root.clone();
        for c in path.components() {
            match c {
                Component::Normal(n) => out.push(n),
                Component::ParentDir => return None,
                Component::RootDir | Component::CurDir | Component::Prefix(_) => {}
            }
        }
        (out != self.root).then_some(out)
    }

    /// Wie `place`, mit Hinweis im Bericht; legt auch die Ordner darüber an.
    fn prepare(&mut self, path: &Path) -> io::Result<Option<PathBuf>> {
        self.meter.checkpoint()?;
        self.meter.current(path);
        let Some(to) = self.place(path) else {
            if path.components().any(|c| c == Component::ParentDir) {
                self.errors.push(format!("{}: ausgelassen, der Pfad führt aus dem Ordner heraus", path.display()));
            }
            return Ok(None);
        };
        if let Some(parent) = to.parent() {
            fs::create_dir_all(parent)?;
        }
        Ok(Some(to))
    }

    fn dir(&mut self, path: &Path, mode: Option<u32>, mtime: Option<SystemTime>) -> io::Result<()> {
        if let Some(to) = self.prepare(path)? {
            fs::create_dir_all(&to)?;
            self.dirs.push((to, mode, mtime));
        }
        Ok(())
    }

    fn file(&mut self, path: &Path, mut data: impl Read, mode: Option<u32>, mtime: Option<SystemTime>) -> io::Result<()> {
        let Some(to) = self.prepare(path)? else { return Ok(()) };
        // Derselbe Name kann in einem TAR mehrfach stehen, der letzte gilt
        if fs::symlink_metadata(&to).is_ok_and(|m| !m.is_dir()) {
            fs::remove_file(&to)?;
        }
        let mut f = fs::OpenOptions::new().write(true).create_new(true).mode(0o666).open(&to)?;
        io::copy(&mut data, &mut f)?;
        f.flush()?;
        if let Some(m) = rights(mode) {
            let _ = f.set_permissions(fs::Permissions::from_mode(m));
        }
        if let Some(t) = mtime {
            let _ = f.set_modified(t);
        }
        Ok(())
    }

    fn link(&mut self, path: &Path, target: PathBuf) -> io::Result<()> {
        if let Some(to) = self.prepare(path)? {
            self.links.push((to, target));
        }
        Ok(())
    }

    fn hard_link(&mut self, path: &Path, target: &Path) -> io::Result<()> {
        let Some(to) = self.prepare(path)? else { return Ok(()) };
        match self.place(target) {
            Some(from) => self.hard.push((to, from)),
            None => self.errors.push(format!("{}: ausgelassen, der Verweis führt aus dem Ordner heraus", path.display())),
        }
        Ok(())
    }

    fn finish(mut self) -> Vec<String> {
        let name = |p: &Path| p.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
        // Feste Verweise vor den Verknüpfungen: so geht keiner durch eine hindurch
        for (to, from) in &self.hard {
            let _ = fs::remove_file(to);
            if let Some((_, target)) = self.links.iter().find(|(l, _)| l == from).cloned() {
                self.links.push((to.clone(), target));
            } else if fs::hard_link(from, to).or_else(|_| fs::copy(from, to).map(|_| ())).is_err() {
                self.errors.push(format!("{}: der Verweis ließ sich nicht anlegen", name(to)));
            }
        }
        for (to, target) in &self.links {
            let _ = fs::remove_file(to);
            if std::os::unix::fs::symlink(target, to).is_err() {
                self.errors.push(format!("{}: die Verknüpfung ließ sich nicht anlegen", name(to)));
            }
        }
        // Von innen nach außen, sonst ändert das Füllen die Zeiten wieder
        self.dirs.sort_by_key(|(p, ..)| std::cmp::Reverse(p.components().count()));
        for (p, mode, mtime) in &self.dirs {
            // Durch eine Verknüpfung, die an die Stelle des Ordners kam, nichts ändern
            if !fs::symlink_metadata(p).is_ok_and(|m| m.is_dir()) {
                continue;
            }
            if let Some(m) = rights(*mode) {
                let _ = fs::set_permissions(p, fs::Permissions::from_mode(m | 0o700));
            }
            if let (Some(t), Ok(f)) = (mtime, File::open(p)) {
                let _ = f.set_modified(*t);
            }
        }
        self.errors
    }
}

/// Rechte aus dem Archiv, ohne setuid und ohne Schreiben für alle; `None`: nicht angegeben (ZIP aus Windows).
fn rights(mode: Option<u32>) -> Option<u32> {
    mode.map(|m| m & 0o775).filter(|m| *m != 0)
}

fn time(unix: i64) -> Option<SystemTime> {
    let t = u64::try_from(unix).ok().filter(|t| *t > 0)?;
    SystemTime::UNIX_EPOCH.checked_add(Duration::from_secs(t))
}

/// Entpackt `path` nach `out` (leerer Ordner); `work` ist der Arbeitsordner darüber.
fn unpack(path: &Path, out: &Path, work: &Path, password: Option<&str>, meter: &Meter) -> Result<Vec<String>, Problem> {
    let mut file = File::open(path)?;
    let mut head = Vec::new();
    Read::by_ref(&mut file).take(512).read_to_end(&mut head)?;
    file.seek(SeekFrom::Start(0))?;
    let mut w = Writer {
        root: out.to_path_buf(),
        meter,
        dirs: Vec::new(),
        links: Vec::new(),
        hard: Vec::new(),
        errors: Vec::new(),
    };
    let input = BufReader::with_capacity(256 << 10, Metered { inner: file, meter });
    if head.starts_with(b"PK") {
        if !unzip(input, &mut w)? {
            return with_7z(path, out, work, password, meter);
        }
    } else if contents::is_tar(&head) {
        untar(input, &mut w)?;
    } else if let Some(how) = contents::compression(&head) {
        let broken = || Problem::from(io::Error::other("Kopf"));
        let mut r = contents::unpack(input, how).ok_or_else(broken)?;
        let mut start = Vec::new();
        Read::by_ref(&mut r).take(512).read_to_end(&mut start)?;
        let tar = contents::is_tar(&start);
        let mut r = start.as_slice().chain(r);
        if tar {
            untar(&mut r, &mut w)?;
            // Bis zum Ende lesen: erst dort steht die Prüfsumme
            whole(io::copy(&mut r, &mut io::sink()))?;
        } else {
            let name = path.file_stem().map(PathBuf::from).unwrap_or_else(|| "Inhalt".into());
            let mtime = fs::metadata(path).and_then(|m| m.modified()).ok();
            w.file(&name, Tolerant(r), None, mtime)?;
        }
    } else {
        return with_7z(path, out, work, password, meter);
    }
    Ok(w.finish())
}

/// Hinter gzip-Daten dürfen Füllbytes stehen (wie bei `gzip`, das sie mit einem Hinweis übergeht).
fn padding(e: &io::Error) -> bool {
    e.kind() == io::ErrorKind::InvalidInput && e.to_string().contains("gzip header")
}

fn whole(r: io::Result<u64>) -> io::Result<()> {
    match r {
        Err(e) if !padding(&e) => Err(e),
        _ => Ok(()),
    }
}

struct Tolerant<R>(R);

impl<R: Read> Read for Tolerant<R> {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        match self.0.read(buf) {
            Err(e) if padding(&e) => Ok(0),
            r => r,
        }
    }
}

/// `Ok(false)`: verschlüsselt oder anders gepackt als üblich, das soll `7z` machen.
fn unzip(input: impl Read + Seek, w: &mut Writer) -> Result<bool, Problem> {
    let broken = |_| Problem::from(io::Error::other("ZIP"));
    let mut zip = zip::ZipArchive::new(input).map_err(broken)?;
    for i in 0..zip.len() {
        let f = zip.by_index_raw(i).map_err(broken)?;
        let known = matches!(f.compression(), zip::CompressionMethod::Stored | zip::CompressionMethod::Deflated);
        if f.encrypted() || !known {
            return Ok(false);
        }
    }
    for i in 0..zip.len() {
        let mut f = zip.by_index(i).map_err(|_| Problem::from(w.meter.checkpoint().err().unwrap_or(io::Error::other("ZIP"))))?;
        let name = f.name().map_or_else(|_| String::from_utf8_lossy(f.name_raw()).into_owned(), |n| n.into_owned());
        // Manche Windows-Programme schreiben „\“
        let name = PathBuf::from(name.replace('\\', "/"));
        let mtime = f.last_modified().and_then(|t| {
            let (y, mo, d) = (t.year() as i32, t.month() as i32, t.day() as i32);
            let t = glib::DateTime::from_local(y, mo, d, t.hour() as i32, t.minute() as i32, t.second() as f64);
            t.ok().and_then(|t| time(t.to_unix()))
        });
        let mode = f.unix_mode();
        if f.is_symlink() {
            let mut target = Vec::new();
            f.take(4096).read_to_end(&mut target)?;
            w.link(&name, PathBuf::from(String::from_utf8_lossy(&target).into_owned()))?;
        } else if f.is_dir() {
            w.dir(&name, mode, mtime)?;
        } else {
            w.file(&name, &mut f, mode, mtime)?;
        }
    }
    Ok(true)
}

fn untar(r: impl Read, w: &mut Writer) -> Result<(), Problem> {
    use tar::EntryType as T;
    let mut archive = tar::Archive::new(r);
    for e in archive.entries()? {
        let mut e = e?;
        let path = e.path()?.into_owned();
        let h = e.header();
        let (kind, mode, mtime) = (h.entry_type(), h.mode().ok(), h.mtime().ok().and_then(|t| time(t as i64)));
        match kind {
            T::Regular | T::Continuous | T::GNUSparse => w.file(&path, &mut e, mode, mtime)?,
            T::Directory => w.dir(&path, mode, mtime)?,
            T::Symlink | T::Link => {
                let Some(target) = e.link_name()? else { continue };
                if kind == T::Symlink { w.link(&path, target.into_owned())? } else { w.hard_link(&path, &target)? }
            }
            T::Char | T::Block | T::Fifo => w.errors.push(format!("{}: Gerätedatei ausgelassen", path.display())),
            // Angaben für das ganze Archiv, z. B. in Paketen von GitHub
            _ => {}
        }
    }
    Ok(())
}

/// Alles andere. Pause wirkt hier erst beim nächsten Archiv, Abbrechen sofort.
fn with_7z(path: &Path, out: &Path, work: &Path, password: Option<&str>, meter: &Meter) -> Result<Vec<String>, Problem> {
    const INPUT: &str = "/tmp/archiv";
    let missing = || Problem::Text("Für dieses Archiv werden die Pakete „7zip“ und „bubblewrap“ gebraucht.".into());
    let program = ["7z", "7zz", "7za"].into_iter().find(|p| glib::find_program_in_path(p).is_some());
    let mut cmd = sandbox::command(program.ok_or_else(missing)?, path, INPUT, Some(work)).ok_or_else(missing)?;
    let dir = out.file_name().unwrap_or_default().to_string_lossy();
    cmd.args(["x", "-y", "-bsp1", "-bb0", "-sccUTF-8"]).arg(format!("-o/tmp/{dir}")).args(["--", INPUT]);
    cmd.stdout(Stdio::piped()).stderr(Stdio::piped());
    // Das Kennwort geht über die Eingabe, nicht als Argument: die Prozessliste kann jeder lesen
    if password.is_some() {
        cmd.stdin(Stdio::piped());
    }
    let mut child = cmd.spawn()?;
    if let (Some(p), Some(mut stdin)) = (password, child.stdin.take()) {
        let _ = stdin.write_all(format!("{p}\n").as_bytes());
    }
    let mut errors = child.stderr.take().expect("Ausgabe");
    let errors = std::thread::spawn(move || {
        let mut text = Vec::new();
        let _ = Read::by_ref(&mut errors).take(64 << 10).read_to_end(&mut text);
        let _ = io::copy(&mut errors, &mut io::sink());
        text
    });
    // Die Ausgabe nennt laufend Prozente („ 45% 12 - datei“)
    let mut output = child.stdout.take().expect("Ausgabe");
    let (percent_tx, percent) = std::sync::mpsc::channel::<u64>();
    let text = std::thread::spawn(move || {
        let (mut text, mut buf) = (Vec::new(), [0u8; 4096]);
        while let Ok(n @ 1..) = output.read(&mut buf) {
            if let Some(p) = last_percent(&buf[..n]) {
                let _ = percent_tx.send(p);
            }
            if text.len() < 64 << 10 {
                text.extend_from_slice(&buf[..n]);
            }
        }
        text
    });
    let base = meter.p.borrow().bytes_done;
    let size = meter.end.get() - base;
    let code = loop {
        if let Some(p) = percent.try_iter().last() {
            meter.p.borrow_mut().bytes_done = base + size * p.min(100) / 100;
            meter.send(false);
        }
        if let Some(status) = child.try_wait()? {
            break status.code();
        }
        if meter.control.cancelled() {
            let _ = child.kill();
            let _ = child.wait();
            break None;
        }
        std::thread::sleep(Duration::from_millis(20));
    };
    let text = [text.join().unwrap_or_default(), errors.join().unwrap_or_default()].concat();
    if meter.control.cancelled() {
        return Err(Problem::Cancelled);
    }
    // Eine gesperrte Sandbox endet ebenfalls mit 1, dann ist nichts da
    if code != Some(0) && fs::read_dir(out)?.next().is_none() && sandbox::blocked() {
        return Err(Problem::Text(sandbox::blocked_text()));
    }
    // 1: entpackt, mit Hinweisen
    if matches!(code, Some(0 | 1)) {
        tidy(out);
        return Ok(Vec::new());
    }
    let text = String::from_utf8_lossy(&text);
    let has = |s: &str| text.contains(s);
    Err(if has("Wrong password") || has("Enter password") || has("encrypted archive") {
        Problem::Password
    } else if has("No space left") {
        io::Error::from_raw_os_error(28).into()
    } else if has("Unsupported Method") && contents::is_rar(path) {
        Problem::Text("Für dieses RAR-Archiv wird zusätzlich das Paket „7zip-rar“ gebraucht.".into())
    } else if has("Missing volume") {
        Problem::Text("Mehrteilige Archive werden noch nicht unterstützt.".into())
    } else if has("Unsupported Method") {
        Problem::Text("Das Archiv ist auf eine Art gepackt, die 7z nicht kennt.".into())
    } else {
        Problem::Text("Das Archiv ist beschädigt oder wird nicht unterstützt.".into())
    })
}

/// „ 12%“ → 12, die letzte Angabe im Stück
fn last_percent(text: &[u8]) -> Option<u64> {
    let end = text.iter().rposition(|b| *b == b'%')?;
    let start = text[..end].iter().rposition(|b| !b.is_ascii_digit()).map_or(0, |i| i + 1);
    std::str::from_utf8(&text[start..end]).ok()?.parse().ok()
}

/// Rechte nach `7z` wie beim eigenen Entpacken begrenzen; Ordner bleiben beschreibbar, sonst ließe sich der
/// Arbeitsordner nicht mehr wegräumen.
fn tidy(dir: &Path) {
    for e in fs::read_dir(dir).into_iter().flatten().flatten() {
        let Ok(m) = e.metadata() else { continue };
        let mode = m.permissions().mode() & 0o7777;
        if m.is_dir() {
            let _ = fs::set_permissions(e.path(), fs::Permissions::from_mode(mode & 0o775 | 0o700));
            tidy(&e.path());
        } else if m.is_file() && mode & !0o775 != 0 {
            let _ = fs::set_permissions(e.path(), fs::Permissions::from_mode(mode & 0o775));
        }
    }
}

/// `archives` in den Ordner `dest` entpacken. Wo ein Kennwort fehlt oder nicht passt, steht das Archiv in
/// `Report::locked`.
pub(crate) fn run(
    id: JobId,
    archives: &[String],
    dest: &str,
    password: Option<&str>,
    control: &Control,
    updates: &async_channel::Sender<Update>,
    r: &mut Report,
) {
    let Some(dest_path) = gio::File::for_uri(dest).path() else {
        r.errors.push("Entpacken geht nur in lokale Ordner.".into());
        return;
    };
    let files: Vec<(String, PathBuf, u64)> = archives
        .iter()
        .filter_map(|uri| {
            let f = gio::File::for_uri(uri);
            // Nur echte Dateien: eine benannte Pipe würde beim Öffnen hängen
            match f.path().and_then(|p| fs::metadata(&p).ok().filter(|m| m.is_file()).map(|m| (p, m.len()))) {
                Some((p, size)) => Some((uri.clone(), p, size)),
                None => {
                    r.errors.push(format!("{}: nicht (mehr) vorhanden oder nicht lokal", label(&f)));
                    None
                }
            }
        })
        .collect();
    let meter = Meter {
        control,
        updates,
        p: RefCell::new(Progress {
            id,
            items_total: files.len() as u64,
            bytes_total: files.iter().map(|f| f.2).sum(),
            ..Progress::default()
        }),
        last: Cell::new(Instant::now()),
        end: Cell::new(0),
    };
    meter.send(true);
    let mut created = Vec::new();
    for (uri, path, size) in files {
        let end = meter.end.get() + size;
        meter.p.borrow_mut().bytes_done = meter.end.get();
        meter.end.set(end);
        let name = path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
        let one = unpack_into(id, &path, &name, &dest_path, password, &meter, r, &mut created);
        match one {
            Ok(()) if r.cancelled => break,
            Ok(()) => r.done.push(uri),
            // Ein Abbruch kommt aus dem Lesen als gewöhnlicher Fehler
            Err(_) if control.cancelled() => {
                r.cancelled = true;
                break;
            }
            Err(Problem::Cancelled) => {
                r.cancelled = true;
                break;
            }
            Err(Problem::Password) => r.locked.push(uri),
            Err(Problem::Text(t)) => r.errors.push(format!("{name}: {t}")),
        }
        let mut p = meter.p.borrow_mut();
        p.bytes_done = end;
        p.items_done += 1;
    }
    meter.send(true);
    r.bytes = meter.p.borrow().bytes_done;
    r.undo = (!created.is_empty()).then_some(Undo::Copy { uris: created });
}

#[allow(clippy::too_many_arguments)]
fn unpack_into(
    id: JobId,
    path: &Path,
    name: &str,
    dest: &Path,
    password: Option<&str>,
    meter: &Meter,
    r: &mut Report,
    created: &mut Vec<String>,
) -> Result<(), Problem> {
    // Im Ziel, damit das Verschieben am Ende nur ein Umbenennen ist; räumt sich selbst weg
    let work = tempfile::Builder::new().prefix(".openfileman-entpacken-").tempdir_in(dest)?;
    let out = work.path().join("inhalt");
    fs::create_dir(&out)?;
    let mut errors = unpack(path, &out, work.path(), password, meter)?;
    let mut top = fs::read_dir(&out)?.collect::<io::Result<Vec<_>>>()?;
    let source = match top.len() {
        0 => return Err(Problem::Text("Das Archiv ist leer.".into())),
        1 => top.remove(0).path(),
        _ => {
            let stem = crate::ops::split_ext(name).0;
            let holder = work.path().join("fertig");
            fs::create_dir(&holder)?;
            let named = holder.join(stem);
            fs::rename(&out, &named)?;
            named
        }
    };
    let uri = |p: &Path| gio::File::for_path(p).uri().to_string();
    let mut moved = Report::default();
    crate::transfer::move_quiet(id, &[uri(&source)], &uri(dest), meter.control, meter.updates, &mut moved);
    if let Some(Undo::Move { pairs }) = moved.undo {
        created.extend(pairs.into_iter().map(|(_, new)| new));
    }
    r.results.append(&mut moved.results);
    r.skipped += moved.skipped;
    r.cancelled |= moved.cancelled;
    r.errors.extend(errors.drain(..).chain(moved.errors).map(|e| format!("{name}: {e}")));
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ops::{Conflict, ConflictAction, Job, Queue, Resolution};

    fn uri(p: &Path) -> String {
        gio::File::for_path(p).uri().to_string()
    }

    fn extract(archive: &Path, dest: &Path, password: Option<&str>, answer: Option<ConflictAction>) -> (Report, Vec<Conflict>) {
        let (tx, rx) = async_channel::unbounded();
        let q = Queue::new(tx);
        q.push(Job::Extract {
            archives: vec![uri(archive)],
            dest: uri(dest),
            password: password.map(Into::into),
        });
        let mut asked = Vec::new();
        loop {
            match rx.recv_blocking().unwrap() {
                Update::Conflict { conflict, reply, .. } => {
                    asked.push(conflict);
                    reply.send(Resolution { action: answer.expect("unerwartete Frage"), all: false }).unwrap();
                }
                Update::Finished { report, .. } => return (report, asked),
                _ => {}
            }
        }
    }

    /// Im Ziel darf nie ein Arbeitsordner liegen bleiben.
    fn names(dir: &Path) -> Vec<String> {
        let mut v: Vec<_> =
            fs::read_dir(dir).unwrap().map(|e| e.unwrap().file_name().to_string_lossy().into_owned()).collect();
        v.sort();
        v
    }

    fn tar_with(f: impl FnOnce(&mut tar::Builder<Vec<u8>>)) -> Vec<u8> {
        let mut b = tar::Builder::new(Vec::new());
        f(&mut b);
        b.into_inner().unwrap()
    }

    fn add(b: &mut tar::Builder<Vec<u8>>, name: &str, data: &[u8], mode: u32) {
        let mut h = tar::Header::new_gnu();
        h.set_mode(mode);
        h.set_mtime(1_000_000_000);
        h.set_size(data.len() as u64);
        // Der Name direkt in den Kopf: `append_data` lehnt „..“ ab
        h.as_mut_bytes()[..name.len()].copy_from_slice(name.as_bytes());
        h.set_cksum();
        b.append(&h, data).unwrap();
    }

    fn add_link(b: &mut tar::Builder<Vec<u8>>, kind: tar::EntryType, name: &str, target: &str) {
        let mut h = tar::Header::new_gnu();
        h.set_entry_type(kind);
        h.set_mode(0o777);
        h.set_size(0);
        b.append_link(&mut h, name, target).unwrap();
    }

    #[test]
    fn one_folder_goes_straight_to_the_target() {
        let d = tempfile::tempdir().unwrap();
        let ziel = d.path().join("ziel");
        fs::create_dir(&ziel).unwrap();
        let data = tar_with(|b| {
            let mut h = tar::Header::new_gnu();
            h.set_entry_type(tar::EntryType::Directory);
            h.set_mode(0o500);
            h.set_mtime(1_000_000_000);
            h.set_size(0);
            b.append_data(&mut h, "paket/", io::empty()).unwrap();
            add(b, "paket/start.sh", b"#!/bin/sh", 0o4777);
            add_link(b, tar::EntryType::Symlink, "paket/link", "start.sh");
            add_link(b, tar::EntryType::Link, "paket/hart", "paket/start.sh");
        });
        let mut gz = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::fast());
        gz.write_all(&data).unwrap();
        let mut gz = gz.finish().unwrap();
        // Füllbytes am Ende stören nicht
        gz.extend([0; 100]);
        let a = d.path().join("x.tar.gz");
        fs::write(&a, gz).unwrap();
        let (r, _) = extract(&a, &ziel, None, None);
        assert!(r.errors.is_empty(), "{:?}", r.errors);
        assert_eq!(names(&ziel), ["paket"]);
        let p = ziel.join("paket");
        let m = fs::metadata(p.join("start.sh")).unwrap();
        assert_eq!(m.permissions().mode() & 0o7777, 0o775);
        let old = time(1_000_000_000).unwrap();
        assert_eq!(m.modified().unwrap(), old);
        assert_eq!(fs::metadata(&p).unwrap().modified().unwrap(), old);
        assert_eq!(fs::metadata(&p).unwrap().permissions().mode() & 0o777, 0o700);
        assert_eq!(fs::read_link(p.join("link")).unwrap(), Path::new("start.sh"));
        assert_eq!(fs::read(p.join("hart")).unwrap(), b"#!/bin/sh");
        assert_eq!(r.undo, Some(Undo::Copy { uris: vec![uri(&p)] }));
    }

    #[test]
    fn several_entries_get_a_folder_and_conflicts_are_asked() {
        let d = tempfile::tempdir().unwrap();
        let a = d.path().join("Urlaub.zip");
        let mut z = zip::ZipWriter::new(File::create(&a).unwrap());
        let o = zip::write::SimpleFileOptions::default();
        for (n, t) in [("ä.txt", "neu"), ("unter\\b.txt", "b")] {
            z.start_file(n, o).unwrap();
            z.write_all(t.as_bytes()).unwrap();
        }
        z.finish().unwrap();
        let (r, asked) = extract(&a, d.path(), None, None);
        assert!(r.errors.is_empty() && asked.is_empty(), "{:?}", r.errors);
        assert_eq!(names(d.path()), ["Urlaub", "Urlaub.zip"]);
        let dir = d.path().join("Urlaub");
        assert_eq!(names(&dir), ["unter", "ä.txt"]);
        // Noch einmal: der Ordner wird zusammengeführt, je Datei eine Frage
        fs::write(dir.join("ä.txt"), "von mir").unwrap();
        fs::remove_dir_all(dir.join("unter")).unwrap();
        let (r, asked) = extract(&a, d.path(), None, Some(ConflictAction::Skip));
        assert_eq!((asked.len(), r.skipped), (1, 1));
        assert_eq!(fs::read_to_string(dir.join("ä.txt")).unwrap(), "von mir");
        assert_eq!(fs::read_to_string(dir.join("unter/b.txt")).unwrap(), "b");
        // Nichts davon ist ganz neu, also auch nichts zum Wegräumen
        assert_eq!(r.undo, None);
        let (_, asked) = extract(&a, d.path(), None, Some(ConflictAction::Replace));
        assert_eq!(asked.len(), 2);
        assert_eq!(fs::read_to_string(dir.join("ä.txt")).unwrap(), "neu");
    }

    #[test]
    fn nothing_escapes_the_target() {
        let d = tempfile::tempdir().unwrap();
        let ziel = d.path().join("ziel");
        let fremd = d.path().join("fremd");
        fs::create_dir(&ziel).unwrap();
        fs::create_dir(&fremd).unwrap();
        fs::write(fremd.join("geheim"), "alt").unwrap();
        let data = tar_with(|b| {
            add(b, "../fremd/a", b"1", 0o644);
            add(b, "/absolut", b"2", 0o644);
            // Erst eine Verknüpfung nach draußen, dann durch sie hindurch schreiben
            add_link(b, tar::EntryType::Symlink, "weg", fremd.to_str().unwrap());
            add(b, "weg/geheim", b"neu", 0o644);
            add_link(b, tar::EntryType::Link, "hart", "weg/geheim");
        });
        let a = d.path().join("böse.tar");
        fs::write(&a, data).unwrap();
        let (r, _) = extract(&a, &ziel, None, None);
        assert_eq!(names(&fremd), ["geheim"]);
        assert_eq!(fs::read_to_string(fremd.join("geheim")).unwrap(), "alt");
        let dir = ziel.join("böse");
        assert_eq!(fs::read_to_string(dir.join("absolut")).unwrap(), "2");
        assert_eq!(fs::read_to_string(dir.join("weg/geheim")).unwrap(), "neu");
        assert!(r.errors.iter().any(|e| e.contains("führt aus dem Ordner")), "{:?}", r.errors);
    }

    #[test]
    fn broken_archives_leave_nothing_behind() {
        let d = tempfile::tempdir().unwrap();
        let ziel = d.path().join("ziel");
        fs::create_dir(&ziel).unwrap();
        let mut gz = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::none());
        gz.write_all(&tar_with(|b| add(b, "a", &[7; 3000], 0o644))).unwrap();
        let gz = gz.finish().unwrap();
        let mut flipped = gz.clone();
        flipped[2000] ^= 1;
        for (name, data) in [("halb.tgz", &gz[..2500]), ("gekippt.tgz", &flipped[..]), ("leer.zip", b"PK kaputt")] {
            let a = d.path().join(name);
            fs::write(&a, data).unwrap();
            let (r, _) = extract(&a, &ziel, None, None);
            assert_eq!(r.errors.len(), 1, "{name}");
            assert!(r.errors[0].contains("beschädigt") && r.done.is_empty(), "{:?}", r.errors);
            assert!(names(&ziel).is_empty(), "{name}");
        }
    }

    #[test]
    fn single_packed_file() {
        let d = tempfile::tempdir().unwrap();
        // Zwei Stücke hintereinander
        let pack = |t: &[u8]| ruzstd::encoding::compress_to_vec(t, ruzstd::encoding::CompressionLevel::Fastest);
        let a = d.path().join("brief.txt.zst");
        fs::write(&a, [pack(b"erster "), pack(b"zweiter")].concat()).unwrap();
        let (r, _) = extract(&a, d.path(), None, None);
        assert!(r.errors.is_empty(), "{:?}", r.errors);
        assert_eq!(fs::read_to_string(d.path().join("brief.txt")).unwrap(), "erster zweiter");
    }

    #[test]
    fn password_via_7z() {
        if glib::find_program_in_path("7z").is_none() || glib::find_program_in_path("bwrap").is_none() {
            return;
        }
        let d = tempfile::tempdir().unwrap();
        let src = d.path().join("q");
        fs::create_dir(&src).unwrap();
        fs::write(src.join("a.txt"), "hallo").unwrap();
        fs::write(src.join("b.txt"), "welt").unwrap();
        for (name, args) in [("x.7z", &["-mhe=on"][..]), ("y.zip", &["-mem=AES256"]), ("z.zip", &[])] {
            let a = d.path().join(name);
            let ok = std::process::Command::new("7z")
                .args(["a", "-pge heim"])
                .args(args)
                .arg(&a)
                .arg(".")
                .current_dir(&src)
                .stdout(Stdio::null())
                .status()
                .unwrap();
            assert!(ok.success());
            let ziel = d.path().join(format!("ziel-{name}"));
            fs::create_dir(&ziel).unwrap();
            for wrong in [None, Some("falsch")] {
                let (r, _) = extract(&a, &ziel, wrong, None);
                assert_eq!(r.locked, [uri(&a)], "{name} {wrong:?} {:?}", r.errors);
                assert!(names(&ziel).is_empty());
            }
            let (r, _) = extract(&a, &ziel, Some("ge heim"), None);
            assert!(r.errors.is_empty() && r.locked.is_empty(), "{name} {:?}", r.errors);
            assert_eq!(fs::read_to_string(ziel.join(&name[..1]).join("a.txt")).unwrap(), "hallo");
        }
    }

    #[test]
    fn cancel_leaves_nothing_behind() {
        let d = tempfile::tempdir().unwrap();
        let ziel = d.path().join("ziel");
        fs::create_dir(&ziel).unwrap();
        let mut gz = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::none());
        io::copy(&mut io::repeat(7).take(400 << 20), &mut gz).unwrap();
        let a = d.path().join("gross.bin.gz");
        fs::write(&a, gz.finish().unwrap()).unwrap();
        let (tx, rx) = async_channel::unbounded();
        let q = Queue::new(tx);
        let id = q.push(Job::Extract { archives: vec![uri(&a)], dest: uri(&ziel), password: None });
        loop {
            match rx.recv_blocking().unwrap() {
                Update::Progress(p) if p.bytes_done > 0 => q.cancel(id),
                Update::Finished { report, .. } => {
                    assert!(report.cancelled && report.errors.is_empty() && report.done.is_empty());
                    break;
                }
                _ => {}
            }
        }
        assert!(names(&ziel).is_empty());
    }

    #[test]
    fn percent_of_7z() {
        assert_eq!(last_percent(b"\x08\x08 12% 3 - a\x08\x08 45% 7"), Some(45));
        assert_eq!(last_percent(b"nichts"), None);
        assert_eq!(last_percent(b"%"), None);
    }
}
