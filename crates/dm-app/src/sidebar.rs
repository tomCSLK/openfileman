//! Seitenleiste wie im Entwurf: Schnellzugriff als 3×2-Kacheln, Persönlicher Ordner, Zuletzt verwendet,
//! Papierkorb mit Anzahl, Laufwerke mit Belegung, Netzwerk mit Statuspunkt, unten Einstellungen.
//! Alles, was das Dateisystem fragt (Belegung, Papierkorb, Lesezeichen), läuft asynchron.
//! Verbinden, Einbinden und Auswerfen kommen in Phase 3.

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use adw::prelude::*;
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
const SETTINGS: &str = "M4 7h10M18 7h2M4 17h4M12 17h8M16 5v4M10 15v4";

/// URI-Schemata, die als Netzwerk gelten (alles andere Eingebundene steht unter „Laufwerke“).
const NET_SCHEMES: [&str; 9] = ["smb", "sftp", "ssh", "ftp", "ftps", "dav", "davs", "afp", "nfs"];

struct Tile {
    label: &'static str,
    dir: glib::UserDirectory,
    path: &'static str,
    color: &'static str,
    color_dark: &'static str,
}

const TILES: [Tile; 6] = [
    Tile { label: "Schreibtisch", dir: glib::UserDirectory::Desktop, path: "M3 4h18v12H3zM8 20h8M12 16v4", color: "#3584e4", color_dark: "#3584e4" },
    Tile { label: "Downloads", dir: glib::UserDirectory::Downloads, path: "M12 4v12M6 10l6 6 6-6M4 20h16", color: "#2ec27e", color_dark: "#2ec27e" },
    Tile { label: "Dokumente", dir: glib::UserDirectory::Documents, path: "M6 3h8l4 4v14H6zM14 3v4h4M9 13h6M9 17h6", color: "#5e81ac", color_dark: "#5e81ac" },
    Tile { label: "Bilder", dir: glib::UserDirectory::Pictures, path: "M4 5h16v14H4zM4 16l5-5 4 4 3-3 4 4M15 9h.01", color: "#c061cb", color_dark: "#c061cb" },
    Tile { label: "Musik", dir: glib::UserDirectory::Music, path: "M9 18V5l11-2v13M9 18a3 3 0 1 1-6 0 3 3 0 0 1 6 0zM20 16a3 3 0 1 1-6 0 3 3 0 0 1 6 0z", color: "#e66100", color_dark: "#e66100" },
    Tile { label: "Videos", dir: glib::UserDirectory::Videos, path: "M4 6h12v12H4zM16 10l5-3v10l-5-3", color: "#e01b24", color_dark: "#e01b24" },
];

const FOLDER: &str = "M3 6h6l2 2h10v11H3z";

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

pub struct Sidebar {
    pub root: gtk::ScrolledWindow,
    drives: gtk::Box,
    net: gtk::Box,
    trash_count: gtk::Label,
    tile_images: RefCell<Vec<(gtk::Image, &'static Tile)>>,
    /// Zeilensymbole in der Textfarbe, werden beim Wechsel hell/dunkel neu gezeichnet
    line_images: RefCell<Vec<(gtk::Image, &'static str)>>,
    /// dasselbe für Laufwerke und Netz, wird bei jedem Neuaufbau geleert
    line_images_dyn: RefCell<Vec<(gtk::Image, &'static str)>>,
    /// Ziele fester Einträge (Kacheln, Orte) und ihre Knöpfe, zum Hervorheben des aktuellen Ordners
    fixed: RefCell<Vec<(gio::File, gtk::Widget)>>,
    dynamic: RefCell<Vec<(gio::File, gtk::Widget)>>,
    location: RefCell<Option<gio::File>>,
    on_navigate: RefCell<Option<NavigateFn>>,
    on_open_tab: RefCell<Option<NavigateFn>>,
    monitor: gio::VolumeMonitor,
    trash_monitor: RefCell<Option<gio::FileMonitor>>,
    bookmarks: RefCell<Vec<(String, Option<String>)>>,
    generation: Cell<u64>,
}

impl Sidebar {
    pub fn new() -> Rc<Self> {
        let content = gtk::Box::new(gtk::Orientation::Vertical, 14);
        content.add_css_class("dm-sidebar");

        let root = gtk::ScrolledWindow::builder()
            .child(&content)
            .hscrollbar_policy(gtk::PolicyType::Never)
            .vexpand(true)
            .build();

        let drives = gtk::Box::new(gtk::Orientation::Vertical, 2);
        let net = gtk::Box::new(gtk::Orientation::Vertical, 1);
        let trash_count = gtk::Label::new(None);
        trash_count.add_css_class("dm-count");

        let this = Rc::new(Self {
            root,
            drives,
            net,
            trash_count,
            tile_images: RefCell::new(Vec::new()),
            line_images: RefCell::new(Vec::new()),
            line_images_dyn: RefCell::new(Vec::new()),
            fixed: RefCell::new(Vec::new()),
            dynamic: RefCell::new(Vec::new()),
            location: RefCell::new(None),
            on_navigate: RefCell::new(None),
            on_open_tab: RefCell::new(None),
            monitor: gio::VolumeMonitor::get(),
            trash_monitor: RefCell::new(None),
            bookmarks: RefCell::new(Vec::new()),
            generation: Cell::new(0),
        });

        // ─── Schnellzugriff ───
        let quick = gtk::Box::new(gtk::Orientation::Vertical, 6);
        quick.append(&caption("Schnellzugriff"));
        let grid = gtk::Grid::builder().column_spacing(4).row_spacing(4).column_homogeneous(true).build();
        let home = glib::home_dir();
        let mut n = 0;
        for tile in &TILES {
            let Some(path) = glib::user_special_dir(tile.dir).filter(|p| *p != home) else { continue };
            let image = gtk::Image::new();
            image.set_pixel_size(22);
            let b = gtk::Box::new(gtk::Orientation::Vertical, 5);
            b.append(&image);
            let l = gtk::Label::new(Some(tile.label));
            l.set_ellipsize(gtk::pango::EllipsizeMode::End);
            b.append(&l);
            let button = this.target_button(&b, gio::File::for_path(&path), true);
            button.add_css_class("dm-tile");
            button.set_tooltip_text(Some(&path.display().to_string()));
            grid.attach(&button, n % 3, n / 3, 1, 1);
            this.tile_images.borrow_mut().push((image, tile));
            n += 1;
        }
        quick.append(&grid);
        content.append(&quick);
        this.paint_tiles();

        // ─── Orte ───
        let places = gtk::Box::new(gtk::Orientation::Vertical, 1);
        places.append(&this.row(
            HOME,
            "Persönlicher Ordner",
            None,
            gio::File::for_path(&home),
            true,
        ));
        places.append(&this.row(
            RECENT,
            "Zuletzt verwendet",
            None,
            gio::File::for_uri("recent:///"),
            true,
        ));
        let trash = gio::File::for_uri("trash:///");
        places.append(&this.row(TRASH, "Papierkorb", Some(this.trash_count.upcast_ref()), trash.clone(), true));
        content.append(&places);

        // ─── Laufwerke ───
        let drives_section = gtk::Box::new(gtk::Orientation::Vertical, 4);
        drives_section.append(&caption("Laufwerke"));
        drives_section.append(&this.drives);
        content.append(&drives_section);

        // ─── Netzwerk ───
        let net_section = gtk::Box::new(gtk::Orientation::Vertical, 1);
        net_section.append(&caption("Netzwerk"));
        net_section.append(&this.net);
        let connect = gtk::Button::new();
        let cb = gtk::Box::new(gtk::Orientation::Horizontal, 10);
        cb.append(&this.line_image(PLUS));
        cb.append(&gtk::Label::new(Some("Mit Server verbinden …")));
        connect.set_child(Some(&cb));
        connect.add_css_class("flat");
        connect.add_css_class("dm-row");
        connect.add_css_class("dm-connect");
        connect.set_tooltip_text(Some("Kommt mit Phase 3 (SMB, SFTP)"));
        connect.set_sensitive(false);
        net_section.append(&connect);
        content.append(&net_section);

        // ─── unten: Einstellungen ───
        let spacer = gtk::Box::new(gtk::Orientation::Vertical, 0);
        spacer.set_vexpand(true);
        content.append(&spacer);
        let settings = gtk::Button::new();
        let sb = gtk::Box::new(gtk::Orientation::Horizontal, 10);
        sb.append(&this.line_image(SETTINGS));
        sb.append(&gtk::Label::new(Some("Einstellungen")));
        settings.set_child(Some(&sb));
        settings.add_css_class("flat");
        settings.add_css_class("dm-row");
        settings.set_tooltip_text(Some("Kommt später (Phase 6)"));
        settings.set_sensitive(false);
        content.append(&settings);

        // Laufwerke und Netz: jetzt und bei jeder Änderung
        for sig in ["mount-added", "mount-removed", "mount-changed"] {
            let w = Rc::downgrade(&this);
            this.monitor.connect_local(sig, false, move |_| {
                if let Some(s) = w.upgrade() {
                    s.rebuild_mounts();
                }
                None
            });
        }
        this.load_bookmarks();
        this.rebuild_mounts();

        // Papierkorb: Anzahl jetzt und bei Änderungen
        this.update_trash_count();
        if let Ok(m) = trash.monitor_directory(gio::FileMonitorFlags::NONE, None::<&gio::Cancellable>) {
            let w = Rc::downgrade(&this);
            m.connect_changed(move |_, _, _, _| {
                if let Some(s) = w.upgrade() {
                    s.update_trash_count();
                }
            });
            *this.trash_monitor.borrow_mut() = Some(m);
        }

        let w = Rc::downgrade(&this);
        adw::StyleManager::default().connect_dark_notify(move |_| {
            if let Some(s) = w.upgrade() {
                s.paint_tiles();
                s.paint_lines();
            }
        });
        this
    }

    pub fn connect_navigate(&self, f: impl Fn(gio::File) + 'static) {
        *self.on_navigate.borrow_mut() = Some(Rc::new(f));
    }

    /// Mittelklick auf einen Ort: in neuem Tab öffnen.
    pub fn connect_open_tab(&self, f: impl Fn(gio::File) + 'static) {
        *self.on_open_tab.borrow_mut() = Some(Rc::new(f));
    }

    /// Den Eintrag des aktuellen Ordners hervorheben (nur bei genauer Übereinstimmung).
    pub fn set_location(&self, file: &gio::File) {
        *self.location.borrow_mut() = Some(file.clone());
        self.highlight();
    }

    fn highlight(&self) {
        let loc = self.location.borrow().clone();
        for (target, widget) in self.fixed.borrow().iter().chain(self.dynamic.borrow().iter()) {
            if loc.as_ref().is_some_and(|l| l.equal(target)) {
                widget.add_css_class("dm-current");
            } else {
                widget.remove_css_class("dm-current");
            }
        }
    }

    fn paint_tiles(&self) {
        let dark = adw::StyleManager::default().is_dark();
        for (image, tile) in self.tile_images.borrow().iter() {
            if let Some(t) = icons::stroke(tile.path, if dark { tile.color_dark } else { tile.color }, 44) {
                image.set_paintable(Some(&t));
            }
        }
    }

    fn paint_lines(&self) {
        let dark = adw::StyleManager::default().is_dark();
        for (image, path) in self.line_images.borrow().iter().chain(self.line_images_dyn.borrow().iter()) {
            image.set_paintable(icons::line(path, dark).as_ref());
        }
    }

    /// 16-px-Strichsymbol in der Textfarbe (wird bei hell/dunkel mitgezogen).
    fn line_image(&self, path: &'static str) -> gtk::Image {
        self.line_image_in(path, true)
    }

    fn line_image_in(&self, path: &'static str, fixed: bool) -> gtk::Image {
        let image = gtk::Image::new();
        image.set_pixel_size(16);
        image.set_paintable(icons::line(path, adw::StyleManager::default().is_dark()).as_ref());
        let list = if fixed { &self.line_images } else { &self.line_images_dyn };
        list.borrow_mut().push((image.clone(), path));
        image
    }

    /// Flacher Knopf, der zu `target` springt.
    fn target_button(self: &Rc<Self>, child: &impl IsA<gtk::Widget>, target: gio::File, fixed: bool) -> gtk::Button {
        let button = gtk::Button::builder().child(child).build();
        button.add_css_class("flat");
        let w = Rc::downgrade(self);
        let t = target.clone();
        button.connect_clicked(move |_| {
            let Some(s) = w.upgrade() else { return };
            let cb = s.on_navigate.borrow().clone();
            if let Some(cb) = cb {
                cb(t.clone());
            }
        });
        let middle = gtk::GestureClick::builder().button(2).build();
        let w = Rc::downgrade(self);
        let t = target.clone();
        middle.connect_released(move |g, _, _, _| {
            g.set_state(gtk::EventSequenceState::Claimed);
            let Some(s) = w.upgrade() else { return };
            let cb = s.on_open_tab.borrow().clone();
            if let Some(cb) = cb {
                cb(t.clone());
            }
        });
        button.add_controller(middle);
        let list = if fixed { &self.fixed } else { &self.dynamic };
        list.borrow_mut().push((target, button.clone().upcast()));
        button
    }

    /// Zeile: Symbol, Name, rechts optional ein Zusatz (Anzahl, Status).
    fn row(
        self: &Rc<Self>,
        icon: &'static str,
        label: &str,
        extra: Option<&gtk::Widget>,
        target: gio::File,
        fixed: bool,
    ) -> gtk::Button {
        let b = gtk::Box::new(gtk::Orientation::Horizontal, 10);
        b.append(&self.line_image_in(icon, fixed));
        let l = gtk::Label::builder().label(label).xalign(0.0).hexpand(true).ellipsize(gtk::pango::EllipsizeMode::End).build();
        b.append(&l);
        if let Some(e) = extra {
            b.append(e);
        }
        let button = self.target_button(&b, target, fixed);
        button.add_css_class("dm-row");
        button
    }

    fn update_trash_count(self: &Rc<Self>) {
        let w = Rc::downgrade(self);
        glib::spawn_future_local(async move {
            let trash = gio::File::for_uri("trash:///");
            let info = trash
                .query_info_future("trash::item-count", gio::FileQueryInfoFlags::NONE, glib::Priority::LOW)
                .await;
            let Some(s) = w.upgrade() else { return };
            let n = info.map(|i| i.attribute_uint32("trash::item-count")).unwrap_or(0);
            s.trash_count.set_text(&if n > 0 { n.to_string() } else { String::new() });
        });
    }

    /// Lesezeichen aus `~/.config/gtk-3.0/bookmarks` (wie Nautilus); hier nur die Netz-Lesezeichen.
    fn load_bookmarks(self: &Rc<Self>) {
        let w = Rc::downgrade(self);
        glib::spawn_future_local(async move {
            let file = gio::File::for_path(glib::user_config_dir().join("gtk-3.0").join("bookmarks"));
            let Ok((bytes, _)) = file.load_contents_future().await else { return };
            let Some(s) = w.upgrade() else { return };
            let text = String::from_utf8_lossy(&bytes);
            let marks = text
                .lines()
                .filter_map(|l| {
                    let mut it = l.splitn(2, ' ');
                    let uri = it.next()?.trim().to_string();
                    let label = it.next().map(|x| x.trim().to_string()).filter(|x| !x.is_empty());
                    let scheme = uri.split(':').next().unwrap_or("");
                    NET_SCHEMES.contains(&scheme).then_some((uri, label))
                })
                .collect();
            *s.bookmarks.borrow_mut() = marks;
            s.rebuild_mounts();
        });
    }

    /// Laufwerke (System und eingebundene Datenträger) und Netzwerk (Netz-Einbindungen und -Lesezeichen) neu.
    fn rebuild_mounts(self: &Rc<Self>) {
        let generation = self.generation.get() + 1;
        self.generation.set(generation);
        self.dynamic.borrow_mut().clear();
        self.line_images_dyn.borrow_mut().clear();
        while let Some(c) = self.drives.first_child() {
            self.drives.remove(&c);
        }
        while let Some(c) = self.net.first_child() {
            self.net.remove(&c);
        }

        let root = gio::File::for_path("/");
        self.drives.append(&self.drive_row("System", root, generation));

        let mut mounts: Vec<gio::Mount> = self.monitor.mounts().into_iter().filter(|m| !m.is_shadowed()).collect();
        mounts.sort_by_key(|m| m.name().to_lowercase());
        let mut net_roots = Vec::new();
        for m in &mounts {
            let r = m.root();
            let scheme = r.uri_scheme().map(|s| s.to_string()).unwrap_or_default();
            if NET_SCHEMES.contains(&scheme.as_str()) {
                net_roots.push(r.clone());
                let row = self.net_row(&m.name(), &scheme, true, r);
                self.net.append(&row);
            } else {
                self.drives.append(&self.drive_row(&m.name(), r, generation));
            }
        }
        let marks = self.bookmarks.borrow().clone();
        for (uri, label) in marks {
            let f = gio::File::for_uri(&uri);
            if net_roots.iter().any(|r| f.equal(r) || f.has_prefix(r)) {
                continue;
            }
            let scheme = f.uri_scheme().map(|s| s.to_string()).unwrap_or_default();
            let name = label.unwrap_or_else(|| {
                glib::Uri::parse(&uri, glib::UriFlags::NONE)
                    .ok()
                    .and_then(|u| u.host().map(|h| h.to_string()))
                    .unwrap_or(uri.clone())
            });
            self.net.append(&self.net_row(&name, &scheme, false, f));
        }
        if self.net.first_child().is_none() {
            let l = gtk::Label::builder().label("Keine Netzlaufwerke").xalign(0.0).build();
            l.add_css_class("dm-empty");
            self.net.append(&l);
        }
        self.highlight();
    }

    fn drive_row(self: &Rc<Self>, name: &str, root: gio::File, generation: u64) -> gtk::Button {
        let outer = gtk::Box::new(gtk::Orientation::Horizontal, 10);
        outer.append(&self.line_image_in(DRIVE, false));
        let col = gtk::Box::new(gtk::Orientation::Vertical, 4);
        col.set_hexpand(true);
        let top = gtk::Box::new(gtk::Orientation::Horizontal, 6);
        let l = gtk::Label::builder().label(name).xalign(0.0).hexpand(true).ellipsize(gtk::pango::EllipsizeMode::End).build();
        top.append(&l);
        let free = gtk::Label::new(None);
        free.add_css_class("dm-count");
        top.append(&free);
        col.append(&top);
        let bar = gtk::ProgressBar::new();
        bar.add_css_class("dm-usage");
        bar.set_visible(false);
        col.append(&bar);
        outer.append(&col);
        let button = self.target_button(&outer, root.clone(), false);
        button.add_css_class("dm-drive");

        let w = Rc::downgrade(self);
        glib::spawn_future_local(async move {
            let Ok(info) = root
                .query_filesystem_info_future("filesystem::free,filesystem::size", glib::Priority::LOW)
                .await
            else {
                return;
            };
            let Some(s) = w.upgrade() else { return };
            if s.generation.get() != generation {
                return;
            }
            let size = info.attribute_uint64("filesystem::size");
            let left = info.attribute_uint64("filesystem::free");
            if size == 0 {
                return;
            }
            free.set_text(&format!("{} frei", glib::format_size(left)));
            let used = 1.0 - left as f64 / size as f64;
            bar.set_fraction(used);
            if used >= 0.9 {
                bar.add_css_class("voll");
            }
            bar.set_visible(true);
            bar.set_tooltip_text(Some(&format!(
                "{} von {} belegt",
                glib::format_size(size - left),
                glib::format_size(size)
            )));
        });
        button
    }

    fn net_row(self: &Rc<Self>, name: &str, scheme: &str, connected: bool, target: gio::File) -> gtk::Button {
        let state = gtk::Box::new(gtk::Orientation::Horizontal, 5);
        let dot = gtk::Box::new(gtk::Orientation::Horizontal, 0);
        dot.add_css_class("dm-dot");
        if connected {
            dot.add_css_class("ok");
        }
        dot.set_valign(gtk::Align::Center);
        state.append(&dot);
        let l = gtk::Label::new(Some(&scheme.to_uppercase()));
        l.add_css_class("dm-count");
        state.append(&l);
        let button = self.row(SERVER, name, Some(state.upcast_ref()), target, false);
        button.set_tooltip_text(Some(if connected {
            "verbunden"
        } else {
            "nicht verbunden (Verbinden kommt mit Phase 3)"
        }));
        if !connected {
            button.add_css_class("dm-offline");
        }
        button
    }
}

fn caption(text: &str) -> gtk::Label {
    let l = gtk::Label::builder().label(text).xalign(0.0).build();
    l.add_css_class("dm-caption");
    l
}
