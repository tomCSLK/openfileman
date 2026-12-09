//! Ein Ansichtsbereich: Pfadleiste, Liste eines Ordners, Statuszeile. Später gibt es davon mehrere
//! (Tabs, geteilte Ansicht); jeder lädt unabhängig und hat seinen eigenen Verlauf.
//!
//! Grundsatz: Die Oberfläche wartet nie auf das Dateisystem. Gelesen wird im Hintergrund
//! ([`dm_core::listing`]), eingefügt in wenigen vorsortierten Stapeln, nachsortiert schrittweise.

use std::cell::{Cell, RefCell};
use std::ffi::OsString;
use std::rc::{Rc, Weak};

use adw::prelude::*;
use dm_core::{Cancel, Event, SortColumn, Source, sort};
use gtk::{gio, glib};

use crate::format;
use crate::item::{Item, entry_of};

pub struct Pane {
    /// Wurzel-Widget, wird in Fenster, Tab oder geteilte Ansicht gesetzt
    pub root: gtk::Box,
    path: gtk::Entry,
    search: gtk::SearchEntry,
    status: gtk::Label,
    timing: gtk::Label,
    back_btn: gtk::Button,
    forward_btn: gtk::Button,
    view: gtk::ColumnView,
    store: gio::ListStore,
    filter: gtk::CustomFilter,
    sorted: gtk::SortListModel,
    selection: gtk::MultiSelection,
    state: RefCell<State>,
    show_hidden: Cell<bool>,
    /// Meldungen gehen an das Fenster (Toast)
    notify: Box<dyn Fn(&str)>,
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
    loading: bool,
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
        view.add_css_class("data-table");

        let back_btn = icon_button("go-previous-symbolic", "Zurück (Alt+Links)");
        let forward_btn = icon_button("go-next-symbolic", "Vor (Alt+Rechts)");
        let up_btn = icon_button("go-up-symbolic", "Übergeordneter Ordner (Alt+Hoch, Rücktaste)");
        let path = gtk::Entry::builder().hexpand(true).tooltip_text("Pfad (Strg+L); auch smb://… oder sftp://…").build();
        let search = gtk::SearchEntry::builder().placeholder_text("Filtern").width_chars(16).build();
        search.set_key_capture_widget(Some(&view));

        let bar = gtk::Box::new(gtk::Orientation::Horizontal, 6);
        bar.set_margin_start(6);
        bar.set_margin_end(6);
        bar.set_margin_top(6);
        bar.set_margin_bottom(6);
        let nav = gtk::Box::new(gtk::Orientation::Horizontal, 0);
        nav.add_css_class("linked");
        nav.append(&back_btn);
        nav.append(&forward_btn);
        nav.append(&up_btn);
        bar.append(&nav);
        bar.append(&path);
        bar.append(&search);

        let scroller = gtk::ScrolledWindow::builder().child(&view).vexpand(true).build();

        let status = gtk::Label::builder().xalign(0.0).hexpand(true).build();
        let timing = gtk::Label::builder().xalign(1.0).build();
        timing.add_css_class("dim-label");
        let status_bar = gtk::Box::new(gtk::Orientation::Horizontal, 12);
        status_bar.set_margin_start(12);
        status_bar.set_margin_end(12);
        status_bar.set_margin_top(3);
        status_bar.set_margin_bottom(3);
        status_bar.append(&status);
        status_bar.append(&timing);
        status.add_css_class("caption");
        timing.add_css_class("caption");

        let root = gtk::Box::new(gtk::Orientation::Vertical, 0);
        root.append(&bar);
        root.append(&gtk::Separator::new(gtk::Orientation::Horizontal));
        root.append(&scroller);
        root.append(&gtk::Separator::new(gtk::Orientation::Horizontal));
        root.append(&status_bar);

        let pane = Rc::new(Self {
            root,
            path,
            search,
            status,
            timing,
            back_btn,
            forward_btn,
            view,
            store,
            filter,
            sorted,
            selection,
            state: RefCell::new(State {
                location: start.clone(),
                back: Vec::new(),
                forward: Vec::new(),
                cancel: None,
                generation: 0,
                needle: String::new(),
                focus_name: None,
                loading: false,
            }),
            show_hidden: Cell::new(false),
            notify: Box::new(notify),
        });

        pane.add_columns();
        if let Some(s) = pane.view.sorter() {
            sorter.append(s);
        }
        if let Some(col) = pane.view.columns().item(0).and_downcast::<gtk::ColumnViewColumn>() {
            pane.view.sort_by_column(Some(&col), gtk::SortType::Ascending);
        }
        pane.connect_signals(&up_btn);
        pane.load(start);
        pane
    }

    // ─── Aufbau ───────────────────────────────────────────────────────────────

    fn add_columns(self: &Rc<Self>) {
        let factory = gtk::SignalListItemFactory::new();
        factory.connect_setup(|_, obj| {
            let li = obj.downcast_ref::<gtk::ListItem>().expect("ListItem");
            let row = gtk::Box::new(gtk::Orientation::Horizontal, 8);
            row.append(&gtk::Image::new());
            row.append(&gtk::Label::builder().xalign(0.0).ellipsize(gtk::pango::EllipsizeMode::Middle).build());
            li.set_child(Some(&row));
        });
        factory.connect_bind(|_, obj| {
            let li = obj.downcast_ref::<gtk::ListItem>().expect("ListItem");
            let item = li.item().and_downcast::<Item>().expect("Item");
            let e = item.entry();
            let row = li.child().and_downcast::<gtk::Box>().expect("Box");
            let image = row.first_child().and_downcast::<gtk::Image>().expect("Image");
            image.set_from_gicon(&gio::content_type_get_symbolic_icon(&e.content_type));
            let label = row.last_child().and_downcast::<gtk::Label>().expect("Label");
            label.set_text(&e.display);
            // Versteckte Einträge (wenn eingeblendet) und Links etwas zurückhaltender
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

        self.text_column("Größe", 100, 1.0, SortColumn::Size, format::size);
        self.text_column("Geändert", 150, 0.0, SortColumn::Modified, |e| format::modified(e.mtime));
        self.text_column("Typ", 180, 0.0, SortColumn::Type, format::kind);
    }

    fn text_column(&self, title: &str, width: i32, xalign: f32, column: SortColumn, text: fn(&dm_core::Entry) -> String) {
        let factory = gtk::SignalListItemFactory::new();
        factory.connect_setup(move |_, obj| {
            let li = obj.downcast_ref::<gtk::ListItem>().expect("ListItem");
            let label = gtk::Label::builder().xalign(xalign).ellipsize(gtk::pango::EllipsizeMode::End).build();
            label.add_css_class("dim-label");
            if xalign > 0.5 {
                label.add_css_class("numeric");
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
    }

    fn connect_signals(self: &Rc<Self>, up_btn: &gtk::Button) {
        let weak = Rc::downgrade(self);
        self.filter.set_filter_func(move |obj| {
            let Some(pane) = weak.upgrade() else { return true };
            let e = entry_of(obj);
            if e.hidden && !pane.show_hidden.get() {
                return false;
            }
            let st = pane.state.borrow();
            st.needle.is_empty() || e.key.contains(st.needle.as_str())
        });

        let w = Rc::downgrade(self);
        self.back_btn.connect_clicked(move |_| with(&w, |p| p.go_back()));
        let w = Rc::downgrade(self);
        self.forward_btn.connect_clicked(move |_| with(&w, |p| p.go_forward()));
        let w = Rc::downgrade(self);
        up_btn.connect_clicked(move |_| with(&w, |p| p.go_up()));

        let w = Rc::downgrade(self);
        self.path.connect_activate(move |e| {
            with(&w, |p| {
                let text = e.text().trim().to_string();
                if !text.is_empty() {
                    p.navigate(parse_location(&text));
                }
                p.view.grab_focus();
            })
        });
        // Escape in der Pfadleiste: zurück zur Liste, Text wiederherstellen
        let keys = gtk::EventControllerKey::new();
        let w = Rc::downgrade(self);
        keys.connect_key_pressed(move |_, key, _, _| {
            if key == gtk::gdk::Key::Escape {
                with(&w, |p| {
                    p.path.set_text(&p.state.borrow().location.parse_name());
                    p.view.grab_focus();
                });
                return glib::Propagation::Stop;
            }
            glib::Propagation::Proceed
        });
        self.path.add_controller(keys);

        let w = Rc::downgrade(self);
        self.search.connect_search_changed(move |s| {
            with(&w, |p| {
                p.state.borrow_mut().needle = s.text().to_lowercase();
                p.filter.changed(gtk::FilterChange::Different);
            })
        });
        let w = Rc::downgrade(self);
        self.search.connect_stop_search(move |s| {
            s.set_text("");
            with(&w, |p| {
                p.view.grab_focus();
            });
        });

        let w = Rc::downgrade(self);
        self.view.connect_activate(move |_, pos| with(&w, |p| p.activate(pos)));

        let w = Rc::downgrade(self);
        self.sorted.connect_items_changed(move |_, _, _, _| with(&w, |p| p.update_status()));
        let w = Rc::downgrade(self);
        self.selection.connect_selection_changed(move |_, _, _| with(&w, |p| p.update_status()));
        // Sobald fertig sortiert: gemerkten Eintrag markieren
        let w = Rc::downgrade(self);
        self.sorted.connect_pending_notify(move |m| {
            if m.pending() == 0 {
                with(&w, |p| p.apply_focus());
            }
        });
    }

    // ─── Laden und Navigieren ─────────────────────────────────────────────────

    pub fn location(&self) -> gio::File {
        self.state.borrow().location.clone()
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
        let keep = self.selected_entries().first().map(|e| e.name.clone());
        let loc = self.location();
        self.load(loc);
        self.state.borrow_mut().focus_name = keep;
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
            st.loading = true;
            let cancel = Cancel::default();
            st.cancel = Some(cancel.clone());
            (st.generation, cancel)
        };
        self.path.set_text(&location.parse_name());
        self.back_btn.set_sensitive(!self.state.borrow().back.is_empty());
        self.forward_btn.set_sensitive(!self.state.borrow().forward.is_empty());
        self.search.set_text("");
        self.store.remove_all();
        self.timing.set_text("lädt …");

        let source = match location.path() {
            Some(p) if location.has_uri_scheme("file") => Source::Local(p),
            _ => Source::Uri(location.uri().to_string()),
        };
        let (tx, rx) = async_channel::unbounded();
        dm_core::listing::spawn(source, tx, cancel);

        let weak = Rc::downgrade(self);
        glib::spawn_future_local(async move {
            let mut first = true;
            while let Ok(event) = rx.recv().await {
                let Some(pane) = weak.upgrade() else { return };
                if pane.state.borrow().generation != generation {
                    return;
                }
                match event {
                    Event::Batch(entries) => {
                        let items: Vec<Item> = entries.into_iter().map(Item::new).collect();
                        pane.store.extend_from_slice(&items);
                        if first {
                            first = false;
                            pane.focus_first_if_unset();
                        }
                    }
                    Event::Done { total, elapsed } => {
                        pane.state.borrow_mut().loading = false;
                        pane.timing.set_text(&format!("{total} Einträge in {} ms", elapsed.as_millis()));
                        if std::env::var_os("DM_ZEIT").is_some() {
                            eprintln!("{}: {total} Einträge, gelesen in {} ms", location.parse_name(), elapsed.as_millis());
                        }
                        pane.apply_focus();
                        pane.update_status();
                    }
                    Event::Failed(msg) => {
                        pane.state.borrow_mut().loading = false;
                        pane.timing.set_text("");
                        pane.status.set_text(&format!("Kann {} nicht öffnen: {msg}", location.parse_name()));
                        (pane.notify)(&format!("Kann {} nicht öffnen: {msg}", location.parse_name()));
                    }
                }
            }
        });
    }

    fn focus_first_if_unset(&self) {
        if self.state.borrow().focus_name.is_none() && self.sorted.n_items() > 0 {
            self.view.scroll_to(0, None, gtk::ListScrollFlags::FOCUS, None);
        }
    }

    /// Markiert den gemerkten Eintrag, sobald geladen und fertig sortiert.
    fn apply_focus(&self) {
        let ready = !self.state.borrow().loading && self.sorted.pending() == 0;
        if !ready {
            return;
        }
        let Some(name) = self.state.borrow_mut().focus_name.take() else { return };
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
        let file = self.location().child(&item.entry().name);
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

    // ─── Auswahl, Filter, Status ──────────────────────────────────────────────

    pub fn selected_entries(&self) -> Vec<dm_core::Entry> {
        let bits = self.selection.selection();
        (0..bits.size())
            .filter_map(|i| self.selection.item(bits.nth(i as u32)).and_downcast::<Item>())
            .map(|it| it.entry().clone())
            .collect()
    }

    pub fn toggle_hidden(&self) {
        self.show_hidden.set(!self.show_hidden.get());
        self.filter.changed(if self.show_hidden.get() { gtk::FilterChange::LessStrict } else { gtk::FilterChange::MoreStrict });
        self.update_status();
    }

    pub fn focus_path(&self) {
        self.path.grab_focus();
        self.path.select_region(0, -1);
    }

    pub fn focus_filter(&self) {
        self.search.grab_focus();
    }

    pub fn focus_list(&self) {
        self.view.grab_focus();
    }

    fn update_status(&self) {
        if self.state.borrow().loading && self.store.n_items() == 0 {
            self.status.set_text("");
            return;
        }
        let shown = self.sorted.n_items();
        let total = self.store.n_items();
        let mut text = if shown == total {
            format!("{shown} Elemente")
        } else {
            format!("{shown} von {total} Elementen")
        };
        let sel = self.selected_entries();
        if !sel.is_empty() {
            let bytes: u64 = sel.iter().map(|e| e.size).sum();
            text.push_str(&format!(" · {} ausgewählt", sel.len()));
            if bytes > 0 {
                text.push_str(&format!(" ({})", glib::format_size(bytes)));
            }
        }
        if self.show_hidden.get() {
            text.push_str(" · versteckte sichtbar");
        }
        self.status.set_text(&text);
    }
}

fn column_sorter(column: SortColumn) -> gtk::CustomSorter {
    gtk::CustomSorter::new(move |a, b| sort::compare(entry_of(a), entry_of(b), column).into())
}

fn icon_button(icon: &str, tooltip: &str) -> gtk::Button {
    let b = gtk::Button::from_icon_name(icon);
    b.set_tooltip_text(Some(tooltip));
    b
}

fn with(w: &Weak<Pane>, f: impl FnOnce(&Rc<Pane>)) {
    if let Some(p) = w.upgrade() {
        f(&p);
    }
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
