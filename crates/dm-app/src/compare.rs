//! Ordnervergleich in der geteilten Ansicht (Schritt 2.6, Entwurf „Geteilte Ansicht“): Leiste über beiden
//! Bereichen mit Zählern (gleich, nur links, neuer, nur rechts), „Nur Unterschiede zeigen“ und „Unterschiede
//! nach rechts kopieren“; die Bereiche zeigen je Eintrag ein Abzeichen. Verglichen wird nach Namen, Größe
//! und Änderungszeit (`dm_core::compare`), neu bei jeder Änderung in einem der Bereiche.
//!
//! „Nach Inhalt“ (4b.2): gleich große Dateien werden zusätzlich im Hintergrund Byte für Byte verglichen; bis
//! dahin gilt der Vergleich nach Zeit, die Leiste zeigt den Fortschritt. Ergebnisse bleiben gemerkt, solange
//! sich Größe und Zeit beider Dateien nicht ändern.

use std::cell::{Cell, RefCell};
use std::collections::{HashMap, HashSet};
use std::ffi::OsString;
use std::rc::{Rc, Weak};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use adw::prelude::*;
use dm_core::compare::{Comparison, Mark, Summary, compare_with, content_candidates, same_content};
use gtk::{gio, glib};

use crate::pane::{CompareMarks, Pane};

/// Noch zu prüfende Paare: Schlüssel, Datei links, Datei rechts.
type Todo = Vec<(String, gio::File, gio::File)>;

pub struct Bar {
    pub root: gtk::Revealer,
    pills: gtk::Box,
    only_diff: gtk::CheckButton,
    by_content: gtk::CheckButton,
    copy: gtk::Button,
    /// Inhaltsvergleich je Dateipaar (Schlüssel: beide URIs, Größe, beide Zeiten); `None`: nicht lesbar
    content: RefCell<HashMap<String, Option<bool>>>,
    /// Laufende Prüfung: Abbruch und was sie prüft
    checking: RefCell<Option<(Arc<AtomicBool>, HashSet<String>)>>,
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
        pills.set_halign(gtk::Align::Start);
        // Zähler dürfen bei schmalem Fenster abgeschnitten werden, statt das Fenster zu verbreitern
        let pills_clip = gtk::ScrolledWindow::builder()
            .child(&pills)
            .hscrollbar_policy(gtk::PolicyType::External)
            .vscrollbar_policy(gtk::PolicyType::Never)
            .propagate_natural_width(true)
            .hexpand(true)
            .build();
        row.append(&pills_clip);
        let by_content = gtk::CheckButton::with_label("Nach Inhalt");
        by_content.set_tooltip_text(Some(
            "Gleich große Dateien Byte für Byte vergleichen: gleicher Inhalt gilt als gleich, auch wenn die Zeit abweicht",
        ));
        row.append(&by_content);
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
            by_content: by_content.clone(),
            copy,
            content: RefCell::new(HashMap::new()),
            checking: RefCell::new(None),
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
        let w = Rc::downgrade(&this);
        by_content.connect_toggled(move |_| {
            if let Some(s) = w.upgrade() {
                s.update();
            }
        });
        if crate::fileops::test_env("DM_NACH_INHALT").is_some() {
            this.by_content.set_active(true);
        }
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
        if !on {
            self.stop_checking();
        }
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

    fn stop_checking(&self) {
        if let Some((stop, _)) = self.checking.borrow_mut().take() {
            stop.store(true, Ordering::Relaxed);
        }
    }

    /// Inhalt: Bekanntes je Name, dazu was noch zu prüfen ist (Schlüssel, links, rechts) und wie viele
    /// Kandidaten es insgesamt gibt.
    fn content_state(
        &self,
        left: &Pane,
        right: &Pane,
        le: &[dm_core::Entry],
        re: &[dm_core::Entry],
    ) -> (HashMap<OsString, bool>, Todo, usize, usize) {
        let mut known = HashMap::new();
        let mut todo = Vec::new();
        let mut failed = 0;
        let names = content_candidates(le, re);
        let by_l: HashMap<&OsString, &dm_core::Entry> = le.iter().map(|e| (&e.name, e)).collect();
        let by_r: HashMap<&OsString, &dm_core::Entry> = re.iter().map(|e| (&e.name, e)).collect();
        let cache = self.content.borrow();
        for n in &names {
            let (Some(l), Some(r)) = (by_l.get(n), by_r.get(n)) else { continue };
            let (lf, rf) = (left.file_of(l), right.file_of(r));
            let key = format!("{}\n{}\n{}\n{}\n{}", lf.uri(), rf.uri(), l.size, l.mtime, r.mtime);
            match cache.get(&key) {
                Some(Some(same)) => {
                    known.insert(n.clone(), *same);
                }
                Some(None) => failed += 1,
                None => todo.push((key, lf, rf)),
            }
        }
        (known, todo, names.len(), failed)
    }

    /// Fehlendes im Hintergrund prüfen (läuft schon eine Prüfung über genau diese Paare, bleibt sie).
    fn check(self: &Rc<Self>, todo: Todo) {
        if todo.is_empty() {
            self.stop_checking();
            return;
        }
        let keys: HashSet<String> = todo.iter().map(|(k, _, _)| k.clone()).collect();
        if self.checking.borrow().as_ref().is_some_and(|(_, running)| keys.is_subset(running)) {
            return;
        }
        self.stop_checking();
        let stop = Arc::new(AtomicBool::new(false));
        self.checking.replace(Some((stop.clone(), keys)));
        let jobs: Vec<(String, String, String)> = todo.into_iter().map(|(k, l, r)| (k, l.uri().into(), r.uri().into())).collect();
        let (tx, rx) = async_channel::unbounded::<(String, Option<bool>)>();
        let stop2 = stop.clone();
        std::thread::spawn(move || {
            for (key, l, r) in jobs {
                if stop2.load(Ordering::Relaxed) {
                    return;
                }
                let res = same_content(&gio::File::for_uri(&l), &gio::File::for_uri(&r), &stop2);
                if stop2.load(Ordering::Relaxed) {
                    return;
                }
                if tx.send_blocking((key, res.ok())).is_err() {
                    return;
                }
            }
        });
        let w = Rc::downgrade(self);
        glib::spawn_future_local(async move {
            while let Ok((key, res)) = rx.recv().await {
                let Some(s) = w.upgrade() else { return };
                if stop.load(Ordering::Relaxed) {
                    return;
                }
                s.content.borrow_mut().insert(key, res);
                s.schedule();
            }
            // Fertig: Prüfung austragen (wenn es noch diese ist)
            if let Some(s) = w.upgrade() {
                let mut c = s.checking.borrow_mut();
                if c.as_ref().is_some_and(|(st, _)| Arc::ptr_eq(st, &stop)) {
                    c.take();
                }
            }
        });
    }

    fn update(self: &Rc<Self>) {
        let panes: Vec<Rc<Pane>> = self.panes.borrow().iter().filter_map(Weak::upgrade).collect();
        let [left, right] = panes.as_slice() else { return };
        let (le, re) = (left.compare_entries(), right.compare_entries());
        let mut progress = None;
        let known = if self.by_content.is_active() {
            let (known, todo, total, failed) = self.content_state(left, right, &le, &re);
            // Erst prüfen, wenn beide Ordner fertig geladen sind
            if !left.is_loading() && !right.is_loading() {
                let open = todo.len();
                self.check(todo);
                progress = Some((total - open - failed, total, failed));
            }
            known
        } else {
            self.stop_checking();
            HashMap::new()
        };
        let Comparison { left: lm, right: rm, summary } = compare_with(&le, &re, &known);
        let active_right = self.active_right.get();
        let from = if active_right { &rm } else { &lm };
        let mut names: Vec<_> =
            from.iter().filter(|(_, m)| matches!(m, Mark::Only | Mark::Newer)).map(|(n, _)| n.clone()).collect();
        names.sort();
        self.pending.replace(names);
        left.set_compare(Some(CompareMarks { marks: Rc::new(lm), right: false }));
        right.set_compare(Some(CompareMarks { marks: Rc::new(rm), right: true }));
        self.show_summary(&summary, left.is_loading() || right.is_loading(), progress);
    }

    /// `content`: (geprüft, Kandidaten, nicht lesbar), wenn nach Inhalt verglichen wird.
    fn show_summary(&self, s: &Summary, loading: bool, content: Option<(usize, usize, usize)>) {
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
        // Fortschritt im Schalter selbst (spart Platz in der Leiste)
        self.by_content.set_label(Some(&match content {
            Some((done, total, _)) if done < total => format!("Nach Inhalt · {done}/{total}"),
            Some((_, _, failed)) if failed > 0 => format!("Nach Inhalt · {failed} nicht lesbar"),
            _ => "Nach Inhalt".to_string(),
        }));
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
