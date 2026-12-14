//! Papierkorb (Schritt 7.1): Ursprungsort und Löschdatum, Wiederherstellen, Leeren, Belegung.
//!
//! Gelesen und gelöscht wird über `trash:///` (gvfs): darin stecken auch die Papierkörbe eingesteckter Datenträger.
//! Zurückgeholt wird auf der Platte selbst (`…/Trash/files/Name` an den alten Ort, danach die Angabe
//! `…/Trash/info/Name.trashinfo` weg, wie es die Papierkorb-Festlegung von freedesktop.org vorsieht). So gelten dieselben
//! Regeln wie beim Verschieben: Zusammenführen von Ordnern, Konfliktfrage, Abbruch.

use std::ffi::{CStr, OsStr};
use std::os::unix::ffi::OsStrExt;
use std::path::{Path, PathBuf};
use std::sync::atomic::AtomicBool;

use dm_i18n::tr;
use gio::glib::translate::ToGlibPtr;
use gio::prelude::*;

use crate::ops::{Control, JobId, Progress, Report, Undo, Update, file, label};

/// Wurzel des Papierkorbs
pub const ROOT: &str = "trash:///";

/// Woher ein Eintrag des Papierkorbs stammt.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Trashed {
    /// Voller Pfad vor dem Löschen
    pub from: PathBuf,
    /// Gelöscht, in Unix-Sekunden (0 = unbekannt)
    pub when: i64,
}

/// Aus den Attributen `trash::orig-path` und `trash::deletion-date`.
pub(crate) fn trashed(info: &gio::FileInfo) -> Option<Trashed> {
    // Pfade sind Bytes, nicht unbedingt UTF-8: deshalb ohne den Umweg über eine Zeichenkette
    let raw = unsafe { gio::ffi::g_file_info_get_attribute_byte_string(info.to_glib_none().0, c"trash::orig-path".as_ptr()) };
    if raw.is_null() {
        return None;
    }
    let from = PathBuf::from(OsStr::from_bytes(unsafe { CStr::from_ptr(raw) }.to_bytes()));
    Some(Trashed { from, when: info.deletion_date().map_or(0, |d| d.to_unix()) })
}

/// Liegt `path` direkt in einem Papierkorb (`…/Trash/files/Name`, `…/.Trash-1000/files/Name`)? Dann die zugehörige Angabe.
fn info_of(path: &Path) -> Option<PathBuf> {
    let files = path.parent()?;
    let trash = files.parent()?;
    let name = |p: &Path| p.file_name().map(|n| n.as_bytes().to_vec()).unwrap_or_default();
    let own = name(trash) == b"Trash" || name(trash).starts_with(b".Trash-");
    // „/media/…/.Trash/1000/files“
    let shared = trash.parent().is_some_and(|p| name(p) == b".Trash");
    if name(files) != b"files" || !(own || shared) {
        return None;
    }
    let mut info = path.file_name()?.to_os_string();
    info.push(".trashinfo");
    Some(trash.join("info").join(info))
}

/// Ein Eintrag hat den Papierkorb verlassen: auch seine Angabe entfernen, sonst bleibt sie unsichtbar liegen.
pub(crate) fn forget(f: &gio::File) {
    if let Some(p) = f.path()
        && std::fs::symlink_metadata(&p).is_err()
        && let Some(info) = info_of(&p)
    {
        let _ = std::fs::remove_file(info);
    }
}

/// Wiederherstellen: was im Papierkorb liegt (auf der Platte) und wohin es gehört.
struct Item {
    uri: String,
    real: gio::File,
    from: PathBuf,
}

pub(crate) fn restore(id: JobId, uris: &[String], control: &Control, updates: &async_channel::Sender<Update>, r: &mut Report) {
    let mut items = Vec::new();
    for uri in uris {
        let f = file(uri);
        let info = f.query_info(
            "standard::target-uri,trash::orig-path,trash::deletion-date",
            gio::FileQueryInfoFlags::NOFOLLOW_SYMLINKS,
            None::<&gio::Cancellable>,
        );
        let found = info.ok().and_then(|i| Some((i.attribute_string("standard::target-uri")?, trashed(&i)?.from)));
        match found {
            Some((real, from)) => items.push(Item { uri: uri.clone(), real: file(&real), from }),
            None => r.errors.push(format!("{}: {}", label(&f), tr!("error-no-origin"))),
        }
    }
    restore_items(id, items, control, updates, r);
}

fn restore_items(id: JobId, items: Vec<Item>, control: &Control, updates: &async_channel::Sender<Update>, r: &mut Report) {
    // Fehlende Ordner wieder anlegen; gemerkt, damit Rückgängig sie (leer) wieder entfernt
    let mut made: Vec<PathBuf> = Vec::new();
    let mut pairs = Vec::new();
    let mut kept = Vec::new();
    for it in items {
        let Some(parent) = it.from.parent() else { continue };
        match make_dirs(parent) {
            Ok(new) => made.extend(new),
            Err(e) => {
                let name = it.from.file_name().unwrap_or_default().to_string_lossy();
                let e = crate::transfer::io_error(e);
                let reason = tr!("error-parent", place = parent.display().to_string(), error = e.message());
                r.errors.push(format!("{name}: {reason}"));
                continue;
            }
        }
        pairs.push((it.real.clone(), gio::File::for_path(&it.from)));
        kept.push(it);
    }
    let landed = crate::transfer::move_exact(id, &pairs, control, updates, r);
    let mut fresh = Vec::new();
    for (it, l) in kept.iter().zip(landed) {
        let Some(l) = l else { continue };
        forget(&it.real);
        r.done.push(it.uri.clone());
        r.results.push(l.uri.clone());
        if l.fresh {
            fresh.push(l.uri);
        }
    }
    let dirs = keep_used(made);
    if !fresh.is_empty() {
        r.undo = Some(Undo::Restore { uris: fresh, dirs });
    }
}

/// Fehlende Ordner bis `dir` anlegen; gibt die neuen zurück, die äußeren zuerst.
pub(crate) fn make_dirs(dir: &Path) -> std::io::Result<Vec<PathBuf>> {
    let mut missing: Vec<PathBuf> =
        dir.ancestors().take_while(|p| std::fs::symlink_metadata(p).is_err()).map(Path::to_path_buf).collect();
    missing.reverse();
    std::fs::create_dir_all(dir)?;
    Ok(missing)
}

/// Übersprungen oder misslungen: eigens angelegte Ordner nicht leer stehen lassen (geht nur, wenn sie leer sind).
/// Gibt die gebliebenen als URI zurück.
pub(crate) fn keep_used(mut made: Vec<PathBuf>) -> Vec<String> {
    for d in made.iter().rev() {
        let _ = std::fs::remove_dir(d);
    }
    made.retain(|d| std::fs::symlink_metadata(d).is_ok());
    made.iter().map(|d| gio::File::for_path(d).uri().to_string()).collect()
}

/// Rückgängig für das Wiederherstellen: wieder in den Papierkorb, eigens angelegte Ordner weg (wenn leer).
pub(crate) fn undo_restore(uris: &[String], dirs: &[String], r: &mut Report) {
    crate::ops::trash_back(uris, r);
    for d in dirs.iter().rev() {
        if let Some(p) = file(d).path() {
            let _ = std::fs::remove_dir(p);
        }
    }
}

/// Alles im Papierkorb endgültig löschen.
pub(crate) fn empty(id: JobId, control: &Control, updates: &async_channel::Sender<Update>, r: &mut Report) {
    let root = file(ROOT);
    let names: Vec<PathBuf> =
        match root.enumerate_children("standard::name", gio::FileQueryInfoFlags::NOFOLLOW_SYMLINKS, None::<&gio::Cancellable>) {
            Ok(en) => std::iter::from_fn(|| en.next_file(None::<&gio::Cancellable>).ok().flatten()).map(|i| i.name()).collect(),
            Err(e) => {
                r.errors.push(tr!("error-trash-unreadable", error = e.message()));
                return;
            }
        };
    for (i, name) in names.iter().enumerate() {
        if control.cancelled() {
            r.cancelled = true;
            break;
        }
        let f = root.child(name);
        let _ = updates.send_blocking(Update::Progress(Progress {
            id,
            items_done: i as u64,
            items_total: names.len() as u64,
            current: label(&f),
            ..Progress::default()
        }));
        match f.delete(None::<&gio::Cancellable>) {
            Ok(()) => r.done.push(f.uri().to_string()),
            // Inzwischen anderswo gelöscht oder zurückgeholt
            Err(e) if e.matches(gio::IOErrorEnum::NotFound) => {}
            Err(e) => r.errors.push(format!("{}: {}", label(&f), e.message())),
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Total {
    pub items: u64,
    pub bytes: u64,
}

/// Was der Papierkorb belegt (Ordner samt Inhalt). Blockiert; in einem Hintergrund-Thread aufrufen.
pub fn total(cancel: &AtomicBool) -> Total {
    let mut t = Total::default();
    let Ok(en) = file(ROOT).enumerate_children(
        "standard::name,standard::type,standard::size,standard::target-uri",
        gio::FileQueryInfoFlags::NOFOLLOW_SYMLINKS,
        None::<&gio::Cancellable>,
    ) else {
        return t;
    };
    let mut dirs = Vec::new();
    while let Ok(Some(info)) = en.next_file(None::<&gio::Cancellable>) {
        t.items += 1;
        match info.attribute_string("standard::target-uri") {
            Some(real) if info.file_type() == gio::FileType::Directory => dirs.push(file(&real)),
            _ => t.bytes += info.size().max(0) as u64,
        }
    }
    t.bytes += crate::usage::count(&dirs, cancel, |_| {}).bytes;
    t
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ops::{Conflict, ConflictAction, Resolution};

    /// Papierkorb nachbauen: (Name darin, alter Ort)
    fn put(trash: &Path, name: &str, from: &Path, text: &str) -> Item {
        std::fs::create_dir_all(trash.join("files")).unwrap();
        std::fs::create_dir_all(trash.join("info")).unwrap();
        std::fs::write(trash.join("files").join(name), text).unwrap();
        std::fs::write(trash.join("info").join(format!("{name}.trashinfo")), "[Trash Info]\n").unwrap();
        item(trash, name, from)
    }

    fn item(trash: &Path, name: &str, from: &Path) -> Item {
        Item {
            uri: format!("trash:///{name}"),
            real: gio::File::for_path(trash.join("files").join(name)),
            from: from.to_path_buf(),
        }
    }

    fn run(items: Vec<Item>, answer: Option<ConflictAction>) -> (Report, Vec<Conflict>) {
        let (tx, rx) = async_channel::unbounded();
        let t = std::thread::spawn(move || {
            let mut seen = Vec::new();
            while let Ok(u) = rx.recv_blocking() {
                if let Update::Conflict { conflict, reply, .. } = u {
                    seen.push(conflict);
                    reply.send(Resolution { action: answer.expect("keine Frage erwartet"), all: false }).unwrap();
                }
            }
            seen
        });
        let mut r = Report::default();
        restore_items(0, items, &Control::default(), &tx, &mut r);
        drop(tx);
        (r, t.join().unwrap())
    }

    #[test]
    fn angabe_zum_eintrag() {
        let i = |p: &str| info_of(Path::new(p)).map(|p| p.display().to_string());
        assert_eq!(i("/h/.local/share/Trash/files/a.txt").as_deref(), Some("/h/.local/share/Trash/info/a.txt.trashinfo"));
        assert_eq!(i("/media/stick/.Trash-1000/files/a").as_deref(), Some("/media/stick/.Trash-1000/info/a.trashinfo"));
        assert_eq!(i("/media/stick/.Trash/1000/files/a").as_deref(), Some("/media/stick/.Trash/1000/info/a.trashinfo"));
        assert_eq!(i("/h/Projekt/files/a.txt"), None, "gewöhnlicher Ordner „files“");
        assert_eq!(i("/h/.local/share/Trash/files/Ordner/a.txt"), None, "nur die oberste Ebene hat Angaben");
    }

    #[test]
    fn wiederherstellen_legt_ordner_an_und_raeumt_auf() {
        let dir = tempfile::tempdir().unwrap();
        let (trash, home) = (dir.path().join("Trash"), dir.path().join("home"));
        std::fs::create_dir(&home).unwrap();
        let from = home.join("Dokumente/Verein/brief.txt");
        // Im Papierkorb kann der Name abweichen
        let (r, asked) = run(vec![put(&trash, "brief.2.txt", &from, "alt")], None);
        assert!(r.errors.is_empty() && asked.is_empty(), "{:?}", r.errors);
        assert_eq!(std::fs::read_to_string(&from).unwrap(), "alt");
        assert!(!trash.join("info/brief.2.txt.trashinfo").exists(), "Angabe bleibt nicht liegen");
        assert_eq!(r.done, ["trash:///brief.2.txt"]);
        let Some(Undo::Restore { uris, dirs }) = r.undo else { panic!("Rückgängig fehlt") };
        assert_eq!(uris, r.results);
        assert_eq!(dirs.len(), 2, "Dokumente und Verein waren neu: {dirs:?}");
    }

    #[test]
    fn gleicher_name_fragt_nach() {
        let dir = tempfile::tempdir().unwrap();
        let (trash, home) = (dir.path().join("Trash"), dir.path().join("home"));
        std::fs::create_dir(&home).unwrap();
        let from = home.join("brief.txt");
        std::fs::write(&from, "neu").unwrap();

        let (r, asked) = run(vec![put(&trash, "brief.3.txt", &from, "alt")], Some(ConflictAction::Skip));
        assert_eq!(asked[0].name, "brief.txt", "gefragt wird mit dem ursprünglichen Namen");
        assert!(r.done.is_empty() && r.skipped == 1 && r.undo.is_none());
        assert!(trash.join("files/brief.3.txt").exists() && trash.join("info/brief.3.txt.trashinfo").exists());

        let (r, _) = run(vec![item(&trash, "brief.3.txt", &from)], Some(ConflictAction::KeepBoth));
        assert_eq!(std::fs::read_to_string(home.join("brief (2).txt")).unwrap(), "alt");
        assert_eq!(std::fs::read_to_string(&from).unwrap(), "neu");
        assert!(r.undo.is_some());

        let (r, _) = run(vec![put(&trash, "brief.txt", &from, "älter")], Some(ConflictAction::Replace));
        assert_eq!(std::fs::read_to_string(&from).unwrap(), "älter");
        assert!(r.undo.is_none(), "Ersetztes kommt nicht zurück");
        assert!(!trash.join("info/brief.txt.trashinfo").exists());
    }

    #[test]
    fn ordner_werden_zusammengefuehrt() {
        let dir = tempfile::tempdir().unwrap();
        let (trash, home) = (dir.path().join("Trash"), dir.path().join("home"));
        put(&trash, "x", &home, "");
        std::fs::create_dir_all(trash.join("files/Fotos/a")).unwrap();
        std::fs::write(trash.join("files/Fotos/a/1.png"), "1").unwrap();
        std::fs::write(trash.join("info/Fotos.trashinfo"), "").unwrap();
        std::fs::create_dir_all(home.join("Fotos/a")).unwrap();
        std::fs::write(home.join("Fotos/a/2.png"), "2").unwrap();
        let (r, asked) = run(vec![item(&trash, "Fotos", &home.join("Fotos"))], None);
        assert!(r.errors.is_empty() && asked.is_empty(), "{:?}", r.errors);
        assert!(home.join("Fotos/a/1.png").exists() && home.join("Fotos/a/2.png").exists());
        assert!(!trash.join("files/Fotos").exists() && !trash.join("info/Fotos.trashinfo").exists());
        assert!(r.undo.is_none(), "zusammengeführt: kein Rückgängig");
    }

    #[test]
    fn uebersprungenes_hinterlaesst_keine_leeren_ordner() {
        let dir = tempfile::tempdir().unwrap();
        let (trash, home) = (dir.path().join("Trash"), dir.path().join("home"));
        std::fs::create_dir(&home).unwrap();
        // Schon weg, bevor wiederhergestellt wird
        let gone = item(&trash, "weg.txt", &home.join("neu/unter/weg.txt"));
        let (r, _) = run(vec![gone], None);
        assert_eq!(r.errors.len(), 1);
        assert!(!home.join("neu").exists());
    }
}
