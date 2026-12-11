//! Belegung eines Ordners zählen (Eigenschaften, Schritt 2.5): Dateien, Ordner, Bytes. Läuft im Hintergrund,
//! meldet Zwischenstände und lässt sich abbrechen. Verknüpfungen werden nicht verfolgt; Einträge, die sich
//! nicht lesen lassen, werden gezählt.

use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use gio::prelude::*;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Usage {
    pub files: u64,
    pub dirs: u64,
    pub bytes: u64,
    /// Ordner, die sich nicht lesen ließen
    pub unreadable: u64,
}

const REPORT_EVERY: Duration = Duration::from_millis(150);

/// Zählt alles unter `files` (der Ordner selbst zählt nicht mit, Dateien in `files` schon).
pub fn count(files: &[gio::File], cancel: &AtomicBool, mut report: impl FnMut(&Usage)) -> Usage {
    let mut u = Usage::default();
    let mut last = Instant::now();
    let mut stack: Vec<(gio::File, bool)> = files.iter().map(|f| (f.clone(), true)).collect();
    while let Some((f, top)) = stack.pop() {
        if cancel.load(Ordering::Relaxed) {
            break;
        }
        let Ok(info) = f.query_info(
            "standard::type,standard::size,standard::allocated-size",
            gio::FileQueryInfoFlags::NOFOLLOW_SYMLINKS,
            None::<&gio::Cancellable>,
        ) else {
            continue;
        };
        if info.file_type() != gio::FileType::Directory {
            u.files += 1;
            u.bytes += info.attribute_uint64("standard::size");
            continue;
        }
        if !top {
            u.dirs += 1;
        }
        match f.enumerate_children(
            "standard::name,standard::type,standard::size",
            gio::FileQueryInfoFlags::NOFOLLOW_SYMLINKS,
            None::<&gio::Cancellable>,
        ) {
            Ok(en) => {
                while let Ok(Some(child)) = en.next_file(None::<&gio::Cancellable>) {
                    if child.file_type() == gio::FileType::Directory {
                        stack.push((f.child(child.name()), false));
                    } else {
                        u.files += 1;
                        u.bytes += child.size().max(0) as u64;
                    }
                    if last.elapsed() >= REPORT_EVERY {
                        last = Instant::now();
                        report(&u);
                    }
                }
            }
            Err(_) => u.unreadable += 1,
        }
    }
    report(&u);
    u
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn zaehlt_ohne_verknuepfungen_zu_folgen() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::create_dir_all(dir.path().join("a/b")).unwrap();
        std::fs::write(dir.path().join("a/x"), vec![0u8; 1000]).unwrap();
        std::fs::write(dir.path().join("a/b/y"), vec![0u8; 24]).unwrap();
        std::os::unix::fs::symlink("/usr", dir.path().join("a/link")).unwrap();
        let u = count(&[gio::File::for_path(dir.path())], &AtomicBool::new(false), |_| {});
        // Dateien x, y und die Verknüpfung (Größe = Länge des Ziels „/usr“); Ordner a und b
        assert_eq!((u.files, u.dirs, u.bytes), (3, 2, 1028));
    }
}
