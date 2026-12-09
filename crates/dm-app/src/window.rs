//! Hauptfenster nach dem Entwurf (`PLAN.md` Abschnitt 5, Leinwand „Hauptfenster“):
//! Kopfleiste (Seitenleiste, Zurück, Vor, Hoch, Neu laden, Pfadleiste, Suchfeld, Hauptmenü),
//! Tableiste, Befehlsleiste, Seitenleiste, Liste, Statuszeile. Jeder Tab hat seinen eigenen Bereich
//! ([`Pane`]) mit Verlauf, Suchtext, Sortierung und Filter; Leisten zeigen immer den aktiven.
//! Rechts der Vorschaubereich ([`Preview`]) für die Auswahl im aktiven Tab. Geteilte Ansicht folgt in 1.8.

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use adw::prelude::*;
use dm_core::{KindFilter, SortColumn};
use gtk::{gio, glib};

use crate::icons;
use crate::pane::Pane;
use crate::pathbar::{PathBar, special_place};
use crate::preview::{Preview, Selection};
use crate::sidebar::{Sidebar, place_icon};
use crate::tabs::TabBar;

struct Win {
    window: adw::ApplicationWindow,
    toasts: adw::ToastOverlay,
    stack: gtk::Stack,
    tabbar: Rc<TabBar>,
    /// Ein Bereich je Tab, in der Reihenfolge der Tableiste
    panes: RefCell<Vec<Rc<Pane>>>,
    active: Cell<usize>,
    sidebar: Rc<Sidebar>,
    preview: Rc<Preview>,
    sidebar_toggle: gtk::ToggleButton,
    pathbar: Rc<PathBar>,
    search: gtk::SearchEntry,
    back: gtk::Button,
    forward: gtk::Button,
    up: gtk::Button,
    status: gtk::Label,
    free: gtk::Label,
    timing: gtk::Label,
    filter_label: gtk::Label,
    /// Was Kopfleiste und Suchfeld zuletzt zeigten: Bereich und Ort
    shown: RefCell<Option<(*const Pane, gio::File)>>,
}

/// Neues Fenster; jede Angabe wird ein Tab (ohne Angabe der Persönliche Ordner).
pub fn open(app: &adw::Application, start: &[gio::File]) {
    let toasts = adw::ToastOverlay::new();
    let stack = gtk::Stack::new();
    stack.set_transition_type(gtk::StackTransitionType::None);
    stack.set_hexpand(true);
    // Liste links, Vorschau rechts daneben (Entwurf: 300 px, unter der Befehlsleiste)
    let t = toasts.clone();
    let preview = Preview::new(move |msg| t.add_toast(adw::Toast::new(msg)));
    let main = gtk::Box::new(gtk::Orientation::Horizontal, 0);
    main.append(&stack);
    main.append(&preview.root);
    toasts.set_child(Some(&main));

    // ─── Kopfleiste ───
    // Eigene Kopfleiste statt adw::HeaderBar: dort bliebe die Pfadleiste mittig und schmal; hier füllt sie
    // den Platz zwischen Navigation und Suchfeld wie im Entwurf.
    let bar = gtk::Box::new(gtk::Orientation::Horizontal, 4);
    bar.add_css_class("dm-header");
    bar.append(&gtk::WindowControls::new(gtk::PackType::Start));
    let sidebar_toggle = gtk::ToggleButton::builder()
        .icon_name("sidebar-show-symbolic")
        .tooltip_text("Seitenleiste (F9)")
        .active(true)
        .build();
    sidebar_toggle.add_css_class("flat");
    bar.append(&sidebar_toggle);
    let back = icon_button("go-previous-symbolic", "Zurück (Alt+Links)");
    back.set_action_name(Some("win.back"));
    let forward = icon_button("go-next-symbolic", "Vor (Alt+Rechts)");
    forward.set_action_name(Some("win.forward"));
    let up = icon_button("go-up-symbolic", "Übergeordneter Ordner (Alt+Hoch, Rücktaste)");
    up.set_action_name(Some("win.up"));
    let reload = icon_button("view-refresh-symbolic", "Neu laden (F5)");
    reload.set_action_name(Some("win.reload"));
    for b in [&back, &forward, &up, &reload] {
        b.add_css_class("flat");
        bar.append(b);
    }
    let pathbar = PathBar::new();
    pathbar.root.set_margin_start(4);
    pathbar.root.set_margin_end(4);
    bar.append(&pathbar.root);

    let menu = gio::Menu::new();
    menu.append(Some("Neuer Tab"), Some("win.new-tab"));
    menu.append(Some("Neues Fenster"), Some("win.new-window"));
    menu.append(Some("Versteckte Dateien anzeigen"), Some("win.hidden"));
    let about = gio::Menu::new();
    about.append(Some("Über Dateimanager"), Some("win.about"));
    menu.append_section(None, &about);
    let menu_btn = gtk::MenuButton::builder()
        .icon_name("open-menu-symbolic")
        .menu_model(&menu)
        .tooltip_text("Hauptmenü (F10)")
        .primary(true)
        .valign(gtk::Align::Center)
        .build();
    menu_btn.add_css_class("flat");
    let search = gtk::SearchEntry::builder().width_chars(26).build();
    search.add_css_class("dm-search");
    search.set_valign(gtk::Align::Center);
    // Tippen in der Liste (gleich welcher Tab) landet im Suchfeld
    search.set_key_capture_widget(Some(&stack));
    bar.append(&search);
    bar.append(&menu_btn);
    bar.append(&gtk::WindowControls::new(gtk::PackType::End));
    let header = gtk::WindowHandle::builder().child(&bar).build();

    // ─── Befehlsleiste ───
    let (cmdbar, filter_label) = command_bar();

    // ─── Statuszeile ───
    let status = gtk::Label::builder().xalign(0.0).ellipsize(gtk::pango::EllipsizeMode::End).build();
    status.add_css_class("dm-status-main");
    let free = gtk::Label::new(None);
    let timing = gtk::Label::new(None);
    let statusbar = gtk::Box::new(gtk::Orientation::Horizontal, 16);
    statusbar.add_css_class("dm-statusbar");
    statusbar.append(&status);
    statusbar.append(&free);
    let spacer = gtk::Box::new(gtk::Orientation::Horizontal, 0);
    spacer.set_hexpand(true);
    statusbar.append(&spacer);
    statusbar.append(&timing);

    let tabbar = TabBar::new();

    let toolbar = adw::ToolbarView::new();
    toolbar.add_top_bar(&header);
    toolbar.add_top_bar(&tabbar.root);
    toolbar.add_top_bar(&cmdbar);
    // Seitenleiste links unter Kopf- und Befehlsleiste, wie im Entwurf
    let sidebar = Sidebar::new();
    // Breite per Ziehen am rechten Rand (Entwurf 1.4b), in Grenzen
    let split = gtk::Paned::builder()
        .orientation(gtk::Orientation::Horizontal)
        .start_child(&sidebar.root)
        .end_child(&toasts)
        .resize_start_child(false)
        .shrink_start_child(false)
        .shrink_end_child(false)
        .position(crate::sidebar::WIDTH)
        .build();
    split.add_css_class("dm-split");
    split.connect_position_notify(|p| {
        let clamped = p.position().clamp(crate::sidebar::WIDTH_MIN, crate::sidebar::WIDTH_MAX);
        if clamped != p.position() {
            p.set_position(clamped);
        }
    });
    sidebar_toggle.bind_property("active", &sidebar.root, "visible").bidirectional().sync_create().build();
    toolbar.set_content(Some(&split));
    toolbar.add_bottom_bar(&statusbar);
    toolbar.set_top_bar_style(adw::ToolbarStyle::Flat);

    let window = adw::ApplicationWindow::builder()
        .application(app)
        .title("Dateimanager")
        .default_width(1280)
        .default_height(820)
        .content(&toolbar)
        .build();

    let win = Rc::new(Win {
        window: window.clone(),
        toasts,
        stack,
        tabbar: tabbar.clone(),
        panes: RefCell::new(Vec::new()),
        active: Cell::new(0),
        sidebar: sidebar.clone(),
        preview: preview.clone(),
        sidebar_toggle: sidebar_toggle.clone(),
        pathbar: pathbar.clone(),
        search: search.clone(),
        back,
        forward,
        up: up.clone(),
        status,
        free,
        timing,
        filter_label,
        shown: RefCell::new(None),
    });

    let w = Rc::downgrade(&win);
    pathbar.connect_navigate(move |target| {
        if let Some(w) = w.upgrade() {
            let p = w.pane();
            p.navigate(target);
            p.focus_list();
        }
    });
    let w = Rc::downgrade(&win);
    sidebar.connect_navigate(move |target| {
        if let Some(w) = w.upgrade() {
            let p = w.pane();
            p.navigate(target);
            p.focus_list();
        }
    });
    let w = Rc::downgrade(&win);
    preview.connect_open(move |file, dir| {
        if let Some(w) = w.upgrade() {
            let p = w.pane();
            p.open(file, dir);
            if dir {
                p.focus_list();
            }
        }
    });
    let w = Rc::downgrade(&win);
    sidebar.connect_open_tab(move |target| {
        if let Some(w) = w.upgrade() {
            w.add_tab(target, w.active.get() + 1, false);
        }
    });
    let w = Rc::downgrade(&win);
    pathbar.connect_cancel(move || {
        if let Some(w) = w.upgrade() {
            w.pane().focus_list();
        }
    });
    let w = Rc::downgrade(&win);
    search.connect_search_changed(move |s| {
        if let Some(w) = w.upgrade() {
            w.pane().set_filter_text(&s.text());
        }
    });
    let w = Rc::downgrade(&win);
    search.connect_stop_search(move |s| {
        s.set_text("");
        if let Some(w) = w.upgrade() {
            w.pane().focus_list();
        }
    });
    let w = Rc::downgrade(&win);
    tabbar.connect_select(move |i| {
        if let Some(w) = w.upgrade() {
            w.select(i);
        }
    });
    let w = Rc::downgrade(&win);
    tabbar.connect_close(move |i| {
        if let Some(w) = w.upgrade() {
            w.close_tab(i);
        }
    });

    let home = [gio::File::for_path(glib::home_dir())];
    let start = if start.is_empty() { &home[..] } else { start };
    for (i, f) in start.iter().enumerate() {
        win.add_tab(f.clone(), i, false);
    }
    win.select(0);

    add_actions(&win);
    // Das Fenster hält Bereich und Leisten am Leben
    let keep = win.clone();
    window.connect_destroy(move |_| {
        let _ = &keep;
    });
    win.refresh();
    window.present();
    win.pane().focus_list();

    if let Some(name) = std::env::var_os("DM_MARKIEREN") {
        win.pane().mark_after_load(name);
    }
    // Nur zum Prüfen: Fensteraktionen der Reihe nach auslösen, z. B. DM_AKTIONEN="new-tab,select-tab(0)"
    if let Ok(list) = std::env::var("DM_AKTIONEN") {
        let mut delay = 600;
        for name in list.split(',').map(str::trim).filter(|n| !n.is_empty()) {
            let w = window.clone();
            let name = name.to_string();
            glib::timeout_add_local_once(std::time::Duration::from_millis(delay), move || {
                match gio::Action::parse_detailed_name(&name) {
                    Ok((action, target)) => gio::prelude::ActionGroupExt::activate_action(&w, &action, target.as_ref()),
                    Err(e) => eprintln!("{name}: {e}"),
                }
            });
            delay += 250;
        }
    }
    if let Some(path) = std::env::var_os("DM_SCHNAPPSCHUSS") {
        snapshot_and_quit(&window, path.into());
    }
}

impl Win {
    /// Der Bereich des aktiven Tabs.
    fn pane(&self) -> Rc<Pane> {
        self.panes.borrow()[self.active.get()].clone()
    }

    /// Neuer Tab an Position `at`; `activate`: gleich dorthin wechseln, sonst im Hintergrund öffnen.
    fn add_tab(self: &Rc<Self>, location: gio::File, at: usize, activate: bool) {
        let t = self.toasts.clone();
        let pane = Pane::new(location, move |msg| t.add_toast(adw::Toast::new(msg)));
        self.stack.add_child(&pane.root);
        let at = at.min(self.panes.borrow().len());
        let had = !self.panes.borrow().is_empty();
        self.panes.borrow_mut().insert(at, pane.clone());
        self.tabbar.insert(at);
        if had && at <= self.active.get() {
            self.active.set(self.active.get() + 1);
        }
        let w = Rc::downgrade(self);
        let p = Rc::downgrade(&pane);
        pane.connect_changed(move || {
            if let (Some(w), Some(p)) = (w.upgrade(), p.upgrade()) {
                w.pane_changed(&p);
            }
        });
        let w = Rc::downgrade(self);
        pane.connect_open_tab(move |f| {
            if let Some(w) = w.upgrade() {
                w.add_tab(f, w.active.get() + 1, false);
            }
        });
        self.update_tab(&pane);
        if activate {
            self.select(at);
        } else {
            self.tabbar.set_active(self.active.get());
        }
    }

    fn select(&self, index: usize) {
        let Some(pane) = self.panes.borrow().get(index).cloned() else { return };
        self.active.set(index);
        self.stack.set_visible_child(&pane.root);
        self.tabbar.set_active(index);
        self.refresh();
        pane.focus_list();
    }

    /// Tab schließen; der letzte schließt das Fenster. Danach ist der rechte Nachbar aktiv (wie im Browser).
    fn close_tab(&self, index: usize) {
        let n = self.panes.borrow().len();
        if index >= n {
            return;
        }
        if n == 1 {
            self.window.close();
            return;
        }
        let pane = self.panes.borrow_mut().remove(index);
        self.stack.remove(&pane.root);
        self.tabbar.remove(index);
        let active = self.active.get();
        let next = if index < active { active - 1 } else { active.min(n - 2) };
        self.active.set(next);
        self.select(next);
    }

    fn cycle_tab(&self, step: isize) {
        let n = self.panes.borrow().len() as isize;
        let next = (self.active.get() as isize + step).rem_euclid(n);
        self.select(next as usize);
    }

    fn pane_changed(&self, pane: &Rc<Pane>) {
        self.update_tab(pane);
        if Rc::ptr_eq(pane, &self.pane()) {
            self.refresh();
        }
    }

    fn update_tab(&self, pane: &Rc<Pane>) {
        let Some(i) = self.panes.borrow().iter().position(|p| Rc::ptr_eq(p, pane)) else { return };
        let loc = pane.location();
        self.tabbar.set_tab(i, &folder_name(&loc), &loc.parse_name(), place_icon(&loc));
    }

    /// Kopfleiste, Befehlsleiste und Statuszeile an den Zustand des aktiven Bereichs angleichen.
    fn refresh(&self) {
        let pane = self.pane();
        let loc = pane.location();
        // Der Baum zeigt versteckte Ordner wie die Liste des aktiven Tabs (vor dem Aufklappen zum Ort)
        self.sidebar.set_show_hidden(pane.show_hidden());
        let moved = !self
            .shown
            .borrow()
            .as_ref()
            .is_some_and(|(p, l)| std::ptr::eq(*p, Rc::as_ptr(&pane)) && l.equal(&loc));
        if moved {
            *self.shown.borrow_mut() = Some((Rc::as_ptr(&pane), loc.clone()));
            self.pathbar.set_location(&loc);
            self.sidebar.set_location(&loc);
            let name = folder_name(&loc);
            // Jeder Tab hat seinen Suchtext; nach einem Ordnerwechsel ist er leer
            self.search.set_text(&pane.filter_text());
            self.search.set_placeholder_text(Some(&format!("In „{name}“ suchen (Strg+F)")));
            self.window.set_title(Some(&name));
        }
        self.back.set_sensitive(pane.can_go_back());
        self.forward.set_sensitive(pane.can_go_forward());
        self.up.set_sensitive(loc.parent().is_some());
        self.sync_action_states();

        let s = pane.status();
        let text = if let Some(err) = &s.error {
            err.clone()
        } else if s.loading && s.total == 0 {
            "lädt …".to_string()
        } else {
            let mut t = if s.shown == s.total {
                format!("{} {}", s.shown, if s.shown == 1 { "Element" } else { "Elemente" })
            } else {
                format!("{} von {} Elementen", s.shown, s.total)
            };
            if s.selected > 0 {
                t.push_str(&format!(" · {} ausgewählt", s.selected));
                if s.selected_bytes > 0 {
                    t.push_str(&format!(" ({})", glib::format_size(s.selected_bytes)));
                }
            }
            if pane.show_hidden() {
                t.push_str(" · versteckte sichtbar");
            }
            t
        };
        self.status.set_text(&text);
        self.free.set_text(&s.free.map(|f| format!("{} frei", glib::format_size(f))).unwrap_or_default());
        self.timing.set_text(&match (s.loading, s.elapsed) {
            (true, _) => "lädt …".to_string(),
            (false, Some(e)) => format!("Gelesen in {} ms", e.as_millis()),
            _ => String::new(),
        });
        let kind = pane.kind_filter();
        self.filter_label.set_text(if kind == KindFilter::All { "Filter" } else { kind.label() });

        if self.preview.is_active() {
            let sel = match (s.selected, pane.single_selected()) {
                (1, Some((file, entry))) => Selection::One { file, entry },
                (0, _) => Selection::Folder { name: folder_name(&loc), file: loc, count: s.shown },
                (n, _) => Selection::Many { count: n, bytes: s.selected_bytes },
            };
            self.preview.show(sel);
        }
    }

    fn sync_action_states(&self) {
        let pane = self.pane();
        let (col, desc) = pane.sort_state();
        set_state(&self.window, "sort-by", sort_id(col).to_variant());
        set_state(&self.window, "sort-desc", desc.to_variant());
        set_state(&self.window, "hidden", pane.show_hidden().to_variant());
        set_state(&self.window, "kind", pane.kind_filter().id().to_variant());
    }
}

fn set_state(window: &adw::ApplicationWindow, name: &str, value: glib::Variant) {
    if let Some(a) = window.lookup_action(name).and_downcast::<gio::SimpleAction>()
        && a.state().as_ref() != Some(&value)
    {
        a.set_state(&value);
    }
}

fn folder_name(f: &gio::File) -> String {
    if f.path().is_some_and(|p| p == glib::home_dir()) {
        return "Persönlicher Ordner".into();
    }
    if f.parent().is_none()
        && let Some((name, _)) = special_place(f)
    {
        return name.into();
    }
    f.basename()
        .map(|b| b.to_string_lossy().into_owned())
        .filter(|b| b != "/")
        .unwrap_or_else(|| if f.has_uri_scheme("file") { "Rechner".into() } else { f.uri().to_string() })
}

fn sort_id(c: SortColumn) -> &'static str {
    match c {
        SortColumn::Name => "name",
        SortColumn::Modified => "modified",
        SortColumn::Size => "size",
        SortColumn::Type => "type",
    }
}

fn sort_from_id(id: &str) -> SortColumn {
    match id {
        "modified" => SortColumn::Modified,
        "size" => SortColumn::Size,
        "type" => SortColumn::Type,
        _ => SortColumn::Name,
    }
}

fn icon_button(icon: &str, tooltip: &str) -> gtk::Button {
    let b = gtk::Button::from_icon_name(icon);
    b.set_tooltip_text(Some(tooltip));
    b
}

/// Knopf mit Symbol und Beschriftung, für Menüknöpfe der Befehlsleiste.
fn labeled(icon: Option<&gtk::Image>, text: &str) -> (gtk::Box, gtk::Label) {
    let b = gtk::Box::new(gtk::Orientation::Horizontal, 6);
    if let Some(i) = icon {
        b.append(i);
    }
    let l = gtk::Label::new(Some(text));
    b.append(&l);
    (b, l)
}

/// Befehlsleiste wie im Entwurf. Dateibefehle sind sichtbar, arbeiten aber erst ab Phase 2.
fn command_bar() -> (gtk::Box, gtk::Label) {
    let bar = gtk::Box::new(gtk::Orientation::Horizontal, 4);
    bar.add_css_class("dm-commandbar");

    let (child, _) = labeled(Some(&gtk::Image::from_icon_name("list-add-symbolic")), "Neu");
    let new_menu = gio::Menu::new();
    new_menu.append(Some("Ordner"), Some("win.new-folder"));
    new_menu.append(Some("Leere Datei"), Some("win.new-file"));
    let new_btn = gtk::MenuButton::builder()
        .child(&child)
        .menu_model(&new_menu)
        .always_show_arrow(true)
        .tooltip_text("Neu (Strg+Umschalt+N) – ab Phase 2")
        .build();
    new_btn.add_css_class("dm-new");
    new_btn.set_sensitive(false);
    bar.append(&new_btn);
    bar.append(&separator());

    for (icon, tip) in [
        ("edit-cut-symbolic", "Ausschneiden (Strg+X)"),
        ("edit-copy-symbolic", "Kopieren (Strg+C)"),
        ("edit-paste-symbolic", "Einfügen (Strg+V)"),
        ("document-edit-symbolic", "Umbenennen (F2)"),
        ("user-trash-symbolic", "In den Papierkorb (Entf)"),
    ] {
        let b = icon_button(icon, &format!("{tip} – ab Phase 2"));
        b.add_css_class("flat");
        b.set_sensitive(false);
        bar.append(&b);
    }
    bar.append(&separator());

    let sort_menu = gio::Menu::new();
    let cols = gio::Menu::new();
    for (label, id) in [("Name", "name"), ("Geändert", "modified"), ("Größe", "size"), ("Typ", "type")] {
        let item = gio::MenuItem::new(Some(label), None);
        item.set_action_and_target_value(Some("win.sort-by"), Some(&id.to_variant()));
        cols.append_item(&item);
    }
    sort_menu.append_section(None, &cols);
    let dir = gio::Menu::new();
    dir.append(Some("Absteigend"), Some("win.sort-desc"));
    sort_menu.append_section(None, &dir);
    let (child, _) = labeled(Some(&gtk::Image::from_icon_name("view-sort-ascending-symbolic")), "Sortieren");
    let sort_btn = gtk::MenuButton::builder().child(&child).menu_model(&sort_menu).always_show_arrow(true).build();
    sort_btn.add_css_class("flat");
    bar.append(&sort_btn);

    let filter_menu = gio::Menu::new();
    filter_menu.append(Some("Versteckte Dateien anzeigen"), Some("win.hidden"));
    let kinds = gio::Menu::new();
    for k in KindFilter::ALL {
        let item = gio::MenuItem::new(Some(k.label()), None);
        item.set_action_and_target_value(Some("win.kind"), Some(&k.id().to_variant()));
        kinds.append_item(&item);
    }
    filter_menu.append_section(Some("Dateiart"), &kinds);
    let funnel = gtk::Image::new();
    let paint_funnel = {
        let funnel = funnel.clone();
        move || {
            if let Some(t) = icons::line(icons::FUNNEL, adw::StyleManager::default().is_dark()) {
                funnel.set_paintable(Some(&t));
            }
        }
    };
    paint_funnel();
    adw::StyleManager::default().connect_dark_notify(move |_| paint_funnel());
    funnel.set_pixel_size(16);
    let (child, filter_label) = labeled(Some(&funnel), "Filter");
    let filter_btn = gtk::MenuButton::builder()
        .child(&child)
        .menu_model(&filter_menu)
        .always_show_arrow(true)
        .tooltip_text("Filter: versteckte Dateien (Strg+H), Dateiart")
        .build();
    filter_btn.add_css_class("flat");
    bar.append(&filter_btn);

    let spacer = gtk::Box::new(gtk::Orientation::Horizontal, 0);
    spacer.set_hexpand(true);
    bar.append(&spacer);

    let views = gtk::Box::new(gtk::Orientation::Horizontal, 2);
    views.add_css_class("dm-viewswitch");
    let details = gtk::ToggleButton::builder().icon_name("view-list-symbolic").active(true).tooltip_text("Details (Strg+1)").build();
    views.append(&details);
    for (icon, tip) in [("view-list-bullet-symbolic", "Liste (Strg+2)"), ("view-grid-symbolic", "Symbole (Strg+3)")] {
        let b = gtk::ToggleButton::builder()
            .icon_name(icon)
            .tooltip_text(format!("{tip} – kommt mit Schritt 1.9"))
            .group(&details)
            .sensitive(false)
            .build();
        views.append(&b);
    }
    bar.append(&views);

    let preview = gtk::ToggleButton::builder()
        .icon_name("sidebar-show-right-symbolic")
        .tooltip_text("Vorschau (Alt+P)")
        .action_name("win.preview")
        .build();
    preview.add_css_class("flat");
    preview.add_css_class("dm-toggle");
    bar.append(&preview);
    let split = gtk::ToggleButton::builder()
        .icon_name("view-dual-symbolic")
        .tooltip_text("Geteilte Ansicht (F3) – kommt mit Schritt 1.8")
        .sensitive(false)
        .build();
    split.add_css_class("flat");
    bar.append(&split);
    (bar, filter_label)
}

fn separator() -> gtk::Separator {
    let s = gtk::Separator::new(gtk::Orientation::Vertical);
    s.add_css_class("dm-cmdsep");
    s
}

fn add_actions(win: &Rc<Win>) {
    let window = &win.window;
    let add = |name: &str, f: fn(&Win)| {
        let action = gio::SimpleAction::new(name, None);
        let weak = Rc::downgrade(win);
        action.connect_activate(move |_, _| {
            if let Some(w) = weak.upgrade() {
                f(&w);
            }
        });
        window.add_action(&action);
    };
    add("back", |w| w.pane().go_back());
    add("forward", |w| w.pane().go_forward());
    add("up", |w| w.pane().go_up());
    add("home", |w| w.pane().go_home());
    add("location", |w| w.pathbar.edit());
    add("filter", |w| {
        w.search.grab_focus();
    });
    add("reload", |w| w.pane().reload());
    add("close-tab", |w| w.close_tab(w.active.get()));
    add("close-window", |w| w.window.close());
    add("next-tab", |w| w.cycle_tab(1));
    add("prev-tab", |w| w.cycle_tab(-1));
    add("new-window", |w| {
        if let Some(app) = w.window.application().and_downcast::<adw::Application>() {
            open(&app, &[w.pane().location()]);
        }
    });
    add("sidebar", |w| w.sidebar_toggle.set_active(!w.sidebar_toggle.is_active()));
    add("about", |w| {
        adw::AboutDialog::builder()
            .application_name("Dateimanager")
            .comments("Arbeitstitel. Dateimanager für Zorin OS, GTK4 und libadwaita.")
            .version(env!("CARGO_PKG_VERSION"))
            .license_type(gtk::License::Custom)
            .license("MIT OR Apache-2.0")
            .build()
            .present(Some(&w.window));
    });

    // Neuer Tab: derselbe Ordner, rechts neben dem aktiven (wie in Nautilus)
    let action = gio::SimpleAction::new("new-tab", None);
    let weak = Rc::downgrade(win);
    action.connect_activate(move |_, _| {
        if let Some(w) = weak.upgrade() {
            w.add_tab(w.pane().location(), w.active.get() + 1, true);
        }
    });
    window.add_action(&action);
    // Alt+1 … Alt+9: Tab Nummer n (Alt+9 der letzte)
    let action = gio::SimpleAction::new("select-tab", Some(glib::VariantTy::INT32));
    let weak = Rc::downgrade(win);
    action.connect_activate(move |_, v| {
        let (Some(w), Some(n)) = (weak.upgrade(), v.and_then(|v| v.get::<i32>())) else { return };
        let len = w.panes.borrow().len();
        let i = if n >= 8 { len - 1 } else { (n as usize).min(len - 1) };
        w.select(i);
    });
    window.add_action(&action);

    let (col, desc) = win.pane().sort_state();
    let stateful = |name: &str, init: glib::Variant, ty: Option<&glib::VariantTy>, f: fn(&Win, &glib::Variant)| {
        let action = gio::SimpleAction::new_stateful(name, ty, &init);
        let weak = Rc::downgrade(win);
        action.connect_change_state(move |a, v| {
            let (Some(w), Some(v)) = (weak.upgrade(), v) else { return };
            a.set_state(v);
            f(&w, v);
        });
        window.add_action(&action);
    };
    stateful("sort-by", sort_id(col).to_variant(), Some(glib::VariantTy::STRING), |w, v| {
        let (_, desc) = w.pane().sort_state();
        w.pane().set_sort(sort_from_id(v.str().unwrap_or("name")), desc);
    });
    stateful("sort-desc", desc.to_variant(), None, |w, v| {
        let (col, _) = w.pane().sort_state();
        w.pane().set_sort(col, v.get::<bool>().unwrap_or(false));
    });
    stateful("hidden", false.to_variant(), None, |w, v| w.pane().set_show_hidden(v.get::<bool>().unwrap_or(false)));
    // Vorschau rechts, wie im Entwurf anfangs sichtbar
    stateful("preview", true.to_variant(), None, |w, v| {
        w.preview.set_active(v.get::<bool>().unwrap_or(true));
        w.refresh();
    });
    stateful("kind", KindFilter::All.id().to_variant(), Some(glib::VariantTy::STRING), |w, v| {
        w.pane().set_kind_filter(KindFilter::from_id(v.str().unwrap_or("")).unwrap_or_default());
    });
    // Ab Phase 2; die Einträge stehen schon im Menü „Neu“
    for name in ["new-folder", "new-file"] {
        let a = gio::SimpleAction::new(name, None);
        a.set_enabled(false);
        window.add_action(&a);
    }
}

/// Nur zum Prüfen gegen den Entwurf: Fenster als PNG speichern und beenden (`DM_SCHNAPPSCHUSS=datei.png`).
fn snapshot_and_quit(window: &adw::ApplicationWindow, path: std::path::PathBuf) {
    let w = window.clone();
    let ms = std::env::var("DM_SCHNAPPSCHUSS_MS").ok().and_then(|v| v.parse().ok()).unwrap_or(1500);
    glib::timeout_add_local_once(std::time::Duration::from_millis(ms), move || {
        let paintable = gtk::WidgetPaintable::new(Some(&w));
        let snap = gtk::Snapshot::new();
        paintable.snapshot(&snap, w.width() as f64, w.height() as f64);
        if let (Some(node), Some(renderer)) = (snap.to_node(), w.renderer()) {
            let tex = renderer.render_texture(&node, None);
            if let Err(e) = tex.save_to_png(&path) {
                eprintln!("Schnappschuss fehlgeschlagen: {e}");
            }
        }
        if let Some(app) = w.application() {
            app.quit();
        }
    });
}
