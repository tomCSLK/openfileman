//! Komprimieren (Schritt 2.4): ausgewählte Dateien und Ordner in ein Archiv (ZIP, TAR.GZ, TAR.XZ), als Auftrag
//! in der Warteschlange mit Fortschritt, Pause und Abbruch. Geschrieben wird in eine Teildatei daneben, erst am
//! Ende kommt der richtige Name; bei Abbruch oder Fehler bleibt nichts liegen.
//!
//! Nur lokale Pfade (dazu zählen auch per gvfs eingebundene Netzlaufwerke mit FUSE-Pfad). Verknüpfungen werden
//! als Verknüpfung gespeichert, nicht verfolgt; Rechte und Änderungszeit kommen mit.

use std::io::{self, Read, Write};
use std::os::unix::fs::MetadataExt;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use gio::glib;
use gio::prelude::*;

use crate::ops::{Control, JobId, Progress, Report, Undo, Update};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ArchiveFormat {
    Zip,
    TarGz,
    TarXz,
}

impl ArchiveFormat {
    pub const ALL: [ArchiveFormat; 3] = [ArchiveFormat::Zip, ArchiveFormat::TarGz, ArchiveFormat::TarXz];

    pub fn ext(self) -> &'static str {
        match self {
            ArchiveFormat::Zip => ".zip",
            ArchiveFormat::TarGz => ".tar.gz",
            ArchiveFormat::TarXz => ".tar.xz",
        }
    }

    /// Für die Auswahl im Dialog
    pub fn label(self) -> &'static str {
        match self {
            ArchiveFormat::Zip => ".zip – läuft überall, auch unter Windows",
            ArchiveFormat::TarGz => ".tar.gz – üblich unter Linux",
            ArchiveFormat::TarXz => ".tar.xz – kleiner, dauert länger",
        }
    }
}

enum Kind {
    File(u64),
    Dir,
    Link(PathBuf),
}

struct Item {
    path: PathBuf,
    /// Pfad im Archiv, mit „/“
    name: String,
    kind: Kind,
    mode: u32,
    mtime: i64,
}

/// Höchstens so oft eine Fortschrittsmeldung.
const PROGRESS_EVERY: Duration = Duration::from_millis(100);

struct Reporter<'a> {
    control: &'a Control,
    updates: &'a async_channel::Sender<Update>,
    p: Progress,
    last: Instant,
}

impl Reporter<'_> {
    fn send(&mut self, force: bool) {
        if force || self.last.elapsed() >= PROGRESS_EVERY {
            self.last = Instant::now();
            let _ = self.updates.send_blocking(Update::Progress(self.p.clone()));
        }
    }

    /// Warten, solange pausiert; Abbruch als Fehler.
    fn checkpoint(&self) -> io::Result<()> {
        while self.control.paused() && !self.control.cancelled() {
            std::thread::sleep(Duration::from_millis(100));
        }
        if self.control.cancelled() { Err(io::Error::other("abgebrochen")) } else { Ok(()) }
    }
}

/// Liest und meldet dabei Fortschritt; hält bei Pause an, bricht bei Abbruch ab.
struct Counting<'r, 'a, R> {
    inner: R,
    rep: &'r mut Reporter<'a>,
}

impl<R: Read> Read for Counting<'_, '_, R> {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        self.rep.checkpoint()?;
        let n = self.inner.read(buf)?;
        self.rep.p.bytes_done += n as u64;
        self.rep.send(false);
        Ok(n)
    }
}

fn collect(path: &Path, name: String, out: &mut Vec<Item>, total: &mut u64) -> io::Result<()> {
    let m = std::fs::symlink_metadata(path)?;
    let ft = m.file_type();
    let kind = if ft.is_symlink() {
        Kind::Link(std::fs::read_link(path)?)
    } else if ft.is_dir() {
        Kind::Dir
    } else if ft.is_file() {
        *total += m.len();
        Kind::File(m.len())
    } else {
        // Geräte, Sockets, Pipes: nicht ins Archiv
        return Ok(());
    };
    let dir = matches!(kind, Kind::Dir);
    out.push(Item { path: path.to_path_buf(), name: name.clone(), kind, mode: m.mode() & 0o7777, mtime: m.mtime() });
    if dir {
        let mut children: Vec<_> = std::fs::read_dir(path)?.filter_map(Result::ok).map(|e| e.file_name()).collect();
        children.sort();
        for c in children {
            collect(&path.join(&c), format!("{name}/{}", c.to_string_lossy()), out, total)?;
        }
    }
    Ok(())
}

fn zip_time(mtime: i64) -> zip::DateTime {
    glib::DateTime::from_unix_local(mtime)
        .ok()
        .and_then(|t| {
            zip::DateTime::from_date_and_time(
                t.year() as u16,
                t.month() as u8,
                t.day_of_month() as u8,
                t.hour() as u8,
                t.minute() as u8,
                t.second() as u8,
            )
            .ok()
        })
        .unwrap_or_default()
}

fn write_zip(file: std::fs::File, items: &[Item], rep: &mut Reporter) -> io::Result<()> {
    let mut z = zip::ZipWriter::new(io::BufWriter::new(file));
    for it in items {
        rep.checkpoint()?;
        rep.p.current = it.name.clone();
        let opts = zip::write::SimpleFileOptions::default()
            .compression_method(zip::CompressionMethod::Deflated)
            .unix_permissions(it.mode)
            .last_modified_time(zip_time(it.mtime));
        match &it.kind {
            Kind::Dir => z.add_directory(format!("{}/", it.name), opts).map_err(io::Error::other)?,
            Kind::Link(t) => z.add_symlink(&it.name, t.to_string_lossy(), opts).map_err(io::Error::other)?,
            Kind::File(size) => {
                z.start_file(&it.name, opts.large_file(*size >= u32::MAX as u64)).map_err(io::Error::other)?;
                let f = std::fs::File::open(&it.path)?;
                io::copy(&mut Counting { inner: f, rep: &mut *rep }, &mut z)?;
            }
        }
        rep.p.items_done += 1;
    }
    z.finish().map_err(io::Error::other)?.flush()
}

fn write_tar<W: Write>(w: W, items: &[Item], rep: &mut Reporter) -> io::Result<W> {
    let mut b = tar::Builder::new(w);
    b.follow_symlinks(false);
    for it in items {
        rep.checkpoint()?;
        rep.p.current = it.name.clone();
        let mut h = tar::Header::new_gnu();
        h.set_mode(it.mode);
        h.set_mtime(it.mtime.max(0) as u64);
        match &it.kind {
            Kind::Dir => {
                h.set_entry_type(tar::EntryType::Directory);
                h.set_size(0);
                b.append_data(&mut h, format!("{}/", it.name), io::empty())?;
            }
            Kind::Link(t) => {
                h.set_entry_type(tar::EntryType::Symlink);
                h.set_size(0);
                b.append_link(&mut h, &it.name, t)?;
            }
            Kind::File(size) => {
                h.set_entry_type(tar::EntryType::Regular);
                h.set_size(*size);
                let f = std::fs::File::open(&it.path)?;
                // Genau `size` Bytes, auch wenn die Datei inzwischen gewachsen ist
                b.append_data(&mut h, &it.name, Counting { inner: f.take(*size), rep: &mut *rep })?;
            }
        }
        rep.p.items_done += 1;
    }
    b.into_inner()
}

fn write(format: ArchiveFormat, file: std::fs::File, items: &[Item], rep: &mut Reporter) -> io::Result<()> {
    match format {
        ArchiveFormat::Zip => write_zip(file, items, rep),
        ArchiveFormat::TarGz => {
            let gz = flate2::write::GzEncoder::new(io::BufWriter::new(file), flate2::Compression::default());
            write_tar(gz, items, rep)?.finish()?.flush()
        }
        ArchiveFormat::TarXz => {
            let xz = lzma_rust2::XzWriter::new(io::BufWriter::new(file), lzma_rust2::XzOptions::with_preset(6))?;
            write_tar(xz, items, rep)?.finish()?.flush()
        }
    }
}

/// `dest`: URI der neuen Archivdatei (gibt es sie schon, ist das ein Fehler; den Namen wählt die Oberfläche).
pub(crate) fn run(
    id: JobId,
    sources: &[String],
    dest: &str,
    format: ArchiveFormat,
    control: &Control,
    updates: &async_channel::Sender<Update>,
    r: &mut Report,
) {
    let dest_file = gio::File::for_uri(dest);
    let Some(dest_path) = dest_file.path() else {
        r.errors.push("Komprimieren geht nur mit lokalen Ordnern als Ziel".into());
        return;
    };
    let display = |p: &Path| p.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    if std::fs::symlink_metadata(&dest_path).is_ok() {
        r.errors.push(format!("{}: gibt es schon", display(&dest_path)));
        return;
    }
    let mut items = Vec::new();
    let mut total = 0;
    for uri in sources {
        let f = gio::File::for_uri(uri);
        let Some(p) = f.path() else {
            r.errors.push(format!("{}: nur lokale Dateien lassen sich komprimieren", crate::ops::label(&f)));
            return;
        };
        if let Err(e) = collect(&p, display(&p), &mut items, &mut total) {
            r.errors.push(format!("{}: {e}", display(&p)));
            return;
        }
    }
    let mut rep = Reporter {
        control,
        updates,
        p: Progress { id, items_total: items.len() as u64, bytes_total: total, ..Progress::default() },
        last: Instant::now(),
    };
    rep.send(true);
    let mut part_name = std::ffi::OsString::from(".");
    part_name.push(dest_path.file_name().unwrap_or_default());
    part_name.push(".dm-teil");
    let part = dest_path.with_file_name(part_name);
    let result = std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(&part)
        .and_then(|file| write(format, file, &items, &mut rep))
        .and_then(|()| {
            // Nicht über eine Datei, die inzwischen entstanden ist
            if std::fs::symlink_metadata(&dest_path).is_ok() {
                return Err(io::Error::new(io::ErrorKind::AlreadyExists, "gibt es inzwischen schon"));
            }
            std::fs::rename(&part, &dest_path)
        });
    rep.send(true);
    match result {
        Ok(()) => {
            r.done = sources.to_vec();
            r.results.push(dest.to_string());
            r.bytes = total;
            r.undo = Some(Undo::Create { uri: dest.to_string() });
        }
        Err(e) => {
            let _ = std::fs::remove_file(&part);
            if control.cancelled() {
                r.cancelled = true;
            } else {
                r.errors.push(format!("{}: {e}", display(&dest_path)));
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ops::{Job, Queue};

    fn uri(p: &Path) -> String {
        gio::File::for_path(p).uri().to_string()
    }

    fn run_job(job: Job) -> Report {
        let (tx, rx) = async_channel::unbounded();
        let q = Queue::new(tx);
        q.push(job);
        loop {
            if let Update::Finished { report, .. } = rx.recv_blocking().unwrap() {
                return report;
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
    fn zip_mit_ordner_und_verknuepfung() {
        let dir = tempfile::tempdir().unwrap();
        tree(dir.path());
        let dest = dir.path().join("archiv.zip");
        let job = Job::Compress {
            sources: vec![uri(&dir.path().join("ordner")), uri(&dir.path().join("einzeln.txt"))],
            dest: uri(&dest),
            format: ArchiveFormat::Zip,
        };
        let r = run_job(job);
        assert!(r.errors.is_empty(), "{:?}", r.errors);
        assert_eq!(r.undo, Some(Undo::Create { uri: uri(&dest) }));
        // Mit dem Systemprogramm prüfen, wenn vorhanden; sonst wenigstens die Signatur
        let bytes = std::fs::read(&dest).unwrap();
        assert_eq!(&bytes[..4], b"PK\x03\x04");
        if let Ok(out) = std::process::Command::new("unzip").arg("-l").arg(&dest).output() {
            let list = String::from_utf8_lossy(&out.stdout);
            for n in ["ordner/", "ordner/a.txt", "ordner/unter/b.bin", "ordner/link", "einzeln.txt"] {
                assert!(list.contains(n), "{n} fehlt in\n{list}");
            }
        }
        assert_eq!(std::fs::read_dir(dir.path()).unwrap().count(), 3, "keine Teildatei übrig");
    }

    #[test]
    fn tar_gz_und_xz_entpacken_sich_wieder() {
        for format in [ArchiveFormat::TarGz, ArchiveFormat::TarXz] {
            let dir = tempfile::tempdir().unwrap();
            tree(dir.path());
            let dest = dir.path().join(format!("archiv{}", format.ext()));
            let job = Job::Compress { sources: vec![uri(&dir.path().join("ordner"))], dest: uri(&dest), format };
            let r = run_job(job);
            assert!(r.errors.is_empty(), "{format:?}: {:?}", r.errors);
            let out = tempfile::tempdir().unwrap();
            let ok = std::process::Command::new("tar").arg("-xf").arg(&dest).arg("-C").arg(out.path()).status().unwrap();
            assert!(ok.success(), "{format:?}: tar konnte nicht entpacken");
            assert_eq!(std::fs::read_to_string(out.path().join("ordner/a.txt")).unwrap(), "aaaa");
            assert_eq!(std::fs::read(out.path().join("ordner/unter/b.bin")).unwrap().len(), 100_000);
            assert_eq!(std::fs::read_link(out.path().join("ordner/link")).unwrap(), Path::new("a.txt"));
        }
    }

    #[test]
    fn vorhandenes_ziel_und_abbruch() {
        let dir = tempfile::tempdir().unwrap();
        tree(dir.path());
        let dest = dir.path().join("einzeln.txt");
        let r = run_job(Job::Compress {
            sources: vec![uri(&dir.path().join("ordner"))],
            dest: uri(&dest),
            format: ArchiveFormat::Zip,
        });
        assert_eq!(r.errors.len(), 1);
        assert_eq!(std::fs::read_to_string(&dest).unwrap(), "123", "nichts überschrieben");

        let (tx, rx) = async_channel::unbounded();
        let q = Queue::new(tx);
        q.pause_all(true);
        let id = q.push(Job::Compress {
            sources: vec![uri(&dir.path().join("ordner"))],
            dest: uri(&dir.path().join("neu.tar.gz")),
            format: ArchiveFormat::TarGz,
        });
        std::thread::sleep(Duration::from_millis(300));
        q.cancel(id);
        loop {
            if let Update::Finished { report, .. } = rx.recv_blocking().unwrap() {
                assert!(report.cancelled);
                break;
            }
        }
        let rest: Vec<_> = std::fs::read_dir(dir.path()).unwrap().map(|e| e.unwrap().file_name()).collect();
        assert_eq!(rest.len(), 2, "kein Archiv und keine Teildatei: {rest:?}");
    }
}
