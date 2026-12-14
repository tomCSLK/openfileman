//! Gemerkte Einstellungen (Schritt 1.10): Fenstergröße, Seitenleiste, Vorschau, versteckte Dateien, Ansicht
//! und Sortierung, dazu was der Dialog „Einstellungen“ festlegt (6.3, `prefs.rs`).
//! Gespeichert als Schlüsseldatei `~/.config/openfileman/einstellungen.ini` (GLib-KeyFile; GSettings bräuchte
//! ein installiertes Schema, das kommt erst mit dem Paket in Phase 6). Es gilt, was zuletzt gewählt wurde:
//! neue Fenster, Tabs und Bereiche starten damit. Geschrieben wird gesammelt kurz nach einer Änderung.
//!
//! Im Prüfmodus (`DM_SCHNAPPSCHUSS`) wird nichts gelesen und nichts geschrieben: Bilder sollen nicht vom
//! Zustand des Nutzers abhängen und ihn nicht verändern. Zum Prüfen des Speicherns selbst nennt
//! `DM_EINSTELLUNGEN=datei.ini` eine eigene Datei, die dann auch im Prüfmodus gilt.

use std::cell::{Cell, RefCell};
use std::path::PathBuf;
use std::time::Duration;

use dm_core::SortColumn;
use gtk::prelude::*;
use gtk::{gio, glib};

use crate::pane::ViewMode;

/// Womit neue Fenster anfangen.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Start {
    Home,
    /// Zuletzt geöffneter Ordner
    Last,
    /// Selbst gewählter Ordner
    Own,
}

impl Start {
    pub fn id(self) -> &'static str {
        match self {
            Self::Home => "persoenlich",
            Self::Last => "zuletzt",
            Self::Own => "eigener",
        }
    }

    pub fn from_id(id: &str) -> Self {
        match id {
            "zuletzt" => Self::Last,
            "eigener" => Self::Own,
            _ => Self::Home,
        }
    }
}

/// Wofür Vorschaubilder erzeugt werden.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Thumbs {
    /// Nur für Dateien auf diesem Rechner
    Local,
    Everywhere,
    Never,
}

impl Thumbs {
    pub fn id(self) -> &'static str {
        match self {
            Self::Local => "rechner",
            Self::Everywhere => "ueberall",
            Self::Never => "nie",
        }
    }

    pub fn from_id(id: &str) -> Self {
        match id {
            "ueberall" => Self::Everywhere,
            "nie" => Self::Never,
            _ => Self::Local,
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Settings {
    pub width: i32,
    pub height: i32,
    pub maximized: bool,
    pub sidebar: bool,
    pub sidebar_width: i32,
    pub preview: bool,
    pub hidden: bool,
    pub view: ViewMode,
    pub sort: SortColumn,
    pub sort_desc: bool,
    /// Sofortsuche: „+ Netzlaufwerke“
    pub search_net: bool,
    /// Ab der Anmeldung im Hintergrund bereit, für „Im Ordner anzeigen“ (6.1)
    pub background: bool,
    pub start: Start,
    /// Eigener Startordner und zuletzt geöffneter Ordner (URI, leer = keiner)
    pub start_folder: String,
    pub last_folder: String,
    /// Öffnen mit Einfachklick statt Doppelklick
    pub single_click: bool,
    /// Feste Ansicht für neue Fenster und Tabs, sonst wie zuletzt (`view`)
    pub fixed_view: Option<ViewMode>,
    pub thumbs: Thumbs,
    /// Suchindex über alle Dateien halten
    pub index: bool,
    /// Fortschrittsfenster beim Kopieren (7.8), und ob darin die Einzelheiten aufgeklappt sind
    pub progress: bool,
    pub progress_details: bool,
    /// Sprache der Oberfläche („de“, „en“), leer: wie das System
    pub language: String,
    /// Standard-Dateimanager vor der Umstellung (Kennung der Anwendung), für „Zurück zu …“ (6.4)
    pub previous_manager: String,
    /// Suche im Startmenü (10.2): die von „Dateien“ war schon vorher aus und bleibt es auch danach
    pub files_search_off: bool,
    /// Auswahldialog (10.1): Größe, Ansicht für Dateien und, wenn Bilder verlangt sind, Vorschau, Sortierung, zuletzt
    /// benutzter Ordner (URI)
    pub choose_width: i32,
    pub choose_height: i32,
    pub choose_view: ViewMode,
    pub choose_pictures: ViewMode,
    pub choose_preview: bool,
    pub choose_sort: SortColumn,
    pub choose_sort_desc: bool,
    pub choose_folder: String,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            width: 1280,
            height: 820,
            maximized: false,
            sidebar: true,
            sidebar_width: crate::sidebar::WIDTH,
            preview: true,
            hidden: false,
            view: ViewMode::Details,
            sort: SortColumn::Name,
            sort_desc: false,
            search_net: false,
            background: false,
            start: Start::Home,
            start_folder: String::new(),
            last_folder: String::new(),
            single_click: false,
            fixed_view: None,
            thumbs: Thumbs::Local,
            index: true,
            progress: true,
            progress_details: true,
            language: String::new(),
            previous_manager: String::new(),
            files_search_off: false,
            choose_width: 980,
            choose_height: 640,
            choose_view: ViewMode::Details,
            choose_pictures: ViewMode::Icons,
            choose_preview: false,
            choose_sort: SortColumn::Name,
            choose_sort_desc: false,
            choose_folder: String::new(),
        }
    }
}

thread_local! {
    static CURRENT: RefCell<Option<Settings>> = const { RefCell::new(None) };
    static SAVE_PENDING: Cell<bool> = const { Cell::new(false) };
}

const GROUP: &str = "openfileman";
/// Gruppe und Ordner unter dem früheren Namen (Testpaket 0.1.0): werden noch gelesen bzw. übernommen
const OLD_GROUP: &str = "Dateimanager";
const OLD_DIR: &str = "dateimanager";
const SAVE_DELAY: Duration = Duration::from_millis(500);

pub fn enabled() -> bool {
    std::env::var_os("DM_SCHNAPPSCHUSS").is_none() || std::env::var_os("DM_EINSTELLUNGEN").is_some()
}

fn path() -> PathBuf {
    match std::env::var_os("DM_EINSTELLUNGEN") {
        Some(p) => PathBuf::from(p),
        None => glib::user_config_dir().join("openfileman").join("einstellungen.ini"),
    }
}

/// Einstellungen unter dem früheren Namen einmalig in den neuen Ordner verschieben.
fn migrate(new: &std::path::Path) {
    if std::env::var_os("DM_EINSTELLUNGEN").is_some() || new.exists() {
        return;
    }
    let old_dir = glib::user_config_dir().join(OLD_DIR);
    let old = old_dir.join("einstellungen.ini");
    if !old.exists() {
        return;
    }
    if let Some(dir) = new.parent()
        && std::fs::create_dir_all(dir).is_ok()
        && std::fs::rename(&old, new).is_ok()
    {
        let _ = std::fs::remove_dir(&old_dir);
    }
}

/// Aktuelle Einstellungen (beim ersten Aufruf aus der Datei, fehlende Werte mit Vorgabe).
pub fn get() -> Settings {
    CURRENT.with(|c| c.borrow_mut().get_or_insert_with(load).clone())
}

/// Ändern und gesammelt speichern.
pub fn update(f: impl FnOnce(&mut Settings)) {
    let changed = CURRENT.with(|c| {
        let mut c = c.borrow_mut();
        let s = c.get_or_insert_with(load);
        let before = s.clone();
        f(s);
        *s != before
    });
    if changed && enabled() && !SAVE_PENDING.replace(true) {
        glib::timeout_add_local_once(SAVE_DELAY, || {
            SAVE_PENDING.set(false);
            save();
        });
    }
}

/// Sofort schreiben (beim Beenden).
pub fn flush() {
    if enabled() {
        save();
    }
}

/// Womit ein neues Fenster anfängt. Gibt es den Ordner auf diesem Rechner nicht mehr, dann der persönliche; Netzorte
/// werden hier nicht geprüft, das übernimmt das schnelle Scheitern beim Öffnen.
pub fn start_folder() -> gio::File {
    let s = get();
    let uri = match s.start {
        Start::Home => String::new(),
        Start::Last => s.last_folder,
        Start::Own => s.start_folder,
    };
    let file = gio::File::for_uri(&uri);
    let gone = uri.is_empty()
        || file.has_uri_scheme("file") && file.path().is_none_or(|p| !dm_core::index::on_network(&p) && !p.is_dir());
    if gone { gio::File::for_path(glib::home_dir()) } else { file }
}

fn load() -> Settings {
    let mut s = Settings::default();
    if !enabled() {
        return s;
    }
    let kf = glib::KeyFile::new();
    let file = path();
    migrate(&file);
    if kf.load_from_file(&file, glib::KeyFileFlags::NONE).is_err() {
        return s;
    }
    let group = if kf.has_group(GROUP) { GROUP } else { OLD_GROUP };
    let int = |k: &str| kf.integer(group, k).ok();
    let boolean = |k: &str| kf.boolean(group, k).ok();
    let text = |k: &str| kf.string(group, k).ok().map(|v| v.to_string());
    if let Some(v) = int("breite").filter(|v| *v >= 400) {
        s.width = v;
    }
    if let Some(v) = int("hoehe").filter(|v| *v >= 300) {
        s.height = v;
    }
    if let Some(v) = boolean("maximiert") {
        s.maximized = v;
    }
    if let Some(v) = boolean("seitenleiste") {
        s.sidebar = v;
    }
    if let Some(v) = int("seitenleiste_breite") {
        s.sidebar_width = v.clamp(crate::sidebar::WIDTH_MIN, crate::sidebar::WIDTH_MAX);
    }
    if let Some(v) = boolean("vorschau") {
        s.preview = v;
    }
    if let Some(v) = boolean("versteckte") {
        s.hidden = v;
    }
    if let Some(v) = text("ansicht") {
        s.view = ViewMode::from_id(&v);
    }
    if let Some(v) = text("sortierung") {
        s.sort = sort_from_id(&v);
    }
    if let Some(v) = boolean("absteigend") {
        s.sort_desc = v;
    }
    if let Some(v) = boolean("suche_netz") {
        s.search_net = v;
    }
    if let Some(v) = boolean("hintergrund") {
        s.background = v;
    }
    if let Some(v) = text("start") {
        s.start = Start::from_id(&v);
    }
    s.start_folder = text("start_ordner").unwrap_or_default();
    s.last_folder = text("letzter_ordner").unwrap_or_default();
    if let Some(v) = boolean("einfachklick") {
        s.single_click = v;
    }
    s.fixed_view = text("ansicht_fest").filter(|v| !v.is_empty()).map(|v| ViewMode::from_id(&v));
    if let Some(v) = text("vorschaubilder") {
        s.thumbs = Thumbs::from_id(&v);
    }
    if let Some(v) = boolean("suchindex") {
        s.index = v;
    }
    if let Some(v) = boolean("fortschrittsfenster") {
        s.progress = v;
    }
    if let Some(v) = boolean("fortschritt_einzelheiten") {
        s.progress_details = v;
    }
    s.language = text("sprache").unwrap_or_default();
    s.previous_manager = text("standard_vorher").unwrap_or_default();
    s.files_search_off = boolean("dateien_suche_aus").unwrap_or(false);
    if let Some(v) = int("auswahl_breite").filter(|v| *v >= 400) {
        s.choose_width = v;
    }
    if let Some(v) = int("auswahl_hoehe").filter(|v| *v >= 300) {
        s.choose_height = v;
    }
    if let Some(v) = text("auswahl_ansicht") {
        s.choose_view = ViewMode::from_id(&v);
    }
    if let Some(v) = text("auswahl_bilder") {
        s.choose_pictures = ViewMode::from_id(&v);
    }
    if let Some(v) = boolean("auswahl_vorschau") {
        s.choose_preview = v;
    }
    if let Some(v) = text("auswahl_sortierung") {
        s.choose_sort = sort_from_id(&v);
    }
    if let Some(v) = boolean("auswahl_absteigend") {
        s.choose_sort_desc = v;
    }
    s.choose_folder = text("auswahl_ordner").unwrap_or_default();
    s
}

fn save() {
    let s = get();
    let kf = glib::KeyFile::new();
    kf.set_comment(None, None, " openfileman: zuletzt gewählte Einstellungen (wird vom Programm geschrieben)").ok();
    kf.set_integer(GROUP, "breite", s.width);
    kf.set_integer(GROUP, "hoehe", s.height);
    kf.set_boolean(GROUP, "maximiert", s.maximized);
    kf.set_boolean(GROUP, "seitenleiste", s.sidebar);
    kf.set_integer(GROUP, "seitenleiste_breite", s.sidebar_width);
    kf.set_boolean(GROUP, "vorschau", s.preview);
    kf.set_boolean(GROUP, "versteckte", s.hidden);
    kf.set_string(GROUP, "ansicht", s.view.id());
    kf.set_string(GROUP, "sortierung", sort_id(s.sort));
    kf.set_boolean(GROUP, "absteigend", s.sort_desc);
    kf.set_boolean(GROUP, "suche_netz", s.search_net);
    kf.set_boolean(GROUP, "hintergrund", s.background);
    kf.set_string(GROUP, "start", s.start.id());
    kf.set_string(GROUP, "start_ordner", &s.start_folder);
    kf.set_string(GROUP, "letzter_ordner", &s.last_folder);
    kf.set_boolean(GROUP, "einfachklick", s.single_click);
    kf.set_string(GROUP, "ansicht_fest", s.fixed_view.map_or("", |v| v.id()));
    kf.set_string(GROUP, "vorschaubilder", s.thumbs.id());
    kf.set_boolean(GROUP, "suchindex", s.index);
    kf.set_boolean(GROUP, "fortschrittsfenster", s.progress);
    kf.set_boolean(GROUP, "fortschritt_einzelheiten", s.progress_details);
    kf.set_string(GROUP, "sprache", &s.language);
    kf.set_string(GROUP, "standard_vorher", &s.previous_manager);
    kf.set_boolean(GROUP, "dateien_suche_aus", s.files_search_off);
    kf.set_integer(GROUP, "auswahl_breite", s.choose_width);
    kf.set_integer(GROUP, "auswahl_hoehe", s.choose_height);
    kf.set_string(GROUP, "auswahl_ansicht", s.choose_view.id());
    kf.set_string(GROUP, "auswahl_bilder", s.choose_pictures.id());
    kf.set_boolean(GROUP, "auswahl_vorschau", s.choose_preview);
    kf.set_string(GROUP, "auswahl_sortierung", sort_id(s.choose_sort));
    kf.set_boolean(GROUP, "auswahl_absteigend", s.choose_sort_desc);
    kf.set_string(GROUP, "auswahl_ordner", &s.choose_folder);
    let p = path();
    if let Some(dir) = p.parent() {
        let _ = std::fs::create_dir_all(dir);
    }
    if let Err(e) = kf.save_to_file(&p) {
        eprintln!("Einstellungen nicht gespeichert ({}): {e}", p.display());
    }
}

pub fn sort_id(c: SortColumn) -> &'static str {
    match c {
        SortColumn::Name => "name",
        SortColumn::Modified => "modified",
        SortColumn::Size => "size",
        SortColumn::Type => "type",
        SortColumn::Origin => "origin",
        SortColumn::Deleted => "deleted",
    }
}

pub fn sort_from_id(id: &str) -> SortColumn {
    match id {
        "modified" => SortColumn::Modified,
        "size" => SortColumn::Size,
        "type" => SortColumn::Type,
        "origin" => SortColumn::Origin,
        "deleted" => SortColumn::Deleted,
        _ => SortColumn::Name,
    }
}
