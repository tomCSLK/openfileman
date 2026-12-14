//! Schnellansicht als eigenes Fenster (10.3): für die Leertaste auf dem Schreibtisch. Dort gibt es kein Hauptfenster, über das
//! sie sich legen könnte. Geblättert wird in der Reihenfolge der Namen, die Anordnung auf dem Schreibtisch kennt openfileman
//! nicht.

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use adw::prelude::*;
use dm_core::listing::{self, Cancel};
use dm_core::sort::{self, SortColumn};
use dm_core::Entry;
use dm_i18n::tr;
use gtk::{gdk, gio, glib};

use crate::quicklook::{Event, QuickLook, Subject};

pub const WIDTH: i32 = 1040;
const HEIGHT: i32 = 720;

thread_local! {
    static OPEN: RefCell<Option<Rc<Shown>>> = const { RefCell::new(None) };
    /// Zählt die Aufrufe; ein langsam gelesener Ordner überholt keinen neueren
    static CALL: Cell<u64> = const { Cell::new(0) };
}

struct Shown {
    window: adw::Window,
    quick: Rc<QuickLook>,
    dir: RefCell<gio::File>,
    entries: RefCell<Vec<Entry>>,
    at: Cell<usize>,
}

/// Datei zeigen. `toggle`: ist genau sie schon zu sehen, stattdessen schließen.
pub fn show(app: &adw::Application, file: gio::File, toggle: bool) {
    let open = OPEN.with(|o| o.borrow().clone());
    if let Some(s) = &open
        && toggle
        && s.file().is_some_and(|f| f.equal(&file))
    {
        return s.close();
    }
    let Some(dir) = file.parent() else { return };
    let call = CALL.with(|c| {
        c.set(c.get() + 1);
        c.get()
    });
    let app = app.clone();
    glib::spawn_future_local(async move {
        // Beim Start durch D-Bus gibt es noch kein Fenster
        let _hold = app.hold();
        let (source, name) = (crate::pane::source_of(&dir), file.basename());
        let read = gio::spawn_blocking(move || {
            let mut all = listing::read(source, &Cancel::default()).unwrap_or_default();
            all.retain(|e| !e.hidden || Some(e.name.as_os_str()) == name.as_ref().map(|n| n.as_os_str()));
            all.sort_by(|a, b| sort::dirs_first(a, b).then_with(|| sort::compare(a, b, SortColumn::Name)));
            let at = all.iter().position(|e| Some(e.name.as_os_str()) == name.as_ref().map(|n| n.as_os_str()));
            (all, at)
        });
        // Inzwischen gelöscht: dann nichts
        let Ok((entries, Some(at))) = read.await else { return };
        if CALL.with(Cell::get) != call {
            return;
        }
        let s = OPEN.with(|o| o.borrow().clone()).unwrap_or_else(|| Shown::new(&app, &dir));
        s.dir.replace(dir);
        s.entries.replace(entries);
        s.at.set(at);
        s.window.present();
        s.show();
    });
}

impl Shown {
    fn new(app: &adw::Application, dir: &gio::File) -> Rc<Self> {
        let quick = QuickLook::new();
        quick.set_alone();
        let window = adw::Window::builder()
            .application(app)
            .title(tr!("action-quick-look"))
            .default_width(WIDTH)
            .default_height(HEIGHT)
            .width_request(520)
            .height_request(360)
            .content(&quick.root)
            .build();
        let this = Rc::new(Self { window, quick, dir: RefCell::new(dir.clone()), entries: RefCell::default(), at: Cell::new(0) });
        let w = Rc::downgrade(&this);
        this.quick.connect(move |e| {
            let Some(s) = w.upgrade() else { return };
            match e {
                Event::Step(by) => s.step(by),
                Event::Close => s.close(),
                Event::Open => s.open(),
            }
        });
        let keys = gtk::EventControllerKey::new();
        keys.set_propagation_phase(gtk::PropagationPhase::Capture);
        let w = Rc::downgrade(&this);
        keys.connect_key_pressed(move |_, key, _, mods| {
            let Some(s) = w.upgrade() else { return glib::Propagation::Proceed };
            if mods.contains(gdk::ModifierType::CONTROL_MASK) && matches!(key, gdk::Key::w | gdk::Key::W) {
                s.close();
            } else if s.window.visible_dialog().is_some() || !s.quick.key(key, mods) {
                return glib::Propagation::Proceed;
            }
            glib::Propagation::Stop
        });
        this.window.add_controller(keys);
        let w = Rc::downgrade(&this);
        this.window.connect_close_request(move |_| {
            if let Some(s) = w.upgrade() {
                s.close();
            }
            glib::Propagation::Stop
        });
        OPEN.with(|o| o.replace(Some(this.clone())));
        this
    }

    fn file(&self) -> Option<gio::File> {
        self.entries.borrow().get(self.at.get()).map(|e| self.dir.borrow().child(&e.name))
    }

    fn show(&self) {
        let (Some(file), n) = (self.file(), self.entries.borrow().len()) else { return };
        let entry = self.entries.borrow()[self.at.get()].clone();
        self.window.set_title(Some(&entry.display));
        let place = tr!("quick-of-folder", name = crate::window::folder_name(&self.dir.borrow()));
        self.quick.show(Subject { file, entry, position: (tr!("quick-position", at = self.at.get() + 1, n = n), place) });
    }

    fn step(&self, by: i32) {
        let last = self.entries.borrow().len().saturating_sub(1);
        self.at.set(self.at.get().saturating_add_signed(by as isize).min(last));
        self.show();
    }

    fn open(self: &Rc<Self>) {
        let Some(file) = self.file() else { return };
        let dir = self.entries.borrow()[self.at.get()].is_dir();
        if dir {
            if let Some(app) = self.window.application().and_downcast::<adw::Application>() {
                crate::window::show_places(&app, vec![(file, Vec::new(), false)], "");
            }
            return self.close();
        }
        // Erst öffnen, dann schließen: das neue Fenster darf nur von einem sichtbaren aus nach vorn. Geht es nicht, steht der
        // Grund in diesem Fenster
        let failed = Rc::new(Cell::new(false));
        let (f, s) = (failed.clone(), self.clone());
        let say: Rc<dyn Fn(&str)> = Rc::new(move |t| {
            f.set(true);
            s.quick.say(t);
        });
        crate::launch::open_file(file, Some(self.window.clone().upcast()), say);
        let s = Rc::downgrade(self);
        glib::timeout_add_local_once(std::time::Duration::from_millis(350), move || {
            if let Some(s) = s.upgrade().filter(|s| !failed.get() && s.window.visible_dialog().is_none()) {
                s.close();
            }
        });
    }

    fn close(&self) {
        OPEN.with(|o| o.take());
        self.quick.close();
        self.window.destroy();
        crate::service::release_memory();
    }
}
