//! Ein Ansichtsbereich: die Liste eines Ordners mit Verlauf, Filter und Sortierung. Kopfleiste, Befehlsleiste
//! und Statuszeile gehören dem Fenster und lesen den Zustand über [`Pane::status`]; Änderungen meldet der
//! Bereich über [`Pane::connect_changed`]. Später gibt es mehrere Bereiche (Tabs, geteilte Ansicht).
//!
//! Grundsatz: Die Oberfläche wartet nie auf das Dateisystem. Gelesen wird im Hintergrund
//! ([`dm_core::listing`]), eingefügt in wenigen vorsortierten Stapeln, nachsortiert schrittweise.

use std::cell::{Cell, RefCell};
use std::ffi::OsString;
use std::rc::{Rc, Weak};
use std::time::Duration;

use adw::prelude::*;
use dm_core::{Category, Cancel, Event, KindFilter, SortColumn, Source, sort};
use gtk::{gio, glib};

use crate::format;
use crate::icons;
use crate::item::{Item, entry_of};

/// Was Kopf- und Statuszeile anzeigen.
#[derive(Clone, Debug, Default)]
pub struct Status {
    pub shown: u32,
    pub total: u32,
    pub selected: u32,
    pub selected_bytes: u64,
    pub loading: bool,
    pub elapsed: Option<Duration>,
    pub error: Option<String>,
    pub free: Option<u64>,
}

pub struct Pane {
    /// Wurzel-Widget, wird in Fenster, Tab oder geteilte Ansicht gesetzt
    pub root: gtk::ScrolledWindow,
    view: gtk::ColumnView,
    store: gio::ListStore,
    filter: gtk::CustomFilter,
    sorted: gtk::SortListModel,
    selection: gtk::MultiSelection,
    columns: RefCell<Vec<(gtk::ColumnViewColumn, SortColumn)>>,
    state: RefCell<State>,
    show_hidden: Cell<bool>,
    kind: Cell<KindFilter>,
    /// Meldungen gehen an das Fenster (Toast)
    notify: Box<dyn Fn(&str)>,
    listeners: RefCell<Vec<Rc<dyn Fn()>>>,
    change_pending: Cell<bool>,
}

struct State {
    location: gio::File,
    back: Vec<gio::File>,
    forward: Vec<gio::File>,
    cancel: Option<Cancel>,
    generation: u64,
    needle: String,
    /// Nach dem Laden diesen Eintrag markieren (beim Hochgehen: der Ordner, aus dem man kam)
    focus_name: Option<OsString>,
    /// Nach dem Laden den Fokus auf den ersten Eintrag setzen (wenn nichts anderes gemerkt ist)
    focus_first: Option<()>,
    loading: bool,
    elapsed: Option<Duration>,
    error: Option<String>,
    free: Option<u64>,
}

impl Pane {
    pub fn new(start: gio::File, notify: impl Fn(&str) + 'static) -> Rc<Self> {
        let store = gio::ListStore::new::<Item>();
        let filter = gtk::CustomFilter::new(|_| true);
        let filtered = gtk::FilterListModel::new(Some(store.clone()), Some(filter.clone()));

        let sorter = gtk::MultiSorter::new();
        sorter.append(gtk::CustomSorter::new(|a, b| sort::dirs_first(entry_of(a), entry_of(b)).into()));
        let sorted = gtk::SortListModel::new(Some(filtered), Some(sorter.clone()));
        // Nachsortieren in kleinen Schritten zwischen den Bildern, statt die Oberfläche anzuhalten
        sorted.set_incremental(true);
        let selection = gtk::MultiSelection::new(Some(sorted.clone()));

        let view = gtk::ColumnView::new(Some(selection.clone()));
        view.set_show_column_separators(false);
        view.set_reorderable(false);
        view.set_enable_rubberband(true);
        view.add_css_class("dm-list");

        let root = gtk::ScrolledWindow::builder().child(&view).vexpand(true).hexpand(true).build();

        let pane = Rc::new(Self {
            root,
            view,
            store,
            filter,
            sorted,
            selection,
            columns: RefCell::new(Vec::new()),
            state: RefCell::new(State {
                location: start.clone(),
                back: Vec::new(),
                forward: Vec::new(),
                cancel: None,
                generation: 0,
                needle: String::new(),
                focus_name: None,
                focus_first: None,
                loading: false,
                elapsed: None,
                error: None,
                free: None,
            }),
            show_hidden: Cell::new(false),
            kind: Cell::new(KindFilter::All),
            notify: Box::new(notify),
            listeners: RefCell::new(Vec::new()),
            change_pending: Cell::new(false),
        });

        pane.add_columns();
        if let Some(s) = pane.view.sorter() {
            sorter.append(s);
        }
        pane.set_sort(SortColumn::Name, false);
        pane.connect_signals();
        pane.load(start);
        pane
    }

    // ─── Aufbau ───────────────────────────────────────────────────────────────

    fn add_columns(self: &Rc<Self>) {
        let factory = gtk::SignalListItemFactory::new();
        factory.connect_setup(|_, obj| {
            let li = obj.downcast_ref::<gtk::ListItem>().expect("ListItem");
            let row = gtk::Box::new(gtk::Orientation::Horizontal, 10);
            let image = gtk::Image::new();
            image.set_pixel_size(18);
            row.append(&image);
            row.append(&gtk::Label::builder().xalign(0.0).ellipsize(gtk::pango::EllipsizeMode::Middle).build());
            li.set_child(Some(&row));
        });
        factory.connect_bind(|_, obj| {
            let li = obj.downcast_ref::<gtk::ListItem>().expect("ListItem");
            let item = li.item().and_downcast::<Item>().expect("Item");
            let e = item.entry();
            let row = li.child().and_downcast::<gtk::Box>().expect("Box");
            let image = row.first_child().and_downcast::<gtk::Image>().expect("Image");
            let dark = adw::StyleManager::default().is_dark();
            match icons::file(Category::of(e), dark) {
                Some(t) => image.set_paintable(Some(&t)),
                None => image.set_from_gicon(&gio::content_type_get_symbolic_icon(&e.content_type)),
            }
            let label = row.last_child().and_downcast::<gtk::Label>().expect("Label");
            label.set_text(&e.display);
            // Versteckte Einträge (wenn eingeblendet) etwas zurückhaltender
            if e.hidden {
                row.add_css_class("dim-label");
            } else {
                row.remove_css_class("dim-label");
            }
            let tip = if e.symlink { Some(format!("{} (Verknüpfung)", e.display)) } else { None };
            row.set_tooltip_text(tip.as_deref());
        });
        let col = gtk::ColumnViewColumn::new(Some("Name"), Some(factory));
        col.set_expand(true);
        col.set_resizable(true);
        col.set_sorter(Some(&column_sorter(SortColumn::Name)));
        self.view.append_column(&col);
        self.columns.borrow_mut().push((col, SortColumn::Name));

        // Reihenfolge und Breiten wie im Entwurf
        self.text_column("Geändert", 150, 0.0, SortColumn::Modified, |e| format::modified(e.mtime));
        self.text_column("Größe", 100, 1.0, SortColumn::Size, format::size);
        self.text_column("Typ", 180, 0.0, SortColumn::Type, format::kind);
    }

    fn text_column(&self, title: &str, width: i32, xalign: f32, column: SortColumn, text: fn(&dm_core::Entry) -> String) {
        let factory = gtk::SignalListItemFactory::new();
        factory.connect_setup(move |_, obj| {
            let li = obj.downcast_ref::<gtk::ListItem>().expect("ListItem");
            let label = gtk::Label::builder().xalign(xalign).ellipsize(gtk::pango::EllipsizeMode::End).build();
            label.add_css_class("dm-dim");
            if xalign > 0.5 {
                label.add_css_class("numeric");
                label.set_margin_end(8);
            }
            li.set_child(Some(&label));
        });
        factory.connect_bind(move |_, obj| {
            let li = obj.downcast_ref::<gtk::ListItem>().expect("ListItem");
            let item = li.item().and_downcast::<Item>().expect("Item");
            li.child().and_downcast::<gtk::Label>().expect("Label").set_text(&text(item.entry()));
        });
        let col = gtk::ColumnViewColumn::new(Some(title), Some(factory));
        col.set_fixed_width(width);
        col.set_resizable(true);
        col.set_sorter(Some(&column_sorter(column)));
        self.view.append_column(&col);
        self.columns.borrow_mut().push((col, column));
    }

    fn connect_signals(self: &Rc<Self>) {
        let weak = Rc::downgrade(self);
        self.filter.set_filter_func(move |obj| {
            let Some(pane) = weak.upgrade() else { return true };
            let e = entry_of(obj);
            if e.hidden && !pane.show_hidden.get() {
                return false;
            }
            if !pane.kind.get().matches(e) {
                return false;
            }
            let st = pane.state.borrow();
            st.needle.is_empty() || e.key.contains(st.needle.as_str())
        });

        let w = Rc::downgrade(self);
        self.view.connect_activate(move |_, pos| with(&w, |p| p.activate(pos)));

        // Rücktaste = hoch, nur wenn die Liste den Fokus hat (in Textfeldern löscht sie)
        let shortcuts = gtk::ShortcutController::new();
        let w = Rc::downgrade(self);
        shortcuts.add_shortcut(gtk::Shortcut::new(
            gtk::ShortcutTrigger::parse_string("BackSpace"),
            Some(gtk::CallbackAction::new(move |_, _| {
                with(&w, |p| p.go_up());
                glib::Propagation::Stop
            })),
        ));
        self.view.add_controller(shortcuts);

        let w = Rc::downgrade(self);
        self.sorted.connect_items_changed(move |_, _, _, _| with(&w, |p| p.emit_changed()));
        let w = Rc::downgrade(self);
        self.selection.connect_selection_changed(move |_, _, _| with(&w, |p| p.emit_changed()));
        if let Some(s) = self.view.sorter() {
            let w = Rc::downgrade(self);
            s.connect_changed(move |_, _| with(&w, |p| p.emit_changed()));
        }
        // Sobald fertig sortiert: gemerkten Eintrag markieren
        let w = Rc::downgrade(self);
        self.sorted.connect_pending_notify(move |m| {
            if m.pending() == 0 {
                with(&w, |p| p.apply_focus());
            }
        });
        // Farbschema gewechselt: Symbole neu zeichnen
        let w = Rc::downgrade(self);
        adw::StyleManager::default().connect_dark_notify(move |_| {
            with(&w, |p| {
                let n = p.selection.n_items();
                p.selection.items_changed(0, n, n);
            })
        });
    }

    pub fn connect_changed(&self, f: impl Fn() + 'static) {
        self.listeners.borrow_mut().push(Rc::new(f));
    }

    /// Meldet Änderungen gebündelt, sobald GTK wieder frei ist: nie mitten in einer Modell-Änderung (dann
    /// sind Auswahl und Ansicht noch nicht nachgezogen) und höchstens einmal je Durchlauf.
    fn emit_changed(self: &Rc<Self>) {
        if self.change_pending.replace(true) {
            return;
        }
        let w = Rc::downgrade(self);
        glib::idle_add_local_once(move || {
            let Some(p) = w.upgrade() else { return };
            p.change_pending.set(false);
            let listeners: Vec<_> = p.listeners.borrow().clone();
            for l in listeners {
                l();
            }
        });
    }

    // ─── Laden und Navigieren ─────────────────────────────────────────────────

    pub fn location(&self) -> gio::File {
        self.state.borrow().location.clone()
    }

    pub fn can_go_back(&self) -> bool {
        !self.state.borrow().back.is_empty()
    }

    pub fn can_go_forward(&self) -> bool {
        !self.state.borrow().forward.is_empty()
    }

    pub fn navigate(self: &Rc<Self>, target: gio::File) {
        {
            let mut st = self.state.borrow_mut();
            if st.location.equal(&target) {
                drop(st);
                self.reload();
                return;
            }
            let old = std::mem::replace(&mut st.location, target.clone());
            st.back.push(old);
            st.forward.clear();
        }
        self.load(target);
    }

    pub fn go_back(self: &Rc<Self>) {
        let target = {
            let mut st = self.state.borrow_mut();
            let Some(t) = st.back.pop() else { return };
            let cur = std::mem::replace(&mut st.location, t.clone());
            st.forward.push(cur);
            t
        };
        self.load(target);
    }

    pub fn go_forward(self: &Rc<Self>) {
        let target = {
            let mut st = self.state.borrow_mut();
            let Some(t) = st.forward.pop() else { return };
            let cur = std::mem::replace(&mut st.location, t.clone());
            st.back.push(cur);
            t
        };
        self.load(target);
    }

    pub fn go_up(self: &Rc<Self>) {
        let cur = self.location();
        if let Some(parent) = cur.parent() {
            let name = cur.basename().map(|p| p.into_os_string());
            self.navigate(parent);
            self.state.borrow_mut().focus_name = name;
        }
    }

    pub fn go_home(self: &Rc<Self>) {
        self.navigate(gio::File::for_path(glib::home_dir()));
    }

    pub fn reload(self: &Rc<Self>) {
        // Markierung behalten: den ersten markierten Eintrag nach dem Laden wieder markieren
        let keep = self.first_selected_name();
        let loc = self.location();
        self.load(loc);
        self.state.borrow_mut().focus_name = keep;
    }

    /// Nach dem Laden diesen Eintrag markieren.
    pub fn mark_after_load(&self, name: OsString) {
        self.state.borrow_mut().focus_name = Some(name);
    }

    fn load(self: &Rc<Self>, location: gio::File) {
        let (generation, cancel) = {
            let mut st = self.state.borrow_mut();
            if let Some(c) = st.cancel.take() {
                c.cancel();
            }
            st.generation += 1;
            st.location = location.clone();
            st.focus_name = None;
            st.focus_first = Some(());
            st.loading = true;
            st.elapsed = None;
            st.error = None;
            st.free = None;
            st.needle.clear();
            let cancel = Cancel::default();
            st.cancel = Some(cancel.clone());
            (st.generation, cancel)
        };
        self.store.remove_all();
        self.filter.changed(gtk::FilterChange::LessStrict);
        self.emit_changed();

        let source = match location.path() {
            Some(p) if location.has_uri_scheme("file") => Source::Local(p),
            _ => Source::Uri(location.uri().to_string()),
        };
        let (tx, rx) = async_channel::unbounded();
        dm_core::listing::spawn(source, tx, cancel);

        let weak = Rc::downgrade(self);
        let loc = location.clone();
        glib::spawn_future_local(async move {
            while let Ok(event) = rx.recv().await {
                let Some(pane) = weak.upgrade() else { return };
                if pane.state.borrow().generation != generation {
                    return;
                }
                match event {
                    Event::Batch(entries) => {
                        let items: Vec<Item> = entries.into_iter().map(Item::new).collect();
                        pane.store.extend_from_slice(&items);

                    }
                    Event::Done { total, elapsed } => {
                        {
                            let mut st = pane.state.borrow_mut();
                            st.loading = false;
                            st.elapsed = Some(elapsed);
                        }
                        if std::env::var_os("DM_ZEIT").is_some() {
                            eprintln!("{}: {total} Einträge, gelesen in {} ms", loc.parse_name(), elapsed.as_millis());
                        }
                        pane.apply_focus();
                        pane.emit_changed();
                    }
                    Event::Failed(msg) => {
                        let text = format!("Kann {} nicht öffnen: {msg}", loc.parse_name());
                        {
                            let mut st = pane.state.borrow_mut();
                            st.loading = false;
                            st.error = Some(text.clone());
                        }
                        (pane.notify)(&text);
                        pane.emit_changed();
                    }
                }
            }
        });

        // Freier Speicher, ebenfalls ohne zu warten
        let weak = Rc::downgrade(self);
        glib::spawn_future_local(async move {
            let Ok(info) = location.query_filesystem_info_future("filesystem::free", glib::Priority::LOW).await else {
                return;
            };
            let Some(pane) = weak.upgrade() else { return };
            if pane.state.borrow().generation != generation || !info.has_attribute("filesystem::free") {
                return;
            }
            pane.state.borrow_mut().free = Some(info.attribute_uint64("filesystem::free"));
            pane.emit_changed();
        });
    }

    /// Markiert den gemerkten Eintrag bzw. setzt den Fokus auf den ersten, sobald geladen und fertig sortiert.
    /// Nicht früher: `scroll_to` während noch Stapel eingefügt und nachsortiert werden, lässt GTK 4.14 die
    /// oberen Zeilen nicht mehr zeichnen (bei 100 000 Einträgen blieb die Liste ganz leer).
    fn apply_focus(&self) {
        let ready = !self.state.borrow().loading && self.sorted.pending() == 0;
        if !ready {
            return;
        }
        let first = self.state.borrow_mut().focus_first.take();
        let Some(name) = self.state.borrow_mut().focus_name.take() else {
            if first.is_some() && self.sorted.n_items() > 0 {
                self.view.scroll_to(0, None, gtk::ListScrollFlags::FOCUS, None);
            }
            return;
        };
        let n = self.sorted.n_items();
        for pos in 0..n {
            if let Some(obj) = self.sorted.item(pos)
                && entry_of(&obj).name == name
            {
                self.view.scroll_to(pos, None, gtk::ListScrollFlags::FOCUS | gtk::ListScrollFlags::SELECT, None);
                return;
            }
        }
    }

    fn activate(self: &Rc<Self>, pos: u32) {
        let Some(item) = self.selection.item(pos).and_downcast::<Item>() else { return };
        // Virtuelle Orte (z. B. „Zuletzt verwendet“) zeigen auf das eigentliche Ziel
        let file = match &item.entry().target {
            Some(t) => gio::File::for_uri(t),
            None => self.location().child(&item.entry().name),
        };
        if item.entry().is_dir() {
            self.navigate(file);
        } else {
            let window = self.root.root().and_downcast::<gtk::Window>();
            let pane = Rc::downgrade(self);
            gtk::FileLauncher::new(Some(&file)).launch(window.as_ref(), None::<&gio::Cancellable>, move |r| {
                if let Err(e) = r
                    && !e.matches(gtk::DialogError::Dismissed)
                {
                    with(&pane, |p| (p.notify)(&format!("Öffnen fehlgeschlagen: {}", e.message())));
                }
            });
        }
    }

    // ─── Auswahl, Filter, Sortierung, Status ──────────────────────────────────

    fn first_selected_name(&self) -> Option<OsString> {
        let bits = self.selection.selection();
        if bits.size() == 0 {
            return None;
        }
        self.selection.item(bits.nth(0)).map(|o| entry_of(&o).name.clone())
    }

    pub fn set_filter_text(&self, text: &str) {
        let needle = text.to_lowercase();
        let change = {
            let mut st = self.state.borrow_mut();
            if st.needle == needle {
                return;
            }
            let change = if needle.contains(st.needle.as_str()) {
                gtk::FilterChange::MoreStrict
            } else if st.needle.contains(needle.as_str()) {
                gtk::FilterChange::LessStrict
            } else {
                gtk::FilterChange::Different
            };
            st.needle = needle;
            change
        };
        self.filter.changed(change);
    }

    pub fn show_hidden(&self) -> bool {
        self.show_hidden.get()
    }

    pub fn set_show_hidden(self: &Rc<Self>, on: bool) {
        if self.show_hidden.replace(on) != on {
            self.filter.changed(if on { gtk::FilterChange::LessStrict } else { gtk::FilterChange::MoreStrict });
            self.emit_changed();
        }
    }

    pub fn kind_filter(&self) -> KindFilter {
        self.kind.get()
    }

    pub fn set_kind_filter(self: &Rc<Self>, kind: KindFilter) {
        if self.kind.replace(kind) != kind {
            self.filter.changed(gtk::FilterChange::Different);
            self.emit_changed();
        }
    }

    /// Spalte und Richtung (absteigend?) der Sortierung.
    pub fn sort_state(&self) -> (SortColumn, bool) {
        let Some(s) = self.view.sorter().and_downcast::<gtk::ColumnViewSorter>() else {
            return (SortColumn::Name, false);
        };
        let col = s.primary_sort_column();
        let column = self
            .columns
            .borrow()
            .iter()
            .find(|(c, _)| Some(c) == col.as_ref())
            .map_or(SortColumn::Name, |(_, k)| *k);
        (column, s.primary_sort_order() == gtk::SortType::Descending)
    }

    pub fn set_sort(&self, column: SortColumn, descending: bool) {
        let col = self.columns.borrow().iter().find(|(_, k)| *k == column).map(|(c, _)| c.clone());
        let order = if descending { gtk::SortType::Descending } else { gtk::SortType::Ascending };
        self.view.sort_by_column(col.as_ref(), order);
    }

    pub fn focus_list(&self) {
        self.view.grab_focus();
    }

    pub fn list_widget(&self) -> gtk::Widget {
        self.view.clone().upcast()
    }

    pub fn status(&self) -> Status {
        let st = self.state.borrow();
        let bits = self.selection.selection();
        let selected = bits.size() as u32;
        let selected_bytes = (0..selected)
            .filter_map(|i| self.selection.item(bits.nth(i)))
            .map(|o| entry_of(&o).size)
            .sum();
        Status {
            shown: self.sorted.n_items(),
            total: self.store.n_items(),
            selected,
            selected_bytes,
            loading: st.loading,
            elapsed: st.elapsed,
            error: st.error.clone(),
            free: st.free,
        }
    }
}

fn column_sorter(column: SortColumn) -> gtk::CustomSorter {
    gtk::CustomSorter::new(move |a, b| sort::compare(entry_of(a), entry_of(b), column).into())
}

fn with(w: &Weak<Pane>, f: impl FnOnce(&Rc<Pane>)) {
    if let Some(p) = w.upgrade() {
        f(&p);
    }
}
