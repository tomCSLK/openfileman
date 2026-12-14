//! Ein Eintrag eines Ordners mit allem, was Anzeige, Sortieren und Filtern brauchen, einmal beim Laden ermittelt.

use std::collections::HashSet;
use std::ffi::{OsStr, OsString};
use std::path::Path;

use crate::sort::{Order, order};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Dir,
    File,
    /// Gerät, Socket, Pipe, oder ein Link, dessen Ziel fehlt
    Other,
}

#[derive(Clone, Debug)]
pub struct Entry {
    /// Name im Dateisystem (Bytes, nicht unbedingt UTF-8)
    pub name: OsString,
    /// Anzeigename
    pub display: String,
    /// Anzeigename in Kleinbuchstaben, zum Filtern
    pub key: String,
    /// Für das Sortieren nach Namen, siehe [`crate::sort::order`]
    pub order: Order,
    pub kind: Kind,
    /// Symbolischer Link (Art, Größe und Zeit sind die des Ziels)
    pub symlink: bool,
    pub hidden: bool,
    /// Größe in Bytes (bei Ordnern 0)
    pub size: u64,
    /// Änderungszeit in Unix-Sekunden (0 = unbekannt)
    pub mtime: i64,
    /// MIME-Typ, aus dem Namen erraten (liest die Datei nicht)
    pub content_type: String,
    /// Eigentliches Ziel bei virtuellen Orten (z. B. `recent:///`), als URI; sonst `None`
    pub target: Option<String>,
    /// Nur im Papierkorb: Ursprungsort und Löschdatum
    pub trashed: Option<Box<crate::trash::Trashed>>,
}

/// Namen, die die Datei `.hidden` im Ordner als versteckt führt (GNOME-Brauch, eine Zeile je Name).
#[derive(Default)]
pub struct HiddenList(HashSet<OsString>);

impl HiddenList {
    pub fn read(dir: &Path) -> Self {
        let Ok(text) = std::fs::read_to_string(dir.join(".hidden")) else {
            return Self::default();
        };
        Self(text.lines().map(str::trim).filter(|l| !l.is_empty()).map(OsString::from).collect())
    }

    pub fn contains(&self, name: &OsStr) -> bool {
        self.0.contains(name)
    }
}

impl Entry {
    /// `content_type` leer lassen, um ihn aus dem Namen zu erraten.
    pub fn new(
        name: OsString,
        kind: Kind,
        symlink: bool,
        size: u64,
        mtime: i64,
        listed_hidden: bool,
        content_type: Option<String>,
    ) -> Self {
        let display = name.to_string_lossy().into_owned();
        let hidden = listed_hidden || display.starts_with('.') || display.ends_with('~');
        let content_type = content_type.unwrap_or_else(|| match kind {
            Kind::Dir => "inode/directory".into(),
            Kind::Other if symlink => "inode/symlink".into(),
            Kind::Other => "inode/x-special".into(),
            Kind::File => gio::content_type_guess(Some(Path::new(&name)), None).0.to_string(),
        });
        Self {
            order: order(&display),
            key: display.to_lowercase(),
            display,
            name,
            kind,
            symlink,
            hidden,
            size: if kind == Kind::Dir { 0 } else { size },
            mtime,
            content_type,
            target: None,
            trashed: None,
        }
    }

    /// Anderer Anzeigename als der Name im Dateisystem (GIO `standard::display-name`).
    pub fn with_display(mut self, display: String) -> Self {
        self.hidden = self.hidden || display.starts_with('.') || display.ends_with('~');
        self.order = order(&display);
        self.key = display.to_lowercase();
        self.display = display;
        self
    }

    pub fn with_target(mut self, target: Option<String>) -> Self {
        self.target = target;
        self
    }

    pub fn is_dir(&self) -> bool {
        self.kind == Kind::Dir
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn versteckt_nach_punkt_tilde_und_liste() {
        let e = |n: &str, listed| Entry::new(n.into(), Kind::File, false, 0, 0, listed, None);
        assert!(e(".bashrc", false).hidden);
        assert!(e("brief.txt~", false).hidden);
        assert!(e("normal.txt", true).hidden);
        assert!(!e("normal.txt", false).hidden);
    }

    #[test]
    fn mime_aus_dem_namen() {
        let e = Entry::new("bild.png".into(), Kind::File, false, 10, 0, false, None);
        assert_eq!(e.content_type, "image/png");
        let d = Entry::new("Ordner".into(), Kind::Dir, false, 4096, 0, false, None);
        assert_eq!(d.content_type, "inode/directory");
        assert_eq!(d.size, 0);
    }

    #[test]
    fn anzeigename_und_ziel() {
        let e = Entry::new("file%3A%2F%2F%2Fa".into(), Kind::File, false, 0, 0, false, None)
            .with_display("Bericht.pdf".into())
            .with_target(Some("file:///a".into()));
        assert_eq!(e.display, "Bericht.pdf");
        assert_eq!(e.key, "bericht.pdf");
        assert_eq!(e.target.as_deref(), Some("file:///a"));
    }

    #[test]
    fn hidden_datei_lesen() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join(".hidden"), "a.txt\n  b \n\n").unwrap();
        let list = HiddenList::read(dir.path());
        assert!(list.contains(OsStr::new("a.txt")));
        assert!(list.contains(OsStr::new("b")));
        assert!(!list.contains(OsStr::new("c")));
    }
}
