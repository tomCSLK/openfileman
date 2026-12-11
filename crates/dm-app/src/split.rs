//! Geteilte Ansicht (Schritt 1.8, Entwurf „Geteilte Ansicht“): Jeder Tab hat einen oder zwei Bereiche
//! ([`Panel`]). Geteilt bekommt jeder Bereich eine eigene Kopfzeile mit „Hoch“ und Pfadleiste; der aktive
//! hat oben eine Akzentlinie, eine getönte Pfadleiste und „AKTIV“. Die Leisten des Fensters (Suchfeld,
//! Befehlsleiste, Seitenleiste, Statuszeile) arbeiten immer auf dem aktiven Bereich.

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use adw::prelude::*;
use gtk::gio;

use crate::pane::Pane;
use crate::pathbar::PathBar;

/// Ein Bereich: Kopfzeile (nur in der geteilten Ansicht sichtbar) und darunter die Liste.
pub struct Panel {
    pub root: gtk::Box,
    head: gtk::Box,
    up: gtk::Button,
    pub pathbar: Rc<PathBar>,
    badge: gtk::Label,
    /// Netzort: Punkt und „smb · 4 ms“ (Entwurf), sonst leer
    net: gtk::Box,
    net_label: gtk::Label,
    pub pane: Rc<Pane>,
    /// Ort, den die Pfadleiste gerade zeigt
    shown: RefCell<Option<gio::File>>,
}

impl Panel {
    pub fn new(pane: Rc<Pane>) -> Rc<Self> {
        let up = gtk::Button::from_icon_name("go-up-symbolic");
        up.set_tooltip_text(Some("Übergeordneter Ordner (Alt+Hoch)"));
        up.add_css_class("flat");
        up.set_valign(gtk::Align::Center);
        let pathbar = PathBar::new();
        pathbar.set_compact();
        let badge = gtk::Label::new(Some("AKTIV"));
        badge.add_css_class("dm-active-badge");
        let head = gtk::Box::new(gtk::Orientation::Horizontal, 6);
        head.add_css_class("dm-panel-head");
        head.append(&up);
        head.append(&pathbar.root);
        let net = gtk::Box::new(gtk::Orientation::Horizontal, 5);
        net.add_css_class("dm-net-state");
        let dot = gtk::Box::new(gtk::Orientation::Horizontal, 0);
        dot.add_css_class("dm-dot");
        dot.set_valign(gtk::Align::Center);
        let net_label = gtk::Label::new(None);
        net.append(&dot);
        net.append(&net_label);
        net.set_visible(false);
        head.append(&net);
        head.append(&badge);
        head.set_visible(false);

        let root = gtk::Box::new(gtk::Orientation::Vertical, 0);
        root.add_css_class("dm-panel");
        root.append(&head);
        root.append(&pane.root);

        let p = Rc::downgrade(&pane);
        up.connect_clicked(move |_| {
            if let Some(p) = p.upgrade() {
                p.go_up();
                p.focus_list();
            }
        });
        let p = Rc::downgrade(&pane);
        pathbar.connect_navigate(move |target| {
            if let Some(p) = p.upgrade() {
                p.navigate(target);
                p.focus_list();
            }
        });
        let p = Rc::downgrade(&pane);
        pathbar.connect_cancel(move || {
            if let Some(p) = p.upgrade() {
                p.focus_list();
            }
        });

        let this = Rc::new(Self { root, head, up, pathbar, badge, net, net_label, pane, shown: RefCell::new(None) });
        this.sync();
        this
    }

    /// Pfadleiste und „Hoch“ an den Ort des Bereichs angleichen (nur wenn er sich geändert hat).
    pub fn sync(&self) {
        match self.pane.net_status() {
            Some((text, ok)) => {
                self.net_label.set_text(if ok { &text } else { "offline" });
                if let Some(dot) = self.net.first_child() {
                    if ok {
                        dot.add_css_class("ok");
                    } else {
                        dot.remove_css_class("ok");
                    }
                }
                self.net.set_visible(true);
            }
            None => self.net.set_visible(false),
        }
        let loc = self.pane.location();
        if self.shown.borrow().as_ref().is_some_and(|l| l.equal(&loc)) {
            return;
        }
        self.up.set_sensitive(loc.parent().is_some());
        self.pathbar.set_location(&loc);
        self.shown.replace(Some(loc));
    }

    /// Kopfzeile zeigen (geteilt) und Lage merken: der linke Bereich hat rechts eine Trennlinie.
    fn set_split(&self, split: bool, left: bool) {
        self.head.set_visible(split);
        self.pane.set_compact(split);
        if split && left {
            self.root.add_css_class("left");
        } else {
            self.root.remove_css_class("left");
        }
    }

    fn set_active(&self, active: bool) {
        if active {
            self.root.add_css_class("active");
        } else {
            self.root.remove_css_class("active");
        }
        self.badge.set_visible(active);
    }

    /// Ctrl+L in der geteilten Ansicht: Pfad des Bereichs als Text.
    pub fn edit_location(&self) {
        self.pathbar.edit();
    }
}

/// Ein Tab: ein Bereich oder zwei nebeneinander (gleich breit wie im Entwurf), darüber die Leiste des
/// Ordnervergleichs (2.6).
pub struct Tab {
    pub root: gtk::Box,
    row: gtk::Box,
    pub compare: Rc<crate::compare::Bar>,
    panels: RefCell<Vec<Rc<Panel>>>,
    active: Cell<usize>,
    /// Ort des zuletzt geschlossenen rechten Bereichs; F3 öffnet ihn dort wieder
    closed: RefCell<Option<gio::File>>,
}

impl Tab {
    pub fn new(first: Rc<Panel>) -> Rc<Self> {
        let row = gtk::Box::new(gtk::Orientation::Horizontal, 0);
        row.set_homogeneous(true);
        row.set_vexpand(true);
        row.append(&first.root);
        let compare = crate::compare::Bar::new();
        let root = gtk::Box::new(gtk::Orientation::Vertical, 0);
        root.add_css_class("dm-tab-view");
        root.append(&compare.root);
        root.append(&row);
        let this = Rc::new(Self {
            root,
            row,
            compare,
            panels: RefCell::new(vec![first]),
            active: Cell::new(0),
            closed: RefCell::new(None),
        });
        this.restyle();
        this
    }

    /// Ordnervergleich an oder aus (nur geteilt).
    pub fn set_compare(&self, on: bool) {
        let panes: Vec<Rc<Pane>> = if on && self.is_split() { self.panels().iter().map(|p| p.pane.clone()).collect() } else { Vec::new() };
        self.compare.set(&panes, self.active.get() == 1);
    }

    pub fn is_split(&self) -> bool {
        self.panels.borrow().len() > 1
    }

    pub fn panels(&self) -> Vec<Rc<Panel>> {
        self.panels.borrow().clone()
    }

    pub fn active_panel(&self) -> Rc<Panel> {
        self.panels.borrow()[self.active.get()].clone()
    }

    pub fn active_index(&self) -> usize {
        self.active.get()
    }

    pub fn contains(&self, pane: &Rc<Pane>) -> Option<usize> {
        self.panels.borrow().iter().position(|p| Rc::ptr_eq(&p.pane, pane))
    }

    /// Bereich `index` aktiv machen; `true`, wenn sich etwas geändert hat.
    pub fn activate(&self, index: usize) -> bool {
        if index >= self.panels.borrow().len() || index == self.active.get() {
            return false;
        }
        self.active.set(index);
        self.restyle();
        self.compare.set_active_right(index == 1);
        true
    }

    /// Wo ein neuer rechter Bereich startet: dort, wo der letzte geschlossen wurde, sonst wie der aktive.
    pub fn next_location(&self) -> gio::File {
        self.closed.borrow().clone().unwrap_or_else(|| self.active_panel().pane.location())
    }

    /// Zweiten Bereich rechts anfügen; der bisherige bleibt aktiv.
    pub fn split(&self, right: Rc<Panel>) {
        if self.is_split() {
            return;
        }
        self.row.append(&right.root);
        self.panels.borrow_mut().push(right);
        self.restyle();
    }

    /// Zurück zu einem Bereich: der aktive bleibt, der andere wird freigegeben (sein Ort gemerkt).
    pub fn unsplit(&self) {
        if !self.is_split() {
            return;
        }
        self.compare.set(&[], false);
        let keep = self.active.get();
        let other = self.panels.borrow_mut().remove(1 - keep);
        self.row.remove(&other.root);
        self.closed.replace(Some(other.pane.location()));
        self.active.set(0);
        self.restyle();
    }

    fn restyle(&self) {
        let split = self.is_split();
        if split {
            self.root.add_css_class("split");
        } else {
            self.root.remove_css_class("split");
        }
        for (i, p) in self.panels.borrow().iter().enumerate() {
            p.set_split(split, i == 0);
            p.set_active(split && i == self.active.get());
        }
    }
}
