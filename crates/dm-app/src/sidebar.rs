//! Seitenleiste wie im Entwurf: Schnellzugriff als 3×2-Kacheln, darunter ein Ordnerbaum wie im
//! Windows-Explorer (Persönlicher Ordner, Laufwerke und Netzlaufwerke als Wurzeln), Zuletzt verwendet,
//! Papierkorb mit Anzahl, Laufwerke mit Belegung, Netzwerk mit Statuspunkt, unten fest „Einstellungen“.
//!
//! Alles steckt in einer einzigen Liste (`ListView` mit `TreeListModel`): GTK baut nur die sichtbaren
//! Zeilen, auch wenn ein Ordner tausende Unterordner hat, und die Tastatur geht wie in jeder Liste.
//! Unterordner werden erst beim Aufklappen im Hintergrund gelesen ([`dm_core::tree`]); der Baum klappt
//! beim Navigieren bis zum geöffneten Ordner auf. Verbinden, Einbinden und Auswerfen kommen in Phase 3.

use std::cell::{Cell, Ref, RefCell};
use std::rc::{Rc, Weak};
use std::time::Duration;

use adw::prelude::*;
use adw::subclass::prelude::*;
use dm_core::listing::Source;
use dm_i18n::tr;
use gtk::{gio, glib};

use crate::icons;

type NavigateFn = Rc<dyn Fn(gio::File)>;

// Strichsymbole wie im Entwurf (24er-Raster)
const HOME: &str = "M3 11l9-7 9 7M5 10v10h14V10";
const RECENT: &str = "M12 21a9 9 0 1 0 0-18 9 9 0 0 0 0 18zM12 7v5l3 2";
const TRASH: &str = "M4 7h16M9 7V4h6v3M6 7l1 13h10l1-13";
const DRIVE: &str = "M3 13h18v6H3zM5 13l2-8h10l2 8M17 16h.01";
const SERVER: &str = "M4 4h16v6H4zM4 14h16v6H4zM8 7h.01M8 17h.01";
const PLUS: &str = "M12 5v14M5 12h14";
const PC: &str = "M3 4h18v12H3zM8 20h8M12 16v4";
const RADAR: &str = "M12 12l6-6M12 3a9 9 0 1 0 9 9M12 7a5 5 0 1 0 5 5";

/// URI-Schemata, die als Netzwerk gelten (alles andere Eingebundene steht unter „Laufwerke“).
const NET_SCHEMES: [&str; 9] = ["smb", "sftp", "ssh", "ftp", "ftps", "dav", "davs", "afp", "nfs"];

struct Tile {
    dir: glib::UserDirectory,
    path: &'static str,
    color: &'static str,
    color_dark: &'static str,
}

const TILES: [Tile; 6] = [
    Tile { dir: glib::UserDirectory::Desktop, path: "M3 4h18v12H3zM8 20h8M12 16v4", color: "#3584e4", color_dark: "#3584e4" },
    Tile { dir: glib::UserDirectory::Downloads, path: "M12 4v12M6 10l6 6 6-6M4 20h16", color: "#2ec27e", color_dark: "#2ec27e" },
    Tile { dir: glib::UserDirectory::Documents, path: "M6 3h8l4 4v14H6zM14 3v4h4M9 13h6M9 17h6", color: "#5e81ac", color_dark: "#5e81ac" },
    Tile { dir: glib::UserDirectory::Pictures, path: "M4 5h16v14H4zM4 16l5-5 4 4 3-3 4 4M15 9h.01", color: "#c061cb", color_dark: "#c061cb" },
    Tile { dir: glib::UserDirectory::Music, path: "M9 18V5l11-2v13M9 18a3 3 0 1 1-6 0 3 3 0 0 1 6 0zM20 16a3 3 0 1 1-6 0 3 3 0 0 1 6 0z", color: "#e66100", color_dark: "#e66100" },
    Tile { dir: glib::UserDirectory::Videos, path: "M4 6h12v12H4zM16 10l5-3v10l-5-3", color: "#e01b24", color_dark: "#e01b24" },
];

impl Tile {
    fn label(&self) -> String {
        match self.dir {
            glib::UserDirectory::Desktop => tr!("side-desktop"),
            glib::UserDirectory::Downloads => tr!("side-downloads"),
            glib::UserDirectory::Documents => tr!("side-documents"),
            glib::UserDirectory::Pictures => tr!("side-pictures"),
            glib::UserDirectory::Music => tr!("side-music"),
            _ => tr!("side-videos"),
        }
    }
}

const FOLDER: &str = "M3 6h6l2 2h10v11H3z";

/// Orte für „Ordner wählen“: persönlicher Ordner, Benutzerordner, Laufwerke, mit `net` auch verbundene Netzorte.
pub fn places(net: bool) -> Vec<(String, &'static str, gio::File)> {
    let mut out = vec![(tr!("place-home"), HOME, gio::File::for_path(glib::home_dir()))];
    out.extend(user_dirs());
    out.push((tr!("side-system"), DRIVE, gio::File::for_path("/")));
    let mut mounts: Vec<gio::Mount> = gio::VolumeMonitor::get().mounts().into_iter().filter(|m| !m.is_shadowed()).collect();
    mounts.sort_by_cached_key(|m| (!m.root().is_native(), dm_core::sort::order(&m.name())));
    for m in mounts {
        let root = m.root();
        if root.is_native() {
            out.push((m.name().to_string(), DRIVE, root));
        } else if net {
            out.push((m.name().to_string(), SERVER, root));
        }
    }
    out
}

/// Strichsymbol für einen Ort (Tabs): Benutzerordner, Papierkorb, Netz usw. wie in der Seitenleiste.
pub fn place_icon(file: &gio::File) -> &'static str {
    if file.has_uri_scheme("trash") {
        return TRASH;
    }
    if file.has_uri_scheme("recent") {
        return RECENT;
    }
    let scheme = file.uri_scheme().map(|s| s.to_string()).unwrap_or_default();
    if NET_SCHEMES.contains(&scheme.as_str()) {
        return SERVER;
    }
    let Some(path) = file.path() else { return FOLDER };
    if path == glib::home_dir() {
        return HOME;
    }
    if path == std::path::Path::new("/") {
        return DRIVE;
    }
    TILES
        .iter()
        .find(|t| glib::user_special_dir(t.dir).is_some_and(|d| d == path))
        .map_or(FOLDER, |t| t.path)
}

/// Breite der Seitenleiste: Vorgabe und Grenzen beim Ziehen.
pub const WIDTH: i32 = 256;
pub const WIDTH_MIN: i32 = 200;
pub const WIDTH_MAX: i32 = 400;

const FOLDER_COLOR: (&str, &str) = ("#5294e2", "#4f8fdc");

/// Art einer Zeile der Seitenleiste.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Kind {
    #[default]
    Caption,
    Tiles,
    Place,
    Drive,
    Net,
    Empty,
    Connect,
    Folder,
    /// Im Netz gefundener Server (4b.3)
    Found,
    /// „Netz absuchen“ bzw. „Netz wird abgesucht …“ (4b.3)
    Scan,
}

/// Was eine Zeile zeigt und wohin sie führt.
#[derive(Clone, Default)]
pub struct Data {
    kind: Kind,
    label: String,
    icon: &'static str,
    /// Symbolfarbe (hell, dunkel); `None`: Textfarbe
    color: Option<(&'static str, &'static str)>,
    file: Option<gio::File>,
    /// Kann aufgeklappt werden (hat ▸)
    expandable: bool,
    /// Rechts: Anzahl (Papierkorb), freier Platz (Laufwerk), Protokoll (Netz)
    extra: String,
    /// Belegung eines Laufwerks 0…1
    usage: Option<f64>,
    tip: Option<String>,
    /// Netz: eingebunden; bei „Netz absuchen“: Suche läuft
    connected: bool,
    /// Netz (Phase 3): Ergebnis der letzten Probe; `None` = noch nicht geprüft
    reachable: Option<bool>,
    /// Eingebunden: zum Aushängen, Auswerfen, Trennen (3.2)
    mount: Option<gio::Mount>,
    /// Fest eingebaut und in `/etc/fstab`: wie die Systemplatte, ohne Aushängen. Auch, solange UDisks2 noch nicht geantwortet hat
    permanent: bool,
    /// Nicht eingebundener Datenträger bzw. Online-Konto: Klick bindet ein (3.2)
    volume: Option<gio::Volume>,
    /// Netz-Lesezeichen (Adresse wie in der Datei): umbenennen, entfernen (3.2)
    bookmark: Option<String>,
    /// Eingestecktes Laufwerk ohne lesbares Dateisystem: Gerät, zum Formatieren (7.7c)
    blank: Option<String>,
}

impl Data {
    /// Einbindung, die sich hier aushängen, auswerfen oder trennen lässt (Knopf ⏏ und Kontextmenü)
    fn releasable(&self) -> Option<&gio::Mount> {
        self.mount.as_ref().filter(|m| !self.permanent && (m.can_eject() || m.can_unmount()))
    }
}

type TextFn = Rc<dyn Fn(&str)>;
type FileFn = Rc<dyn Fn(&gio::File)>;
/// Holt Bereiche an den neuen Ort zurück: in ihren Unterordner (`true`) oder in dessen oberste Ebene.
pub type BackFn = Box<dyn FnOnce(&gio::File, bool)>;
/// Schickt die Bereiche unter einem Ort weg und liefert, was sie zurückholt.
pub type AsideFn = Rc<dyn Fn(&gio::File) -> BackFn>;

mod node_imp {
    use super::*;

    #[derive(Default)]
    pub struct SideNode {
        pub data: RefCell<Data>,
        /// Unterordner sind gelesen
        pub loaded: Cell<bool>,
        /// Aktualisiert die gerade gebundene Zeile, wenn sich Anzahl oder Belegung ändern
        pub updater: RefCell<Option<super::Updater>>,
        /// Überwachung des aufgeklappten Ordners (neue und gelöschte Unterordner)
        pub monitor: RefCell<Option<gio::FileMonitor>>,
        /// Beobachtung „aufgeklappt?“ der gebundenen Zeile (für den Winkel), wird beim Lösen getrennt
        pub expand_handler: RefCell<Option<(glib::WeakRef<gtk::TreeListRow>, glib::SignalHandlerId)>>,
        /// Gefundener Server (4b.3): Freigaben erst beim Aufklappen lesen (GTK fragt schon beim Anzeigen)
        pub found_handler: RefCell<Option<(glib::WeakRef<gtk::TreeListRow>, glib::SignalHandlerId)>>,
        pub requested: Cell<bool>,
    }

    #[glib::object_subclass]
    impl ObjectSubclass for SideNode {
        const NAME: &'static str = "DmSideNode";
        type Type = super::SideNode;
    }

    impl ObjectImpl for SideNode {}
}

glib::wrapper! {
    pub struct SideNode(ObjectSubclass<node_imp::SideNode>);
}

impl SideNode {
    fn new(data: Data) -> Self {
        let obj: Self = glib::Object::new();
        obj.imp().data.replace(data);
        obj
    }

    fn data(&self) -> Ref<'_, Data> {
        self.imp().data.borrow()
    }

    /// Anzahl, Belegung o. Ä. ändern und die sichtbare Zeile nachziehen.
    fn update(&self, f: impl FnOnce(&mut Data)) {
        f(&mut self.imp().data.borrow_mut());
        let data = self.data().clone();
        if let Some(u) = self.imp().updater.borrow().as_ref() {
            u(&data);
        }
    }
}

fn node(kind: Kind, label: &str, icon: &'static str, file: Option<gio::File>) -> SideNode {
    SideNode::new(Data { kind, label: label.to_string(), icon, file, ..Default::default() })
}

/// Ordner im Baum: Benutzerordner mit Symbol und Farbe ihrer Kachel, sonst Ordnersymbol in Ordnerfarbe.
fn folder_node(file: gio::File, label: String, expandable: bool) -> SideNode {
    let tile = file.path().and_then(|p| TILES.iter().find(|t| glib::user_special_dir(t.dir).is_some_and(|d| d == p)));
    let (icon, color) = match tile {
        Some(t) => (t.path, (t.color, t.color_dark)),
        None => (FOLDER, FOLDER_COLOR),
    };
    SideNode::new(Data {
        kind: Kind::Folder,
        label,
        icon,
        color: Some(color),
        file: Some(file),
        expandable,
        ..Default::default()
    })
}

fn source_of(file: &gio::File) -> Source {
    match file.path() {
        Some(p) if file.has_uri_scheme("file") => Source::Local(p),
        _ => Source::Uri(file.uri().to_string()),
    }
}

/// Symbole, die beim Wechsel hell/dunkel neu gezeichnet werden.
#[derive(Default)]
struct Painter(RefCell<Vec<Painted>>);

/// Symbol, Strichpfad, Farbe (hell, dunkel), Pixelgröße
type Painted = (glib::WeakRef<gtk::Image>, &'static str, Option<(&'static str, &'static str)>, u32);
type Updater = Box<dyn Fn(&Data)>;

impl Painter {
    fn image(&self, path: &'static str, color: Option<(&'static str, &'static str)>, size: i32) -> gtk::Image {
        let image = gtk::Image::new();
        image.set_pixel_size(size);
        let px = (size * 2) as u32;
        Self::paint_one(&image, path, color, px);
        let mut list = self.0.borrow_mut();
        if list.len() > 256 {
            list.retain(|(w, ..)| w.upgrade().is_some());
        }
        list.push((image.downgrade(), path, color, px));
        image
    }

    fn paint_one(image: &gtk::Image, path: &'static str, color: Option<(&'static str, &'static str)>, px: u32) {
        let dark = adw::StyleManager::default().is_dark();
        let t = match color {
            Some((light, dk)) => icons::stroke(path, if dark { dk } else { light }, px),
            None => icons::stroke(path, if dark { "#f0f0f2" } else { "#2e2e33" }, px),
        };
        image.set_paintable(t.as_ref());
    }

    fn repaint(&self) {
        self.0.borrow_mut().retain(|(w, ..)| w.upgrade().is_some());
        for (w, path, color, px) in self.0.borrow().iter() {
            if let Some(img) = w.upgrade() {
                Self::paint_one(&img, path, *color, *px);
            }
        }
    }
}

pub struct Sidebar {
    /// Wurzel-Widget (Liste, darunter fest „Einstellungen“, rechts der Griff zum Ziehen)
    pub root: gtk::Overlay,
    view: gtk::ListView,
    roots: gio::ListStore,
    tree: gtk::TreeListModel,
    selection: gtk::SingleSelection,
    tiles: gtk::Grid,
    tile_buttons: RefCell<Vec<(gio::File, gtk::Button)>>,
    trash: SideNode,
    painter: Painter,
    location: RefCell<Option<gio::File>>,
    /// Ordner, bis zu dem der Baum noch aufklappen soll (wartet ggf. auf das Lesen der Unterordner)
    reveal: RefCell<Option<gio::File>>,
    /// Versteckte Ordner zeigen (folgt Strg+H des aktiven Tabs)
    show_hidden: Cell<bool>,
    on_navigate: RefCell<Option<NavigateFn>>,
    on_open_tab: RefCell<Option<NavigateFn>>,
    /// „Mit Server verbinden …“ (setzt das Fenster)
    on_connect: RefCell<Option<Rc<dyn Fn()>>>,
    /// Meldung (Toast) im Fenster
    on_notify: RefCell<Option<TextFn>>,
    /// Vor dem Aushängen: Bereiche, die dort stehen, woanders hin
    on_leave: RefCell<Option<FileFn>>,
    /// Vor dem Umbenennen eines Laufwerks: wie `on_leave`, mit Rückkehr (7.7)
    on_aside: RefCell<Option<AsideFn>>,
    /// Prüfhilfe DM_SEITENMENUE nur einmal
    test_menu_done: Cell<bool>,
    /// Prüfhilfe DM_AUFKLAPPEN nur einmal
    test_expand_done: Cell<bool>,
    bookmarks_monitor: RefCell<Option<gio::FileMonitor>>,
    volumes: gio::VolumeMonitor,
    trash_monitor: RefCell<Option<gio::FileMonitor>>,
    bookmarks: RefCell<Vec<(String, Option<String>)>>,
    /// Netzorte der Seitenleiste, für die regelmäßige Probe
    net_nodes: RefCell<Vec<SideNode>>,
    /// Abschnitt „Im Netz gefunden“ (4b.3): Überschrift, Treffer, „Nichts gefunden“, „Netz absuchen“
    found_caption: SideNode,
    found_nodes: RefCell<Vec<SideNode>>,
    found_empty: SideNode,
    scan: SideNode,
    choice: Option<Choice>,
    /// Auswahldialog: Zeilen über den Laufwerken
    fixed: u32,
}

/// Wie oft die Netzorte der Seitenleiste geprüft werden.
const NET_PROBE_EVERY: u32 = 60;

/// Seitenleiste des Auswahldialogs (10.1): nur Orte zum Hingehen, die Ordner darin ausklappbar.
pub struct Choice {
    /// „Zuletzt verwendet“: nur, wenn Dateien gewählt werden
    pub recent: bool,
    /// Ordner der offenen Tabs
    pub open: Vec<gio::File>,
}

/// Position der ersten Zeile, die beim Neuaufbau von Laufwerken und Netz ersetzt wird
/// (Kacheln, Persönlicher Ordner, Zuletzt verwendet, Papierkorb, „Laufwerke“).
const DYNAMIC_START: u32 = 5;

/// Zeile für Vorleseprogramme, z. B. „Daten, 12 GB frei“ oder „Fotos, offline“.
fn spoken(d: &Data) -> String {
    let mut t = match d.kind {
        Kind::Tiles => tr!("side-quick"),
        _ => d.label.clone(),
    };
    if !d.extra.is_empty() {
        t.push_str(", ");
        t.push_str(&d.extra);
    }
    // Den Punkt sieht nur, wer die Farbe sieht
    if d.kind == Kind::Net && d.reachable != Some(false) {
        t.push_str(", ");
        t.push_str(&if d.reachable.unwrap_or(d.connected) { tr!("side-spoken-reachable") } else { tr!("net-unreachable") });
    }
    if d.kind == Kind::Scan && d.connected {
        t.push_str(", ");
        t.push_str(&tr!("side-spoken-running"));
    }
    t
}

impl Sidebar {
    pub fn new() -> Rc<Self> {
        Self::build(None)
    }

    pub fn for_choice(choice: Choice) -> Rc<Self> {
        Self::build(Some(choice))
    }

    fn build(choice: Option<Choice>) -> Rc<Self> {
        let home_dir = glib::home_dir();
        let home = SideNode::new(Data {
            kind: Kind::Place,
            label: tr!("place-home"),
            icon: HOME,
            file: Some(gio::File::for_path(&home_dir)),
            expandable: true,
            ..Default::default()
        });
        let trash = node(Kind::Place, &tr!("place-trash"), TRASH, Some(gio::File::for_uri("trash:///")));
        let roots = gio::ListStore::new::<SideNode>();
        let recent = node(Kind::Place, &tr!("place-recent"), RECENT, Some(gio::File::for_uri("recent:///")));
        match &choice {
            None => roots.extend_from_slice(&[
                node(Kind::Tiles, "", "", None),
                home.clone(),
                recent,
                trash.clone(),
                node(Kind::Caption, &tr!("side-drives"), "", None),
            ]),
            Some(c) => roots.extend_from_slice(&c.fixed_rows(home.clone(), recent)),
        }

        let this = Rc::new_cyclic(|weak: &Weak<Self>| {
            let w = weak.clone();
            let tree = gtk::TreeListModel::new(roots.clone(), false, false, move |obj| {
                let node = obj.downcast_ref::<SideNode>()?;
                if !node.data().expandable {
                    return None;
                }
                let store = gio::ListStore::new::<SideNode>();
                if node.data().kind == Kind::Found {
                    // Einbinden (ggf. mit Anmeldung) erst, wenn wirklich aufgeklappt wird (siehe `factory`)
                    node.imp().requested.set(false);
                } else if let Some(s) = w.upgrade() {
                    s.load_children(node, &store);
                }
                Some(store.upcast())
            });
            let selection = gtk::SingleSelection::builder().model(&tree).autoselect(false).can_unselect(true).build();
            selection.set_selected(gtk::INVALID_LIST_POSITION);
            let view = gtk::ListView::new(Some(selection.clone()), None::<gtk::ListItemFactory>);
            view.add_css_class("dm-tree");
            crate::access::name(&view, &tr!("side-name"));

            // Drei gleich breite Spalten über die ganze Breite (Entwurf), auch bei kurzen Namen
            let tiles = gtk::Grid::builder().column_spacing(4).row_spacing(4).column_homogeneous(true).hexpand(true).build();

            let scroller = gtk::ScrolledWindow::builder()
                .child(&view)
                .hscrollbar_policy(gtk::PolicyType::Never)
                .vexpand(true)
                .build();
            let content = gtk::Box::new(gtk::Orientation::Vertical, 0);
            content.add_css_class("dm-sidebar");
            content.set_size_request(WIDTH_MIN, -1);
            content.append(&scroller);
            let root = gtk::Overlay::builder().child(&content).build();

            Self {
                root,
                view,
                roots: roots.clone(),
                tree,
                selection,
                tiles,
                tile_buttons: RefCell::new(Vec::new()),
                trash,
                painter: Painter::default(),
                location: RefCell::new(None),
                reveal: RefCell::new(None),
                show_hidden: Cell::new(crate::settings::get().hidden),
                on_navigate: RefCell::new(None),
                on_open_tab: RefCell::new(None),
                on_connect: RefCell::new(None),
                on_notify: RefCell::new(None),
                on_leave: RefCell::new(None),
                on_aside: RefCell::new(None),
                test_menu_done: Cell::new(false),
                test_expand_done: Cell::new(false),
                bookmarks_monitor: RefCell::new(None),
                volumes: gio::VolumeMonitor::get(),
                trash_monitor: RefCell::new(None),
                bookmarks: RefCell::new(Vec::new()),
                net_nodes: RefCell::new(Vec::new()),
                found_caption: node(Kind::Caption, &tr!("side-found"), "", None),
                found_nodes: RefCell::new(Vec::new()),
                found_empty: node(Kind::Empty, &tr!("side-found-none"), "", None),
                scan: node(Kind::Scan, &tr!("side-scan"), RADAR, None),
                fixed: roots.n_items(),
                choice,
            }
        });

        if this.choice.is_none() {
            this.build_tiles();
        }
        this.build_bottom();
        this.view.set_factory(Some(&this.factory()));
        this.connect_keys();

        // Laufwerke und Netz: jetzt und bei jeder Änderung
        for sig in ["mount-added", "mount-removed", "mount-changed", "volume-added", "volume-removed", "volume-changed", "drive-connected",
            "drive-disconnected", "drive-changed"]
        {
            let w = Rc::downgrade(&this);
            this.volumes.connect_local(sig, false, move |args| {
                if let Some(s) = w.upgrade() {
                    // Von außen ausgehängt oder gezogen: Bereiche dort verlassen
                    if sig == "mount-removed"
                        && let Some(m) = args.get(1).and_then(|a| a.get::<gio::Mount>().ok())
                    {
                        let cb = s.on_leave.borrow().clone();
                        if let Some(cb) = cb {
                            cb(&m.root());
                        }
                    }
                    s.rebuild_mounts();
                }
                None
            });
        }
        this.load_bookmarks();
        this.rebuild_mounts();
        if this.choice.is_some() {
            this.connect_dark();
            return this;
        }
        // Server im Netz (4b.3): eine Suche für alle Fenster, beim ersten Fenster einmal von selbst
        let w = Rc::downgrade(&this);
        crate::netfind::subscribe(move || match w.upgrade() {
            Some(s) => {
                s.update_found();
                true
            }
            None => false,
        });
        crate::netfind::start_once();
        // Netzorte regelmäßig prüfen (Statuspunkt), im Hintergrund
        let w = Rc::downgrade(&this);
        glib::timeout_add_seconds_local(NET_PROBE_EVERY, move || match w.upgrade() {
            Some(s) => {
                // nur im aktiven Fenster: kein ständiges Anklopfen beim NAS, wenn niemand hinsieht
                if s.root.root().and_downcast::<gtk::Window>().is_some_and(|w| w.is_active()) {
                    s.probe_net();
                }
                glib::ControlFlow::Continue
            }
            None => glib::ControlFlow::Break,
        });

        // Papierkorb: Anzahl jetzt und bei Änderungen
        this.update_trash_count();
        if let Ok(m) = gio::File::for_uri("trash:///").monitor_directory(gio::FileMonitorFlags::NONE, None::<&gio::Cancellable>) {
            let w = Rc::downgrade(&this);
            m.connect_changed(move |_, _, _, _| {
                if let Some(s) = w.upgrade() {
                    s.update_trash_count();
                }
            });
            *this.trash_monitor.borrow_mut() = Some(m);
        }

        this.connect_dark();
        this
    }

    fn connect_dark(self: &Rc<Self>) {
        let w = Rc::downgrade(self);
        adw::StyleManager::default().connect_dark_notify(move |_| {
            if let Some(s) = w.upgrade() {
                s.painter.repaint();
            }
        });
    }

    pub fn connect_navigate(&self, f: impl Fn(gio::File) + 'static) {
        *self.on_navigate.borrow_mut() = Some(Rc::new(f));
    }

    /// Mittelklick auf einen Ort: in neuem Tab öffnen.
    pub fn connect_notify(&self, f: impl Fn(&str) + 'static) {
        *self.on_notify.borrow_mut() = Some(Rc::new(f));
    }

    /// Vor dem Aushängen eines Orts aufgerufen (Wurzel des Orts).
    pub fn connect_leave(&self, f: impl Fn(&gio::File) + 'static) {
        *self.on_leave.borrow_mut() = Some(Rc::new(f));
    }

    /// Laufwerk kurz aushängen: Bereiche verlassen den Ort und kehren danach zurück.
    pub fn connect_aside(&self, f: impl Fn(&gio::File) -> BackFn + 'static) {
        *self.on_aside.borrow_mut() = Some(Rc::new(f));
    }

    fn notify(&self, text: &str) {
        let cb = self.on_notify.borrow().clone();
        if let Some(cb) = cb {
            cb(text);
        }
    }

    /// Klick oder Enter auf eine Zeile: „Mit Server verbinden …“, einbinden oder öffnen.
    fn activate_node(self: &Rc<Self>, node: &SideNode) {
        let d = node.data().clone();
        if d.kind == Kind::Connect {
            let cb = self.on_connect.borrow().clone();
            if let Some(cb) = cb {
                cb();
            }
            return;
        }
        if d.kind == Kind::Scan {
            crate::netfind::start();
            return;
        }
        if let Some(v) = d.volume.filter(|v| v.get_mount().is_none()) {
            self.mount_volume(v, false);
            return;
        }
        if let Some(device) = d.blank {
            self.format_drive(device);
            return;
        }
        if let Some(f) = d.file {
            self.navigate(f);
        }
    }

    /// Datenträger oder Konto einbinden (im Hintergrund, Anmeldung über GTK), danach öffnen.
    fn mount_volume(self: &Rc<Self>, v: gio::Volume, new_tab: bool) {
        let w = Rc::downgrade(self);
        let parent = self.root.root().map(|r| r.upcast::<gtk::Widget>());
        glib::spawn_future_local(async move {
            let name = v.name().to_string();
            let r = crate::login::mount_volume(&v, parent).await;
            let Some(s) = w.upgrade() else { return };
            match r {
                Ok(()) => {
                    if let Some(root) = v.get_mount().map(|m| m.root()).or_else(|| v.activation_root()) {
                        if new_tab { s.open_tab(root) } else { s.navigate(root) }
                    }
                }
                Err(e) if crate::login::quiet(&e) => {}
                Err(e) => s.notify(&tr!("side-mount-failed", name = name, error = e.message())),
            }
        });
    }

    /// Aushängen, Auswerfen (Wechseldatenträger) bzw. Trennen (Netz). Bereiche, die dort stehen, gehen vorher
    /// in den persönlichen Ordner.
    fn unmount(self: &Rc<Self>, m: gio::Mount, name: String) {
        let root = m.root();
        let cb = self.on_leave.borrow().clone();
        if let Some(cb) = cb {
            cb(&root);
        }
        let w = Rc::downgrade(self);
        let parent = self.root.root().and_downcast::<gtk::Window>();
        glib::spawn_future_local(async move {
            // kurz warten, bis die Bereiche ihre Überwachung dort beendet haben
            glib::timeout_future(std::time::Duration::from_millis(150)).await;
            let op = gtk::MountOperation::new(parent.as_ref());
            let net = root.uri_scheme().is_some_and(|s| NET_SCHEMES.contains(&s.as_str()));
            let eject = m.can_eject();
            let r = if eject {
                m.eject_with_operation_future(gio::MountUnmountFlags::NONE, Some(&op)).await
            } else {
                m.unmount_with_operation_future(gio::MountUnmountFlags::NONE, Some(&op)).await
            };
            let Some(s) = w.upgrade() else { return };
            match r {
                Ok(()) if net => s.notify(&tr!("side-disconnected", name = name)),
                Ok(()) if eject => s.notify(&tr!("side-ejected", name = name)),
                Ok(()) => s.notify(&tr!("side-unmounted", name = name)),
                Err(e) if e.matches(gio::IOErrorEnum::FailedHandled) || e.matches(gio::IOErrorEnum::Cancelled) => {}
                Err(e) if e.matches(gio::IOErrorEnum::Busy) => {
                    s.notify(&tr!("side-busy", name = name))
                }
                Err(e) => s.notify(&tr!("side-unmount-failed", name = name, error = e.message())),
            }
        });
    }

    /// Rechtsklick auf eine Zeile: Kontextmenü.
    fn context_click(self: &Rc<Self>, widget: &gtk::Widget, node: &SideNode) {
        let g = gtk::GestureClick::builder().button(3).build();
        let (w, n, wd) = (Rc::downgrade(self), node.downgrade(), widget.downgrade());
        g.connect_pressed(move |g, _, x, y| {
            g.set_state(gtk::EventSequenceState::Claimed);
            if let (Some(s), Some(n), Some(wd)) = (w.upgrade(), n.upgrade(), wd.upgrade()) {
                s.context_menu(&wd, &n, x, y);
            }
        });
        widget.add_controller(g);
        // Prüfhilfe DM_SEITENMENUE="Name" bzw. "Name>Eintrag": Menü dieser Zeile öffnen (und Eintrag wählen)
        if let Some(want) = crate::fileops::test_env("DM_SEITENMENUE")
            && want.split('>').next() == Some(node.data().label.as_str())
            && !self.test_menu_done.get()
        {
            let (w, n, wd) = (Rc::downgrade(self), node.downgrade(), widget.downgrade());
            glib::timeout_add_local_once(std::time::Duration::from_millis(900), move || {
                let (Some(s), Some(n), Some(wd)) = (w.upgrade(), n.upgrade(), wd.upgrade()) else { return };
                // Die Seitenleiste kann inzwischen neu aufgebaut sein: nur eine sichtbare Zeile, nur einmal
                if !wd.is_mapped() || s.test_menu_done.replace(true) {
                    return;
                }
                let items = s.context_menu(&wd, &n, 30.0, 10.0);
                if let Some(entry) = want.split('>').nth(1).map(str::to_string) {
                    glib::timeout_add_local_once(std::time::Duration::from_millis(400), move || {
                        match items.iter().find(|(l, _)| *l == entry) {
                            Some((_, b)) => b.emit_clicked(),
                            None => eprintln!("DM_SEITENMENUE: kein Eintrag „{entry}“"),
                        }
                    });
                }
            });
        }
    }

    /// Kontextmenü einer Zeile: Öffnen, in neuem Tab, Einbinden/Aushängen/Auswerfen/Trennen, Lesezeichen.
    /// Gibt die Einträge zurück (für die Prüfhilfe).
    fn context_menu(self: &Rc<Self>, widget: &gtk::Widget, node: &SideNode, x: f64, y: f64) -> Vec<(String, gtk::Button)> {
        use crate::contextmenu::{close_menu, item, open_at, separator};
        use crate::icons::draw;
        let d = node.data().clone();
        let menu = gtk::Box::new(gtk::Orientation::Vertical, 0);
        let mut items: Vec<(String, gtk::Button)> = Vec::new();
        let add = |menu: &gtk::Box, items: &mut Vec<(String, gtk::Button)>, icon: &str, label: &str, f: Box<dyn Fn()>| {
            let b = item(icon, label, "");
            b.connect_clicked(move |b| {
                close_menu(b);
                f();
            });
            menu.append(&b);
            items.push((label.to_string(), b));
        };
        let w = Rc::downgrade(self);
        let unmounted = d.volume.clone().filter(|v| v.get_mount().is_none());
        let net = d.kind == Kind::Net;
        if let Some(v) = unmounted.clone() {
            let (w2, v2) = (w.clone(), v.clone());
            add(&menu, &mut items, if net { draw::SERVER } else { draw::DISK }, &if net { tr!("action-connect") } else { tr!("side-mount") }, Box::new(move || {
                if let Some(s) = w2.upgrade() {
                    s.mount_volume(v2.clone(), false);
                }
            }));
            let w = w.clone();
            add(&menu, &mut items, draw::TAB, &tr!("action-open-tab"), Box::new(move || {
                if let Some(s) = w.upgrade() {
                    s.mount_volume(v.clone(), true);
                }
            }));
        } else if let Some(f) = d.file.clone() {
            let (w2, f2) = (w.clone(), f.clone());
            add(&menu, &mut items, draw::FOLDER, &tr!("action-open"), Box::new(move || {
                if let Some(s) = w2.upgrade() {
                    s.navigate(f2.clone());
                }
            }));
            let w2 = w.clone();
            add(&menu, &mut items, draw::TAB, &tr!("action-open-tab"), Box::new(move || {
                if let Some(s) = w2.upgrade() {
                    s.open_tab(f.clone());
                }
            }));
        }
        if d.file.as_ref().is_some_and(|f| f.uri() == dm_core::trash::ROOT) {
            menu.append(&separator());
            let w2 = w.clone();
            add(&menu, &mut items, draw::TRASH, &tr!("action-empty-trash"), Box::new(move || {
                if let Some(s) = w2.upgrade() {
                    let _ = s.root.activate_action("win.empty-trash", None);
                }
            }));
            if let Some((_, b)) = items.last() {
                b.add_css_class("dm-danger");
                b.set_sensitive(!d.extra.is_empty());
            }
        }
        if let Some(m) = d.releasable().cloned() {
            menu.append(&separator());
            let label = release_label(net, &m);
            let (w2, label2) = (w.clone(), d.label.clone());
            add(&menu, &mut items, draw::EJECT, &label, Box::new(move || {
                if let Some(s) = w2.upgrade() {
                    s.unmount(m.clone(), label2.clone());
                }
            }));
        }
        let volume = d.mount.as_ref().and_then(|m| m.volume()).or_else(|| d.volume.clone());
        let mut device = d.blank.clone();
        if d.kind == Kind::Drive
            && let Some(v) = volume.filter(crate::drives::may_change)
        {
            device = v.identifier("unix-device").map(|s| s.to_string());
            menu.append(&separator());
            let w2 = w.clone();
            add(&menu, &mut items, draw::RENAME, &tr!("action-rename-more"), Box::new(move || {
                if let Some(s) = w2.upgrade() {
                    s.rename_drive(v.clone());
                }
            }));
        }
        if let Some(device) = device {
            let w2 = w.clone();
            add(&menu, &mut items, draw::DISK, &tr!("action-format-more"), Box::new(move || {
                if let Some(s) = w2.upgrade() {
                    s.format_drive(device.clone());
                }
            }));
            if let Some((_, b)) = items.last() {
                b.add_css_class("dm-danger");
            }
        }
        if d.kind == Kind::Found
            && let Some(f) = d.file.clone()
        {
            menu.append(&separator());
            let (w2, label) = (w.clone(), d.label.clone());
            add(&menu, &mut items, draw::PLUS, &tr!("action-keep"), Box::new(move || {
                if let Some(s) = w2.upgrade() {
                    s.keep_found(&f, &label);
                }
            }));
        }
        if net {
            match d.bookmark.clone() {
                Some(uri) => {
                    menu.append(&separator());
                    let (w2, u, l) = (w.clone(), uri.clone(), d.label.clone());
                    add(&menu, &mut items, draw::RENAME, &tr!("action-rename-more"), Box::new(move || {
                        if let Some(s) = w2.upgrade() {
                            s.rename_bookmark(&u, &l);
                        }
                    }));
                    let w2 = w.clone();
                    add(&menu, &mut items, draw::MINUS, &tr!("side-forget"), Box::new(move || {
                        let (w2, u) = (w2.clone(), uri.clone());
                        glib::spawn_future_local(async move {
                            if let Err(e) = crate::connect::change_bookmarks(move |t| dm_core::net::remove_bookmark(t, &u)).await
                                && let Some(s) = w2.upgrade()
                            {
                                s.notify(&e);
                            }
                        });
                    }));
                }
                None if d.mount.is_some() => {
                    if let Some(f) = d.file.clone().filter(|f| f.uri_scheme().is_some_and(|x| NET_SCHEMES.contains(&x.as_str()))) {
                        menu.append(&separator());
                        let (w2, label) = (w.clone(), d.label.clone());
                        add(&menu, &mut items, draw::PLUS, &tr!("action-keep"), Box::new(move || {
                            let (w2, u, l) = (w2.clone(), f.uri().to_string(), label.clone());
                            glib::spawn_future_local(async move {
                                if let Err(e) = crate::connect::change_bookmarks(move |t| dm_core::net::add_bookmark(t, &u, Some(&l))).await
                                    && let Some(s) = w2.upgrade()
                                {
                                    s.notify(&e);
                                }
                            });
                        }));
                    }
                }
                None => {}
            }
        }
        if items.is_empty() {
            return items;
        }
        let rect = gtk::gdk::Rectangle::new(x as i32, y as i32, 1, 1);
        open_at(widget, &rect, &menu);
        if let Some((_, b)) = items.first() {
            b.grab_focus();
        }
        items
    }

    /// Wechseldatenträger formatieren (7.7c).
    fn format_drive(self: &Rc<Self>, device: String) {
        let w = Rc::downgrade(self);
        let host = crate::formatdrive::Host {
            root: self.root.clone().upcast(),
            notify: Rc::new(move |t| {
                if let Some(s) = w.upgrade() {
                    s.notify(t);
                }
            }),
            aside: self.on_aside.borrow().clone(),
        };
        crate::formatdrive::open(host, device);
    }

    /// Bezeichnung eines Wechseldatenträgers ändern (7.7): erst ansehen, dann fragen.
    fn rename_drive(self: &Rc<Self>, v: gio::Volume) {
        use crate::drives::Refusal;
        let Some(device) = v.identifier("unix-device") else { return };
        let w = Rc::downgrade(self);
        glib::spawn_future_local(async move {
            let r = crate::drives::inspect(&device).await;
            let Some(s) = w.upgrade() else { return };
            match r {
                Ok(disk) => s.ask_label(v, disk),
                Err(Refusal::Text(t)) => s.notify(&t),
                Err(Refusal::Package(fs, package)) => {
                    let body = tr!("drive-package-body", fs = fs, package = package);
                    let body = format!("{body}\n\nsudo apt install {package}");
                    let d = adw::AlertDialog::new(Some(&tr!("drive-package")), Some(&body));
                    d.add_response("close", &tr!("action-dismiss"));
                    d.present(Some(&s.root));
                }
            }
        });
    }

    fn ask_label(self: &Rc<Self>, v: gio::Volume, disk: crate::drives::Disk) {
        let body = v.get_mount().map(|_| tr!("drive-rename-body"));
        let d = adw::AlertDialog::new(Some(&tr!("drive-rename")), body.as_deref());
        let entry = gtk::Entry::builder().text(&disk.label).placeholder_text(tr!("drive-no-label")).activates_default(true).build();
        crate::access::name(&entry, &tr!("drive-new-label"));
        let rule = dm_core::label::hint(&disk.fs);
        let hint = gtk::Label::builder().label(&rule).xalign(0.0).wrap(true).max_width_chars(36).build();
        hint.add_css_class("caption");
        let bx = gtk::Box::new(gtk::Orientation::Vertical, 6);
        bx.append(&entry);
        bx.append(&hint);
        d.set_extra_child(Some(&bx));
        d.add_responses(&[("cancel", &tr!("action-cancel")), ("rename", &tr!("action-rename"))]);
        d.set_response_appearance("rename", adw::ResponseAppearance::Suggested);
        d.set_default_response(Some("rename"));
        d.set_close_response("cancel");
        d.set_response_enabled("rename", false);
        let (d2, fs, old) = (d.downgrade(), disk.fs.clone(), disk.label.clone());
        entry.connect_changed(move |e| {
            let r = dm_core::label::check(&fs, &e.text());
            if let Some(d) = d2.upgrade() {
                d.set_response_enabled("rename", r.as_ref().is_ok_and(|l| *l != old));
            }
            hint.set_text(r.as_ref().err().unwrap_or(&rule));
            if r.is_err() { hint.add_css_class("error") } else { hint.remove_css_class("error") }
        });
        let (w, e, disk) = (Rc::downgrade(self), entry.clone(), RefCell::new(Some(disk)));
        d.connect_response(None, move |_, r| {
            if r == "rename"
                && let Some(s) = w.upgrade()
                && let Some(disk) = disk.take()
                && let Ok(label) = dm_core::label::check(&disk.fs, &e.text())
            {
                s.write_label(v.clone(), disk, label);
            }
        });
        d.present(Some(&self.root));
        let e = entry.clone();
        glib::idle_add_local_once(move || {
            e.grab_focus();
            e.select_region(0, -1);
        });
        if let Some(text) = crate::fileops::test_env("DM_EINGABE") {
            glib::timeout_add_local_once(std::time::Duration::from_millis(400), move || {
                entry.set_text(&text);
                if d.is_response_enabled("rename") {
                    crate::fileops::test_answer(&d);
                }
            });
        }
    }

    /// Aushängen, Bezeichnung schreiben, wieder einhängen. Auch wenn das Schreiben scheitert, kommt das Laufwerk zurück.
    fn write_label(self: &Rc<Self>, v: gio::Volume, disk: crate::drives::Disk, label: String) {
        let w = Rc::downgrade(self);
        let name = v.name().to_string();
        let say = move |t: String| {
            if let Some(s) = w.upgrade() {
                s.notify(&t);
            }
        };
        let aside = self.on_aside.borrow().clone();
        let parent = self.root.root().and_downcast::<gtk::Window>();
        glib::spawn_future_local(async move {
            let mut back = None;
            let mounted = v.get_mount();
            if let Some(m) = &mounted {
                let root = m.root();
                back = aside.map(|f| f(&root));
                // kurz warten, bis die Bereiche ihre Überwachung dort beendet haben
                glib::timeout_future(std::time::Duration::from_millis(150)).await;
                let op = gtk::MountOperation::new(parent.as_ref());
                if let Err(e) = m.unmount_with_operation_future(gio::MountUnmountFlags::NONE, Some(&op)).await {
                    if let Some(back) = back {
                        back(&root, true);
                    }
                    if e.matches(gio::IOErrorEnum::Busy) {
                        say(tr!("side-busy", name = name));
                    } else if !e.matches(gio::IOErrorEnum::FailedHandled) && !e.matches(gio::IOErrorEnum::Cancelled) {
                        say(tr!("side-unmount-failed", name = name, error = e.message()));
                    }
                    return;
                }
            }
            let written = disk.set_label(&label).await;
            let again = if mounted.is_some() { Some(disk.mount().await) } else { None };
            if let (Some(Ok(root)), Some(back)) = (&again, back) {
                back(root, true);
            }
            let done = match written {
                Ok(()) if label.is_empty() => tr!("drive-label-removed"),
                Ok(()) => tr!("drive-label-set", label = label),
                Err(e) => tr!("drive-label-failed", name = name, error = e),
            };
            say(match again {
                Some(Err(e)) => tr!("drive-not-back", done = done, error = e),
                _ => done,
            });
        });
    }

    /// Namen eines Netz-Lesezeichens ändern (Datei wie bei Nautilus).
    fn rename_bookmark(self: &Rc<Self>, uri: &str, current: &str) {
        let d = adw::AlertDialog::new(Some(&tr!("bookmark-rename")), None);
        let entry = gtk::Entry::builder().text(current).activates_default(true).build();
        d.set_extra_child(Some(&entry));
        d.add_responses(&[("cancel", &tr!("action-cancel")), ("rename", &tr!("action-rename"))]);
        d.set_response_appearance("rename", adw::ResponseAppearance::Suggested);
        d.set_default_response(Some("rename"));
        d.set_close_response("cancel");
        let (w, u, e) = (Rc::downgrade(self), uri.to_string(), entry.clone());
        d.connect_response(None, move |_, r| {
            if r != "rename" {
                return;
            }
            let (w, u, name) = (w.clone(), u.clone(), e.text().trim().to_string());
            glib::spawn_future_local(async move {
                let label = (!name.is_empty()).then_some(name);
                if let Err(err) = crate::connect::change_bookmarks(move |t| dm_core::net::add_bookmark(t, &u, label.as_deref())).await
                    && let Some(s) = w.upgrade()
                {
                    s.notify(&err);
                }
            });
        });
        d.present(Some(&self.root));
        let e = entry.clone();
        glib::idle_add_local_once(move || {
            e.grab_focus();
            e.select_region(0, -1);
        });
        if let Some(text) = crate::fileops::test_env("DM_EINGABE") {
            let (d, e) = (d.clone(), entry.clone());
            glib::timeout_add_local_once(std::time::Duration::from_millis(400), move || {
                e.set_text(&text);
                d.emit_by_name::<()>("response", &[&"rename"]);
            });
        }
    }

    pub fn connect_connect(&self, f: impl Fn() + 'static) {
        *self.on_connect.borrow_mut() = Some(Rc::new(f));
    }

    /// Gespeicherte Netzverbindungen (Netz-Lesezeichen) für „Mit Server verbinden …“.
    pub fn saved_connections(&self) -> Vec<(String, Option<String>)> {
        self.bookmarks.borrow().clone()
    }

    pub fn connect_open_tab(&self, f: impl Fn(gio::File) + 'static) {
        *self.on_open_tab.borrow_mut() = Some(Rc::new(f));
    }

    fn navigate(&self, file: gio::File) {
        let cb = self.on_navigate.borrow().clone();
        if let Some(cb) = cb {
            cb(file);
        }
    }

    fn open_tab(&self, file: gio::File) {
        let cb = self.on_open_tab.borrow().clone();
        if let Some(cb) = cb {
            cb(file);
        }
    }

    /// Aktueller Ordner: Kachel hervorheben, Baum bis dorthin aufklappen und die Zeile markieren.
    pub fn set_location(&self, file: &gio::File) {
        *self.location.borrow_mut() = Some(file.clone());
        for (target, button) in self.tile_buttons.borrow().iter() {
            if target.equal(file) {
                button.add_css_class("dm-current");
            } else {
                button.remove_css_class("dm-current");
            }
        }
        // Auswahldialog: derselbe Ordner kann mehrfach dastehen (offener Tab und im Baum), die angeklickte Zeile bleibt es
        let clicked = self.selection.selected_item().and_downcast::<gtk::TreeListRow>().and_then(|r| r.item()).and_downcast::<SideNode>();
        if self.choice.is_some() && clicked.is_some_and(|n| n.data().file.as_ref().is_some_and(|f| f.equal(file))) {
            self.reveal.replace(None);
            return;
        }
        *self.reveal.borrow_mut() = Some(file.clone());
        self.continue_reveal();
    }

    /// Einen Schritt Richtung Ziel: passende Zeile markieren, sonst den tiefsten passenden Vorfahren
    /// aufklappen. Sind dessen Unterordner noch nicht gelesen, geht es nach dem Lesen hier weiter.
    fn continue_reveal(&self) {
        let Some(target) = self.reveal.borrow().clone() else { return };
        let mut best: Option<(gtk::TreeListRow, usize)> = None;
        for pos in 0..self.tree.n_items() {
            let Some(row) = self.tree.item(pos).and_downcast::<gtk::TreeListRow>() else { continue };
            let Some(node) = row.item().and_downcast::<SideNode>() else { continue };
            let Some(file) = node.data().file.clone() else { continue };
            if file.equal(&target) {
                self.reveal.replace(None);
                self.selection.set_selected(pos);
                self.view.scroll_to(pos, gtk::ListScrollFlags::NONE, None);
                return;
            }
            if node.data().expandable && target.has_prefix(&file) {
                let depth = file.uri().len();
                if best.as_ref().is_none_or(|(_, d)| depth > *d) {
                    best = Some((row, depth));
                }
            }
        }
        match best {
            Some((row, _)) if !row.is_expanded() => row.set_expanded(true),
            Some((row, _)) => {
                let loaded = row.item().and_downcast::<SideNode>().is_some_and(|n| n.imp().loaded.get());
                if loaded {
                    // Ziel nicht im Baum (z. B. versteckter Ordner): nichts markieren
                    self.reveal.replace(None);
                    self.selection.set_selected(gtk::INVALID_LIST_POSITION);
                }
            }
            None => {
                self.reveal.replace(None);
                self.selection.set_selected(gtk::INVALID_LIST_POSITION);
            }
        }
    }

    /// Versteckte Ordner im Baum zeigen oder nicht (wie die Liste des aktiven Tabs, Strg+H). Alle
    /// aufgeklappten Ordner werden abgeglichen; was aufgeklappt war, bleibt es. Danach wieder bis zum
    /// aktuellen Ordner aufklappen (er kann selbst versteckt sein).
    pub fn set_show_hidden(self: &Rc<Self>, on: bool) {
        if self.show_hidden.replace(on) == on {
            return;
        }
        let open: Vec<(SideNode, gio::ListStore)> = (0..self.tree.n_items())
            .filter_map(|pos| self.tree.item(pos).and_downcast::<gtk::TreeListRow>())
            .filter(|row| row.is_expanded())
            .filter_map(|row| Some((row.item().and_downcast::<SideNode>()?, row.children().and_downcast::<gio::ListStore>()?)))
            .collect();
        self.reveal.replace(self.location.borrow().clone());
        for (node, store) in open {
            self.refresh_children(&node, &store);
        }
    }

    /// Unterordner von `node` im Hintergrund lesen und in `store` legen; danach den Ordner überwachen.
    fn load_children(self: &Rc<Self>, node: &SideNode, store: &gio::ListStore) {
        let Some(dir) = node.data().file.clone() else { return };
        node.imp().loaded.set(false);
        let found = node.data().kind == Kind::Found;
        let label = node.data().label.clone();
        let show_hidden = self.show_hidden.get();
        let parent = self.root.root().map(|r| r.upcast::<gtk::Widget>());
        let w = Rc::downgrade(self);
        let n = node.downgrade();
        let st = store.downgrade();
        glib::spawn_future_local(async move {
            // Gefundener Server (4b.3): Freigaben zeigen; braucht der Server eine Anmeldung, kommt der Dialog
            if found && !is_mounted(&dir) {
                let header = crate::login::Header::of(&dir, Some(&label));
                if let Err(e) = crate::login::mount_location(&dir, parent, header).await
                    && !e.matches(gio::IOErrorEnum::AlreadyMounted)
                {
                    if !crate::login::quiet(&e)
                        && let Some(s) = w.upgrade()
                    {
                        s.notify(&tr!("side-found-failed", name = label, error = e.message()));
                    }
                    if let Some(node) = n.upgrade() {
                        node.imp().loaded.set(true);
                        // erneutes Aufklappen versucht es noch einmal
                        node.imp().requested.set(false);
                        if let Some(s) = w.upgrade() {
                            s.collapse(&node);
                        }
                    }
                    return;
                }
            }
            let (tx, rx) = async_channel::bounded(1);
            dm_core::tree::spawn_list_dirs(source_of(&dir), show_hidden, tx);
            let result = rx.recv().await;
            let (Some(s), Some(node), Some(store)) = (w.upgrade(), n.upgrade(), st.upgrade()) else { return };
            if let Ok(Ok(dirs)) = result {
                let items: Vec<SideNode> = dirs
                    .into_iter()
                    .map(|d| folder_node(dir.child(&d.name), d.display, d.has_children != Some(false)))
                    .collect();
                store.splice(0, store.n_items(), &items);
            }
            node.imp().loaded.set(true);
            s.watch_children(&node, &store);
            s.continue_reveal();
        });
    }

    /// Aufgeklappten Ordner überwachen: neue, gelöschte und umbenannte Unterordner nachziehen (gesammelt).
    fn watch_children(self: &Rc<Self>, node: &SideNode, store: &gio::ListStore) {
        if node.imp().monitor.borrow().is_some() {
            return;
        }
        let Some(dir) = node.data().file.clone() else { return };
        if !["file", "trash"].iter().any(|s| dir.has_uri_scheme(s)) {
            return;
        }
        let Ok(monitor) = dir.monitor_directory(gio::FileMonitorFlags::WATCH_MOVES, None::<&gio::Cancellable>) else {
            return;
        };
        let w = Rc::downgrade(self);
        let n = node.downgrade();
        let st = store.downgrade();
        let pending = Rc::new(Cell::new(false));
        monitor.connect_changed(move |_, _, _, event| {
            use gio::FileMonitorEvent as E;
            if !matches!(event, E::Created | E::Deleted | E::MovedIn | E::MovedOut | E::Renamed) || pending.replace(true) {
                return;
            }
            let (w, n, st, pending) = (w.clone(), n.clone(), st.clone(), pending.clone());
            glib::timeout_add_local_once(Duration::from_millis(300), move || {
                pending.set(false);
                if let (Some(s), Some(node), Some(store)) = (w.upgrade(), n.upgrade(), st.upgrade()) {
                    s.refresh_children(&node, &store);
                }
            });
        });
        node.imp().monitor.replace(Some(monitor));
    }

    /// Unterordner neu lesen und abgleichen: vorhandene Zeilen bleiben (samt Aufklappzustand).
    fn refresh_children(self: &Rc<Self>, node: &SideNode, store: &gio::ListStore) {
        let Some(dir) = node.data().file.clone() else { return };
        let (tx, rx) = async_channel::bounded(1);
        dm_core::tree::spawn_list_dirs(source_of(&dir), self.show_hidden.get(), tx);
        let st = store.downgrade();
        let w = Rc::downgrade(self);
        glib::spawn_future_local(async move {
            let (Ok(Ok(dirs)), Some(store), Some(s)) = (rx.recv().await, st.upgrade(), w.upgrade()) else { return };
            let wanted: Vec<gio::File> = dirs.iter().map(|d| dir.child(&d.name)).collect();
            // Weg damit, was es nicht mehr gibt (von hinten)
            for i in (0..store.n_items()).rev() {
                let gone = store
                    .item(i)
                    .and_downcast::<SideNode>()
                    .and_then(|n| n.data().file.clone())
                    .is_none_or(|f| !wanted.iter().any(|x| x.equal(&f)));
                if gone {
                    store.remove(i);
                }
            }
            // Neues an seiner Stelle einfügen; die Reihenfolge der übrigen stimmt schon. Hat sich nur geändert,
            // ob ein Ordner Unterordner hat (z. B. nur versteckte), wird seine Zeile ersetzt: zugeklappt war
            // sie dann ohnehin bzw. leer.
            for (j, (d, file)) in dirs.into_iter().zip(wanted).enumerate() {
                let j = j as u32;
                let expandable = d.has_children != Some(false);
                let existing = store.item(j).and_downcast::<SideNode>();
                let same = existing.as_ref().and_then(|n| n.data().file.clone()).is_some_and(|f| f.equal(&file));
                if !same {
                    store.insert(j, &folder_node(file, d.display, expandable));
                } else if existing.is_some_and(|n| n.data().expandable != expandable) {
                    store.splice(j, 1, &[folder_node(file, d.display, expandable)]);
                }
            }
            // Der geöffnete Ordner ist eben erst dazugekommen (gerade angelegt und betreten): jetzt markieren
            let here = s.location.borrow().clone();
            if s.selection.selected() == gtk::INVALID_LIST_POSITION
                && here.as_ref().and_then(|l| l.parent()).is_some_and(|p| p.equal(&dir))
            {
                s.reveal.replace(here);
            }
            s.continue_reveal();
        });
    }

    // ─── Aufbau ───────────────────────────────────────────────────────────────

    fn build_tiles(self: &Rc<Self>) {
        let home = glib::home_dir();
        let mut n = 0;
        for tile in &TILES {
            let Some(path) = glib::user_special_dir(tile.dir).filter(|p| *p != home) else { continue };
            let image = self.painter.image(tile.path, Some((tile.color, tile.color_dark)), 22);
            let b = gtk::Box::new(gtk::Orientation::Vertical, 5);
            b.append(&image);
            let l = gtk::Label::new(Some(&tile.label()));
            l.set_ellipsize(gtk::pango::EllipsizeMode::End);
            b.append(&l);
            let button = gtk::Button::builder().child(&b).tooltip_text(path.display().to_string()).build();
            button.add_css_class("flat");
            button.add_css_class("dm-tile");
            let file = gio::File::for_path(&path);
            let w = Rc::downgrade(self);
            let f = file.clone();
            button.connect_clicked(move |_| {
                if let Some(s) = w.upgrade() {
                    s.navigate(f.clone());
                }
            });
            self.middle_click(&button, file.clone());
            let w = Rc::downgrade(self);
            let f = file.clone();
            crate::dnd::folder_target(&button, file.clone(), move || {
                if let Some(s) = w.upgrade() {
                    s.navigate(f.clone());
                }
            });
            self.tiles.attach(&button, n % 3, n / 3, 1, 1);
            self.tile_buttons.borrow_mut().push((file, button));
            n += 1;
        }
    }

    /// Unten fest „Einstellungen“, rechts der Griff zum Ziehen der Breite.
    fn build_bottom(&self) {
        if self.choice.is_some() {
            return;
        }
        let content = self.root.child().and_downcast::<gtk::Box>().expect("Box");
        let settings = gtk::Button::new();
        let sb = gtk::Box::new(gtk::Orientation::Horizontal, 10);
        sb.append(&self.painter.image(crate::icons::draw::SLIDERS, None, 16));
        sb.append(&gtk::Label::new(Some(&tr!("settings-title"))));
        settings.set_child(Some(&sb));
        settings.add_css_class("flat");
        settings.add_css_class("dm-row");
        settings.add_css_class("dm-settings");
        settings.set_tooltip_text(Some(&tr!("side-settings")));
        settings.set_action_name(Some("win.settings"));
        content.append(&settings);

        let grip = gtk::Box::new(gtk::Orientation::Vertical, 0);
        grip.add_css_class("dm-grip");
        grip.set_halign(gtk::Align::End);
        grip.set_valign(gtk::Align::Center);
        grip.set_can_target(false);
        self.root.add_overlay(&grip);
    }

    fn middle_click(self: &Rc<Self>, widget: &impl IsA<gtk::Widget>, file: gio::File) {
        let middle = gtk::GestureClick::builder().button(2).build();
        let w = Rc::downgrade(self);
        middle.connect_released(move |g, _, _, _| {
            g.set_state(gtk::EventSequenceState::Claimed);
            if let Some(s) = w.upgrade() {
                s.open_tab(file.clone());
            }
        });
        widget.add_controller(middle);
    }

    fn factory(self: &Rc<Self>) -> gtk::SignalListItemFactory {
        let factory = gtk::SignalListItemFactory::new();
        factory.connect_setup(|_, obj| {
            let li = obj.downcast_ref::<gtk::ListItem>().expect("ListItem");
            li.set_child(Some(&gtk::TreeExpander::new()));
        });
        let w = Rc::downgrade(self);
        factory.connect_bind(move |_, obj| {
            let li = obj.downcast_ref::<gtk::ListItem>().expect("ListItem");
            let Some(s) = w.upgrade() else { return };
            let expander = li.child().and_downcast::<gtk::TreeExpander>().expect("TreeExpander");
            let row = li.item().and_downcast::<gtk::TreeListRow>().expect("TreeListRow");
            let node = row.item().and_downcast::<SideNode>().expect("SideNode");
            expander.set_list_row(Some(&row));
            let kind = node.data().kind;
            let treeish = matches!(kind, Kind::Place | Kind::Drive | Kind::Net | Kind::Folder | Kind::Found);
            // Eigener Winkel wie im Entwurf statt des Dreiecks aus dem Thema; der Expander rückt nur ein
            expander.set_hide_expander(true);
            expander.set_indent_for_icon(false);
            let navigable = treeish && {
                let d = node.data();
                d.file.is_some() || d.volume.is_some() || d.blank.is_some()
            };
            li.set_selectable(navigable);
            li.set_activatable(navigable);
            let button_like = matches!(kind, Kind::Connect | Kind::Scan);
            li.set_activatable(navigable || button_like);
            li.set_focusable(navigable || button_like || kind == Kind::Tiles);
            let child = s.row_widget(&node);
            if treeish && let Some(b) = child.downcast_ref::<gtk::Box>() {
                b.prepend(&s.chevron(&row, &node));
            }
            if kind == Kind::Found {
                let (w2, n2) = (Rc::downgrade(&s), node.downgrade());
                let load = move |r: &gtk::TreeListRow| {
                    if let (true, Some(s), Some(n)) = (r.is_expanded(), w2.upgrade(), n2.upgrade())
                        && !n.imp().requested.replace(true)
                        && let Some(store) = r.children().and_downcast::<gio::ListStore>()
                    {
                        s.load_children(&n, &store);
                    }
                };
                load(&row);
                let id = row.connect_expanded_notify(load);
                if let Some((old, old_id)) = node.imp().found_handler.replace(Some((row.downgrade(), id)))
                    && let Some(old) = old.upgrade()
                {
                    old.disconnect(old_id);
                }
            }
            if navigable || button_like {
                let click = gtk::GestureClick::builder().button(1).build();
                let w2 = Rc::downgrade(&s);
                let n2 = node.downgrade();
                click.connect_released(move |_, n, _, _| {
                    if n == 1
                        && let (Some(s), Some(node)) = (w2.upgrade(), n2.upgrade())
                    {
                        s.activate_node(&node);
                    }
                });
                child.add_controller(click);
                if navigable && s.choice.is_none() {
                    s.context_click(&child, &node);
                }
            }
            if navigable && s.choice.is_none() && node.data().volume.is_none() && let Some(file) = node.data().file.clone() {
                // Ablegen: in diesen Ort bzw. Ordner, auf den Papierkorb hineinwerfen (2.3)
                // Server ohne Freigabe (gefunden) nimmt nichts auf
                if !file.has_uri_scheme("recent") && kind != Kind::Found {
                    let w2 = Rc::downgrade(&s);
                    let n2 = node.downgrade();
                    crate::dnd::folder_target(&child, file.clone(), move || {
                        if let (Some(s), Some(node)) = (w2.upgrade(), n2.upgrade()) {
                            s.activate_node(&node);
                        }
                    });
                }
                s.middle_click(&child, file);
            }
            expander.set_child(Some(&child));
            // Für Vorleseprogramme: die Zeile hat den Fokus, ihr Text steckt sonst nur in den Teilen darin
            let inner = node.imp().updater.take();
            let l = li.downgrade();
            let update = move |d: &Data| {
                if let Some(u) = &inner {
                    u(d);
                }
                if let Some(l) = l.upgrade() {
                    l.set_accessible_label(&spoken(d));
                }
            };
            update(&node.data());
            node.imp().updater.replace(Some(Box::new(update)));
        });
        factory.connect_unbind(|_, obj| {
            let li = obj.downcast_ref::<gtk::ListItem>().expect("ListItem");
            if let Some(expander) = li.child().and_downcast::<gtk::TreeExpander>() {
                expander.set_child(None::<&gtk::Widget>);
                expander.set_list_row(None);
            }
            if let Some(node) = li.item().and_downcast::<gtk::TreeListRow>().and_then(|r| r.item()).and_downcast::<SideNode>() {
                node.imp().updater.replace(None);
                for slot in [&node.imp().expand_handler, &node.imp().found_handler] {
                    if let Some((row, id)) = slot.take()
                        && let Some(row) = row.upgrade()
                    {
                        row.disconnect(id);
                    }
                }
            }
        });
        factory
    }

    /// Winkel ▸/▾ vor einer Baumzeile; Klick klappt auf oder zu (ohne zu navigieren).
    fn chevron(&self, row: &gtk::TreeListRow, node: &SideNode) -> gtk::Image {
        let image = self.painter.image(icons::CHEVRON, Some(("#77767b", "#9a9996")), 12);
        image.add_css_class("dm-chev");
        if !row.is_expandable() {
            image.set_opacity(0.0);
            image.set_can_target(false);
            return image;
        }
        let set = |img: &gtk::Image, open: bool| {
            if open {
                img.add_css_class("open");
            } else {
                img.remove_css_class("open");
            }
        };
        set(&image, row.is_expanded());
        let img = image.downgrade();
        let id = row.connect_expanded_notify(move |r| {
            if let Some(i) = img.upgrade() {
                set(&i, r.is_expanded());
            }
        });
        if let Some((old, old_id)) = node.imp().expand_handler.replace(Some((row.downgrade(), id)))
            && let Some(old) = old.upgrade()
        {
            old.disconnect(old_id);
        }
        let click = gtk::GestureClick::builder().button(1).build();
        let r = row.downgrade();
        click.connect_pressed(move |g, _, _, _| {
            // Beansprucht den Klick, damit die Zeile nicht zusätzlich navigiert
            g.set_state(gtk::EventSequenceState::Claimed);
            if let Some(r) = r.upgrade() {
                r.set_expanded(!r.is_expanded());
            }
        });
        image.add_controller(click);
        image
    }

    /// Inhalt einer Zeile je nach Art.
    fn row_widget(self: &Rc<Self>, node: &SideNode) -> gtk::Widget {
        let d = node.data().clone();
        match d.kind {
            Kind::Tiles => {
                // Die Kacheln gibt es nur einmal: aus einer früher gebundenen Zeile lösen
                if let Some(old) = self.tiles.parent().and_downcast::<gtk::Box>() {
                    old.remove(&self.tiles);
                }
                let b = gtk::Box::new(gtk::Orientation::Vertical, 6);
                b.add_css_class("dm-quick");
                b.append(&caption(&tr!("side-quick")));
                b.append(&self.tiles);
                b.upcast()
            }
            Kind::Caption => {
                let l = caption(&d.label);
                l.add_css_class("dm-section");
                l.upcast()
            }
            Kind::Empty => {
                let l = gtk::Label::builder().label(&d.label).xalign(0.0).build();
                l.add_css_class("dm-empty");
                l.upcast()
            }
            Kind::Connect => {
                let b = gtk::Box::new(gtk::Orientation::Horizontal, 8);
                b.add_css_class("dm-srow");
                b.add_css_class("dm-connect");
                b.append(&self.painter.image(PLUS, Some(("#1c71d8", "#78aeed")), 16));
                b.append(&gtk::Label::new(Some(&d.label)));
                b.set_tooltip_text(Some(&tr!("side-connect-tip")));
                b.upcast()
            }
            Kind::Drive => {
                let outer = gtk::Box::new(gtk::Orientation::Horizontal, 8);
                outer.add_css_class("dm-srow");
                outer.add_css_class("dm-drive");
                outer.append(&self.painter.image(d.icon, None, 16));
                let col = gtk::Box::new(gtk::Orientation::Vertical, 4);
                col.set_hexpand(true);
                col.set_valign(gtk::Align::Center);
                let top = gtk::Box::new(gtk::Orientation::Horizontal, 6);
                top.append(&name_label(&d.label));
                let free = gtk::Label::new(Some(&d.extra));
                free.add_css_class("dm-count");
                top.append(&free);
                col.append(&top);
                let bar = gtk::ProgressBar::new();
                bar.add_css_class("dm-usage");
                crate::access::name(&bar, &tr!("side-usage"));
                col.append(&bar);
                outer.append(&col);
                let eject = d.mount.as_ref().map(|m| eject_button(self, m, &d.label));
                if let Some(b) = &eject {
                    outer.append(b);
                }
                if d.volume.is_some() || d.blank.is_some() {
                    outer.add_css_class("dm-offline");
                }
                let apply = {
                    let (free, bar, outer) = (free.downgrade(), bar.downgrade(), outer.downgrade());
                    let eject = eject.map(|b| b.downgrade());
                    move |d: &Data| {
                        if let Some(b) = eject.as_ref().and_then(|b| b.upgrade()) {
                            b.set_visible(d.releasable().is_some());
                        }
                        let (Some(free), Some(bar), Some(outer)) = (free.upgrade(), bar.upgrade(), outer.upgrade()) else { return };
                        free.set_text(&d.extra);
                        bar.set_visible(d.usage.is_some());
                        bar.set_fraction(d.usage.unwrap_or(0.0));
                        if d.usage.is_some_and(|u| u >= 0.9) {
                            bar.add_css_class("voll");
                        }
                        outer.set_tooltip_text(d.tip.as_deref());
                    }
                };
                apply(&d);
                node.imp().updater.replace(Some(Box::new(apply)));
                outer.upcast()
            }
            Kind::Net => {
                let b = gtk::Box::new(gtk::Orientation::Horizontal, 8);
                b.add_css_class("dm-srow");
                b.append(&self.painter.image(d.icon, None, 16));
                b.append(&name_label(&d.label));
                let dot = gtk::Box::new(gtk::Orientation::Horizontal, 0);
                dot.add_css_class("dm-dot");
                dot.set_valign(gtk::Align::Center);
                b.append(&dot);
                let l = gtk::Label::new(Some(&d.extra));
                l.add_css_class("dm-count");
                b.append(&l);
                if let Some(e) = d.releasable().map(|m| eject_button(self, m, &d.label)) {
                    b.append(&e);
                }
                // Punkt: grün = antwortet (Probe) bzw. eingebunden, grau und blass = offline
                let apply = {
                    let (b, dot, l) = (b.downgrade(), dot.downgrade(), l.downgrade());
                    move |d: &Data| {
                        let (Some(b), Some(dot), Some(l)) = (b.upgrade(), dot.upgrade(), l.upgrade()) else { return };
                        let ok = d.reachable.unwrap_or(d.connected);
                        if ok {
                            dot.add_css_class("ok");
                            b.remove_css_class("dm-offline");
                        } else {
                            dot.remove_css_class("ok");
                            b.add_css_class("dm-offline");
                        }
                        l.set_text(&d.extra);
                        b.set_tooltip_text(d.tip.as_deref());
                    }
                };
                apply(&d);
                node.imp().updater.replace(Some(Box::new(apply)));
                b.upcast()
            }
            Kind::Found => {
                let b = gtk::Box::new(gtk::Orientation::Horizontal, 8);
                b.add_css_class("dm-srow");
                b.add_css_class("dm-found");
                b.append(&self.painter.image(d.icon, Some(("#77767b", "#9a9996")), 16));
                b.append(&name_label(&d.label));
                // „+“ erscheint beim Überfahren an der Stelle der Art („SMB“), damit die rechte Kante gleich bleibt
                let l = gtk::Label::builder().label(&d.extra).xalign(1.0).build();
                l.add_css_class("dm-count");
                let end = gtk::Overlay::new();
                end.set_child(Some(&l));
                let keep = gtk::Button::from_icon_name("list-add-symbolic");
                keep.add_css_class("flat");
                keep.add_css_class("dm-keep");
                keep.set_valign(gtk::Align::Center);
                keep.set_tooltip_text(Some(&tr!("action-keep")));
                if let Some(f) = d.file.clone() {
                    let (w, label) = (Rc::downgrade(self), d.label.clone());
                    keep.connect_clicked(move |_| {
                        if let Some(s) = w.upgrade() {
                            s.keep_found(&f, &label);
                        }
                    });
                }
                keep.set_halign(gtk::Align::End);
                end.add_overlay(&keep);
                b.append(&end);
                b.set_tooltip_text(d.tip.as_deref());
                b.upcast()
            }
            Kind::Scan => {
                let b = gtk::Box::new(gtk::Orientation::Horizontal, 8);
                b.add_css_class("dm-srow");
                b.add_css_class("dm-connect");
                b.append(&self.painter.image(d.icon, Some(("#1c71d8", "#78aeed")), 16));
                let l = gtk::Label::builder().xalign(0.0).hexpand(true).build();
                b.append(&l);
                let spinner = gtk::Spinner::new();
                b.append(&spinner);
                let apply = {
                    let (b, l, spinner) = (b.downgrade(), l.downgrade(), spinner.downgrade());
                    move |d: &Data| {
                        let (Some(b), Some(l), Some(spinner)) = (b.upgrade(), l.upgrade(), spinner.upgrade()) else { return };
                        l.set_text(&d.label);
                        spinner.set_visible(d.connected);
                        spinner.set_spinning(d.connected);
                        b.set_tooltip_text(d.tip.as_deref());
                    }
                };
                apply(&d);
                node.imp().updater.replace(Some(Box::new(apply)));
                b.upcast()
            }
            Kind::Place | Kind::Folder => {
                let b = gtk::Box::new(gtk::Orientation::Horizontal, 8);
                b.add_css_class("dm-srow");
                b.append(&self.painter.image(d.icon, d.color, 16));
                b.append(&name_label(&d.label));
                let count = gtk::Label::new(Some(&d.extra));
                count.add_css_class("dm-count");
                b.append(&count);
                let c = count.downgrade();
                node.imp().updater.replace(Some(Box::new(move |d: &Data| {
                    if let Some(c) = c.upgrade() {
                        c.set_text(&d.extra);
                    }
                })));
                b.upcast()
            }
        }
    }

    /// Enter öffnet; Rechts klappt auf bzw. geht zum ersten Unterordner, Links klappt zu bzw. geht zum
    /// übergeordneten Ordner (wie im Explorer).
    fn connect_keys(self: &Rc<Self>) {
        let w = Rc::downgrade(self);
        self.view.connect_activate(move |_, pos| {
            let Some(s) = w.upgrade() else { return };
            let Some(node) =
                s.tree.item(pos).and_downcast::<gtk::TreeListRow>().and_then(|r| r.item()).and_downcast::<SideNode>()
            else {
                return;
            };
            s.activate_node(&node);
        });
        let keys = gtk::EventControllerKey::new();
        keys.set_propagation_phase(gtk::PropagationPhase::Capture);
        let w = Rc::downgrade(self);
        keys.connect_key_pressed(move |_, key, _, mods| {
            let Some(s) = w.upgrade() else { return glib::Propagation::Proceed };
            // Menü-Taste oder Umschalt+F10: Kontextmenü der Zeile mit dem Fokus (3.2)
            let menu_key = (key == gtk::gdk::Key::Menu && mods.is_empty())
                || (key == gtk::gdk::Key::F10 && mods == gtk::gdk::ModifierType::SHIFT_MASK);
            if menu_key {
                if s.choice.is_none()
                    && let Some(row) = s.focused_row()
                    && let Some(node) = row.item().and_downcast::<SideNode>()
                    && let Some(child) = s.view.focus_child().and_then(|r| r.first_child()).and_downcast::<gtk::TreeExpander>().and_then(|e| e.child())
                {
                    s.context_menu(&child, &node, 24.0, child.height() as f64 / 2.0);
                    return glib::Propagation::Stop;
                }
                return glib::Propagation::Proceed;
            }
            if !mods.is_empty() || !matches!(key, gtk::gdk::Key::Left | gtk::gdk::Key::Right) {
                return glib::Propagation::Proceed;
            }
            if s.tree_key(key == gtk::gdk::Key::Right) {
                glib::Propagation::Stop
            } else {
                glib::Propagation::Proceed
            }
        });
        self.view.add_controller(keys);
    }

    /// Rechts/Links auf der Zeile mit dem Fokus; `false`, wenn keine Baumzeile den Fokus hat.
    fn tree_key(&self, right: bool) -> bool {
        let Some(row) = self.focused_row() else { return false };
        if right {
            if row.is_expandable() && !row.is_expanded() {
                row.set_expanded(true);
            } else if row.is_expanded() && row.children().is_some_and(|c| c.n_items() > 0) {
                self.view.scroll_to(row.position() + 1, gtk::ListScrollFlags::FOCUS, None);
            }
        } else if row.is_expanded() {
            row.set_expanded(false);
        } else if let Some(parent) = row.parent() {
            self.view.scroll_to(parent.position(), gtk::ListScrollFlags::FOCUS, None);
        }
        true
    }

    fn focused_row(&self) -> Option<gtk::TreeListRow> {
        let row_widget = self.view.focus_child()?;
        let expander = row_widget.first_child().and_downcast::<gtk::TreeExpander>()?;
        expander.list_row()
    }

    // ─── Papierkorb, Laufwerke, Netz ──────────────────────────────────────────

    fn update_trash_count(self: &Rc<Self>) {
        let w = Rc::downgrade(self);
        glib::spawn_future_local(async move {
            let info = gio::File::for_uri("trash:///")
                .query_info_future("trash::item-count", gio::FileQueryInfoFlags::NONE, glib::Priority::LOW)
                .await;
            let Some(s) = w.upgrade() else { return };
            let n = info.map(|i| i.attribute_uint32("trash::item-count")).unwrap_or(0);
            s.trash.update(|d| d.extra = if n > 0 { n.to_string() } else { String::new() });
        });
    }

    /// Lesezeichen aus `~/.config/gtk-3.0/bookmarks` (wie Nautilus); hier nur die Netz-Lesezeichen.
    fn load_bookmarks(self: &Rc<Self>) {
        let w = Rc::downgrade(self);
        glib::spawn_future_local(async move {
            let file = gio::File::for_path(crate::connect::bookmarks_path());
            // Änderungen (auch von Nautilus oder „Mit Server verbinden …“) sofort übernehmen
            if let Some(s) = w.upgrade()
                && s.bookmarks_monitor.borrow().is_none()
                && let Ok(m) = file.monitor_file(gio::FileMonitorFlags::WATCH_MOVES, None::<&gio::Cancellable>)
            {
                let w2 = w.clone();
                m.connect_changed(move |_, _, _, ev| {
                    if matches!(ev, gio::FileMonitorEvent::ChangesDoneHint | gio::FileMonitorEvent::Created | gio::FileMonitorEvent::Deleted | gio::FileMonitorEvent::MovedIn | gio::FileMonitorEvent::Renamed)
                        && let Some(s) = w2.upgrade()
                    {
                        s.load_bookmarks();
                    }
                });
                s.bookmarks_monitor.replace(Some(m));
            }
            let text = match file.load_contents_future().await {
                Ok((bytes, _)) => String::from_utf8_lossy(&bytes).into_owned(),
                Err(_) => String::new(),
            };
            let Some(s) = w.upgrade() else { return };
            let marks = dm_core::net::parse_bookmarks(&text)
                .into_iter()
                .filter(|(uri, _)| NET_SCHEMES.contains(&uri.split(':').next().unwrap_or("")))
                .collect();
            *s.bookmarks.borrow_mut() = marks;
            s.rebuild_mounts();
        });
    }

    /// Laufwerke (System und eingebundene Datenträger) und Netzwerk neu; der Rest des Baums bleibt.
    fn rebuild_mounts(self: &Rc<Self>) {
        if self.choice.is_some() {
            return self.rebuild_choice();
        }
        let mut items = vec![self.drive_node(&tr!("side-system"), gio::File::for_path("/"))];
        let mut mounts: Vec<gio::Mount> = self.volumes.mounts().into_iter().filter(|m| !m.is_shadowed()).collect();
        mounts.sort_by_cached_key(|m| dm_core::sort::order(&m.name()));
        let mut net = Vec::new();
        let mut net_roots = Vec::new();
        let mut mounted = Vec::new();
        for m in &mounts {
            let r = m.root();
            let scheme = r.uri_scheme().map(|s| s.to_string()).unwrap_or_default();
            if NET_SCHEMES.contains(&scheme.as_str()) || (scheme != "file" && m.drive().is_none()) {
                // gemerkter Name, wenn es für diesen Ort ein Lesezeichen gibt
                let mark = self.bookmarks.borrow().iter().find(|(u, _)| gio::File::for_uri(u).equal(&r)).cloned();
                let label = mark.as_ref().and_then(|(_, l)| l.clone()).unwrap_or_else(|| m.name().to_string());
                net_roots.push(r.clone());
                let n = net_node(&label, &scheme, true, r);
                n.update(|d| {
                    d.mount = Some(m.clone());
                    d.bookmark = mark.map(|(u, _)| u);
                });
                net.push(n);
            } else {
                let n = self.drive_node(&m.name(), r);
                n.update(|d| {
                    d.mount = Some(m.clone());
                    // Bis UDisks2 antwortet, fehlt der Knopf lieber kurz, als dass er aufblitzt; bei Sticks ist er gleich da
                    d.permanent = m.volume().is_some() && !m.can_eject();
                });
                mounted.push(n.downgrade());
                items.push(n);
            }
        }
        // Nicht eingebundene Datenträger und Online-Konten: Klick bindet ein
        let mut volumes: Vec<gio::Volume> =
            self.volumes.volumes().into_iter().filter(|v| v.get_mount().is_none() && v.can_mount()).collect();
        volumes.sort_by_cached_key(|v| dm_core::sort::order(&v.name()));
        for v in volumes {
            let root = v.activation_root();
            let scheme = root.as_ref().and_then(|r| r.uri_scheme()).map(|s| s.to_string()).unwrap_or_default();
            if !scheme.is_empty() && scheme != "file" {
                let n = net_node(&v.name(), &scheme, false, root.clone().unwrap_or_else(|| gio::File::for_uri("network:///")));
                n.update(|d| {
                    d.extra = short_scheme(&scheme);
                    d.tip = Some(tr!("side-not-connected"));
                    d.volume = Some(v.clone());
                });
                net.push(n);
            } else {
                items.push(SideNode::new(Data {
                    kind: Kind::Drive,
                    label: v.name().to_string(),
                    icon: DRIVE,
                    extra: tr!("side-not-mounted"),
                    tip: Some(tr!("side-click-mounts")),
                    volume: Some(v),
                    ..Default::default()
                }));
            }
        }
        // Eingesteckt, aber leer oder unlesbar: sonst wäre ein solcher Stick gar nicht zu sehen. CD-Laufwerke nicht
        for drive in self.volumes.connected_drives() {
            let device = drive.identifier("unix-device").map(|s| s.to_string()).filter(|d| !d.starts_with("/dev/sr"));
            let Some(device) = device.filter(|_| drive.is_removable() && drive.has_media() && !drive.has_volumes()) else { continue };
            items.push(SideNode::new(Data {
                kind: Kind::Drive,
                label: drive.name().to_string(),
                icon: DRIVE,
                extra: tr!("side-blank"),
                tip: Some(tr!("side-blank-tip")),
                blank: Some(device),
                ..Default::default()
            }));
        }
        for (uri, label) in self.bookmarks.borrow().iter() {
            let f = gio::File::for_uri(uri);
            if net_roots.iter().any(|r| f.equal(r) || f.has_prefix(r)) {
                continue;
            }
            let scheme = f.uri_scheme().map(|s| s.to_string()).unwrap_or_default();
            let name = label.clone().unwrap_or_else(|| {
                glib::Uri::parse(uri, glib::UriFlags::NONE)
                    .ok()
                    .and_then(|u| u.host().map(|h| h.to_string()))
                    .unwrap_or(uri.clone())
            });
            let n = net_node(&name, &scheme, false, f);
            n.update(|d| d.bookmark = Some(uri.clone()));
            net.push(n);
        }
        items.push(node(Kind::Caption, &tr!("side-network"), "", None));
        if net.is_empty() {
            items.push(node(Kind::Empty, &tr!("side-network-none"), "", None));
        }
        self.net_nodes.replace(net.clone());
        items.extend(net);
        // Der Abschnitt „Im Netz gefunden“ bleibt stehen (samt Aufklappzustand), wenn es ihn schon gibt
        let caption = (0..self.roots.n_items()).find(|&i| self.roots.item(i).is_some_and(|x| x == *self.found_caption.upcast_ref::<glib::Object>()));
        match caption {
            Some(end) => {
                self.roots.splice(DYNAMIC_START, end - DYNAMIC_START, &items);
                self.update_found();
            }
            None => {
                items.extend(self.found_section());
                items.push(node(Kind::Connect, &tr!("action-connect-server"), "", None));
                let n = self.roots.n_items().saturating_sub(DYNAMIC_START);
                self.roots.splice(DYNAMIC_START, n, &items);
            }
        }
        if let Some(loc) = self.location.borrow().clone() {
            *self.reveal.borrow_mut() = Some(loc);
        }
        self.continue_reveal();
        self.probe_net();
        if !mounted.is_empty() {
            glib::spawn_future_local(async move {
                let permanent = crate::drives::permanent_mounts().await;
                for n in mounted.iter().filter_map(|n| n.upgrade()) {
                    n.update(|d| d.permanent = d.file.as_ref().and_then(|f| f.path()).is_some_and(|p| permanent.contains(&p)));
                }
            });
        }
    }

    /// Auswahldialog: „Laufwerke und Netz“ neu, der Rest bleibt. Was noch nicht eingebunden ist, bindet ein Klick ein.
    fn rebuild_choice(self: &Rc<Self>) {
        let place = |label: &str, icon: &'static str, file: gio::File, expandable: bool| {
            SideNode::new(Data { kind: Kind::Place, label: label.to_string(), icon, file: Some(file), expandable, ..Default::default() })
        };
        let mut items = vec![place(&tr!("side-system"), DRIVE, gio::File::for_path("/"), true)];
        let mut net: Vec<SideNode> = Vec::new();
        let mut mounts: Vec<gio::Mount> = self.volumes.mounts().into_iter().filter(|m| !m.is_shadowed()).collect();
        mounts.sort_by_cached_key(|m| dm_core::sort::order(&m.name()));
        let marks = self.bookmarks.borrow();
        for m in &mounts {
            let r = m.root();
            if r.is_native() {
                items.push(place(&m.name(), DRIVE, r, true));
            } else {
                let mark = marks.iter().find(|(u, _)| gio::File::for_uri(u).equal(&r)).and_then(|(_, l)| l.clone());
                net.push(place(&mark.unwrap_or_else(|| m.name().to_string()), SERVER, r, true));
            }
        }
        let mut volumes: Vec<gio::Volume> =
            self.volumes.volumes().into_iter().filter(|v| v.get_mount().is_none() && v.can_mount()).collect();
        volumes.sort_by_cached_key(|v| dm_core::sort::order(&v.name()));
        for v in volumes {
            let remote = v.activation_root().is_some_and(|r| !r.is_native());
            let n = SideNode::new(Data {
                kind: Kind::Place,
                label: v.name().to_string(),
                icon: if remote { SERVER } else { DRIVE },
                tip: Some(tr!("side-click-mounts")),
                volume: Some(v),
                ..Default::default()
            });
            if remote { net.push(n) } else { items.push(n) }
        }
        for (uri, label) in marks.iter() {
            let f = gio::File::for_uri(uri);
            if mounts.iter().map(|m| m.root()).any(|r| f.equal(&r) || f.has_prefix(&r)) {
                continue;
            }
            let name = label.clone().unwrap_or_else(|| crate::pathbar::net_root_label(&f));
            net.push(place(&name, SERVER, f, false));
        }
        drop(marks);
        items.extend(net);
        self.roots.splice(self.fixed, self.roots.n_items() - self.fixed, &items);
        if let Some(loc) = self.location.borrow().clone() {
            self.reveal.replace(Some(loc));
        }
        self.continue_reveal();
    }

    /// Jeden Netzort antesten (Hintergrund, Zeitlimit) und Punkt, Beschriftung und Hinweis setzen.
    fn probe_net(&self) {
        for n in self.net_nodes.borrow().iter() {
            let Some(file) = n.data().file.clone() else { continue };
            let Some(target) = dm_core::net::target_of(&file.uri()) else { continue };
            let weak = n.downgrade();
            glib::spawn_future_local(async move {
                let t = target.clone();
                let Ok(result) = gio::spawn_blocking(move || dm_core::net::probe(&t)).await else { return };
                let Some(n) = weak.upgrade() else { return };
                n.update(|d| {
                    let scheme = target.scheme.to_uppercase();
                    match &result {
                        Ok(lat) => {
                            d.reachable = Some(true);
                            d.extra = scheme;
                            let ms = lat.as_millis().max(1);
                            d.tip = Some(if d.connected {
                                tr!("side-connected-ms", ms = ms)
                            } else {
                                tr!("side-reachable-ms", ms = ms)
                            });
                        }
                        Err(e) => {
                            d.reachable = Some(false);
                            d.extra = tr!("side-offline");
                            d.tip = Some(tr!("net-state", host = target.host.as_str(), why = e.describe()));
                        }
                    }
                });
            });
        }
    }

    /// Abschnitt „Im Netz gefunden“: Überschrift, Treffer (ohne gemerkte Server), ggf.
    /// „Nichts gefunden“, dann „Netz absuchen“. Vorhandene Zeilen bleiben (samt Aufklappzustand).
    fn found_section(&self) -> Vec<SideNode> {
        let running = crate::netfind::running();
        // Gemerkte Server stehen schon oben; eingebundene nicht herausnehmen, sonst springt ein gerade
        // aufgeklappter Server beim Einbinden weg
        let known: Vec<String> = self
            .bookmarks
            .borrow()
            .iter()
            .filter_map(|(u, _)| dm_core::net::target_of(u).map(|t| t.host.to_lowercase()))
            .collect();
        let old = self.found_nodes.borrow().clone();
        let nodes: Vec<SideNode> = crate::netfind::found()
            .into_iter()
            .filter(|f| !known.contains(&f.host.to_lowercase()))
            .map(|f| {
                let uri = f.uri();
                old.iter()
                    .find(|n| n.data().file.as_ref().is_some_and(|x| x.uri() == uri))
                    .cloned()
                    .unwrap_or_else(|| found_node(&f))
            })
            .collect();
        self.found_nodes.replace(nodes.clone());
        self.scan.update(|d| {
            d.connected = running;
            d.label = if running { tr!("side-scanning") } else { tr!("side-scan") };
            d.tip = Some(tr!("side-scan-tip"));
        });
        let mut items = vec![self.found_caption.clone()];
        items.extend(nodes);
        if crate::netfind::nothing() {
            items.push(self.found_empty.clone());
        }
        items.push(self.scan.clone());
        items
    }

    /// Neue Treffer bzw. Ende der Suche: nur den Abschnitt „Im Netz gefunden“ abgleichen.
    fn update_found(&self) {
        let wanted = self.found_section();
        let pos = |n: &SideNode| (0..self.roots.n_items()).find(|&i| self.roots.item(i).is_some_and(|x| x == *n.upcast_ref::<glib::Object>()));
        let (Some(start), Some(end)) = (pos(&self.found_caption), pos(&self.scan)) else { return };
        // Weg, was nicht mehr dazugehört (von hinten), dann Neues an seiner Stelle einfügen
        for i in (start..=end).rev() {
            let keep = self.roots.item(i).and_downcast::<SideNode>().is_some_and(|n| wanted.contains(&n));
            if !keep {
                self.roots.remove(i);
            }
        }
        for (k, n) in wanted.iter().enumerate() {
            let i = start + k as u32;
            if self.roots.item(i).and_downcast::<SideNode>().as_ref() != Some(n) {
                self.roots.insert(i, n);
            }
        }
        // Prüfhilfe DM_AUFKLAPPEN="Name": gefundenen Server einmal aufklappen
        if let Some(want) = crate::fileops::test_env("DM_AUFKLAPPEN")
            && !self.test_expand_done.get()
            && let Some(row) = (0..self.tree.n_items()).filter_map(|i| self.tree.row(i)).find(|r| {
                r.item().and_downcast::<SideNode>().is_some_and(|n| n.data().kind == Kind::Found && n.data().label == want)
            })
        {
            self.test_expand_done.set(true);
            row.set_expanded(true);
        }
    }

    /// Zeile eines Knotens zuklappen (z. B. wenn das Einbinden scheiterte).
    fn collapse(&self, node: &SideNode) {
        if let Some(r) = (0..self.tree.n_items())
            .filter_map(|i| self.tree.row(i))
            .find(|r| r.item().and_downcast::<SideNode>().as_ref() == Some(node))
        {
            r.set_expanded(false);
        }
    }

    /// Gefundenen Server als Netz-Lesezeichen merken; er steht dann oben bei den gemerkten.
    fn keep_found(self: &Rc<Self>, file: &gio::File, label: &str) {
        let (w, u, l) = (Rc::downgrade(self), file.uri().to_string(), label.to_string());
        glib::spawn_future_local(async move {
            if let Err(e) = crate::connect::change_bookmarks(move |t| dm_core::net::add_bookmark(t, &u, Some(&l))).await
                && let Some(s) = w.upgrade()
            {
                s.notify(&e);
            }
        });
    }

    fn drive_node(self: &Rc<Self>, name: &str, root: gio::File) -> SideNode {
        let n = SideNode::new(Data {
            kind: Kind::Drive,
            label: name.to_string(),
            icon: DRIVE,
            file: Some(root.clone()),
            expandable: true,
            ..Default::default()
        });
        let weak = n.downgrade();
        glib::spawn_future_local(async move {
            let Ok(info) = root
                .query_filesystem_info_future("filesystem::free,filesystem::size", glib::Priority::LOW)
                .await
            else {
                return;
            };
            let Some(n) = weak.upgrade() else { return };
            let size = info.attribute_uint64("filesystem::size");
            let left = info.attribute_uint64("filesystem::free");
            if size == 0 {
                return;
            }
            n.update(|d| {
                d.extra = tr!("status-free", size = glib::format_size(left).as_str());
                d.usage = Some(1.0 - left as f64 / size as f64);
                d.tip = Some(tr!("side-used", used = glib::format_size(size - left).as_str(), total = glib::format_size(size).as_str()));
            });
        });
        n
    }
}

impl Choice {
    /// Höchstens so viele offene Ordner
    const OPEN_MAX: usize = 6;

    /// Alles über „Laufwerke und Netz“, samt dieser Überschrift.
    fn fixed_rows(&self, home: SideNode, recent: SideNode) -> Vec<SideNode> {
        let mut rows = if self.recent { vec![recent, home] } else { vec![home] };
        for (label, _, file) in user_dirs() {
            rows.push(folder_node(file, label, true));
        }
        let open = self.open_rows();
        if !open.is_empty() {
            rows.push(node(Kind::Caption, &tr!("side-open-here"), "", None));
            rows.extend(open);
        }
        rows.push(node(Kind::Caption, &tr!("side-drives-network"), "", None));
        rows
    }

    /// Ordner der offenen Tabs, ohne die, die ohnehin dastehen.
    fn open_rows(&self) -> Vec<SideNode> {
        let home = gio::File::for_path(glib::home_dir());
        let known: Vec<gio::File> = user_dirs().into_iter().map(|d| d.2).chain([home]).collect();
        let mut seen: Vec<&gio::File> = Vec::new();
        for f in &self.open {
            let scheme = f.uri_scheme().map(|s| s.to_string()).unwrap_or_default();
            let fits = scheme == "file" && f.path().is_none_or(|p| p != std::path::Path::new("/")) || NET_SCHEMES.contains(&scheme.as_str());
            if fits && seen.len() < Self::OPEN_MAX && !known.iter().chain(seen.iter().copied()).any(|k| k.equal(f)) {
                seen.push(f);
            }
        }
        seen.into_iter().map(|f| folder_node(f.clone(), crate::window::folder_name(f), true)).collect()
    }
}

/// Eingerichtete Benutzerordner (Beschriftung, Symbol, Ort), in der Reihenfolge der Kacheln.
fn user_dirs() -> Vec<(String, &'static str, gio::File)> {
    let home = glib::home_dir();
    // Nicht eingerichtete zeigen auf den persönlichen Ordner
    let dir = |t: &Tile| glib::user_special_dir(t.dir).filter(|p| *p != home && p.is_dir());
    TILES.iter().filter_map(|t| Some((t.label(), t.path, gio::File::for_path(dir(t)?)))).collect()
}

fn net_node(name: &str, scheme: &str, connected: bool, target: gio::File) -> SideNode {
    SideNode::new(Data {
        kind: Kind::Net,
        label: name.to_string(),
        icon: SERVER,
        file: Some(target),
        expandable: connected,
        extra: scheme.to_uppercase(),
        connected,
        tip: Some(if connected { tr!("side-connected") } else { tr!("side-not-connected") }),
        ..Default::default()
    })
}

fn found_node(f: &dm_core::discover::Found) -> SideNode {
    // WS-Discovery meldet Rechner (meist Windows-PCs oder NAS), mDNS angekündigte Dienste
    SideNode::new(Data {
        kind: Kind::Found,
        label: f.name.clone(),
        icon: if f.scheme == "smb" { PC } else { SERVER },
        file: Some(gio::File::for_uri(&f.uri())),
        expandable: true,
        extra: short_scheme(&f.scheme),
        tip: Some(tr!("side-found-tip", address = f.uri())),
        ..Default::default()
    })
}

/// Ort liegt in einer bestehenden Einbindung (aus dem Speicher, fragt kein Netz).
fn is_mounted(file: &gio::File) -> bool {
    gio::VolumeMonitor::get().mounts().iter().any(|m| {
        let r = m.root();
        file.equal(&r) || file.has_prefix(&r)
    })
}

/// Kurzname der Art rechts in der Zeile.
fn short_scheme(scheme: &str) -> String {
    match scheme {
        "google-drive" => "Google".into(),
        "onedrive" => "OneDrive".into(),
        s => s.to_uppercase(),
    }
}

/// Wie das Lösen einer Einbindung heißt.
fn release_label(net: bool, m: &gio::Mount) -> String {
    match (net, m.can_eject()) {
        (true, _) => tr!("side-disconnect"),
        (false, true) => tr!("side-eject"),
        (false, false) => tr!("side-unmount"),
    }
}

/// Knopf ⏏ rechts in der Zeile eines eingebundenen Orts.
fn eject_button(s: &Rc<Sidebar>, m: &gio::Mount, name: &str) -> gtk::Button {
    let net = m.root().uri_scheme().is_some_and(|x| x != "file") && m.drive().is_none();
    let b = gtk::Button::from_icon_name("media-eject-symbolic");
    b.add_css_class("flat");
    b.add_css_class("dm-eject");
    b.set_valign(gtk::Align::Center);
    b.set_tooltip_text(Some(&release_label(net, m)));
    let (w, m, name) = (Rc::downgrade(s), m.clone(), name.to_string());
    b.connect_clicked(move |_| {
        if let Some(s) = w.upgrade() {
            s.unmount(m.clone(), name.clone());
        }
    });
    b
}

fn name_label(text: &str) -> gtk::Label {
    let l = gtk::Label::builder().label(text).xalign(0.0).hexpand(true).ellipsize(gtk::pango::EllipsizeMode::End).build();
    l.add_css_class("dm-name");
    l
}

fn caption(text: &str) -> gtk::Label {
    let l = gtk::Label::builder().label(text).xalign(0.0).build();
    l.add_css_class("dm-caption");
    l
}
