//! Ein Eintrag der Liste: die Felder, die Ansicht, Sortierung und Filter brauchen, einmal beim Laden
//! aus der `gio::FileInfo` gelesen, damit Sortieren und Filtern nichts mehr nachschlagen oder kopieren.

use std::path::PathBuf;

use gtk::gio;
use gtk::glib;
use gtk::subclass::prelude::*;

pub struct Data {
    /// Name im Dateisystem (Bytes, nicht unbedingt UTF-8)
    pub name: PathBuf,
    /// Anzeigename
    pub display: String,
    /// Kleingeschriebener Anzeigename für Sortieren und Filtern
    pub key: String,
    pub is_dir: bool,
    pub hidden: bool,
    pub size: u64,
    /// Änderungszeit in Unix-Sekunden
    pub mtime: i64,
    /// MIME-Typ, nur aus dem Namen erraten (schnell, liest die Datei nicht)
    pub content_type: String,
}

mod imp {
    use std::cell::OnceCell;

    use super::*;

    #[derive(Default)]
    pub struct Entry {
        pub data: OnceCell<Data>,
    }

    #[glib::object_subclass]
    impl ObjectSubclass for Entry {
        const NAME: &'static str = "DmEntry";
        type Type = super::Entry;
    }

    impl ObjectImpl for Entry {}
}

glib::wrapper! {
    pub struct Entry(ObjectSubclass<imp::Entry>);
}

impl Entry {
    pub fn from_info(info: &gio::FileInfo) -> Self {
        let display = info.display_name().to_string();
        let is_dir = info.file_type() == gio::FileType::Directory;
        let data = Data {
            name: info.name(),
            key: display.to_lowercase(),
            display,
            is_dir,
            hidden: info.is_hidden(),
            size: u64::try_from(info.size()).unwrap_or(0),
            mtime: info.modification_date_time().map(|t| t.to_unix()).unwrap_or(0),
            content_type: info
                .attribute_string("standard::fast-content-type")
                .map(|s| s.to_string())
                .unwrap_or_else(|| if is_dir { "inode/directory".into() } else { "application/octet-stream".into() }),
        };
        let obj: Self = glib::Object::new();
        let _ = obj.imp().data.set(data);
        obj
    }

    pub fn data(&self) -> &Data {
        self.imp().data.get().expect("beim Anlegen gesetzt")
    }
}
