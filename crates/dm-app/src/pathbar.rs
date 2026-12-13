//! Pfadleiste wie im Entwurf: Brotkrumen (jeder Teil ein Knopf), Klick ins Leere oder Strg+L macht daraus ein
//! Textfeld (Pfad oder URI, `~` erlaubt), Enter springt hin, Esc oder Verlassen kehrt zu den Brotkrumen zurück.

use std::cell::RefCell;
use std::rc::Rc;

use adw::prelude::*;
use gtk::{gio, glib};

use crate::icons::{self, draw};

type NavigateFn = Rc<dyn Fn(gio::File)>;

pub struct PathBar {
    pub root: gtk::Stack,
    crumbs: gtk::Box,
    scroller: gtk::ScrolledWindow,
    lead: icons::LineIcon,
    hint: gtk::Label,
    entry: gtk::Entry,
    location: RefCell<Option<gio::File>>,
    on_navigate: RefCell<Option<NavigateFn>>,
    on_cancel: RefCell<Option<Rc<dyn Fn()>>>,
}

impl PathBar {
    pub fn new() -> Rc<Self> {
        let lead = icons::widget(draw::HOME, 15, 2.0);
        lead.add_css_class("dim-label");
        let crumbs = gtk::Box::new(gtk::Orientation::Horizontal, 0);
        crumbs.set_valign(gtk::Align::Center);
        let scroller = gtk::ScrolledWindow::builder()
            .child(&crumbs)
            .hscrollbar_policy(gtk::PolicyType::External)
            .vscrollbar_policy(gtk::PolicyType::Never)
            .hexpand(true)
            .propagate_natural_height(true)
            .build();
        // Wird die Leiste schmaler oder breiter (z. B. geteilte Ansicht), bleibt das Ende sichtbar
        // (erst danach: mitten in der Größenberechnung von GTK ginge die Verschiebung verloren)
        scroller.hadjustment().connect_changed(|adj| {
            let adj = adj.clone();
            glib::idle_add_local_once(move || adj.set_value(adj.upper() - adj.page_size()));
        });
        let hint = gtk::Label::new(Some("Klick ins Leere: Pfad als Text (Strg+L)"));
        hint.add_css_class("dm-hint");
        hint.add_css_class("dim-label");

        let bar = gtk::Box::new(gtk::Orientation::Horizontal, 4);
        bar.add_css_class("dm-pathbar");
        bar.append(&lead);
        bar.append(&scroller);
        bar.append(&hint);

        let entry = gtk::Entry::builder()
            .hexpand(true)
            .placeholder_text("Pfad oder Adresse, z. B. ~/Dokumente, smb://…, sftp://…")
            .build();
        entry.add_css_class("dm-pathentry");

        let root = gtk::Stack::new();
        root.set_hexpand(true);
        root.set_valign(gtk::Align::Center);
        root.set_width_request(180);
        root.set_hhomogeneous(true);
        root.set_vhomogeneous(true);
        root.add_named(&bar, Some("krumen"));
        root.add_named(&entry, Some("text"));

        let this = Rc::new(Self {
            root,
            crumbs,
            scroller,
            lead,
            hint,
            entry,
            location: RefCell::new(None),
            on_navigate: RefCell::new(None),
            on_cancel: RefCell::new(None),
        });

        // Klick ins Leere (Knöpfe nehmen ihre Klicks selbst)
        let click = gtk::GestureClick::new();
        let w = Rc::downgrade(&this);
        click.connect_released(move |_, _, _, _| {
            if let Some(p) = w.upgrade() {
                p.edit();
            }
        });
        bar.add_controller(click);

        let w = Rc::downgrade(&this);
        this.entry.connect_activate(move |e| {
            let Some(p) = w.upgrade() else { return };
            let text = e.text().trim().to_string();
            p.show_crumbs();
            if !text.is_empty() {
                let target = parse_location(&text);
                let cb = p.on_navigate.borrow().clone();
                if let Some(cb) = cb {
                    cb(target);
                }
            }
        });
        let keys = gtk::EventControllerKey::new();
        let w = Rc::downgrade(&this);
        keys.connect_key_pressed(move |_, key, _, _| {
            if key == gtk::gdk::Key::Escape {
                if let Some(p) = w.upgrade() {
                    p.show_crumbs();
                    let cb = p.on_cancel.borrow().clone();
                    if let Some(cb) = cb {
                        cb();
                    }
                }
                return glib::Propagation::Stop;
            }
            glib::Propagation::Proceed
        });
        this.entry.add_controller(keys);
        let focus = gtk::EventControllerFocus::new();
        let w = Rc::downgrade(&this);
        focus.connect_leave(move |_| {
            if let Some(p) = w.upgrade() {
                p.show_crumbs();
            }
        });
        this.entry.add_controller(focus);
        // Farbschema gewechselt: Winkel neu zeichnen
        let w = Rc::downgrade(&this);
        adw::StyleManager::default().connect_dark_notify(move |_| {
            if let Some(p) = w.upgrade() {
                let loc = p.location.borrow().clone();
                if let Some(loc) = loc {
                    p.set_location(&loc);
                }
            }
        });
        this
    }

    pub fn connect_navigate(&self, f: impl Fn(gio::File) + 'static) {
        *self.on_navigate.borrow_mut() = Some(Rc::new(f));
    }

    /// Esc im Textmodus (z. B. Fokus zurück in die Liste).
    pub fn connect_cancel(&self, f: impl Fn() + 'static) {
        *self.on_cancel.borrow_mut() = Some(Rc::new(f));
    }

    /// Schmale Form für die Bereiche der geteilten Ansicht: ohne Hinweistext, mit kleinerer Mindestbreite.
    pub fn set_compact(&self) {
        self.hint.set_visible(false);
        self.root.set_width_request(120);
        self.root.add_css_class("dm-compact");
    }

    /// Schmales Fenster: ohne Hinweistext.
    pub fn set_narrow(&self, on: bool) {
        self.hint.set_visible(!on && !self.root.has_css_class("dm-compact"));
    }

    /// Textmodus (Strg+L): ganzer Pfad markiert.
    pub fn edit(&self) {
        if let Some(loc) = self.location.borrow().as_ref() {
            self.entry.set_text(&display_path(loc));
        }
        self.root.set_visible_child_name("text");
        self.entry.grab_focus();
        self.entry.select_region(0, -1);
    }

    fn show_crumbs(&self) {
        if self.root.visible_child_name().as_deref() != Some("krumen") {
            self.root.set_visible_child_name("krumen");
        }
    }

    pub fn set_location(self: &Rc<Self>, file: &gio::File) {
        *self.location.borrow_mut() = Some(file.clone());
        self.show_crumbs();
        while let Some(child) = self.crumbs.first_child() {
            self.crumbs.remove(&child);
        }
        let (icon, parts) = segments(file);
        self.lead.set_path(icon);
        let last = parts.len().saturating_sub(1);
        for (i, (label, target)) in parts.into_iter().enumerate() {
            let sep = gtk::Image::new();
            if let Some(t) = icons::line(icons::CHEVRON, adw::StyleManager::default().is_dark()) {
                sep.set_paintable(Some(&t));
            }
            sep.set_pixel_size(14);
            sep.add_css_class("dim-label");
            self.crumbs.append(&sep);
            let b = gtk::Button::with_label(&label);
            b.add_css_class("flat");
            b.add_css_class("dm-crumb");
            if i == last {
                b.add_css_class("current");
            }
            // Ablegen auf einen Teil des Pfads: in diesen Ordner (2.3)
            if i != last {
                let w = Rc::downgrade(self);
                let t = target.clone();
                crate::dnd::folder_target(&b, target.clone(), move || {
                    if let Some(p) = w.upgrade() {
                        let cb = p.on_navigate.borrow().clone();
                        if let Some(cb) = cb {
                            cb(t.clone());
                        }
                    }
                });
            }
            let w = Rc::downgrade(self);
            b.connect_clicked(move |_| {
                let Some(p) = w.upgrade() else { return };
                let cb = p.on_navigate.borrow().clone();
                if let Some(cb) = cb {
                    cb(target.clone());
                }
            });
            self.crumbs.append(&b);
        }
        // ans Ende scrollen, damit der aktuelle Ordner sichtbar ist
        let sc = self.scroller.clone();
        glib::idle_add_local_once(move || {
            let adj = sc.hadjustment();
            adj.set_value(adj.upper() - adj.page_size());
        });
    }
}

/// Symbol vorn und die Teile des Pfads (Beschriftung, Ziel). Unter dem Home-Ordner beginnt die Kette mit
/// „Persönlicher Ordner“, sonst mit „Rechner“ (/) bzw. dem Server.
fn segments(file: &gio::File) -> (&'static str, Vec<(String, gio::File)>) {
    let home = gio::File::for_path(glib::home_dir());
    let local = file.has_uri_scheme("file");
    let mut chain = Vec::new();
    let mut cur = Some(file.clone());
    let mut icon = if local { draw::DISK } else { draw::SERVER };
    while let Some(f) = cur {
        if local && f.equal(&home) {
            chain.push(("Persönlicher Ordner".to_string(), f));
            icon = draw::HOME;
            break;
        }
        let parent = f.parent();
        if parent.is_none()
            && let Some((name, special_icon)) = special_place(&f)
        {
            chain.push((name.to_string(), f));
            icon = special_icon;
            break;
        }
        let label = match &parent {
            None if local => "Rechner".to_string(),
            None => net_root_label(&f),
            Some(_) => f.basename().map(|b| b.to_string_lossy().into_owned()).unwrap_or_default(),
        };
        chain.push((label, f));
        cur = parent;
    }
    chain.reverse();
    (icon, chain)
}

/// Ort in einer Zeile: „Bilder › Sommerfest 2026“, „fotos auf nas › 2026“, „USB-Stick › Belege“.
pub fn trail(file: &gio::File) -> String {
    let mut parts: Vec<String> = segments(file).1.into_iter().map(|(label, _)| label).collect();
    let user = glib::user_name().to_string_lossy().into_owned();
    let drive = |p: &[String]| match p {
        [_, media, name, _, ..] if media == "media" && *name == user => 3,
        [_, run, media, name, _, ..] if run == "run" && media == "media" && *name == user => 4,
        _ => 0,
    };
    // Eingesteckte Datenträger ohne den Teil davor, der persönliche Ordner nur, wenn er selbst gemeint ist
    let skip = match drive(&parts) {
        0 if parts.len() > 1 && file.has_prefix(&gio::File::for_path(glib::home_dir())) => 1,
        n => n,
    };
    parts.drain(..skip);
    parts.join(" › ")
}

/// Wurzel eines Netzorts: „fotos auf nas“ (Freigabe, wie Nautilus), sonst der Rechner.
pub fn net_root_label(f: &gio::File) -> String {
    let Ok(u) = glib::Uri::parse(&f.uri(), glib::UriFlags::NONE) else { return f.uri().to_string() };
    let Some(host) = u.host().map(|h| h.to_string()).filter(|h| !h.is_empty()) else { return f.uri().to_string() };
    let path = u.path();
    let share = glib::Uri::unescape_string(path.trim_matches('/'), None::<&str>).map(|s| s.to_string()).unwrap_or_default();
    if share.is_empty() { host } else { format!("{share} auf {host}") }
}

/// Besondere Orte ohne Pfad: Beschriftung und Symbol.
pub fn special_place(file: &gio::File) -> Option<(&'static str, &'static str)> {
    if file.has_uri_scheme("recent") {
        Some(("Zuletzt verwendet", draw::RECENT))
    } else if file.has_uri_scheme("trash") {
        Some(("Papierkorb", draw::TRASH))
    } else {
        None
    }
}

/// Pfad für den Textmodus: unter dem Home-Ordner mit `~`.
pub fn display_path(file: &gio::File) -> String {
    if let Some(p) = file.path().filter(|_| file.has_uri_scheme("file")) {
        let home = glib::home_dir();
        if p == home {
            return "~".into();
        }
        if let Ok(rest) = p.strip_prefix(&home) {
            return format!("~/{}", rest.display());
        }
    }
    file.parse_name().to_string()
}

/// Text aus der Pfadleiste: `~` wird zum Home-Ordner, sonst wie GIO es versteht (Pfad oder URI).
pub fn parse_location(text: &str) -> gio::File {
    if text == "~" {
        return gio::File::for_path(glib::home_dir());
    }
    if let Some(rest) = text.strip_prefix("~/") {
        return gio::File::for_path(glib::home_dir().join(rest));
    }
    gio::File::for_parse_name(text)
}
