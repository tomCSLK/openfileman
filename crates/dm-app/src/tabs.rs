//! Tableiste wie im Entwurf: linksbündige Tabs bis 230 px (Symbol, Name, ×), der aktive hell mit Schatten
//! und fett, am Ende „+“. Bei vielen Tabs schrumpfen alle gleichmäßig. Die Leiste kennt nur Positionen;
//! welche Ansicht zu welchem Tab gehört, weiß das Fenster.

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use adw::prelude::*;
use gtk::glib;

use crate::icons;

/// Breite eines Tabs, solange Platz ist, und Abstand zwischen Tabs (wie im Entwurf).
const TAB_WIDTH: i32 = 230;
const GAP: i32 = 4;
const CLOSE: &str = "M6 6l12 12M18 6L6 18";
const PLUS: &str = "M12 5v14M5 12h14";

type IndexFn = Rc<dyn Fn(usize)>;

struct TabView {
    root: gtk::Box,
    image: gtk::Image,
    label: gtk::Label,
    icon: Cell<&'static str>,
}

pub struct TabBar {
    pub root: gtk::Box,
    strip: gtk::Box,
    tabs: RefCell<Vec<TabView>>,
    active: Cell<usize>,
    close_images: RefCell<Vec<gtk::Image>>,
    plus: gtk::Image,
    on_select: RefCell<Option<IndexFn>>,
    on_close: RefCell<Option<IndexFn>>,
}

impl TabBar {
    pub fn new() -> Rc<Self> {
        let root = gtk::Box::new(gtk::Orientation::Horizontal, GAP);
        root.add_css_class("dm-tabbar");

        let strip = gtk::Box::new(gtk::Orientation::Horizontal, 0);
        strip.set_overflow(gtk::Overflow::Hidden);
        strip.set_layout_manager(Some(strip_layout()));
        root.append(&strip);

        let plus = gtk::Image::new();
        plus.set_pixel_size(15);
        let plus_box = gtk::Box::new(gtk::Orientation::Horizontal, 0);
        plus_box.set_halign(gtk::Align::Center);
        plus_box.append(&plus);
        let new_tab = gtk::Button::builder()
            .child(&plus_box)
            .tooltip_text("Neuer Tab (Strg+T)")
            .action_name("win.new-tab")
            .valign(gtk::Align::Center)
            .build();
        new_tab.add_css_class("flat");
        new_tab.add_css_class("dm-tab-new");
        root.append(&new_tab);

        let this = Rc::new(Self {
            root,
            strip,
            tabs: RefCell::new(Vec::new()),
            active: Cell::new(0),
            close_images: RefCell::new(Vec::new()),
            plus,
            on_select: RefCell::new(None),
            on_close: RefCell::new(None),
        });
        this.paint();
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
        let close = gtk::Button::builder().child(&close_box).tooltip_text("Tab schließen (Strg+W)").valign(gtk::Align::Center).build();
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
        let w = Rc::downgrade(self);
        let r = root.clone();
        middle.connect_released(move |g, _, _, _| {
            g.set_state(gtk::EventSequenceState::Claimed);
            if let Some(t) = w.upgrade()
                && let Some(i) = t.index_of(&r)
            {
                t.emit(&t.on_close, i);
            }
        });
        root.add_controller(middle);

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
                // Mindestens ein Tab muss passen; wird es enger, werden die hinteren abgeschnitten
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
            let mut x = 0;
            for c in kids {
                let (cmin, _, _, _) = c.measure(gtk::Orientation::Horizontal, -1);
                let w = each.max(cmin);
                c.size_allocate(&gtk::Allocation::new(x, 0, w, height), -1);
                x += w + GAP;
            }
        }
    }
}

glib::wrapper! {
    pub struct StripLayout(ObjectSubclass<imp::StripLayout>) @extends gtk::LayoutManager;
}
