//! Ordnervergleich in der geteilten Ansicht (Schritt 2.6, Entwurf „Geteilte Ansicht“): Leiste über beiden
//! Bereichen mit Zählern (gleich, nur links, neuer, nur rechts), „Nur Unterschiede zeigen“ und „Unterschiede
//! nach rechts kopieren“; die Bereiche zeigen je Eintrag ein Abzeichen. Verglichen wird nach Namen, Größe
//! und Änderungszeit (`dm_core::compare`), neu bei jeder Änderung in einem der Bereiche.

use std::cell::{Cell, RefCell};
use std::rc::{Rc, Weak};

use adw::prelude::*;
use dm_core::compare::{Comparison, Mark, Summary, compare};
use gtk::glib;

use crate::pane::{CompareMarks, Pane};

pub struct Bar {
    pub root: gtk::Revealer,
    pills: gtk::Box,
    only_diff: gtk::CheckButton,
    copy: gtk::Button,
    on: Cell<bool>,
    scheduled: Cell<bool>,
    panes: RefCell<Vec<Weak<Pane>>>,
    /// Zuletzt berechnet: was der aktive Bereich hinüberkopieren würde (Namen)
    pending: RefCell<Vec<std::ffi::OsString>>,
    active_right: Cell<bool>,
}

impl Bar {
    pub fn new() -> Rc<Self> {
        let row = gtk::Box::new(gtk::Orientation::Horizontal, 10);
        row.add_css_class("dm-compare-bar");
        let dark = adw::StyleManager::default().is_dark();
        let icon = gtk::Image::new();
        icon.set_pixel_size(16);
        if let Some(t) =
            crate::icons::stroke("M7 4v16M3 8l4-4 4 4M17 20V4M13 16l4 4 4-4", if dark { "#78aeed" } else { "#1c62c4" }, 32)
        {
            icon.set_paintable(Some(&t));
        }
        row.append(&icon);
        let title = gtk::Label::new(Some("Ordner vergleichen"));
        title.add_css_class("heading");
        row.append(&title);
        let pills = gtk::Box::new(gtk::Orientation::Horizontal, 6);
        row.append(&pills);
        let spacer = gtk::Box::new(gtk::Orientation::Horizontal, 0);
        spacer.set_hexpand(true);
        row.append(&spacer);
        let only_diff = gtk::CheckButton::with_label("Nur Unterschiede zeigen");
        row.append(&only_diff);
        let copy = gtk::Button::with_label("");
        copy.add_css_class("suggested-action");
        copy.set_action_name(Some("win.compare-copy"));
        row.append(&copy);
        let close = gtk::Button::from_icon_name("window-close-symbolic");
        close.add_css_class("flat");
        close.set_tooltip_text(Some("Vergleich beenden (Strg+F3)"));
        close.set_action_name(Some("win.compare"));
        row.append(&close);

        let root = gtk::Revealer::builder()
            .child(&row)
            .transition_type(gtk::RevealerTransitionType::SlideDown)
            .reveal_child(false)
            .build();
        let this = Rc::new(Self {
            root,
            pills,
            only_diff: only_diff.clone(),
            copy,
            on: Cell::new(false),
            scheduled: Cell::new(false),
            panes: RefCell::new(Vec::new()),
            pending: RefCell::new(Vec::new()),
            active_right: Cell::new(false),
        });
        let w = Rc::downgrade(&this);
        only_diff.connect_toggled(move |b| {
            if let Some(s) = w.upgrade() {
                for p in s.panes.borrow().iter().filter_map(Weak::upgrade) {
                    p.set_only_diff(b.is_active());
                }
            }
        });
        this
    }

    pub fn is_on(&self) -> bool {
        self.on.get()
    }

    /// Vergleich starten (`panes` = links, rechts) oder beenden (leer).
    pub fn set(self: &Rc<Self>, panes: &[Rc<Pane>], active_right: bool) {
        let on = panes.len() == 2;
        self.on.set(on);
        self.root.set_reveal_child(on);
        for p in self.panes.borrow().iter().filter_map(Weak::upgrade) {
            p.set_only_diff(false);
            p.set_compare(None);
        }
        self.panes.replace(panes.iter().map(Rc::downgrade).collect());
        self.active_right.set(active_right);
        if on {
            if crate::fileops::test_env("DM_NUR_UNTERSCHIEDE").is_some() {
                self.only_diff.set_active(true);
            }
            for p in panes {
                p.set_only_diff(self.only_diff.is_active());
            }
            self.update();
        }
    }

    /// Aktiver Bereich hat gewechselt: Richtung des Kopierknopfs.
    pub fn set_active_right(self: &Rc<Self>, right: bool) {
        if self.on.get() && self.active_right.replace(right) != right {
            self.update();
        }
    }

    /// Neu vergleichen, gebündelt (bei vielen Änderungen nur einmal je Durchlauf).
    pub fn schedule(self: &Rc<Self>) {
        if !self.on.get() || self.scheduled.replace(true) {
            return;
        }
        let w = Rc::downgrade(self);
        glib::timeout_add_local_once(std::time::Duration::from_millis(120), move || {
            if let Some(s) = w.upgrade() {
                s.scheduled.set(false);
                s.update();
            }
        });
    }

    fn update(&self) {
        let panes: Vec<Rc<Pane>> = self.panes.borrow().iter().filter_map(Weak::upgrade).collect();
        let [left, right] = panes.as_slice() else { return };
        let Comparison { left: lm, right: rm, summary } = compare(&left.compare_entries(), &right.compare_entries());
        let active_right = self.active_right.get();
        let from = if active_right { &rm } else { &lm };
        let mut names: Vec<_> =
            from.iter().filter(|(_, m)| matches!(m, Mark::Only | Mark::Newer)).map(|(n, _)| n.clone()).collect();
        names.sort();
        self.pending.replace(names);
        left.set_compare(Some(CompareMarks { marks: Rc::new(lm), right: false }));
        right.set_compare(Some(CompareMarks { marks: Rc::new(rm), right: true }));
        self.show_summary(&summary, left.is_loading() || right.is_loading());
    }

    fn show_summary(&self, s: &Summary, loading: bool) {
        while let Some(c) = self.pills.first_child() {
            self.pills.remove(&c);
        }
        for (n, text, class) in [
            (s.same, "gleich", "same"),
            (s.only_left, "nur links", "only-l"),
            (s.newer_left, "neuer links", "newer"),
            (s.only_right, "nur rechts", "only-r"),
            (s.newer_right, "neuer rechts", "newer"),
            (s.differs, "anders", "differs"),
        ] {
            if n == 0 && class != "same" {
                continue;
            }
            let pill = gtk::Label::new(Some(&format!("{n} {text}")));
            pill.add_css_class("dm-cmp-pill");
            pill.add_css_class(class);
            self.pills.append(&pill);
        }
        if loading {
            let l = gtk::Label::new(Some("lädt …"));
            l.add_css_class("dim-label");
            self.pills.append(&l);
        }
        let n = self.pending.borrow().len();
        let side = if self.active_right.get() { "links" } else { "rechts" };
        self.copy.set_label(&match n {
            0 => format!("Nichts nach {side} zu kopieren"),
            1 => format!("1 Unterschied nach {side} kopieren"),
            n => format!("{n} Unterschiede nach {side} kopieren"),
        });
        self.copy.set_sensitive(n > 0);
        self.copy.set_tooltip_text(Some(&format!(
            "Was nur im aktiven Bereich liegt oder dort neuer ist, nach {side} kopieren; ältere Dateien drüben werden erst nach Rückfrage ersetzt"
        )));
    }

    /// Namen (im aktiven Bereich), die „Unterschiede kopieren“ hinüberbringt.
    pub fn pending(&self) -> Vec<std::ffi::OsString> {
        self.pending.borrow().clone()
    }
}
