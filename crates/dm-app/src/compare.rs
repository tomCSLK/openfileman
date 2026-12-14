//! Ordnervergleich in der geteilten Ansicht (Schritt 2.6, Entwurf „Geteilte Ansicht“): Leiste über beiden
//! Bereichen mit Zählern (gleich, nur links, neuer, nur rechts), „Nur Unterschiede zeigen“ und „Unterschiede
//! nach rechts kopieren“; die Bereiche zeigen je Eintrag ein Abzeichen. Verglichen wird nach Namen, Größe
//! und Änderungszeit (`dm_core::compare`), neu bei jeder Änderung in einem der Bereiche.
//!
//! „Nach Inhalt“ (4b.2): gleich große Dateien werden zusätzlich im Hintergrund Byte für Byte verglichen; bis
//! dahin gilt der Vergleich nach Zeit, die Leiste zeigt den Fortschritt. Ergebnisse bleiben gemerkt, solange
//! sich Größe und Zeit beider Dateien nicht ändern.
//!
//! „Unterordner“ (7.4): Ordner auf beiden Seiten werden im Hintergrund durch alle Ebenen verglichen. Sie bekommen ein
//! Abzeichen mit der Zahl der Unterschiede darin, die Zähler zählen mit, und das Kopieren bringt genau diese Einträge
//! an ihren Platz. Neu verglichen wird nach eigenen Dateioperationen und mit F5; Änderungen anderer Programme tief in
//! einem Ordner bemerkt die Ansicht nicht von selbst.
//!
//! Dateien mit „anders“ (gleiche Zeit, andere Größe oder anderer Inhalt) kopiert der Knopf erst, wenn man gesagt hat,
//! welche Seite gilt.

use std::cell::{Cell, RefCell};
use std::collections::{HashMap, HashSet};
use std::ffi::OsString;
use std::rc::{Rc, Weak};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use adw::prelude::*;
use dm_core::compare::{
    Comparison, ContentMemory, Diff, Found, Inside, Side, Summary, common_dirs, compare_with, content_candidates, content_key,
    differences, folder_mark, inside, same_content,
};
use dm_core::ops::CopyItem;
use dm_i18n::tr;
use gtk::{gio, glib};

use crate::fileops::{self, Ctx, test_env};
use crate::pane::{CompareMarks, Pane};

/// Noch zu prüfende Paare: Schlüssel, Datei links, Datei rechts.
type Todo = Vec<(String, gio::File, gio::File)>;

/// Laufender oder fertiger Vergleich der Unterordner.
struct Walk {
    stop: Arc<AtomicBool>,
    /// Wofür er gilt: Orte, Ordner mit ihren Zeiten, Einstellungen
    key: String,
    places: String,
    open: usize,
    total: usize,
}

pub struct Bar {
    pub root: gtk::Revealer,
    pills: gtk::Box,
    only_diff: gtk::CheckButton,
    by_content: gtk::CheckButton,
    deep: gtk::CheckButton,
    /// Öffnet die beiden, zeigt ihren Fortschritt
    more: gtk::MenuButton,
    copy: gtk::Button,
    /// Inhaltsvergleich je Dateipaar
    content: Arc<ContentMemory>,
    bar: gtk::Box,
    row: gtk::Box,
    tools: gtk::Box,
    close: gtk::Button,
    /// Stand der Dateioperationen beider Bereiche beim letzten Vergleich
    touched: Cell<(u32, u32)>,
    /// Laufende Prüfung: Abbruch und was sie prüft
    checking: RefCell<Option<(Arc<AtomicBool>, HashSet<String>)>>,
    on: Cell<bool>,
    scheduled: Cell<bool>,
    panes: RefCell<Vec<Weak<Pane>>>,
    /// Ergebnis je Ordner auf beiden Seiten
    insides: RefCell<HashMap<OsString, Inside>>,
    walk: RefCell<Option<Walk>>,
    /// Zuletzt berechnet: alle Unterschiede, auch die in Unterordnern
    found: RefCell<Vec<Found>>,
    active_right: Cell<bool>,
}

impl Bar {
    pub fn new() -> Rc<Self> {
        // Zwei Hälften: nebeneinander wie im Entwurf, bei wenig Platz übereinander (`fit`)
        let bar = gtk::Box::new(gtk::Orientation::Horizontal, 10);
        bar.add_css_class("dm-compare-bar");
        let row = gtk::Box::new(gtk::Orientation::Horizontal, 10);
        row.set_hexpand(true);
        let tools = gtk::Box::new(gtk::Orientation::Horizontal, 10);
        bar.append(&row);
        bar.append(&tools);
        let dark = adw::StyleManager::default().is_dark();
        let icon = gtk::Image::new();
        icon.set_pixel_size(16);
        if let Some(t) =
            crate::icons::stroke("M7 4v16M3 8l4-4 4 4M17 20V4M13 16l4 4 4-4", if dark { "#78aeed" } else { "#1c62c4" }, 32)
        {
            icon.set_paintable(Some(&t));
        }
        row.append(&icon);
        let title = gtk::Label::new(Some(&tr!("compare-title")));
        title.add_css_class("heading");
        row.append(&title);
        let pills = gtk::Box::new(gtk::Orientation::Horizontal, 6);
        pills.set_halign(gtk::Align::Start);
        pills.set_valign(gtk::Align::Center);
        // Zähler dürfen bei schmalem Fenster abgeschnitten werden, statt das Fenster zu verbreitern
        let pills_clip = gtk::ScrolledWindow::builder()
            .child(&pills)
            .hscrollbar_policy(gtk::PolicyType::External)
            .vscrollbar_policy(gtk::PolicyType::Never)
            .propagate_natural_width(true)
            .hexpand(true)
            .build();
        row.append(&pills_clip);
        let by_content = gtk::CheckButton::with_label(&tr!("compare-content"));
        by_content.set_tooltip_text(Some(&tr!("compare-content-tip")));
        let deep = gtk::CheckButton::with_label(&tr!("compare-deep"));
        deep.set_tooltip_text(Some(&tr!("compare-deep-tip")));
        // Nicht einzeln in die Leiste: dort sollen die Zähler Platz haben
        let choices = gtk::Box::new(gtk::Orientation::Vertical, 6);
        choices.append(&deep);
        choices.append(&by_content);
        let more = gtk::MenuButton::builder()
            .label(tr!("compare-more"))
            .tooltip_text(tr!("compare-more-tip"))
            .popover(&gtk::Popover::builder().child(&choices).build())
            .build();
        more.add_css_class("flat");
        tools.append(&more);
        // Lange Beschriftungen kürzen, statt das Fenster zu verbreitern
        let only_text = gtk::Label::builder().label(tr!("compare-only-different")).ellipsize(gtk::pango::EllipsizeMode::End).build();
        let only_diff = gtk::CheckButton::builder().child(&only_text).tooltip_text(tr!("compare-only-different")).build();
        only_diff.update_property(&[gtk::accessible::Property::Label(&tr!("compare-only-different"))]);
        tools.append(&only_diff);
        let copy = gtk::Button::with_label("");
        copy.add_css_class("suggested-action");
        // Schmal: Beschriftung kürzen (steht ausführlich im Hinweis)
        copy.set_can_shrink(true);
        copy.set_action_name(Some("win.compare-copy"));
        copy.set_hexpand(true);
        copy.set_halign(gtk::Align::End);
        tools.append(&copy);
        let close = gtk::Button::from_icon_name("window-close-symbolic");
        close.add_css_class("flat");
        close.set_tooltip_text(Some(&tr!("compare-end")));
        close.set_action_name(Some("win.compare"));
        bar.append(&close);

        let root = gtk::Revealer::builder()
            .child(&bar)
            .transition_type(gtk::RevealerTransitionType::SlideDown)
            .reveal_child(false)
            .build();
        let this = Rc::new(Self {
            root,
            bar,
            row,
            tools,
            close,
            pills,
            only_diff: only_diff.clone(),
            by_content: by_content.clone(),
            deep: deep.clone(),
            more,
            copy,
            content: Arc::default(),
            touched: Cell::default(),
            insides: RefCell::default(),
            walk: RefCell::new(None),
            checking: RefCell::new(None),
            on: Cell::new(false),
            scheduled: Cell::new(false),
            panes: RefCell::new(Vec::new()),
            found: RefCell::new(Vec::new()),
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
        for b in [&by_content, &deep] {
            let w = Rc::downgrade(&this);
            b.connect_toggled(move |_| {
                if let Some(s) = w.upgrade() {
                    s.update();
                }
            });
        }
        // Breite hat sich geändert (der sichtbare Teil der Zähler ändert sich mit)
        let w = Rc::downgrade(&this);
        pills_clip.hadjustment().connect_changed(move |_| {
            let w = w.clone();
            glib::idle_add_local_once(move || {
                if let Some(s) = w.upgrade() {
                    s.fit();
                }
            });
        });
        // Zugeklappt ganz weg, sonst zählte sie bei der Mindestbreite mit
        this.root.set_visible(false);
        this.root.connect_child_revealed_notify(|r| {
            if !r.is_child_revealed() && !r.reveals_child() {
                r.set_visible(false);
            }
        });
        this.by_content.set_active(test_env("DM_NACH_INHALT").is_some());
        this.deep.set_active(test_env("DM_UNTERORDNER").is_some());
        this
    }

    pub fn is_on(&self) -> bool {
        self.on.get()
    }

    /// Vergleich starten (`panes` = links, rechts) oder beenden (leer).
    pub fn set(self: &Rc<Self>, panes: &[Rc<Pane>], active_right: bool) {
        let on = panes.len() == 2;
        self.on.set(on);
        if on {
            self.root.set_visible(true);
            self.fit();
        }
        self.root.set_reveal_child(on);
        for p in self.panes.borrow().iter().filter_map(Weak::upgrade) {
            p.set_only_diff(false);
            p.set_compare(None);
        }
        self.panes.replace(panes.iter().map(Rc::downgrade).collect());
        self.active_right.set(active_right);
        self.stop_walk();
        self.insides.borrow_mut().clear();
        if !on {
            self.stop_checking();
        }
        if on {
            if test_env("DM_NUR_UNTERSCHIEDE").is_some() {
                self.only_diff.set_active(true);
            }
            for p in panes {
                p.set_only_diff(self.only_diff.is_active());
            }
            self.update();
            // Prüfhilfe: Menü „Genauer“ aufklappen
            if test_env("DM_UNTERORDNER").as_deref() == Some("offen") {
                let more = self.more.clone();
                glib::timeout_add_local_once(std::time::Duration::from_millis(600), move || more.popup());
            }
        }
    }

    /// Reicht die Breite nicht für alles in einer Zeile, kommen die Befehle in eine zweite.
    fn fit(&self) {
        let room = self.root.parent().map_or(0, |p| p.width());
        if room == 0 {
            return;
        }
        let want = |w: &gtk::Widget| w.measure(gtk::Orientation::Horizontal, -1).1;
        // 28 Innenabstand, 2 × 10 zwischen den Teilen
        let needed = want(self.row.upcast_ref()) + want(self.tools.upcast_ref()) + want(self.close.upcast_ref()) + 48;
        let two_rows = needed > room;
        if two_rows == (self.bar.orientation() == gtk::Orientation::Vertical) {
            return;
        }
        // „Beenden“ bleibt in der ersten Zeile ganz rechts
        if two_rows {
            self.bar.remove(&self.close);
            self.row.append(&self.close);
            self.bar.set_orientation(gtk::Orientation::Vertical);
            self.bar.set_spacing(4);
        } else {
            self.row.remove(&self.close);
            self.bar.append(&self.close);
            self.bar.set_orientation(gtk::Orientation::Horizontal);
            self.bar.set_spacing(10);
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
        let cache = self.content.lock().unwrap();
        for n in &names {
            let (Some(l), Some(r)) = (by_l.get(n), by_r.get(n)) else { continue };
            let (lf, rf) = (left.file_of(l), right.file_of(r));
            let key = content_key(&lf, &rf, l, r);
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
                s.content.lock().unwrap().insert(key, res);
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

    fn stop_walk(&self) {
        if let Some(w) = self.walk.borrow_mut().take() {
            w.stop.store(true, Ordering::Relaxed);
        }
    }

    /// Unterordner vergleichen, wenn sich seit dem letzten Mal etwas geändert haben kann. Bis ein neues Ergebnis da ist,
    /// bleibt das alte stehen, kopiert wird so lange nicht.
    fn walk(self: &Rc<Self>, left: &Pane, right: &Pane, le: &[dm_core::Entry], re: &[dm_core::Entry]) {
        let (l, r) = (left.location(), right.location());
        let hidden = left.shows_hidden() || right.shows_hidden();
        let content = self.by_content.is_active();
        let dirs = common_dirs(le, re);
        let names: HashSet<&OsString> = dirs.iter().collect();
        let times = |v: &[dm_core::Entry]| {
            let mut t: Vec<_> = v.iter().filter(|e| names.contains(&e.name)).map(|e| format!("{:?}{}", e.name, e.mtime)).collect();
            t.sort();
            t.join("/")
        };
        let places = format!("{}\n{}", l.uri(), r.uri());
        let key = format!(
            "{places}\n{hidden} {content} {} {}\n{}\n{}",
            left.touched(),
            right.touched(),
            times(le),
            times(re)
        );
        if self.walk.borrow().as_ref().is_some_and(|w| w.key == key) {
            return;
        }
        if self.walk.borrow().as_ref().is_some_and(|w| w.places != places) {
            self.insides.borrow_mut().clear();
        }
        self.insides.borrow_mut().retain(|n, _| names.contains(n));
        self.stop_walk();
        let stop = Arc::new(AtomicBool::new(false));
        let total = dirs.len();
        self.walk.replace(Some(Walk { stop: stop.clone(), key, places, open: total, total }));
        let (l, r) = (l.uri().to_string(), r.uri().to_string());
        let (memory, stop2) = (self.content.clone(), stop.clone());
        let (tx, rx) = async_channel::unbounded::<(OsString, Inside)>();
        std::thread::spawn(move || {
            let (l, r) = (gio::File::for_uri(&l), gio::File::for_uri(&r));
            for name in dirs {
                let found = inside(&l.child(&name), &r.child(&name), hidden, content.then_some(&*memory), &stop2);
                let Some(found) = found else { return };
                if tx.send_blocking((name, found)).is_err() {
                    return;
                }
            }
        });
        let w = Rc::downgrade(self);
        glib::spawn_future_local(async move {
            while let Ok((name, found)) = rx.recv().await {
                let Some(s) = w.upgrade() else { return };
                if stop.load(Ordering::Relaxed) {
                    return;
                }
                s.insides.borrow_mut().insert(name, found);
                if let Some(w) = s.walk.borrow_mut().as_mut() {
                    w.open -= 1;
                }
                s.schedule();
            }
        });
    }

    fn update(self: &Rc<Self>) {
        let panes: Vec<Rc<Pane>> = self.panes.borrow().iter().filter_map(Weak::upgrade).collect();
        let [left, right] = panes.as_slice() else { return };
        let (le, re) = (left.compare_entries(), right.compare_entries());
        let loading = left.is_loading() || right.is_loading();
        let mut progress = None;
        // Eine Kopie behält Größe und Zeit: Was verschieden war, kann nach eigenen Dateioperationen gleich sein, ohne dass
        // sich der Schlüssel ändert. Ebenso nach F5.
        let touched = (left.touched(), right.touched());
        if self.touched.replace(touched) != touched || loading {
            self.stop_checking();
            self.content.lock().unwrap().retain(|_, same| *same == Some(true));
        }
        let known = if self.by_content.is_active() {
            let (known, todo, total, failed) = self.content_state(left, right, &le, &re);
            // Erst prüfen, wenn beide Ordner fertig geladen sind
            if !loading {
                let open = todo.len();
                self.check(todo);
                progress = Some((total - open - failed, total, failed));
            }
            known
        } else {
            self.stop_checking();
            HashMap::new()
        };
        match (self.deep.is_active(), loading) {
            (true, false) => self.walk(left, right, &le, &re),
            // Nach dem Laden neu, so wirkt auch F5
            (true, true) => self.stop_walk(),
            (false, _) => {
                self.stop_walk();
                self.insides.borrow_mut().clear();
            }
        }
        let mut c = compare_with(&le, &re, &known);
        let mut found = differences(&le, &re, &c, std::path::Path::new(""));
        for (name, i) in self.insides.borrow().iter() {
            c.summary.add(&i.summary);
            c.left.insert(name.clone(), folder_mark(i));
            c.right.insert(name.clone(), folder_mark(i));
            found.extend(i.found.iter().map(|f| Found { path: std::path::Path::new(name).join(&f.path), ..f.clone() }));
        }
        found.sort_by(|a, b| a.path.cmp(&b.path));
        self.found.replace(found);
        let Comparison { left: lm, right: rm, summary } = c;
        left.set_compare(Some(CompareMarks { marks: Rc::new(lm), right: false }));
        right.set_compare(Some(CompareMarks { marks: Rc::new(rm), right: true }));
        self.show_summary(&summary, loading, progress);
    }

    /// `content`: (geprüft, Kandidaten, nicht lesbar), wenn nach Inhalt verglichen wird.
    fn show_summary(&self, s: &Summary, loading: bool, content: Option<(usize, usize, usize)>) {
        while let Some(c) = self.pills.first_child() {
            self.pills.remove(&c);
        }
        for (n, text, class) in kinds(s) {
            if n == 0 && class != "same" {
                continue;
            }
            let pill = gtk::Label::new(Some(&text));
            pill.add_css_class("dm-cmp-pill");
            pill.add_css_class(class);
            self.pills.append(&pill);
        }
        // Fortschritt im Schalter und am Knopf davor
        self.by_content.set_label(Some(&match content {
            Some((done, total, _)) if done < total => tr!("compare-content-state", state = format!("{done}/{total}")),
            Some((_, _, failed)) if failed > 0 => {
                tr!("compare-content-state", state = tr!("compare-unreadable", n = failed))
            }
            _ => tr!("compare-content"),
        }));
        let (open, total) = self.walk.borrow().as_ref().map_or((0, 0), |w| (w.open, w.total));
        let unreadable: usize = self.insides.borrow().values().map(|i| i.unreadable).sum();
        self.deep.set_label(Some(&match (open, unreadable) {
            (0, 0) => tr!("compare-deep"),
            (0, n) => tr!("compare-deep-state", state = tr!("compare-unreadable", n = n)),
            _ => tr!("compare-deep-state", state = format!("{}/{total}", total - open)),
        }));
        let checking = content.filter(|(done, total, _)| done < total).map(|(done, total, _)| format!("{done}/{total}"));
        let walking = (open > 0).then(|| format!("{}/{total}", total - open));
        let missing = unreadable + content.map_or(0, |(_, _, failed)| failed);
        let state = walking.or(checking).or((missing > 0).then(|| tr!("compare-unreadable", n = missing)));
        self.more.set_label(&state.map_or_else(|| tr!("compare-more"), |s| tr!("compare-more-state", state = s)));
        match self.deep.is_active() || self.by_content.is_active() {
            true => self.more.add_css_class("dm-on"),
            false => self.more.remove_css_class("dm-on"),
        }
        if loading {
            let l = gtk::Label::new(Some(&tr!("status-loading")));
            l.add_css_class("dim-label");
            self.pills.append(&l);
        }
        let right = self.active_right.get();
        let (n, ask) = {
            let found = self.found.borrow();
            (found.iter().filter(|f| goes_over(f, right)).count(), found.iter().filter(|f| f.askable()).count())
        };
        // Vom rechten Bereich geht es nach links
        self.copy.set_label(&match (n, ask, right) {
            (0, 0, true) => tr!("compare-none-to-left"),
            (0, 0, false) => tr!("compare-none-to-right"),
            (0, a, _) => tr!("compare-ask", n = a),
            (n, 0, true) => tr!("compare-to-left", n = n),
            (n, 0, false) => tr!("compare-to-right", n = n),
            (n, _, true) => tr!("compare-to-left-ask", n = n),
            (n, _, false) => tr!("compare-to-right-ask", n = n),
        });
        self.copy.set_sensitive(n + ask > 0 && open == 0 && !loading);
        let mut tip = if right { tr!("compare-to-left-tip") } else { tr!("compare-to-right-tip") };
        if ask > 0 {
            tip = tr!("compare-tip-ask", tip = tip);
        }
        self.copy.set_tooltip_text(Some(&tip));
        self.fit();
    }

    /// „Unterschiede kopieren“ vom aktiven Bereich `from` nach `to`; bei „anders“ erst fragen, welche Seite gilt.
    pub fn copy(&self, ctx: &Ctx, from: &Rc<Pane>, to: &Rc<Pane>) {
        if !self.copy.is_sensitive() {
            return;
        }
        let right = self.active_right.get();
        let found = self.found.borrow();
        let item = |from: &gio::File, to: &gio::File, f: &Found, replace| {
            let dest = f.path.parent().filter(|p| !p.as_os_str().is_empty()).map_or(to.clone(), |p| to.resolve_relative_path(p));
            CopyItem { source: from.resolve_relative_path(&f.path).uri().into(), dest: dest.uri().into(), replace }
        };
        let (here, there) = (from.location(), to.location());
        let items: Vec<CopyItem> = found.iter().filter(|f| goes_over(f, right)).map(|f| item(&here, &there, f, false)).collect();
        let ask: Vec<Found> = found.iter().filter(|f| f.askable()).cloned().collect();
        drop(found);
        if ask.is_empty() {
            return fileops::copy_each(ctx, from, to, items);
        }
        let (ctx2, from, to) = (ctx.clone(), from.clone(), to.clone());
        decide(ctx, ask, items.len(), right, move |chosen| {
            let mut items = items.clone();
            for (f, choice) in chosen {
                match (choice, right) {
                    (Choice::Skip, _) => {}
                    (Choice::Left, false) | (Choice::Right, true) => items.push(item(&here, &there, &f, true)),
                    _ => items.push(item(&there, &here, &f, true)),
                }
            }
            fileops::copy_each(&ctx2, &from, &to, items);
        });
    }
}

/// Bringt der Knopf diesen Unterschied ohne Frage auf die andere Seite?
fn goes_over(f: &Found, from_right: bool) -> bool {
    match f.diff {
        Diff::OnlyLeft | Diff::NewerLeft => !from_right,
        Diff::OnlyRight | Diff::NewerRight => from_right,
        Diff::Differs => false,
    }
}

/// Zahl, Text („2 nur links“) und Farbe je Art
fn kinds(s: &Summary) -> [(usize, String, &'static str); 6] {
    [
        (s.same, tr!("compare-same", n = s.same), "same"),
        (s.only_left, tr!("compare-only-left", n = s.only_left), "only-l"),
        (s.newer_left, tr!("compare-newer-left", n = s.newer_left), "newer"),
        (s.only_right, tr!("compare-only-right", n = s.only_right), "only-r"),
        (s.newer_right, tr!("compare-newer-right", n = s.newer_right), "newer"),
        (s.differs, tr!("compare-differs", n = s.differs), "differs"),
    ]
}

/// „2 nur links, 1 neuer rechts“
pub fn counts(s: &Summary) -> String {
    kinds(s).into_iter().skip(1).filter(|(n, ..)| *n > 0).map(|(_, text, _)| text).collect::<Vec<_>>().join(", ")
}

#[derive(Clone, Copy, PartialEq)]
enum Choice {
    Skip,
    Left,
    Right,
}

/// In der Reihenfolge der Auswahl
const CHOICES: [Choice; 3] = [Choice::Skip, Choice::Left, Choice::Right];
/// Mehr Dateien bekommen keine eigene Zeile, für sie gilt „Für alle“.
const MAX_ROWS: usize = 200;

/// Welche Seite gilt? `others` so viele Unterschiede gehen ohnehin nach links bzw. rechts.
fn decide(ctx: &Ctx, files: Vec<Found>, others: usize, to_left: bool, done: impl Fn(Vec<(Found, Choice)>) + 'static) {
    let mut body = tr!("compare-side-body", n = files.len());
    if others > 0 {
        body.push(' ');
        body.push_str(&if to_left { tr!("compare-side-more-left", n = others) } else { tr!("compare-side-more-right", n = others) });
    }
    let d = adw::AlertDialog::new(Some(&tr!("compare-side")), Some(&body));
    d.add_response("cancel", &tr!("action-cancel"));
    d.add_response("copy", &tr!("action-copy"));
    d.set_response_appearance("copy", adw::ResponseAppearance::Suggested);
    d.set_default_response(Some("copy"));
    d.set_close_response("cancel");

    let labels = CHOICES.map(|c| match c {
        Choice::Skip => tr!("compare-keep-none"),
        Choice::Left => tr!("compare-keep-left"),
        Choice::Right => tr!("compare-keep-right"),
    });
    let pick = |row: &adw::ActionRow, name: &str| {
        let p = gtk::DropDown::from_strings(&labels.each_ref().map(String::as_str));
        p.set_valign(gtk::Align::Center);
        p.update_property(&[gtk::accessible::Property::Label(name)]);
        row.add_suffix(&p);
        p
    };
    let list = || {
        let l = gtk::ListBox::builder().selection_mode(gtk::SelectionMode::None).build();
        l.add_css_class("boxed-list");
        l
    };
    let all_row = adw::ActionRow::builder().title(tr!("compare-for-all")).build();
    let all = pick(&all_row, &tr!("compare-for-all"));
    let rows = list();
    // Platz für den Schatten, den der Rollbereich sonst abschneidet
    rows.set_margin_bottom(3);
    let picks: Vec<gtk::DropDown> = files
        .iter()
        .take(MAX_ROWS)
        .map(|f| {
            let path = f.path.to_string_lossy();
            // Erst ohne Markup, dann der Name: er darf „&“ enthalten
            let row = adw::ActionRow::builder().use_markup(false).title_lines(1).build();
            row.set_title(&path);
            row.set_subtitle(&sides(f));
            row.set_tooltip_text(Some(&path));
            let p = pick(&row, &path);
            rows.append(&row);
            p
        })
        .collect();
    let content = gtk::Box::new(gtk::Orientation::Vertical, 12);
    content.set_size_request(520, -1);
    if files.len() > 1 {
        let l = list();
        l.append(&all_row);
        content.append(&l);
    }
    let scroll = gtk::ScrolledWindow::builder()
        .child(&rows)
        .hscrollbar_policy(gtk::PolicyType::Never)
        .propagate_natural_height(true)
        .max_content_height(320)
        .build();
    content.append(&scroll);
    if files.len() > MAX_ROWS {
        let more = gtk::Label::new(Some(&tr!("compare-and-more", n = files.len() - MAX_ROWS)));
        more.add_css_class("dim-label");
        content.append(&more);
    }
    d.set_extra_child(Some(&content));

    let state = Rc::new((files, picks, all));
    let ready = {
        let (d, state) = (d.downgrade(), Rc::downgrade(&state));
        move || {
            let (Some(d), Some(s)) = (d.upgrade(), state.upgrade()) else { return };
            let chosen = s.1.iter().any(|p| p.selected() != 0) || s.0.len() > MAX_ROWS && s.2.selected() != 0;
            d.set_response_enabled("copy", others > 0 || chosen);
        }
    };
    let w = Rc::downgrade(&state);
    let ready2 = ready.clone();
    state.2.connect_selected_notify(move |all| {
        let Some(s) = w.upgrade() else { return };
        s.1.iter().for_each(|p| p.set_selected(all.selected()));
        ready2();
    });
    for p in &state.1 {
        let ready = ready.clone();
        p.connect_selected_notify(move |_| ready());
    }
    ready();
    // Prüfhilfe: DM_SEITE=links|rechts für alle
    match test_env("DM_SEITE").as_deref() {
        Some("links") => state.2.set_selected(1),
        Some("rechts") => state.2.set_selected(2),
        _ => {}
    }
    d.connect_response(None, move |_, response| {
        if response != "copy" {
            return;
        }
        let (files, picks, all) = &*state;
        let choice = |i: usize| CHOICES[picks.get(i).unwrap_or(all).selected() as usize % CHOICES.len()];
        done(files.iter().enumerate().map(|(i, f)| (f.clone(), choice(i))).collect());
    });
    d.present(Some(&ctx.window));
    fileops::test_answer(&d);
}

/// „links 4,1 MB, rechts 4,0 MB · 14.09.2026 18:02“
fn sides(f: &Found) -> String {
    let (Some(l), Some(r)) = (f.left, f.right) else { return String::new() };
    let size = |s: Side| glib::format_size(s.size).to_string();
    let what = match l.size == r.size {
        true => tr!("compare-size-both", size = size(l)),
        false => tr!("compare-sizes", left = size(l), right = size(r)),
    };
    format!("{what} · {}", crate::format::modified(l.mtime))
}
