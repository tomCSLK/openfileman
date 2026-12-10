//! Unterordner für den Ordnerbaum der Seitenleiste: nur Ordner, natürlich sortiert, und je Ordner, ob er
//! selbst Unterordner hat (dann zeigt der Baum ein Dreieck). Läuft im Hintergrund-Thread.

use std::ffi::OsString;
use std::path::Path;

use crate::listing::Source;
use crate::sort::natural_cmp;

#[derive(Clone, Debug)]
pub struct DirNode {
    /// Name im Dateisystem
    pub name: OsString,
    /// Anzeigename
    pub display: String,
    /// Hat selbst Unterordner? `None`: unbekannt (Netz; der Baum zeigt dann ein Dreieck)
    pub has_children: Option<bool>,
}

/// Unterordner von `source`, versteckte nur mit `show_hidden`.
pub fn list_dirs(source: &Source, show_hidden: bool) -> Result<Vec<DirNode>, String> {
    let mut out = match source {
        Source::Local(dir) => local(dir, show_hidden)?,
        Source::Uri(uri) => remote(uri, show_hidden)?,
    };
    out.sort_by(|a, b| {
        natural_cmp(a.display.to_lowercase().as_bytes(), b.display.to_lowercase().as_bytes())
            .then_with(|| a.display.cmp(&b.display))
    });
    Ok(out)
}

fn hidden(name: &str) -> bool {
    name.starts_with('.') || name.ends_with('~')
}

/// Ordner, auch über einen Link (wie im Explorer); kaputte Links nicht.
fn is_dir(entry: &std::fs::DirEntry) -> bool {
    match entry.file_type() {
        Ok(t) if t.is_dir() => true,
        Ok(t) if t.is_symlink() => std::fs::metadata(entry.path()).is_ok_and(|m| m.is_dir()),
        _ => false,
    }
}

fn local(dir: &Path, show_hidden: bool) -> Result<Vec<DirNode>, String> {
    let rd = std::fs::read_dir(dir).map_err(|e| e.to_string())?;
    let mut out = Vec::new();
    for de in rd.flatten() {
        if !is_dir(&de) {
            continue;
        }
        let name = de.file_name();
        let display = name.to_string_lossy().into_owned();
        if !show_hidden && hidden(&display) {
            continue;
        }
        let has_children = Some(has_subdir(&de.path(), show_hidden));
        out.push(DirNode { name, display, has_children });
    }
    Ok(out)
}

/// Bricht beim ersten Unterordner ab; dank `d_type` meist ohne `stat`.
fn has_subdir(dir: &Path, show_hidden: bool) -> bool {
    let Ok(rd) = std::fs::read_dir(dir) else { return false };
    rd.flatten()
        .any(|de| (show_hidden || !hidden(&de.file_name().to_string_lossy())) && is_dir(&de))
}

fn remote(uri: &str, show_hidden: bool) -> Result<Vec<DirNode>, String> {
    use gio::prelude::*;
    let file = gio::File::for_uri(uri);
    let en = file
        .enumerate_children(
            "standard::name,standard::display-name,standard::type,standard::is-hidden",
            gio::FileQueryInfoFlags::NONE,
            None::<&gio::Cancellable>,
        )
        .map_err(|e| e.message().to_string())?;
    let mut out = Vec::new();
    while let Some(info) = en.next_file(None::<&gio::Cancellable>).map_err(|e| e.message().to_string())? {
        if !matches!(info.file_type(), gio::FileType::Directory | gio::FileType::Mountable) {
            continue;
        }
        let display = info.display_name().to_string();
        // Nicht jedes GVfs-Backend liefert „is-hidden“ (sonst meldet GIO bei jedem Eintrag einen Fehler)
        let flagged = info.has_attribute("standard::is-hidden") && info.is_hidden();
        if !show_hidden && (flagged || hidden(&display)) {
            continue;
        }
        out.push(DirNode { name: info.name().into_os_string(), display, has_children: None });
    }
    Ok(out)
}

/// [`list_dirs`] in einem eigenen Thread; das Ergebnis kommt über `tx`.
pub fn spawn_list_dirs(
    source: Source,
    show_hidden: bool,
    tx: async_channel::Sender<Result<Vec<DirNode>, String>>,
) {
    let _ = std::thread::Builder::new().name("ordnerbaum".into()).spawn(move || {
        let _ = tx.send_blocking(list_dirs(&source, show_hidden));
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn nur_ordner_sortiert_mit_unterordner_angabe() {
        let dir = tempfile::tempdir().unwrap();
        let p = dir.path();
        for d in ["b10", "b9", "Alpha/innen", "leer", ".versteckt"] {
            std::fs::create_dir_all(p.join(d)).unwrap();
        }
        std::fs::write(p.join("datei.txt"), b"x").unwrap();
        std::fs::write(p.join("leer/nur-datei.txt"), b"x").unwrap();
        #[cfg(unix)]
        std::os::unix::fs::symlink(p.join("Alpha"), p.join("link-auf-alpha")).unwrap();

        let src = Source::Local(p.to_path_buf());
        let out = list_dirs(&src, false).unwrap();
        let names: Vec<_> = out.iter().map(|n| n.display.as_str()).collect();
        assert_eq!(names, ["Alpha", "b9", "b10", "leer", "link-auf-alpha"]);
        assert_eq!(out[0].has_children, Some(true));
        assert_eq!(out[3].has_children, Some(false), "nur eine Datei darin");
        assert!(list_dirs(&src, true).unwrap().iter().any(|n| n.display == ".versteckt"));
    }
}
