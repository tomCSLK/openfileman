//! Gemerkte Einstellungen (Schritt 1.10): Fenstergröße, Seitenleiste, Vorschau, versteckte Dateien, Ansicht
//! und Sortierung.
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
use gtk::glib;

use crate::pane::ViewMode;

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
    }
}

pub fn sort_from_id(id: &str) -> SortColumn {
    match id {
        "modified" => SortColumn::Modified,
        "size" => SortColumn::Size,
        "type" => SortColumn::Type,
        _ => SortColumn::Name,
    }
}
