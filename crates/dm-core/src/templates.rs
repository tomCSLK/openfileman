//! Vorlagen (Schritt 7.3): der Ordner „Vorlagen“ des Nutzers (`XDG_TEMPLATES_DIR`) als Auswahl für „Neu“.
//! Unterordner werden Untermenüs. Angelegt wird über `Job::FromTemplate`.

use std::path::{Path, PathBuf};

use gio::glib;

/// So tief werden Unterordner gelesen, und so viele Vorlagen insgesamt gezeigt (ein Menü, keine Dateiliste).
const DEPTH: usize = 3;
const MAX: usize = 100;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Template {
    File(PathBuf),
    /// Unterordner mit mindestens einer Vorlage
    Folder(PathBuf, Vec<Template>),
}

impl Template {
    pub fn path(&self) -> &Path {
        match self {
            Template::File(p) | Template::Folder(p, _) => p,
        }
    }

    pub fn name(&self) -> String {
        self.path().file_name().unwrap_or_default().to_string_lossy().into_owned()
    }
}

/// Der Ordner „Vorlagen“. `None`, wenn keiner eingerichtet ist (dann nennt xdg-user-dirs den persönlichen Ordner).
pub fn dir() -> Option<PathBuf> {
    glib::user_special_dir(glib::UserDirectory::Templates).filter(|d| *d != glib::home_dir())
}

/// Vorlagen in `dir`: Ordner zuerst, dann Dateien, natürlich sortiert, ohne Versteckte. Blockiert.
pub fn list(dir: &Path) -> Vec<Template> {
    read(dir, DEPTH, &mut MAX.clone())
}

fn read(dir: &Path, depth: usize, left: &mut usize) -> Vec<Template> {
    let Ok(rd) = std::fs::read_dir(dir) else { return Vec::new() };
    let mut items: Vec<(bool, String, PathBuf)> = rd
        .flatten()
        .map(|e| (e.path(), e.file_name().to_string_lossy().into_owned()))
        .filter(|(_, n)| !n.starts_with('.') && !n.ends_with('~'))
        // `metadata` folgt Verknüpfungen: eine Verknüpfung auf eine Datei ist auch eine Vorlage
        .filter_map(|(p, n)| {
            let m = std::fs::metadata(&p).ok()?;
            (m.is_dir() || m.is_file()).then_some((m.is_dir(), n, p))
        })
        .collect();
    items.sort_by(|a, b| b.0.cmp(&a.0).then_with(|| crate::natural_cmp(a.1.as_bytes(), b.1.as_bytes())));
    let mut out = Vec::new();
    for (is_dir, _, path) in items {
        if *left == 0 {
            break;
        }
        if !is_dir {
            *left -= 1;
            out.push(Template::File(path));
        } else if depth > 1 {
            let inner = read(&path, depth - 1, left);
            if !inner.is_empty() {
                out.push(Template::Folder(path, inner));
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn vorlagen_mit_unterordnern() {
        let d = tempfile::tempdir().unwrap();
        let p = |n: &str| d.path().join(n);
        std::fs::create_dir_all(p("Briefe/leer")).unwrap();
        std::fs::create_dir(p("Nichts")).unwrap();
        for f in ["Brief 10.odt", "Brief 2.odt", ".versteckt", "alt.txt~", "Briefe/Mahnung.odt"] {
            std::fs::write(p(f), "x").unwrap();
        }
        // Eine Verknüpfung im Kreis endet an der Tiefe
        std::os::unix::fs::symlink(d.path(), p("Briefe/kreis")).unwrap();
        let l = list(d.path());
        let names: Vec<String> = l.iter().map(Template::name).collect();
        assert_eq!(names, ["Briefe", "Brief 2.odt", "Brief 10.odt"]);
        let Template::Folder(_, inner) = &l[0] else { panic!("Ordner erwartet") };
        assert!(inner.contains(&Template::File(p("Briefe/Mahnung.odt"))));
        assert!(list(&p("fehlt")).is_empty());
    }
}
