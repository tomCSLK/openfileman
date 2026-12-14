//! Dialog „Ordner wählen“ (7.7) für „Entpacken nach …“ und den eigenen Startordner: links Orte und Laufwerke, rechts
//! die Unterordner, unten das Ziel. Ersetzt den Dialog des Systems, der wie „Dateien“ aussieht.
//!
//! Gewählt wird der markierte Ordner, ohne Markierung der geöffnete; was gilt, steht immer unten.

use std::cell::{Cell, RefCell};
use std::rc::{Rc, Weak};

use adw::prelude::*;
use dm_core::listing::Source;
use dm_core::ops::{self, Job};
use dm_core::tree::DirNode;
use dm_i18n::tr;
use gtk::{gdk, gio, glib, pango};

use crate::access;
use crate::icons::{self, draw};
use crate::pathbar::{self, PathBar};

/// Was gewählt werden soll.
pub struct Options {
    pub title: String,
    /// Beschriftung des Knopfs
    pub accept: String,
    /// Es wird dort geschrieben: nur Ordner auf diesem Rechner, und nur mit Schreibrechten
    pub write: bool,
}

type DoneFn = Box<dyn FnOnce(gio::File)>;

struct Picker {
    dialog: adw::Dialog,
    bar: Rc<PathBar>,
    up: gtk::Button,
    new: gtk::Button,
    accept: gtk::Button,
    places: gtk::ListBox,
    place_files: Vec<gio::File>,
    store: gio::ListStore,
    selection: gtk::SingleSelection,
    list: gtk::ListView,
    /// Rahmen der Liste; nimmt den Fokus, solange sie leer ist (eine leere Liste kann ihn nicht haben)
    scroller: gtk::ScrolledWindow,
    empty: gtk::Label,
    target: gtk::Label,
    note: gtk::Label,
    here: RefCell<gio::File>,
    write: bool,
    hidden: Cell<bool>,
    /// Zählt beim Wechseln hoch: ältere Ergebnisse gelten nicht mehr
    generation: Cell<u32>,
    /// Zählt bei jedem neuen Ziel hoch (Schreibrecht wird im Hintergrund geprüft)
    target_generation: Cell<u32>,
    /// Getippter Anfang eines Namens und wann zuletzt getippt wurde
    typed: RefCell<(String, i64)>,
    done: RefCell<Option<DoneFn>>,
}

thread_local! {
    /// Der offene Dialog, für die Tasten (sonst nähme sie das Fenster darunter)
    static OPEN: RefCell<Weak<Picker>> = const { RefCell::new(Weak::new()) };
}

/// Dialog zeigen; `done` nur, wenn gewählt wurde.
pub fn show(parent: &impl IsA<gtk::Widget>, o: Options, start: &gio::File, done: impl FnOnce(gio::File) + 'static) {
    let d = adw::Dialog::builder()
        .title(o.title)
        .content_width(access::scaled(760))
        .content_height(access::scaled(540))
        .build();
    let cancel = gtk::Button::with_label(&tr!("action-cancel"));
    let accept = gtk::Button::with_label(&o.accept);
    accept.add_css_class("suggested-action");
    let header = adw::HeaderBar::new();

    // Orte
    let places = gtk::ListBox::new();
    places.add_css_class("dm-pick-places");
    access::name(&places, &tr!("side-name"));
    let mut place_files = Vec::new();
    for (label, icon, file) in crate::sidebar::places(!o.write) {
        let b = gtk::Box::new(gtk::Orientation::Horizontal, 10);
        b.append(&icons::widget(icon, 16, 1.8));
        b.append(&gtk::Label::builder().label(&label).xalign(0.0).ellipsize(pango::EllipsizeMode::End).build());
        let row = gtk::ListBoxRow::builder().child(&b).tooltip_text(pathbar::display_path(&file)).build();
        access::name(&row, &label);
        places.append(&row);
        place_files.push(file);
    }
    let left = gtk::ScrolledWindow::builder()
        .child(&places)
        .hscrollbar_policy(gtk::PolicyType::Never)
        .width_request(access::scaled(196))
        .build();
    left.add_css_class("dm-pick-side");
    access::name(&left, &tr!("side-name"));

    // Pfad, darunter die Unterordner
    let round = |icon: &str, tip: &str| {
        let b = gtk::Button::builder().child(&icons::widget(icon, 16, 1.8)).tooltip_text(tip).build();
        b.add_css_class("flat");
        access::name(&b, tip);
        b
    };
    let up = round(draw::UP, &tr!("pick-up"));
    let new = round(draw::NEW_FOLDER, &tr!("pick-new"));
    let bar = PathBar::new();
    bar.set_compact();
    let top = gtk::Box::new(gtk::Orientation::Horizontal, 6);
    top.add_css_class("dm-pick-top");
    for w in [up.upcast_ref::<gtk::Widget>(), bar.root.upcast_ref(), new.upcast_ref()] {
        top.append(w);
    }
    let store = gio::ListStore::new::<glib::BoxedAnyObject>();
    let selection = gtk::SingleSelection::builder().model(&store).autoselect(false).can_unselect(true).build();
    let list = gtk::ListView::new(Some(selection.clone()), Some(factory()));
    list.add_css_class("dm-pick-list");
    access::name(&list, &tr!("pick-list"));
    let empty = gtk::Label::builder().wrap(true).justify(gtk::Justification::Center).visible(false).build();
    empty.add_css_class("dim-label");
    empty.set_can_target(false);
    let scroller = gtk::ScrolledWindow::builder().child(&list).hscrollbar_policy(gtk::PolicyType::Never).vexpand(true).build();
    access::name(&scroller, &tr!("pick-list"));
    let area = gtk::Overlay::builder().child(&scroller).build();
    area.add_overlay(&empty);
    let right = gtk::Box::new(gtk::Orientation::Vertical, 0);
    right.set_hexpand(true);
    right.append(&top);
    right.append(&area);

    // Unten: was der Knopf gleich nimmt
    let target = gtk::Label::builder().xalign(0.0).hexpand(true).ellipsize(pango::EllipsizeMode::Start).build();
    let note = gtk::Label::builder().xalign(1.0).visible(false).build();
    note.add_css_class("error");
    // Knöpfe unten rechts wie im Auswahldialog für andere Programme (10.1)
    let line = gtk::Box::new(gtk::Orientation::Horizontal, 8);
    for w in [target.upcast_ref::<gtk::Widget>(), note.upcast_ref(), cancel.upcast_ref(), accept.upcast_ref()] {
        line.append(w);
    }
    let foot = gtk::Box::new(gtk::Orientation::Vertical, 0);
    foot.add_css_class("dm-choose-foot");
    foot.append(&line);

    let body = gtk::Box::new(gtk::Orientation::Horizontal, 0);
    body.append(&left);
    body.append(&right);
    let view = adw::ToolbarView::new();
    view.add_top_bar(&header);
    view.set_content(Some(&body));
    view.add_bottom_bar(&foot);
    d.set_child(Some(&view));

    let p = Rc::new(Picker {
        dialog: d.clone(),
        bar,
        up,
        new,
        accept,
        places,
        place_files,
        store,
        selection,
        list,
        scroller,
        empty,
        target,
        note,
        here: RefCell::new(start.clone()),
        write: o.write,
        hidden: Cell::new(crate::settings::get().hidden),
        generation: Cell::new(0),
        target_generation: Cell::new(0),
        typed: RefCell::new((String::new(), 0)),
        done: RefCell::new(Some(Box::new(done))),
    });
    p.connect(&cancel);
    OPEN.with(|o| *o.borrow_mut() = Rc::downgrade(&p));
    // Der Dialog hält seinen Zustand, bis er geschlossen ist
    let keep = RefCell::new(Some(p.clone()));
    d.connect_closed(move |_| {
        keep.take();
    });
    d.present(Some(parent));
    p.go(start.clone());
}

/// Tasten, solange der Dialog in diesem Fenster offen ist; `true`: erledigt, das Fenster selbst bekommt sie nicht.
pub fn key(window: &gtk::Window, key: gdk::Key, mods: gdk::ModifierType) -> bool {
    let Some(p) = OPEN.with(|o| o.borrow().upgrade()) else { return false };
    p.dialog.root().is_some_and(|r| r == *window.upcast_ref::<gtk::Root>()) && p.key(key, mods)
}

fn factory() -> gtk::SignalListItemFactory {
    let f = gtk::SignalListItemFactory::new();
    f.connect_setup(|_, item| {
        let Some(item) = item.downcast_ref::<gtk::ListItem>() else { return };
        let b = gtk::Box::new(gtk::Orientation::Horizontal, 10);
        let icon = gtk::Image::new();
        icon.set_pixel_size(18);
        b.append(&icon);
        b.append(&gtk::Label::builder().xalign(0.0).ellipsize(pango::EllipsizeMode::Middle).build());
        item.set_child(Some(&b));
    });
    f.connect_bind(|_, item| {
        let Some(item) = item.downcast_ref::<gtk::ListItem>() else { return };
        let Some(o) = item.item().and_downcast::<glib::BoxedAnyObject>() else { return };
        let node = o.borrow::<DirNode>();
        let Some(b) = item.child() else { return };
        if let Some(i) = b.first_child().and_downcast::<gtk::Image>() {
            i.set_paintable(icons::file(dm_core::Category::Folder, adw::StyleManager::default().is_dark()).as_ref());
        }
        if let Some(l) = b.last_child().and_downcast::<gtk::Label>() {
            l.set_text(&node.display);
        }
        item.set_accessible_label(&node.display);
    });
    f
}

impl Picker {
    fn connect(self: &Rc<Self>, cancel: &gtk::Button) {
        let w = Rc::downgrade(self);
        let with = move |f: fn(&Rc<Self>)| {
            let w = w.clone();
            move || {
                if let Some(p) = w.upgrade() {
                    f(&p);
                }
            }
        };
        let f = with(|p| {
            p.dialog.close();
        });
        cancel.connect_clicked(move |_| f());
        let f = with(Self::finish);
        self.accept.connect_clicked(move |_| f());
        let f = with(Self::go_up);
        self.up.connect_clicked(move |_| f());
        let f = with(Self::new_folder);
        self.new.connect_clicked(move |_| f());
        let f = with(Self::show_target);
        self.selection.connect_selected_notify(move |_| f());

        let w = Rc::downgrade(self);
        self.list.connect_activate(move |_, pos| {
            if let Some(p) = w.upgrade()
                && let Some(f) = p.folder(pos)
            {
                p.go(f);
            }
        });
        let w = Rc::downgrade(self);
        self.places.connect_row_activated(move |_, row| {
            if let Some(p) = w.upgrade()
                && let Some(f) = usize::try_from(row.index()).ok().and_then(|i| p.place_files.get(i))
            {
                // Der Fokus bleibt bei den Orten
                p.load(f.clone(), None, false);
            }
        });
        let w = Rc::downgrade(self);
        self.bar.connect_navigate(move |f| {
            if let Some(p) = w.upgrade() {
                p.go(f);
            }
        });
        let f = with(|p| p.focus_list());
        self.bar.connect_cancel(f);
        // Klick ins Leere hebt die Markierung auf: dann gilt wieder der geöffnete Ordner
        let click = gtk::GestureClick::new();
        let w = Rc::downgrade(self);
        click.connect_released(move |g, _, x, y| {
            let (Some(p), Some(list)) = (w.upgrade(), g.widget()) else { return };
            if list.pick(x, y, gtk::PickFlags::DEFAULT).is_none_or(|hit| hit == list) {
                p.selection.set_selected(gtk::INVALID_LIST_POSITION);
            }
        });
        self.list.add_controller(click);
    }

    /// Ordner öffnen, Fokus in die Liste.
    fn go(self: &Rc<Self>, file: gio::File) {
        self.load(file, None, true);
    }

    fn focus_list(&self) {
        if self.store.n_items() > 0 { self.list.grab_focus() } else { self.scroller.grab_focus() };
    }

    fn in_list(&self) -> bool {
        let focus = self.dialog.root().and_then(|r| r.focus());
        focus.is_some_and(|f| f == *self.scroller.upcast_ref::<gtk::Widget>() || f.is_ancestor(&self.scroller))
    }

    /// Unterordner im Hintergrund lesen; `select`: diesen danach markieren.
    fn load(self: &Rc<Self>, file: gio::File, select: Option<String>, focus: bool) {
        let g = self.generation.get() + 1;
        self.generation.set(g);
        *self.here.borrow_mut() = file.clone();
        self.typed.borrow_mut().0.clear();
        self.bar.set_location(&file);
        self.up.set_sensitive(file.parent().is_some());
        let place = self.place_files.iter().position(|f| f.equal(&file));
        self.places.select_row(place.and_then(|i| self.places.row_at_index(i as i32)).as_ref());
        if focus {
            self.scroller.grab_focus();
        }
        self.store.remove_all();
        self.empty.set_visible(false);
        self.show_target();
        let source = match file.path().filter(|_| file.is_native()) {
            Some(p) => Source::Local(p),
            None => Source::Uri(file.uri().to_string()),
        };
        let (tx, rx) = async_channel::bounded(1);
        dm_core::tree::spawn_list_dirs(source, self.hidden.get(), tx);
        let w = Rc::downgrade(self);
        glib::spawn_future_local(async move {
            let result = rx.recv().await;
            let Some(p) = w.upgrade().filter(|p| p.generation.get() == g) else { return };
            match result {
                Ok(Ok(dirs)) => {
                    let found = select.and_then(|n| dirs.iter().position(|d| d.display == n));
                    let items: Vec<_> = dirs.into_iter().map(glib::BoxedAnyObject::new).collect();
                    p.store.extend_from_slice(&items);
                    match found {
                        Some(i) => p.select(i as u32),
                        None if p.in_list() => p.focus_list(),
                        None => {}
                    }
                    p.say(&if items.is_empty() { tr!("pick-empty") } else { String::new() });
                }
                Ok(Err(e)) => {
                    p.say(&format!("{}\n{e}", tr!("pick-unreadable")));
                    p.accept.set_sensitive(false);
                    p.new.set_sensitive(false);
                }
                Err(_) => {}
            }
        });
    }

    fn say(&self, text: &str) {
        self.empty.set_text(text);
        self.empty.set_visible(!text.is_empty());
    }

    fn folder(&self, pos: u32) -> Option<gio::File> {
        let o = self.store.item(pos).and_downcast::<glib::BoxedAnyObject>()?;
        let node = o.borrow::<DirNode>();
        Some(self.here.borrow().child(&node.name))
    }

    /// Markierter Ordner, sonst der geöffnete.
    fn chosen(&self) -> gio::File {
        self.folder(self.selection.selected()).unwrap_or_else(|| self.here.borrow().clone())
    }

    /// Fußzeile und Knopf auf das Ziel einstellen; das Schreibrecht klärt sich im Hintergrund.
    fn show_target(self: &Rc<Self>) {
        let f = self.chosen();
        let path = pathbar::display_path(&f);
        self.target.set_text(&tr!("pick-target", path = path.as_str()));
        self.target.set_tooltip_text(Some(&path));
        let g = self.target_generation.get() + 1;
        self.target_generation.set(g);
        self.refuse("");
        self.new.set_sensitive(true);
        // Bis die Antwort da ist, nichts annehmen
        self.accept.set_sensitive(false);
        if self.write && !f.is_native() {
            self.new.set_sensitive(false);
            return self.refuse(&tr!("pick-local-only"));
        }
        let here = self.here.borrow().clone();
        let w = Rc::downgrade(self);
        glib::spawn_future_local(async move {
            let ask = |f: gio::File| async move {
                f.query_info_future("standard::type,access::can-write", gio::FileQueryInfoFlags::NONE, glib::Priority::DEFAULT).await
            };
            let writable = |i: &gio::FileInfo| !i.has_attribute("access::can-write") || i.boolean("access::can-write");
            let info = ask(f).await;
            let in_here = ask(here).await;
            let Some(p) = w.upgrade().filter(|p| p.target_generation.get() == g) else { return };
            p.new.set_sensitive(in_here.as_ref().is_ok_and(writable));
            match info {
                Ok(i) if i.file_type() != gio::FileType::Directory => p.refuse(&tr!("pick-no-folder")),
                Ok(i) if p.write && !writable(&i) => p.refuse(&tr!("pick-read-only")),
                Ok(_) => p.accept.set_sensitive(true),
                Err(_) => p.refuse(&tr!("pick-unreachable")),
            }
        });
    }

    fn refuse(&self, why: &str) {
        self.note.set_text(why);
        self.note.set_visible(!why.is_empty());
    }

    fn finish(self: &Rc<Self>) {
        if !self.accept.is_sensitive() {
            return;
        }
        let f = self.chosen();
        let done = self.done.take();
        self.dialog.close();
        if let Some(done) = done {
            done(f);
        }
    }

    fn go_up(self: &Rc<Self>) {
        let here = self.here.borrow().clone();
        if let Some(parent) = here.parent() {
            self.go(parent);
        }
    }

    fn new_folder(self: &Rc<Self>) {
        if !self.new.is_sensitive() {
            return;
        }
        let names: Rc<Vec<String>> = Rc::new(
            (0..self.store.n_items())
                .filter_map(|i| self.store.item(i).and_downcast::<glib::BoxedAnyObject>())
                .map(|o| o.borrow::<DirNode>().display.clone())
                .collect(),
        );
        let n = names.clone();
        let initial = ops::unique_with(&tr!("name-folder"), move |x| n.iter().any(|y| y == x));
        let w = Rc::downgrade(self);
        crate::fileops::name_popover(
            self.new.upcast_ref(),
            &tr!("create-folder"),
            &initial,
            false,
            &tr!("create-do"),
            move |name| names.iter().any(|x| x == name).then(|| tr!("name-taken", name = name)),
            move |name| {
                let Some(p) = w.upgrade() else { return };
                let here = p.here.borrow().clone();
                let w = w.clone();
                crate::fileops::run(Job::CreateFolder { parent: here.uri().to_string(), name: name.clone() }, move |r| {
                    let Some(p) = w.upgrade().filter(|p| p.here.borrow().equal(&here)) else { return };
                    match r.errors.first() {
                        Some(e) => p.refuse(e),
                        None => p.load(here, Some(name), true),
                    }
                });
            },
        );
    }

    fn select(&self, pos: u32) {
        self.list.scroll_to(pos, gtk::ListScrollFlags::SELECT | gtk::ListScrollFlags::FOCUS, None);
    }

    fn key(self: &Rc<Self>, key: gdk::Key, mods: gdk::ModifierType) -> bool {
        use gdk::{Key, ModifierType as M};
        let mods = mods & (M::SHIFT_MASK | M::CONTROL_MASK | M::ALT_MASK | M::SUPER_MASK);
        let (ctrl, alt) = (mods.contains(M::CONTROL_MASK), mods.contains(M::ALT_MASK));
        let focus = self.dialog.root().and_then(|r| r.focus());
        // Textfelder (Pfad, Name des neuen Ordners) und das Fähnchen darum bekommen ihre Tasten selbst
        if focus.as_ref().is_some_and(|f| f.is::<gtk::Text>() || f.ancestor(gtk::Popover::static_type()).is_some()) {
            return false;
        }
        let in_list = self.in_list();
        match key.to_lower() {
            Key::Return | Key::KP_Enter if ctrl => self.finish(),
            Key::Up | Key::KP_Up if alt => self.go_up(),
            Key::BackSpace if mods.is_empty() => self.go_up(),
            Key::n if ctrl && mods.contains(M::SHIFT_MASK) => self.new_folder(),
            Key::l if ctrl => self.bar.edit(),
            Key::h if ctrl => {
                self.hidden.set(!self.hidden.get());
                let here = self.here.borrow().clone();
                self.go(here);
            }
            Key::F5 => {
                let here = self.here.borrow().clone();
                self.go(here);
            }
            // Ohne Markierung fängt ↓ beim ersten Ordner an (GTK nähme den zweiten)
            Key::Down | Key::KP_Down
                if in_list && mods.is_empty() && self.selection.selected() == gtk::INVALID_LIST_POSITION && self.store.n_items() > 0 =>
            {
                self.select(0)
            }
            // Beenden bleibt beim Fenster, alles andere mit Strg, Alt oder F-Taste gilt hier nicht
            Key::q if ctrl => return false,
            _ if ctrl || alt => {}
            k if (Key::F1..=Key::F12).contains(&k) => {}
            _ => {
                let Some(c) = key.to_unicode().filter(|c| !c.is_control()) else { return false };
                // Leertaste drückt Knöpfe und wählt Orte; in der Liste gehört sie zum getippten Namen
                if !in_list || (c == ' ' && self.typed.borrow().0.is_empty()) {
                    return false;
                }
                self.type_ahead(c);
            }
        }
        true
    }

    /// Tippen springt zum nächsten Ordner, dessen Name so beginnt.
    fn type_ahead(&self, c: char) {
        let now = glib::monotonic_time();
        let mut typed = self.typed.borrow_mut();
        if now - typed.1 > 1_500_000 {
            typed.0.clear();
        }
        typed.1 = now;
        typed.0.extend(c.to_lowercase());
        let hit = (0..self.store.n_items()).find(|&i| {
            self.store
                .item(i)
                .and_downcast::<glib::BoxedAnyObject>()
                .is_some_and(|o| o.borrow::<DirNode>().display.to_lowercase().starts_with(&typed.0))
        });
        drop(typed);
        if let Some(i) = hit {
            self.select(i);
        }
    }
}
