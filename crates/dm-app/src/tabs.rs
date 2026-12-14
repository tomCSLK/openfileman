//! Tableiste wie im Entwurf (9.1): oberste Zeile des Fensters, linksbündige Tabs bis 230 px (Symbol, Name, ×), der
//! aktive fett und in der Farbe der Adresszeile darunter, gleich daneben „+“, rechts die Fensterknöpfe. Die freie
//! Fläche dazwischen verschiebt das Fenster. Bei vielen Tabs schrumpfen alle gleichmäßig. Die Leiste kennt nur
//! Positionen; welche Ansicht zu welchem Tab gehört, weiß das Fenster.
//!
//! Ziehen (4b.1): ein Tab lässt sich in der Leiste verschieben (er wandert beim Ziehen mit, wie im Browser);
//! auf einen Tab gezogene Dateien landen in dessen Ordner, und verweilt man darüber, wechselt die Ansicht.

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use adw::prelude::*;
use dm_i18n::tr;
use gtk::{gdk, gio, glib};

use crate::icons;

/// Breite eines Tabs, solange Platz ist, und Abstand zwischen Tabs (wie im Entwurf).
const TAB_WIDTH: i32 = 230;
const GAP: i32 = 4;
/// So viel freie Fläche bleibt auch bei vielen Tabs, um das Fenster zu verschieben.
const FREE: i32 = 48;
const CLOSE: &str = "M6 6l12 12M18 6L6 18";
const PLUS: &str = "M12 5v14M5 12h14";

type IndexFn = Rc<dyn Fn(usize)>;
type MoveFn = Rc<dyn Fn(usize, usize)>;
type LocationFn = Rc<dyn Fn(usize) -> Option<gio::File>>;

/// Gezogener Tab (nur innerhalb des Programms; der Inhalt der Ziehdaten ist nur eine Marke).
struct DraggedTab;

thread_local! {
    static DRAGGED: RefCell<Option<gtk::Box>> = const { RefCell::new(None) };
}

struct TabView {
    root: gtk::Box,
    image: gtk::Image,
    label: gtk::Label,
    icon: Cell<&'static str>,
}

pub struct TabBar {
    pub root: gtk::WindowHandle,
    strip: gtk::Box,
    tabs: RefCell<Vec<TabView>>,
    active: Cell<usize>,
    close_images: RefCell<Vec<gtk::Image>>,
    plus: gtk::Image,
    bar: gtk::Box,
    on_select: RefCell<Option<IndexFn>>,
    on_close: RefCell<Option<IndexFn>>,
    on_move: RefCell<Option<MoveFn>>,
    on_location: RefCell<Option<LocationFn>>,
}

impl TabBar {
    pub fn new() -> Rc<Self> {
        let bar = gtk::Box::new(gtk::Orientation::Horizontal, GAP);
        bar.add_css_class("dm-tabbar");
        bar.append(&controls(gtk::PackType::Start));

        let strip = gtk::Box::new(gtk::Orientation::Horizontal, 0);
        strip.set_overflow(gtk::Overflow::Hidden);
        strip.add_css_class("dm-tabstrip");
        strip.set_layout_manager(Some(strip_layout()));
        // Nur so breit wie die Tabs: ihre Beschriftungen dehnten den Streifen sonst aus und schöben „+“ ganz nach rechts
        strip.set_hexpand(false);
        bar.append(&strip);

        let plus = gtk::Image::new();
        plus.set_pixel_size(15);
        let plus_box = gtk::Box::new(gtk::Orientation::Horizontal, 0);
        plus_box.set_halign(gtk::Align::Center);
        plus_box.append(&plus);
        let new_tab = gtk::Button::builder()
            .child(&plus_box)
            .tooltip_text(tr!("tab-new"))
            .action_name("win.new-tab")
            .valign(gtk::Align::Center)
            .build();
        new_tab.add_css_class("flat");
        new_tab.add_css_class("dm-tab-new");
        bar.append(&new_tab);
        bar.append(&gtk::Box::builder().hexpand(true).width_request(FREE).build());
        bar.append(&controls(gtk::PackType::End));
        let root = gtk::WindowHandle::builder().child(&bar).build();

        let this = Rc::new(Self {
            root,
            strip,
            tabs: RefCell::new(Vec::new()),
            active: Cell::new(0),
            close_images: RefCell::new(Vec::new()),
            plus,
            bar,
            on_select: RefCell::new(None),
            on_close: RefCell::new(None),
            on_move: RefCell::new(None),
            on_location: RefCell::new(None),
        });
        this.paint();
        this.reorder_target();
        let w = Rc::downgrade(&this);
        adw::StyleManager::default().connect_dark_notify(move |_| {
            if let Some(t) = w.upgrade() {
                t.paint();
            }
        });
        this
    }

    pub fn connect_select(&self, f: impl Fn(usize) + 'static) {
        *self.on_select.borrow_mut() = Some(Rc::new(f));
    }

    pub fn connect_close(&self, f: impl Fn(usize) + 'static) {
        *self.on_close.borrow_mut() = Some(Rc::new(f));
    }

    /// Tab von `from` nach `to` verschieben (beim Ziehen); das Fenster ordnet um und ruft [`Self::reorder`].
    pub fn connect_move(&self, f: impl Fn(usize, usize) + 'static) {
        *self.on_move.borrow_mut() = Some(Rc::new(f));
    }

    /// Ordner, den Tab `i` zeigt (Ziel beim Ablegen auf den Tab).
    pub fn connect_location(&self, f: impl Fn(usize) -> Option<gio::File> + 'static) {
        *self.on_location.borrow_mut() = Some(Rc::new(f));
    }

    /// Tab `from` an Stelle `to` setzen (nur die Leiste; die Ansichten ordnet das Fenster).
    pub fn reorder(&self, from: usize, to: usize) {
        let mut tabs = self.tabs.borrow_mut();
        if from >= tabs.len() || to >= tabs.len() || from == to {
            return;
        }
        let t = tabs.remove(from);
        tabs.insert(to, t);
        let prev = to.checked_sub(1).map(|p| tabs[p].root.clone());
        self.strip.reorder_child_after(&tabs[to].root, prev.as_ref());
    }

    /// Stelle, an die ein gezogener Tab bei `x` (in Koordinaten des Streifens) gehört: die des Tabs, über
    /// dessen Mitte der Zeiger hinaus ist (von der Seite des gezogenen aus gesehen).
    fn slot_at(&self, from: usize, x: f64) -> usize {
        let tabs = self.tabs.borrow();
        let mut to = from;
        for (i, t) in tabs.iter().enumerate() {
            let Some(b) = t.root.compute_bounds(&self.strip) else { continue };
            let mid = (b.x() + b.width() / 2.0) as f64;
            if (i < from && x < mid) || (i > from && x > mid) {
                to = if i < from { to.min(i) } else { i };
            }
        }
        to
    }

    /// Gezogenen Tab bei `x` einsortieren; `true`, wenn er sich bewegt hat.
    fn drag_to(&self, dragged: &gtk::Box, x: f64) -> bool {
        let Some(from) = self.index_of(dragged) else { return false };
        let to = self.slot_at(from, x);
        if to == from {
            return false;
        }
        let cb = self.on_move.borrow().clone();
        if let Some(cb) = cb {
            cb(from, to);
        }
        true
    }

    /// Ablegen eines gezogenen Tabs auf dem Streifen: er wandert schon beim Bewegen an seine neue Stelle.
    fn reorder_target(self: &Rc<Self>) {
        let target = gtk::DropTarget::new(glib::BoxedAnyObject::static_type(), gdk::DragAction::MOVE);
        let w = Rc::downgrade(self);
        let mine = move || -> Option<(Rc<TabBar>, gtk::Box)> {
            let t = w.upgrade()?;
            let dragged = DRAGGED.with(|d| d.borrow().clone())?;
            t.index_of(&dragged).map(|_| (t, dragged))
        };
        let m = mine.clone();
        target.connect_accept(move |_, _| m().is_some());
        let m = mine.clone();
        let motion = move |x: f64| -> gdk::DragAction {
            match m() {
                Some((t, dragged)) => {
                    t.drag_to(&dragged, x);
                    gdk::DragAction::MOVE
                }
                None => gdk::DragAction::empty(),
            }
        };
        let mo = motion.clone();
        target.connect_enter(move |_, x, _| mo(x));
        target.connect_motion(move |_, x, _| motion(x));
        target.connect_drop(move |_, _, _, _| mine().is_some());
        self.strip.add_controller(target);
    }

    /// Ziehen eines Tabs beginnen (an seinem Hauptteil; ein kurzer Klick wählt ihn weiterhin).
    fn drag_source(self: &Rc<Self>, handle: &gtk::Button, root: &gtk::Box) {
        let source = gtk::DragSource::new();
        source.set_actions(gdk::DragAction::MOVE);
        let r = root.clone();
        source.connect_prepare(move |_, _, _| {
            DRAGGED.with(|d| *d.borrow_mut() = Some(r.clone()));
            Some(gdk::ContentProvider::for_value(&glib::BoxedAnyObject::new(DraggedTab).to_value()))
        });
        let (w, r) = (Rc::downgrade(self), root.clone());
        source.connect_drag_begin(move |_, drag| {
            // Der gezogene Tab wird aktiv (wie im Browser)
            if let Some(t) = w.upgrade()
                && let Some(i) = t.index_of(&r)
                && i != t.active.get()
            {
                t.emit(&t.on_select, i);
            }
            let icon = gtk::DragIcon::for_drag(drag);
            // Standbild, bevor der Tab selbst abgeblendet wird
            let paintable = gtk::WidgetPaintable::new(Some(&r)).current_image();
            let picture = gtk::Picture::for_paintable(&paintable);
            picture.set_size_request(r.width(), r.height());
            picture.add_css_class("dm-tab-ghost");
            icon.set_child(Some(&picture));
            drag.set_hotspot(r.width() / 2, r.height() / 2);
            r.add_css_class("dragging");
        });
        let r = root.clone();
        source.connect_drag_end(move |_, _, _| {
            r.remove_css_class("dragging");
            DRAGGED.with(|d| d.borrow_mut().take());
        });
        // Der Knopf beansprucht das Drücken für sich und schlösse das Ziehen damit aus: beide in einer Gruppe dürfen es
        let click = handle.observe_controllers().iter::<glib::Object>().flatten().find_map(|c| c.downcast::<gtk::GestureClick>().ok());
        handle.add_controller(source.clone());
        if let Some(click) = click {
            source.group_with(&click);
        }
    }

    /// Nur im Prüfmodus: `DM_TAB_ZIEHEN="VON>NACH"` zieht Tab VON über die Mitte von Tab NACH (gezählt ab 0),
    /// über denselben Weg wie die Maus.
    pub fn test_drag(self: &Rc<Self>) {
        let Some(spec) = crate::fileops::test_env("DM_TAB_ZIEHEN") else { return };
        let Some((from, to)) = spec.split_once('>').and_then(|(a, b)| Some((a.trim().parse::<usize>().ok()?, b.trim().parse::<usize>().ok()?))) else { return };
        let w = Rc::downgrade(self);
        glib::timeout_add_local_once(std::time::Duration::from_millis(900), move || {
            let Some(t) = w.upgrade() else { return };
            let (dragged, target) = {
                let tabs = t.tabs.borrow();
                let (Some(a), Some(b)) = (tabs.get(from), tabs.get(to)) else { return };
                (a.root.clone(), b.root.clone())
            };
            let Some(b) = target.compute_bounds(&t.strip) else { return };
            // knapp hinter die Mitte des Ziel-Tabs, von der Seite des gezogenen aus
            let x = (b.x() + b.width() / 2.0) as f64 + if to > from { 4.0 } else { -4.0 };
            let moved = t.drag_to(&dragged, x);
            eprintln!("Tab ziehen {from}>{to}: {}", if moved { "verschoben" } else { "bleibt" });
        });
    }

    /// Neuen Tab an Position `at` (noch ohne Titel).
    pub fn insert(self: &Rc<Self>, at: usize) {
        let image = gtk::Image::new();
        image.set_pixel_size(15);
        let label = gtk::Label::builder().xalign(0.0).hexpand(true).ellipsize(gtk::pango::EllipsizeMode::End).build();
        let inner = gtk::Box::new(gtk::Orientation::Horizontal, 8);
        inner.append(&image);
        inner.append(&label);
        let main = gtk::Button::builder().child(&inner).hexpand(true).build();
        main.add_css_class("flat");
        main.add_css_class("dm-tab-main");

        let close_image = gtk::Image::new();
        close_image.set_pixel_size(10);
        // Bild in einer Box: direkt im Knopf übergeht GTK die Bildgröße
        let close_box = gtk::Box::new(gtk::Orientation::Horizontal, 0);
        close_box.set_halign(gtk::Align::Center);
        close_box.append(&close_image);
        let close = gtk::Button::builder().child(&close_box).tooltip_text(tr!("tab-close")).valign(gtk::Align::Center).build();
        close.add_css_class("flat");
        close.add_css_class("dm-tab-close");
        self.close_images.borrow_mut().push(close_image);

        let root = gtk::Box::new(gtk::Orientation::Horizontal, 0);
        root.add_css_class("dm-tab");
        root.append(&main);
        root.append(&close);

        let w = Rc::downgrade(self);
        let r = root.clone();
        main.connect_clicked(move |_| {
            if let Some(t) = w.upgrade()
                && let Some(i) = t.index_of(&r)
            {
                t.emit(&t.on_select, i);
            }
        });
        let w = Rc::downgrade(self);
        let r = root.clone();
        close.connect_clicked(move |_| {
            if let Some(t) = w.upgrade()
                && let Some(i) = t.index_of(&r)
            {
                t.emit(&t.on_close, i);
            }
        });
        // Mittelklick schließt, wie im Browser
        let middle = gtk::GestureClick::builder().button(2).build();
        // Schon beim Drücken beanspruchen: sonst nimmt ihn der Fenstergriff ringsum (Mittelklick auf die Titelleiste)
        middle.connect_pressed(|g, _, _, _| {
            g.set_state(gtk::EventSequenceState::Claimed);
        });
        let w = Rc::downgrade(self);
        let r = root.clone();
        middle.connect_released(move |_, _, _, _| {
            if let Some(t) = w.upgrade()
                && let Some(i) = t.index_of(&r)
            {
                t.emit(&t.on_close, i);
            }
        });
        root.add_controller(middle);
        self.drag_source(&main, &root);
        // Dateien auf den Tab ziehen: in seinen Ordner; verweilen wechselt zu ihm (4b.1)
        let (w, r) = (Rc::downgrade(self), root.clone());
        let (w2, r2) = (Rc::downgrade(self), root.clone());
        crate::dnd::tab_target(
            &root,
            move || {
                let t = w.upgrade()?;
                let i = t.index_of(&r)?;
                let cb = t.on_location.borrow().clone();
                cb.and_then(|cb| cb(i))
            },
            move || {
                if let Some(t) = w2.upgrade()
                    && let Some(i) = t.index_of(&r2)
                    && i != t.active.get()
                {
                    t.emit(&t.on_select, i);
                }
            },
        );

        let mut tabs = self.tabs.borrow_mut();
        let at = at.min(tabs.len());
        match at.checked_sub(1).and_then(|p| tabs.get(p)) {
            Some(prev) => self.strip.insert_child_after(&root, Some(&prev.root)),
            None => self.strip.prepend(&root),
        }
        tabs.insert(at, TabView { root, image, label, icon: Cell::new("") });
        drop(tabs);
        self.paint();
    }

    pub fn remove(&self, index: usize) {
        let mut tabs = self.tabs.borrow_mut();
        if index < tabs.len() {
            let t = tabs.remove(index);
            self.strip.remove(&t.root);
        }
    }

    pub fn set_active(&self, index: usize) {
        self.active.set(index);
        for (i, t) in self.tabs.borrow().iter().enumerate() {
            if i == index {
                t.root.add_css_class("active");
            } else {
                t.root.remove_css_class("active");
            }
        }
        self.strip.queue_allocate();
        self.paint();
    }

    pub fn set_tab(&self, index: usize, title: &str, tooltip: &str, icon: &'static str) {
        let tabs = self.tabs.borrow();
        let Some(t) = tabs.get(index) else { return };
        t.label.set_text(title);
        t.root.set_tooltip_text(Some(tooltip));
        if t.icon.replace(icon) != icon {
            drop(tabs);
            self.paint();
        }
    }

    fn index_of(&self, root: &gtk::Box) -> Option<usize> {
        self.tabs.borrow().iter().position(|t| &t.root == root)
    }

    fn emit(&self, slot: &RefCell<Option<IndexFn>>, index: usize) {
        let cb = slot.borrow().clone();
        if let Some(cb) = cb {
            cb(index);
        }
    }

    /// Symbole zeichnen: aktiver Tab in Ordnerfarbe, die anderen gedämpft (wie im Entwurf).
    fn paint(&self) {
        let dark = adw::StyleManager::default().is_dark();
        if dark {
            self.bar.add_css_class("dark");
        } else {
            self.bar.remove_css_class("dark");
        }
        let (accent, dim) = if dark { ("#4f8fdc", "#a9a9ae") } else { ("#5294e2", "#5c5c62") };
        for (i, t) in self.tabs.borrow().iter().enumerate() {
            let icon = t.icon.get();
            if icon.is_empty() {
                continue;
            }
            let color = if i == self.active.get() { accent } else { dim };
            t.image.set_paintable(icons::stroke(icon, color, 30).as_ref());
        }
        // Bilder geschlossener Tabs hängen nicht mehr im Baum und fallen hier heraus
        self.close_images.borrow_mut().retain(|img| img.is_ancestor(&self.strip));
        for img in self.close_images.borrow().iter() {
            img.set_paintable(icons::stroke(CLOSE, dim, 20).as_ref());
        }
        self.plus.set_paintable(icons::line(PLUS, dark).as_ref());
    }
}

/// Fensterknöpfe einer Seite; ohne Knöpfe dort (je nach Einstellung des Systems) auch kein Abstand.
pub(crate) fn controls(side: gtk::PackType) -> gtk::WindowControls {
    let c = gtk::WindowControls::new(side);
    c.bind_property("empty", &c, "visible").invert_boolean().sync_create().build();
    c
}

/// Anordnung der Tabs: jeder so breit wie [`TAB_WIDTH`], bei Platzmangel alle gleich schmaler.
fn strip_layout() -> StripLayout {
    glib::Object::new()
}

mod imp {
    use gtk::glib;
    use gtk::prelude::*;
    use gtk::subclass::prelude::*;

    use super::{GAP, TAB_WIDTH};

    #[derive(Default)]
    pub struct StripLayout;

    #[glib::object_subclass]
    impl ObjectSubclass for StripLayout {
        const NAME: &'static str = "DmTabStripLayout";
        type Type = super::StripLayout;
        type ParentType = gtk::LayoutManager;
    }

    impl ObjectImpl for StripLayout {}

    fn children(widget: &gtk::Widget) -> Vec<gtk::Widget> {
        let mut out = Vec::new();
        let mut child = widget.first_child();
        while let Some(c) = child {
            if c.should_layout() {
                out.push(c.clone());
            }
            child = c.next_sibling();
        }
        out
    }

    impl LayoutManagerImpl for StripLayout {
        fn measure(
            &self,
            widget: &gtk::Widget,
            orientation: gtk::Orientation,
            _for_size: i32,
        ) -> (i32, i32, i32, i32) {
            let kids = children(widget);
            let (mut min, mut nat) = (0, 0);
            for c in &kids {
                let (cmin, cnat, _, _) = c.measure(orientation, -1);
                min = min.max(cmin);
                nat = nat.max(cnat);
            }
            if orientation == gtk::Orientation::Horizontal {
                // Mindestens ein Tab muss passen; wird es enger, sind nicht mehr alle zu sehen
                let n = kids.len() as i32;
                nat = n * TAB_WIDTH + (n - 1).max(0) * GAP;
            }
            (min, nat, -1, -1)
        }

        fn allocate(&self, widget: &gtk::Widget, width: i32, height: i32, _baseline: i32) {
            let kids = children(widget);
            let n = kids.len() as i32;
            if n == 0 {
                return;
            }
            let each = ((width - (n - 1) * GAP) / n).min(TAB_WIDTH);
            let widths: Vec<i32> = kids.iter().map(|c| each.max(c.measure(gtk::Orientation::Horizontal, -1).0)).collect();
            // Passen nicht alle: so weit rollen, dass der aktive Tab ganz zu sehen ist
            let end = kids.iter().position(|c| c.has_css_class("active")).map_or(0, |i| widths[..=i].iter().sum::<i32>() + i as i32 * GAP);
            let mut x = (width - end).min(0);
            for (c, w) in kids.iter().zip(widths) {
                c.size_allocate(&gtk::Allocation::new(x, 0, w, height), -1);
                x += w + GAP;
            }
        }
    }
}

glib::wrapper! {
    pub struct StripLayout(ObjectSubclass<imp::StripLayout>) @extends gtk::LayoutManager;
}
