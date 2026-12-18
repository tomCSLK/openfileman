//! Hauptfenster nach dem Entwurf (`PLAN.md` Abschnitt 5, Leinwand „Hauptfenster“):
//! Tableiste mit den Fensterknöpfen, Adresszeile (Seitenleiste, Zurück, Vor, Hoch, Neu laden, Pfadleiste, Suchfeld,
//! Hauptmenü), Befehlsleiste, Seitenleiste, Liste, Statuszeile. Jeder Tab hat einen Bereich ([`Pane`]) mit
//! Verlauf, Suchtext, Sortierung und Filter, geteilt (F3) zwei ([`Tab`]); Leisten zeigen immer den aktiven.
//! Rechts der Vorschaubereich ([`Preview`]) für die Auswahl im aktiven Bereich (nicht in der geteilten
//! Ansicht, wie im Entwurf).

use std::cell::{Cell, RefCell};
use std::ffi::OsString;
use std::rc::Rc;

use adw::prelude::*;
use dm_core::KindFilter;
use dm_core::templates::Template;
use dm_i18n::tr;
use gtk::{gio, glib};

use crate::fileops::New;
use crate::icons::{self, draw};
use crate::pane::{Pane, ViewMode};
use crate::pathbar::{PathBar, special_place};
use crate::preview::{Preview, Selection};
use crate::quicklook::{Event as QuickEvent, QuickLook, Subject};
use crate::sidebar::{Sidebar, place_icon};
use crate::split::{Panel, Tab};
use crate::tabs::TabBar;

/// Höchstens so viele geschlossene Tabs merken (Strg+Umschalt+T).
const CLOSED_MAX: usize = 20;
/// So lange nach dem letzten Zeichen gehört die Leertaste in der Liste noch zum getippten Suchtext.
pub(crate) const TYPING: std::time::Duration = std::time::Duration::from_millis(1000);

/// Ein Bereich zum Neuaufbau: Ort, Verlauf und Ansicht.
struct PaneState {
    location: gio::File,
    back: Vec<gio::File>,
    forward: Vec<gio::File>,
    hidden: bool,
    sort: (dm_core::SortColumn, bool),
    view: ViewMode,
}

/// Ein Tab zum Neuaufbau (wiederherstellen, in ein anderes Fenster ziehen): je Bereich der Zustand, welcher aktiv war.
struct TabState {
    panes: Vec<PaneState>,
    active: usize,
}

impl TabState {
    fn of(tab: &Tab) -> Self {
        let panes = tab
            .panels()
            .iter()
            .map(|p| {
                let pane = &p.pane;
                let (back, forward) = pane.history();
                PaneState {
                    location: pane.location(),
                    back,
                    forward,
                    hidden: pane.show_hidden(),
                    sort: pane.sort_state(),
                    view: pane.view_mode(),
                }
            })
            .collect();
        Self { panes, active: tab.active_index() }
    }
}

/// Geschlossener Tab: Stelle und Zustand.
struct ClosedTab {
    at: usize,
    state: TabState,
}

struct Win {
    window: adw::ApplicationWindow,
    toasts: adw::ToastOverlay,
    stack: gtk::Stack,
    tabbar: Rc<TabBar>,
    /// Die Tabs in der Reihenfolge der Tableiste, je mit einem oder zwei Bereichen
    tabs: RefCell<Vec<Rc<Tab>>>,
    active: Cell<usize>,
    /// Zuletzt geschlossene Tabs, der jüngste hinten (4b.1)
    closed: RefCell<Vec<ClosedTab>>,
    sidebar: Rc<Sidebar>,
    preview: Rc<Preview>,
    /// Vorschau eingeschaltet (Alt+P); sichtbar nur, wenn der Tab nicht geteilt ist
    preview_on: Cell<bool>,
    /// Fensterbreite, siehe [`Room`]
    room: Cell<Room>,
    sort_label: gtk::Label,
    texts: Vec<gtk::Label>,
    preview_toggle: gtk::ToggleButton,
    sidebar_toggle: gtk::ToggleButton,
    pathbar: Rc<PathBar>,
    /// Geteilt statt der Pfadleiste: „links ⇄ rechts“
    title: gtk::Label,
    search: gtk::SearchEntry,
    back: gtk::Button,
    forward: gtk::Button,
    up: gtk::Button,
    reload: gtk::Button,
    status: gtk::Label,
    /// Geteilt: Zustand des rechten Bereichs (links steht in `status`)
    status2: gtk::Label,
    /// Geteilt: Tastenhinweise statt freiem Platz und Ladezeit
    keys: gtk::Box,
    free: gtk::Label,
    timing: gtk::Label,
    filter_label: gtk::Label,
    /// „Neu ▾“ in der Befehlsleiste (Anker für das Namensfeld beim Anlegen)
    new_btn: gtk::MenuButton,
    /// „Entpacken“, nur bei markierten Archiven
    extract: gtk::Box,
    /// Befehle der Befehlsleiste: überall sonst bzw. im Papierkorb (7.1)
    cmds: gtk::Box,
    trash_cmds: gtk::Box,
    sort_btn: gtk::MenuButton,
    /// Knopf „Übertragungen“ in der Statuszeile samt Karte (2.2)
    transfers: Rc<crate::transfers::Panel>,
    /// Liegen Dateien in der Zwischenablage? (für „Einfügen“)
    clip_files: Cell<bool>,
    /// Fenster und Hinweisfläche für Dateioperationen
    ops: crate::fileops::Ctx,
    /// Was Kopfleiste und Suchfeld zuletzt zeigten: Bereich und Ort
    shown: RefCell<Option<(*const Pane, gio::File)>>,
    /// Sofortsuche (4.2) als eigene Seite des Fensters statt der Ordneransicht
    outer: gtk::Stack,
    search_view: Rc<crate::search::SearchView>,
    /// Während die Suche offen ist, gesperrte Fensteraktionen (wirken sonst unsichtbar auf den Ordner)
    search_locked: RefCell<Vec<String>>,
    /// Schnellansicht (5.2) über dem ganzen Fensterinhalt
    quick: Rc<QuickLook>,
    /// Zuletzt in der Liste getippter Suchtext (die Leertaste gehört dann noch zum Text)
    typed: Cell<Option<std::time::Instant>>,
    /// Schnellansicht bei mehreren markierten: die wievielte davon
    quick_at: Cell<u32>,
}

thread_local! {
    /// Offene Fenster, das jüngste hinten. Die Liste hält sie am Leben, bis sie geschlossen sind.
    static WINDOWS: RefCell<Vec<Rc<Win>>> = const { RefCell::new(Vec::new()) };
}

/// Geschlossene Fenster freigeben (einmal beim Start). GTK gibt ein Fenster nur frei, wenn niemand mehr darauf
/// verweist; seine Bereiche und Menüs tun das aber, deshalb wird es hier ausdrücklich abgebaut.
pub fn watch(app: &adw::Application) {
    app.connect_window_removed(|_, window| {
        let window = window.clone();
        // Nicht mitten im Schließen
        glib::idle_add_local_once(move || {
            let win = WINDOWS.with(|w| {
                let mut w = w.borrow_mut();
                let at = w.iter().position(|w| w.window.upcast_ref::<gtk::Window>() == &window)?;
                Some(w.remove(at))
            });
            if let Some(win) = win {
                // Sicher: das Fenster ist zerstört und kommt nicht wieder
                unsafe { win.window.run_dispose() };
                drop(win);
                crate::service::release_memory();
            }
        });
    });
}

/// Ordner, darin zu markierende Namen, ist ein versteckter dabei?
pub type Place = (gio::File, Vec<OsString>, bool);

/// Orte für ein anderes Programm zeigen (6.1). Ist ein einzelner Ordner schon offen, dann dort, sonst in einem neuen
/// Fenster. `id`: Startkennung des Aufrufers, damit das Fenster nach vorn kommen darf.
pub fn show_places(app: &adw::Application, places: Vec<Place>, id: &str) {
    if places.is_empty() {
        return;
    }
    if let [place] = &places[..] {
        let open: Vec<Rc<Win>> = WINDOWS.with(|w| w.borrow().iter().rev().cloned().collect());
        // Das gerade benutzte Fenster zuerst
        let found = open.iter().filter(|w| w.window.is_active()).chain(open.iter().filter(|w| !w.window.is_active()));
        for w in found {
            let Some((tab, panel)) = w.find_place(&place.0) else { continue };
            w.close_quick();
            w.close_search();
            w.select(tab);
            let t = w.tab();
            if t.activate(panel) {
                w.refresh();
            }
            w.mark_place(&w.pane(), place);
            if !id.is_empty() {
                w.window.set_startup_id(id);
            }
            w.window.present();
            return;
        }
    }
    let dirs: Vec<gio::File> = places.iter().map(|p| p.0.clone()).collect();
    let win = open_window(app, &dirs, id);
    let tabs = win.tabs.borrow().clone();
    for (tab, place) in tabs.iter().zip(&places) {
        win.mark_place(&tab.active_panel().pane, place);
    }
}

/// Sofortsuche mit diesem Text in einem neuen Fenster („Weitere Treffer“ im Startmenü, 10.2).
pub fn search(app: &adw::Application, text: &str) {
    open_window(app, &[], "").open_search(Some(text));
}

/// Alle Listen neu zeichnen (Einstellung „Vorschaubilder erzeugen“).
pub fn repaint_all() {
    let open: Vec<Rc<Win>> = WINDOWS.with(|w| w.borrow().clone());
    for p in open.iter().flat_map(|w| w.all_panes()) {
        p.repaint();
    }
}

/// Ordner aller Tabs als URI, für einen Neustart: das benutzte Fenster zuerst und darin der gezeigte Tab.
pub fn open_places() -> Vec<String> {
    let mut open: Vec<Rc<Win>> = WINDOWS.with(|w| w.borrow().clone());
    open.sort_by_key(|w| !w.window.is_active());
    let mut out: Vec<String> = Vec::new();
    for w in open {
        let first = w.active.get();
        let tabs = w.tabs.borrow();
        let order = tabs.get(first).into_iter().chain(tabs.iter().enumerate().filter(|(i, _)| *i != first).map(|(_, t)| t));
        out.extend(order.map(|t| t.active_panel().pane.location().uri().to_string()));
    }
    out
}

/// Gemerkten Zustand auf einen neuen Bereich übertragen (Einstellungen nur anfassen, wo sie abweichen).
fn adopt(pane: &Rc<Pane>, s: PaneState) {
    if pane.show_hidden() != s.hidden {
        pane.set_show_hidden(s.hidden);
    }
    if pane.sort_state() != s.sort {
        pane.set_sort(s.sort.0, s.sort.1);
    }
    if pane.view_mode() != s.view {
        pane.set_view_mode(s.view);
    }
    pane.set_history(s.back, s.forward);
}

/// Neues Fenster; jede Angabe wird ein Tab (ohne Angabe der eingestellte Ordner, 6.3).
pub fn open(app: &adw::Application, start: &[gio::File]) {
    open_window(app, start, "");
}

/// Wie [`open`], mit der Startkennung des Aufrufers.
pub fn open_for(app: &adw::Application, start: &[gio::File], id: &str) {
    open_window(app, start, id);
}

fn open_window(app: &adw::Application, start: &[gio::File], id: &str) -> Rc<Win> {
    let toasts = adw::ToastOverlay::new();
    let stack = gtk::Stack::new();
    stack.set_transition_type(gtk::StackTransitionType::None);
    stack.set_hexpand(true);
    // Liste links, Vorschau rechts daneben (Entwurf: 300 px, unter der Befehlsleiste)
    let t = toasts.clone();
    let preview = Preview::new(move |msg| crate::access::toast(&t, adw::Toast::new(msg)));
    let main = gtk::Box::new(gtk::Orientation::Horizontal, 0);
    main.append(&stack);
    main.append(&preview.root);
    toasts.set_child(Some(&main));

    // ─── Adresszeile ───
    // Eigene Zeile statt adw::HeaderBar: dort bliebe die Pfadleiste mittig und schmal; hier füllt sie
    // den Platz zwischen Navigation und Suchfeld wie im Entwurf.
    let bar = gtk::Box::new(gtk::Orientation::Horizontal, 4);
    bar.add_css_class("dm-header");
    let sidebar_toggle = gtk::ToggleButton::builder()
        .active(crate::settings::get().sidebar)
        .build();
    line_button(&sidebar_toggle, draw::SIDEBAR, 16, 2.0, &tr!("head-sidebar"));
    sidebar_toggle.add_css_class("flat");
    sidebar_toggle.set_valign(gtk::Align::Center);
    bar.append(&sidebar_toggle);
    let back = head_button(draw::BACK, &tr!("head-back"));
    back.set_action_name(Some("win.back"));
    let forward = head_button(draw::FORWARD, &tr!("head-forward"));
    forward.set_action_name(Some("win.forward"));
    let up = head_button(draw::UP, &tr!("head-up"));
    up.set_action_name(Some("win.up"));
    let reload = head_button(draw::RELOAD, &tr!("head-reload"));
    reload.set_action_name(Some("win.reload"));
    for b in [&back, &forward, &up, &reload] {
        b.add_css_class("flat");
        bar.append(b);
    }
    let pathbar = PathBar::new();
    pathbar.root.set_margin_start(4);
    pathbar.root.set_margin_end(4);
    bar.append(&pathbar.root);
    let title = gtk::Label::builder().hexpand(true).ellipsize(gtk::pango::EllipsizeMode::Middle).visible(false).build();
    title.add_css_class("dm-split-title");
    bar.append(&title);

    let menu = gio::Menu::new();
    menu.append(Some(&tr!("action-new-tab")), Some("win.new-tab"));
    menu.append(Some(&tr!("action-restore-tab")), Some("win.restore-tab"));
    menu.append(Some(&tr!("action-new-window")), Some("win.new-window"));
    menu.append(Some(&tr!("menu-hidden")), Some("win.hidden"));
    menu.append(Some(&tr!("action-compare")), Some("win.compare"));
    menu.append(Some(&tr!("menu-search")), Some("win.search-everywhere"));
    menu.append(Some(&tr!("action-connect-server")), Some("win.connect-server"));
    let about = gio::Menu::new();
    about.append(Some(&tr!("settings-title")), Some("win.settings"));
    about.append(Some(&tr!("action-shortcuts")), Some("win.shortcuts"));
    about.append(Some(&tr!("menu-about")), Some("win.about"));
    menu.append_section(None, &about);
    let menu_btn = gtk::MenuButton::builder()
        .child(&icons::widget(draw::MENU, 16, 2.0))
        .menu_model(&menu)
        .tooltip_text(tr!("head-menu-tip"))
        .primary(true)
        .valign(gtk::Align::Center)
        .build();
    menu_btn.add_css_class("flat");
    // Abstände wie bei Knöpfen mit Systemsymbol (der eigentliche Knopf steckt im Menüknopf)
    if let Some(inner) = menu_btn.first_child() {
        inner.add_css_class("image-button");
    }
    menu_btn.update_property(&[gtk::accessible::Property::Label(&tr!("head-menu"))]);
    let search = gtk::SearchEntry::builder().width_chars(12).max_width_chars(26).build();
    search.add_css_class("dm-search");
    search.set_valign(gtk::Align::Center);
    // Tippen in der Liste (gleich welcher Tab) landet im Suchfeld
    search.set_key_capture_widget(Some(&stack));
    bar.append(&search);
    bar.append(&menu_btn);
    let header = gtk::WindowHandle::builder().child(&bar).build();

    // ─── Befehlsleiste ───
    let CommandBar { bar: cmdbar, filter_label, preview: preview_toggle, new_btn, extract, cmds, trash_cmds, sort_btn, sort_label, texts } = command_bar();

    // ─── Statuszeile ───
    let status = gtk::Label::builder().xalign(0.0).ellipsize(gtk::pango::EllipsizeMode::End).build();
    status.add_css_class("dm-status-main");
    let status2 = gtk::Label::builder().xalign(0.0).ellipsize(gtk::pango::EllipsizeMode::End).visible(false).build();
    let free = gtk::Label::new(None);
    let timing = gtk::Label::new(None);
    let statusbar = gtk::Box::new(gtk::Orientation::Horizontal, 16);
    statusbar.add_css_class("dm-statusbar");
    statusbar.append(&status);
    statusbar.append(&status2);
    statusbar.append(&free);
    let spacer = gtk::Box::new(gtk::Orientation::Horizontal, 0);
    spacer.set_hexpand(true);
    statusbar.append(&spacer);
    statusbar.append(&timing);
    // Tastenhinweise der geteilten Ansicht wie im Entwurf
    let keys = gtk::Box::new(gtk::Orientation::Horizontal, 14);
    keys.set_visible(false);
    for (key, text) in [
        ("Tab", tr!("hint-other-pane")),
        ("F3", tr!("hint-split")),
        ("Shift+F5", tr!("hint-copy-over")),
        ("Shift+F6", tr!("hint-move-over")),
    ] {
        let b = gtk::Box::new(gtk::Orientation::Horizontal, 5);
        let k = gtk::Label::new(Some(&crate::shortcuts::spell(key)));
        k.add_css_class("dm-kbd");
        k.set_valign(gtk::Align::Center);
        b.append(&k);
        b.append(&gtk::Label::new(Some(&text)));
        keys.append(&b);
    }
    statusbar.append(&keys);

    let tabbar = TabBar::new();

    let toolbar = adw::ToolbarView::new();
    toolbar.add_css_class("dm-window");
    // Tabs mit den Fensterknöpfen ganz oben, darunter die Adresse (9.1)
    toolbar.add_top_bar(&tabbar.root);
    toolbar.add_top_bar(&header);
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
        .position(crate::settings::get().sidebar_width)
        .build();
    split.add_css_class("dm-split");
    split.connect_position_notify(|p| {
        let clamped = p.position().clamp(crate::sidebar::WIDTH_MIN, crate::sidebar::WIDTH_MAX);
        if clamped != p.position() {
            p.set_position(clamped);
        } else if p.start_child().is_some_and(|c| c.is_visible()) {
            crate::settings::update(|s| s.sidebar_width = clamped);
        }
    });
    sidebar_toggle.connect_active_notify(|b| crate::settings::update(|s| s.sidebar = b.is_active()));
    sidebar_toggle.bind_property("active", &sidebar.root, "visible").bidirectional().sync_create().build();
    toolbar.set_content(Some(&split));
    toolbar.add_bottom_bar(&statusbar);
    toolbar.set_top_bar_style(adw::ToolbarStyle::Flat);

    let window = adw::ApplicationWindow::builder()
        .application(app)
        .title("openfileman")
        .default_width(crate::settings::get().width)
        .default_height(crate::settings::get().height)
        .maximized(crate::settings::get().maximized)
        .build();
    let outer = gtk::Stack::new();
    outer.set_transition_type(gtk::StackTransitionType::Crossfade);
    outer.set_transition_duration(120);
    outer.add_named(&toolbar, Some("browse"));
    let search_view = crate::search::SearchView::new();
    outer.add_named(&search_view.root, Some("search"));
    outer.set_visible_child_name("browse");
    // Darüber die Schnellansicht (5.2)
    let quick = QuickLook::new();
    let layers = gtk::Overlay::new();
    layers.set_child(Some(&outer));
    layers.add_overlay(&quick.root);
    window.set_content(Some(&layers));
    // Größe nur merken, solange das Fenster frei ist (maximiert behält die vorige)
    let remember_size = |w: &adw::ApplicationWindow| {
        if !w.is_maximized() && !w.is_fullscreen() {
            let (width, height) = w.default_size();
            if width > 0 && height > 0 {
                crate::settings::update(|s| {
                    s.width = width;
                    s.height = height;
                });
            }
        }
    };
    window.connect_default_width_notify(remember_size);
    window.connect_default_height_notify(remember_size);
    window.connect_maximized_notify(|w| crate::settings::update(|s| s.maximized = w.is_maximized()));

    let ops_toasts = toasts.clone();
    // Übertragungen ganz rechts in der Statuszeile (Entwurf)
    let transfers = crate::transfers::Panel::new(&window);
    statusbar.append(&transfers.button);
    let win = Rc::new(Win {
        window: window.clone(),
        toasts,
        stack,
        tabbar: tabbar.clone(),
        tabs: RefCell::new(Vec::new()),
        active: Cell::new(0),
        closed: RefCell::new(Vec::new()),
        sidebar: sidebar.clone(),
        preview: preview.clone(),
        preview_on: Cell::new(crate::settings::get().preview),
        room: Cell::new(Room::Wide),
        sort_label,
        texts,
        preview_toggle,
        sidebar_toggle: sidebar_toggle.clone(),
        pathbar: pathbar.clone(),
        title,
        search: search.clone(),
        back,
        forward,
        up: up.clone(),
        reload: reload.clone(),
        status,
        status2,
        keys,
        free,
        timing,
        filter_label,
        new_btn,
        extract,
        cmds,
        trash_cmds,
        sort_btn,
        transfers,
        clip_files: Cell::new(crate::fileops::clipboard_has_files(&window.clipboard())),
        ops: crate::fileops::Ctx { window: window.clone(), toasts: ops_toasts },
        shown: RefCell::new(None),
        outer,
        search_view,
        search_locked: RefCell::new(Vec::new()),
        quick,
        typed: Cell::new(None),
        quick_at: Cell::new(0),
    });
    let w = Rc::downgrade(&win);
    win.quick.connect(move |e| {
        let Some(w) = w.upgrade() else { return };
        match e {
            QuickEvent::Step(by) => w.quick_step(by),
            QuickEvent::Close => w.close_quick(),
            QuickEvent::Open => {
                let target = w.quick_subject().map(|s| (s.file, s.entry.is_dir()));
                w.close_quick();
                if w.search_open() {
                    w.search_view.open_selected();
                } else if let Some((file, dir)) = target {
                    w.pane().open(file, dir);
                }
            }
        }
    });
    // In der Liste getippt (landet im Suchfeld): Zeitpunkt merken, siehe Leertaste
    let w = Rc::downgrade(&win);
    search.connect_changed(move |s| {
        if let Some(w) = w.upgrade() {
            w.typed.set((!s.text().is_empty()).then(std::time::Instant::now));
        }
    });
    // Dateibefehle nicht, solange in ein Textfeld geschrieben wird (Entf, F2, Strg+Z gehören dann dem Feld)
    let w = Rc::downgrade(&win);
    window.connect_focus_widget_notify(move |_| {
        if let Some(w) = w.upgrade() {
            w.update_file_actions();
        }
    });
    // Letztes Fenster schließen, während noch kopiert wird: erst fragen
    let confirmed = Rc::new(Cell::new(false));
    window.connect_close_request(move |w| {
        let last = w.application().is_none_or(|a| a.windows().iter().filter(|w| !crate::chooser::is_chooser(*w)).count() <= 1);
        if confirmed.get() || !last || !crate::fileops::busy() {
            return glib::Propagation::Proceed;
        }
        let (w2, c2) = (w.clone(), confirmed.clone());
        crate::fileops::confirm_quit(w, move || {
            c2.set(true);
            // Im Hintergrundbetrieb endet das Programm nicht und bräche sie sonst nicht ab
            if crate::service::background() {
                crate::fileops::shutdown();
            }
            w2.close();
        });
        glib::Propagation::Stop
    });
    let w = Rc::downgrade(&win);
    window.clipboard().connect_changed(move |c| {
        if let Some(w) = w.upgrade() {
            w.clip_files.set(crate::fileops::clipboard_has_files(c));
            w.update_file_actions();
        }
    });
    // Ablegen in diesem Fenster (2.3): das Ergebnis markiert der Bereich, der das Ziel zeigt
    let w = Rc::downgrade(&win);
    crate::dnd::register_window(&window, move |uris, dest, how| {
        let Some(w) = w.upgrade() else { return };
        let active = w.pane();
        let panes = w.all_panes();
        let target = std::iter::once(active.clone())
            .chain(panes.iter().cloned())
            .find(|p| p.location().equal(&dest))
            .unwrap_or(active);
        crate::fileops::drop_files(&w.ops, &target, panes, uris, &dest, how);
    });
    let w = Rc::downgrade(&win);
    crate::fileops::connect_undo_changed(move || {
        if let Some(w) = w.upgrade() {
            w.update_file_actions();
        }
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
    sidebar.connect_notify(move |text| {
        if let Some(w) = w.upgrade() {
            w.ops.toast(text);
        }
    });
    // Ort wird ausgehängt (oder ist weg): Bereiche dort in den persönlichen Ordner
    let w = Rc::downgrade(&win);
    sidebar.connect_leave(move |root| {
        let Some(w) = w.upgrade() else { return };
        for p in w.all_panes() {
            let loc = p.location();
            if loc.equal(root) || loc.has_prefix(root) {
                p.navigate(gio::File::for_path(glib::home_dir()));
            }
        }
    });
    let w = Rc::downgrade(&win);
    sidebar.connect_aside(move |root| {
        let home = gio::File::for_path(glib::home_dir());
        let mut left = Vec::new();
        for p in w.upgrade().map(|w| w.all_panes()).unwrap_or_default() {
            let loc = p.location();
            let inside = if loc.equal(root) { Some(std::path::PathBuf::new()) } else { root.relative_path(&loc) };
            if let Some(inside) = inside {
                p.navigate(home.clone());
                left.push((Rc::downgrade(&p), inside));
            }
        }
        Box::new(move |root, keep| {
            for (p, inside) in left {
                // Wer inzwischen woanders ist, bleibt dort
                if let Some(p) = p.upgrade().filter(|p| p.location().equal(&home)) {
                    p.navigate(if !keep || inside.as_os_str().is_empty() { root.clone() } else { root.resolve_relative_path(inside) });
                }
            }
        })
    });
    let w = Rc::downgrade(&win);
    sidebar.connect_connect(move || {
        if let Some(w) = w.upgrade() {
            gio::prelude::ActionGroupExt::activate_action(&w.window, "connect-server", None);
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
        let Some(w) = w.upgrade() else { return };
        let in_list = |w: &Win| gtk::prelude::GtkWindowExt::focus(&w.window).is_some_and(|f| f.is_ancestor(&w.stack));
        let typing_in_list = in_list(&w);
        w.pane().set_filter_text(&s.text());
        if typing_in_list {
            // Kein Treffer mehr: GTK gäbe den Fokus an den nächstbesten Bereich, Weitertippen ginge ins Leere.
            // Dann geht es im Suchfeld weiter (auch die Rücktaste löscht dort).
            let w = Rc::downgrade(&w);
            glib::timeout_add_local_once(std::time::Duration::from_millis(30), move || {
                if let Some(w) = w.upgrade()
                    && !w.search.text().is_empty()
                    && w.pane().status().shown == 0
                {
                    w.search.grab_focus();
                    w.search.set_position(-1);
                }
            });
        }
    });
    // Enter im Ordner-Suchfeld: mit diesem Text überall suchen
    let w = Rc::downgrade(&win);
    search.connect_activate(move |s| {
        if let Some(w) = w.upgrade() {
            let t = s.text().to_string();
            w.open_search(Some(&t));
        }
    });
    let w = Rc::downgrade(&win);
    win.search_view.connect_close(move || {
        if let Some(w) = w.upgrade() {
            w.close_search();
        }
    });
    let w = Rc::downgrade(&win);
    win.search_view.connect_open_dir(move |dir, mark| {
        if let Some(w) = w.upgrade() {
            w.close_search();
            let pane = w.pane();
            pane.navigate(dir);
            if let Some(m) = mark {
                pane.select_names(vec![m.into()]);
            }
            pane.focus_list();
        }
    });
    let w = Rc::downgrade(&win);
    win.search_view.connect_quick(move || {
        if let Some(w) = w.upgrade() {
            w.open_quick();
            w.test_quick_keys();
        }
    });
    let w = Rc::downgrade(&win);
    win.search_view.connect_rows(move |still_there| {
        if let Some(w) = w.upgrade() {
            if still_there { w.sync_quick() } else { w.close_quick() }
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
    let w = Rc::downgrade(&win);
    tabbar.connect_move(move |from, to| {
        if let Some(w) = w.upgrade() {
            w.move_tab(from, to);
        }
    });
    let w = Rc::downgrade(&win);
    tabbar.connect_detach(move |i| {
        if let Some(w) = w.upgrade() {
            w.detach_tab(i);
        }
    });
    let w = Rc::downgrade(&win);
    tabbar.connect_receive(move |root, at| {
        if let Some(w) = w.upgrade() {
            w.receive_tab(&root, at);
        }
    });
    let w = Rc::downgrade(&win);
    tabbar.connect_location(move |i| {
        let w = w.upgrade()?;
        let tab = w.tabs.borrow().get(i).cloned()?;
        Some(tab.active_panel().pane.location())
    });

    let own = [crate::settings::start_folder()];
    let start = if start.is_empty() { &own[..] } else { start };
    for (i, f) in start.iter().enumerate() {
        win.add_tab(f.clone(), i, false);
    }
    win.select(0);

    // Ein eigener Tab, irgendwo im Fenster losgelassen, bleibt einfach (sonst löste er sich in ein neues Fenster, 9.3)
    let keep = gtk::DropTarget::new(glib::BoxedAnyObject::static_type(), gtk::gdk::DragAction::MOVE);
    let w = Rc::downgrade(&win);
    keep.connect_accept(move |_, _| w.upgrade().is_some_and(|w| w.tabbar.owns_drag()));
    keep.connect_enter(|_, _, _| {
        crate::tabs::drag_over(true);
        gtk::gdk::DragAction::MOVE
    });
    keep.connect_motion(|_, _, _| {
        crate::tabs::drag_over(true);
        gtk::gdk::DragAction::MOVE
    });
    keep.connect_leave(|_| crate::tabs::drag_over(false));
    keep.connect_drop(|_, _, _, _| {
        crate::tabs::keep_drop();
        true
    });
    layers.add_css_class("dm-tab-home");
    layers.add_controller(keep);

    add_actions(&win);
    win.refresh();
    watch_width(&win);
    WINDOWS.with(|w| w.borrow_mut().push(win.clone()));
    if !id.is_empty() {
        window.set_startup_id(id);
    }
    window.present();
    win.pane().focus_list();

    let w = Rc::downgrade(&win);
    crate::dnd::test_drop(&window, move |i| {
        let w = w.upgrade()?;
        let tab = w.tabs.borrow().get(i).cloned()?;
        Some(tab.active_panel().pane.location())
    });
    win.tabbar.test_drag();
    win.update_restore();
    // Mehrere mit „|“ getrennt
    if let Ok(names) = std::env::var("DM_MARKIEREN")
        && names.contains('|')
    {
        win.pane().select_names(names.split('|').map(OsString::from).collect());
    } else if let Some(name) = std::env::var_os("DM_MARKIEREN") {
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
    crate::progress::sample(&window);
    if let Some(path) = std::env::var_os("DM_SCHNAPPSCHUSS") {
        snapshot_and_quit(&window, path.into());
    }
    win
}

/// Platz im Fenster. Die Schwellen gelten für die übliche Schrift und wachsen mit ihr (Einheit „sp“).
#[derive(Clone, Copy, PartialEq)]
enum Room {
    Wide,
    /// Ohne Vorschau und Tastenhinweise, z. B. halber Bildschirm
    Half,
    /// Dazu Befehle nur als Symbole
    Small,
}

const HALF: u32 = 1040;
const SMALL: u32 = 920;
/// Schmaler geht das Fenster nicht.
const MIN_WIDTH: i32 = 680;
const MIN_HEIGHT: i32 = 420;

/// Fensterbreite beobachten und die Leisten anpassen. Mit den Haltepunkten gilt die feste Mindestgröße, nicht mehr die Summe
/// aller Teile: was hier nicht schrumpfen kann, würde abgeschnitten (Prüfhilfe `DM_MASSE`).
fn watch_width(win: &Rc<Win>) {
    crate::access::on_text_scale(&win.window, |w| w.set_size_request(crate::access::scaled(MIN_WIDTH), MIN_HEIGHT));
    // Es gilt immer nur einer, der zuletzt angefügte passende
    for (width, room) in [(HALF, Room::Half), (SMALL, Room::Small)] {
        let condition = adw::BreakpointCondition::new_length(adw::BreakpointConditionLengthType::MaxWidth, f64::from(width), adw::LengthUnit::Sp);
        let point = adw::Breakpoint::new(condition);
        let w = Rc::downgrade(win);
        point.connect_apply(move |_| {
            if let Some(w) = w.upgrade() {
                w.set_room(room);
            }
        });
        let w = Rc::downgrade(win);
        point.connect_unapply(move |_| {
            if let Some(w) = w.upgrade() {
                w.set_room(Room::Wide);
            }
        });
        win.window.add_breakpoint(point);
    }
}

impl Win {
    fn set_room(&self, room: Room) {
        if self.room.replace(room) == room {
            return;
        }
        for t in &self.texts {
            t.set_visible(room != Room::Small);
        }
        self.show_sort_texts();
        self.pathbar.set_narrow(room != Room::Wide);
        self.search_view.set_narrow(room != Room::Wide, room == Room::Small);
        self.refresh();
    }

    /// „Sortieren“ und „Filter“ ausgeschrieben? Die Befehle im Papierkorb sind länger, dort weichen sie früher.
    fn show_sort_texts(&self) {
        let on = match self.room.get() {
            Room::Wide => true,
            Room::Half => !self.pane().is_trash(),
            Room::Small => false,
        };
        self.sort_label.set_visible(on);
        self.filter_label.set_visible(on);
    }

    fn tab(&self) -> Rc<Tab> {
        self.tabs.borrow()[self.active.get()].clone()
    }

    /// Tab und Bereich, die diesen Ordner zeigen; der aktive Tab zuerst.
    fn find_place(&self, dir: &gio::File) -> Option<(usize, usize)> {
        let tabs = self.tabs.borrow();
        let active = self.active.get();
        std::iter::once(active).chain((0..tabs.len()).filter(|i| *i != active)).find_map(|i| {
            let tab = tabs.get(i)?;
            let shows = |p: &Rc<Panel>| p.pane.location().equal(dir);
            let first = tab.active_index();
            let panels = tab.panels();
            let at = if panels.get(first).is_some_and(shows) { first } else { panels.iter().position(shows)? };
            Some((i, at))
        })
    }

    /// Namen in einem Bereich markieren; was sie verbergen könnte, wird aufgehoben.
    fn mark_place(&self, pane: &Rc<Pane>, (_, names, hidden): &Place) {
        if names.is_empty() {
            return;
        }
        pane.set_filter_text("");
        pane.set_kind_filter(dm_core::KindFilter::All);
        if *hidden {
            pane.reveal_hidden();
        }
        pane.select_names(names.clone());
        self.refresh();
    }

    fn search_open(&self) -> bool {
        self.outer.visible_child_name().as_deref() == Some("search")
    }

    /// Sofortsuche zeigen; `text`: Suchtext übernehmen (Enter im Ordner-Suchfeld).
    fn open_search(&self, text: Option<&str>) {
        let pane = self.pane();
        // lokale Ordner und eingebundene Netzlaufwerke (gvfs zeigt sie auch als Pfad)
        let loc = pane.location();
        let here = loc.path().filter(|p| loc.is_native() || p.starts_with(dm_core::index::gvfs_dir()));
        let ctx = crate::search::Context { here, hidden: pane.show_hidden() };
        if !self.search_open() {
            self.lock_actions(&["search-everywhere", "new-window", "settings", "shortcuts", "about"]);
            self.outer.set_visible_child_name("search");
        }
        self.search_view.present(ctx, text);
    }

    fn close_search(&self) {
        if !self.search_open() {
            return;
        }
        self.outer.set_visible_child_name("browse");
        self.unlock_actions();
        self.refresh();
        self.pane().focus_list();
    }

    /// Fensteraktionen sperren, bis auf die, die mit dem Ordner nichts zu tun haben (`keep`).
    fn lock_actions(&self, keep: &[&str]) {
        let mut locked = Vec::new();
        for name in self.window.list_actions() {
            if keep.contains(&name.as_str()) {
                continue;
            }
            if let Some(a) = self.window.lookup_action(&name).and_downcast::<gio::SimpleAction>()
                && a.is_enabled()
            {
                a.set_enabled(false);
                locked.push(name.to_string());
            }
        }
        self.search_locked.replace(locked);
    }

    fn unlock_actions(&self) {
        for name in self.search_locked.take() {
            if let Some(a) = self.window.lookup_action(&name).and_downcast::<gio::SimpleAction>() {
                a.set_enabled(true);
            }
        }
    }

    // ─── Schnellansicht (5.2) ─────────────────────────────────────────────────

    /// Was die Schnellansicht zeigen soll: der markierte Eintrag, bei mehreren der gerade gewählte davon.
    fn quick_subject(&self) -> Option<Subject> {
        if self.search_open() {
            return self.search_view.quick_subject();
        }
        let pane = self.pane();
        let n = pane.selected_count() as u32;
        let at = if n > 1 { self.quick_at.get().min(n - 1) } else { 0 };
        let (file, entry, pos) = pane.selected_at(at)?;
        let position = if n > 1 {
            (tr!("quick-position", at = at + 1, n = n), tr!("quick-of-selected"))
        } else {
            let place = folder_name(&pane.location());
            (tr!("quick-position", at = pos + 1, n = pane.status().shown), tr!("quick-of-folder", name = place))
        };
        Some(Subject { file, entry, position })
    }

    /// Öffnen (Leertaste in der Liste oder auf einem Treffer der Sofortsuche).
    fn open_quick(&self) {
        if self.quick.is_open() {
            return;
        }
        self.quick_at.set(0);
        let Some(subject) = self.quick_subject() else { return };
        if self.search_open() {
            // Das meiste ist schon gesperrt
            self.enable_search_rest(false);
            self.search_view.set_quick(true);
        } else {
            self.lock_actions(&["new-window", "about"]);
        }
        // Tab bleibt in der Schnellansicht
        self.outer.set_can_focus(false);
        self.quick.show(subject);
    }

    fn close_quick(&self) {
        if !self.quick.is_open() {
            return;
        }
        self.quick.close();
        self.outer.set_can_focus(true);
        if self.search_open() {
            self.enable_search_rest(true);
            self.search_view.set_quick(false);
            return;
        }
        self.unlock_actions();
        self.refresh();
        self.pane().focus_selected();
    }

    /// Was in der Sofortsuche noch geht, in der Schnellansicht darüber aber nicht.
    fn enable_search_rest(&self, on: bool) {
        for name in ["search-everywhere", "settings", "shortcuts"] {
            if let Some(a) = self.window.lookup_action(name).and_downcast::<gio::SimpleAction>() {
                a.set_enabled(on);
            }
        }
    }

    /// Prüfhilfe: Tasten in der Schnellansicht der Reihe nach, z. B. DM_SCHNELLTASTEN="Right,plus,r,R"
    fn test_quick_keys(&self) {
        let Some(keys) = crate::fileops::test_env("DM_SCHNELLTASTEN") else { return };
        for (i, name) in keys.split(',').map(|k| k.trim().to_string()).enumerate() {
            let q = self.quick.clone();
            glib::timeout_add_local_once(std::time::Duration::from_millis(500 + 300 * i as u64), move || {
                let Some(key) = gtk::gdk::Key::from_name(&name) else { return eprintln!("Taste {name}?") };
                let shift = if key == gtk::gdk::Key::R { gtk::gdk::ModifierType::SHIFT_MASK } else { gtk::gdk::ModifierType::empty() };
                q.key(key, shift);
            });
        }
    }

    /// Nächste oder vorige Datei: die Markierung wandert mit; sind mehrere markiert, nur durch diese.
    fn quick_step(&self, by: i32) {
        if self.search_open() {
            self.search_view.step(by.into());
            return self.sync_quick();
        }
        let pane = self.pane();
        let n = pane.selected_count() as u32;
        if n > 1 {
            let at = self.quick_at.get().min(n - 1).saturating_add_signed(by).min(n - 1);
            self.quick_at.set(at);
        } else {
            pane.select_neighbour(by);
        }
        self.sync_quick();
    }

    /// Anzeige an Auswahl und Liste angleichen; ist nichts mehr markiert (Datei gelöscht), schließen.
    fn sync_quick(&self) {
        match self.quick_subject() {
            Some(s) => self.quick.show(s),
            None => self.close_quick(),
        }
    }

    /// Leertaste in der Liste; `false`: GTK macht weiter.
    fn space_in_list(self: &Rc<Self>) -> bool {
        // Mitten im getippten Suchtext („Protokoll Jahres…“) ist sie ein Leerzeichen
        if self.typed.get().is_some_and(|t| t.elapsed() < TYPING) {
            let mut end = -1;
            self.search.insert_text(" ", &mut end);
            self.search.set_position(-1);
            return true;
        }
        if self.pane().selected_count() == 0 {
            // GTK markiert damit den Eintrag mit dem Fokus, den dann zeigen
            let w = Rc::downgrade(self);
            glib::idle_add_local_once(move || {
                if let Some(w) = w.upgrade() {
                    w.open_quick();
                }
            });
            return false;
        }
        self.open_quick();
        true
    }

    /// Der aktive Bereich des aktiven Tabs; auf ihn wirken Kopf-, Befehls- und Seitenleiste.
    fn pane(&self) -> Rc<Pane> {
        self.tab().active_panel().pane.clone()
    }

    /// Neuer Bereich mit allen Verbindungen zum Fenster.
    fn new_panel(self: &Rc<Self>, location: gio::File) -> Rc<Panel> {
        let t = self.toasts.clone();
        let pane = Pane::new(location, move |msg| crate::access::toast(&t, adw::Toast::new(msg)));
        let w = Rc::downgrade(self);
        let p = Rc::downgrade(&pane);
        pane.connect_changed(move || {
            if let (Some(w), Some(p)) = (w.upgrade(), p.upgrade()) {
                w.pane_changed(&p);
            }
        });
        // Rechtsklick: Kontextmenü (2.4)
        let (w, p) = (Rc::downgrade(self), Rc::downgrade(&pane));
        pane.connect_context(move |widget, x, y, on_item| {
            if let (Some(w), Some(p)) = (w.upgrade(), p.upgrade()) {
                w.activate_pane(&p);
                w.update_file_actions();
                crate::contextmenu::popup(&w.ops, &p, widget, x, y, on_item);
            }
        });
        // Netzort nicht erreichbar (Phase 3): Hinweis wie im Entwurf, mit „Erneut versuchen“
        let (t, p) = (self.toasts.clone(), Rc::downgrade(&pane));
        pane.connect_offline(move |text| {
            let toast = adw::Toast::builder().title(text).button_label(tr!("action-retry")).timeout(10).build();
            let p = p.clone();
            toast.connect_button_clicked(move |_| {
                if let Some(p) = p.upgrade() {
                    p.reload();
                }
            });
            crate::access::toast(&t, toast);
        });
        let w = Rc::downgrade(self);
        pane.connect_open_tab(move |f| {
            if let Some(w) = w.upgrade() {
                w.add_tab(f, w.active.get() + 1, false);
            }
        });
        let panel = Panel::new(pane.clone());

        // Fokus oder Klick in einen Bereich macht ihn zum aktiven
        let focus = gtk::EventControllerFocus::new();
        let (w, p) = (Rc::downgrade(self), Rc::downgrade(&pane));
        focus.connect_enter(move |_| {
            if let (Some(w), Some(p)) = (w.upgrade(), p.upgrade()) {
                w.activate_pane(&p);
            }
        });
        panel.root.add_controller(focus);
        let click = gtk::GestureClick::builder().button(0).propagation_phase(gtk::PropagationPhase::Capture).build();
        let (w, p) = (Rc::downgrade(self), Rc::downgrade(&pane));
        click.connect_pressed(move |_, _, _, _| {
            if let (Some(w), Some(p)) = (w.upgrade(), p.upgrade()) {
                w.activate_pane(&p);
            }
        });
        panel.root.add_controller(click);

        // Tab in der Liste: zum anderen Bereich (nur geteilt; sonst wie gewohnt weiter im Fokus)
        let keys = gtk::EventControllerKey::new();
        keys.set_propagation_phase(gtk::PropagationPhase::Capture);
        let w = Rc::downgrade(self);
        keys.connect_key_pressed(move |_, key, _, mods| {
            use gtk::gdk::{Key, ModifierType as M};
            // Leertaste: Schnellansicht (nicht in Textfeldern wie Umbenennen)
            if matches!(key, Key::space | Key::KP_Space)
                && (mods & (M::SHIFT_MASK | M::CONTROL_MASK | M::ALT_MASK | M::SUPER_MASK)).is_empty()
                && let Some(w) = w.upgrade()
                && !gtk::prelude::GtkWindowExt::focus(&w.window).is_some_and(|f| f.is::<gtk::Text>())
                && w.space_in_list()
            {
                return glib::Propagation::Stop;
            }
            let tab_key = matches!(key, Key::Tab | Key::ISO_Left_Tab | Key::KP_Tab);
            if tab_key
                && (mods - M::SHIFT_MASK).is_empty()
                && let Some(w) = w.upgrade()
                && w.switch_pane()
            {
                return glib::Propagation::Stop;
            }
            glib::Propagation::Proceed
        });
        pane.root.add_controller(keys);
        panel
    }

    /// Neuer Tab an Position `at`; `activate`: gleich dorthin wechseln, sonst im Hintergrund öffnen.
    fn add_tab(self: &Rc<Self>, location: gio::File, at: usize, activate: bool) {
        let tab = Tab::new(self.new_panel(location));
        self.stack.add_child(&tab.root);
        let at = at.min(self.tabs.borrow().len());
        let had = !self.tabs.borrow().is_empty();
        self.tabs.borrow_mut().insert(at, tab.clone());
        self.tabbar.insert(at);
        if had && at <= self.active.get() {
            self.active.set(self.active.get() + 1);
        }
        self.update_tab(&tab);
        if activate {
            self.select(at);
        } else {
            self.tabbar.set_active(self.active.get());
        }
    }

    fn select(&self, index: usize) {
        let Some(tab) = self.tabs.borrow().get(index).cloned() else { return };
        self.active.set(index);
        self.stack.set_visible_child(&tab.root);
        self.tabbar.set_active(index);
        self.refresh();
        self.pane().focus_list();
    }

    /// Tab schließen; der letzte schließt das Fenster. Danach ist der rechte Nachbar aktiv (wie im Browser).
    fn close_tab(&self, index: usize) {
        let n = self.tabs.borrow().len();
        if index >= n {
            return;
        }
        if n == 1 {
            self.window.close();
            return;
        }
        let state = self.remove_tab(index);
        {
            let mut closed = self.closed.borrow_mut();
            closed.push(ClosedTab { at: index, state });
            if closed.len() > CLOSED_MAX {
                closed.remove(0);
            }
        }
        self.update_restore();
    }

    /// Tab `index` aus Fenster und Leiste nehmen (nicht den letzten); danach ist der rechte Nachbar aktiv.
    fn remove_tab(&self, index: usize) -> TabState {
        let n = self.tabs.borrow().len();
        let tab = self.tabs.borrow_mut().remove(index);
        let state = TabState::of(&tab);
        self.stack.remove(&tab.root);
        self.tabbar.remove(index);
        let active = self.active.get();
        let next = if index < active { active - 1 } else { active.min(n - 2) };
        self.active.set(next);
        self.select(next);
        state
    }

    /// Tab an Stelle `at` aus einem gemerkten Zustand aufbauen und zeigen.
    fn insert_state(self: &Rc<Self>, state: TabState, at: usize) {
        let Some(first) = state.panes.first() else { return };
        let at = at.min(self.tabs.borrow().len());
        self.add_tab(first.location.clone(), at, false);
        let Some(tab) = self.tabs.borrow().get(at).cloned() else { return };
        self.apply_state(&tab, state);
        self.select(at);
    }

    /// Gemerkten Zustand auf einen frischen Tab übertragen, der schon am Ort des ersten Bereichs steht.
    fn apply_state(self: &Rc<Self>, tab: &Rc<Tab>, state: TabState) {
        let mut panes = state.panes.into_iter();
        let Some(first) = panes.next() else { return };
        adopt(&tab.active_panel().pane, first);
        if let Some(second) = panes.next() {
            let panel = self.new_panel(second.location.clone());
            adopt(&panel.pane, second);
            tab.split(panel);
            tab.activate(state.active);
        }
        self.update_tab(tab);
    }

    /// Tab `index` außerhalb aller Fenster losgelassen (9.3): er kommt in ein neues Fenster.
    fn detach_tab(self: &Rc<Self>, index: usize) {
        if self.tabs.borrow().len() < 2 || index >= self.tabs.borrow().len() {
            return;
        }
        let Some(app) = self.window.application().and_downcast::<adw::Application>() else { return };
        let state = self.remove_tab(index);
        let first = state.panes[0].location.clone();
        let win = open_window(&app, std::slice::from_ref(&first), "");
        // Verlauf, Ansicht und geteilte Ansicht kommen mit
        let Some(tab) = win.tabs.borrow().first().cloned() else { return };
        win.apply_state(&tab, state);
        win.refresh();
        win.pane().focus_list();
    }

    /// Tab eines anderen Fensters auf der Tableiste losgelassen (9.3): er wandert an Stelle `at`. War er dort der
    /// einzige, schließt sich das andere Fenster.
    fn receive_tab(self: &Rc<Self>, root: &gtk::Box, at: usize) {
        let open: Vec<Rc<Win>> = WINDOWS.with(|w| w.borrow().clone());
        let Some((from, index)) = open.iter().filter(|w| !Rc::ptr_eq(w, self)).find_map(|w| Some((w.clone(), w.tabbar.position(root)?)))
        else {
            return;
        };
        let state = if from.tabs.borrow().len() < 2 {
            let state = from.tabs.borrow().first().map(|t| TabState::of(t));
            from.window.close();
            state
        } else {
            Some(from.remove_tab(index))
        };
        if let Some(state) = state {
            self.insert_state(state, at);
            // Unter GNOME/Wayland bleibt der Fokus trotzdem beim anderen Fenster (keine Erlaubnis, sich vorzudrängen)
            self.window.present();
        }
    }

    /// Zuletzt geschlossenen Tab wieder öffnen (Strg+Umschalt+T): an seiner alten Stelle, mit Verlauf und,
    /// war er geteilt, mit beiden Bereichen.
    fn restore_tab(self: &Rc<Self>) {
        let Some(c) = self.closed.borrow_mut().pop() else { return };
        self.update_restore();
        self.insert_state(c.state, c.at);
    }

    /// „Tab wiederherstellen“ nur anbieten, wenn einer geschlossen wurde (nicht während der Sofortsuche,
    /// die die Aktionen selbst sperrt und wieder freigibt).
    fn update_restore(&self) {
        if self.search_open() {
            return;
        }
        if let Some(a) = self.window.lookup_action("restore-tab").and_downcast::<gio::SimpleAction>() {
            a.set_enabled(!self.closed.borrow().is_empty());
        }
    }

    /// Tab von `from` nach `to` verschieben (Ziehen, Strg+Umschalt+Bild↑/↓); der aktive bleibt aktiv.
    fn move_tab(&self, from: usize, to: usize) {
        let n = self.tabs.borrow().len();
        if from >= n || to >= n || from == to {
            return;
        }
        let active = self.tab();
        {
            let mut tabs = self.tabs.borrow_mut();
            let t = tabs.remove(from);
            tabs.insert(to, t);
        }
        self.tabbar.reorder(from, to);
        let i = self.tabs.borrow().iter().position(|t| Rc::ptr_eq(t, &active)).unwrap_or(0);
        self.active.set(i);
        self.tabbar.set_active(i);
    }

    fn cycle_tab(&self, step: isize) {
        let n = self.tabs.borrow().len() as isize;
        let next = (self.active.get() as isize + step).rem_euclid(n);
        self.select(next as usize);
    }

    /// Geteilte Ansicht im aktiven Tab an oder aus (F3). An: rechts ein zweiter Bereich (dort, wo zuletzt
    /// einer geschlossen wurde, sonst am selben Ort, mit denselben Ansichtseinstellungen); der bisherige
    /// bleibt aktiv. Aus: der aktive Bereich bleibt.
    fn set_split(self: &Rc<Self>, on: bool) {
        let tab = self.tab();
        if tab.is_split() == on {
            return;
        }
        if on {
            let current = self.pane();
            // Prüfhilfe DM_RECHTS: Ort des rechten Bereichs
            let at = crate::fileops::test_env("DM_RECHTS").map(|p| gio::File::for_commandline_arg(&p));
            let panel = self.new_panel(at.unwrap_or_else(|| tab.next_location()));
            panel.pane.set_show_hidden(current.show_hidden());
            let (col, desc) = current.sort_state();
            panel.pane.set_sort(col, desc);
            panel.pane.set_view_mode(current.view_mode());
            tab.split(panel);
        } else {
            tab.unsplit();
        }
        self.update_tab(&tab);
        self.refresh();
        self.pane().focus_list();
    }

    /// Tab: in den anderen Bereich; `false`, wenn nicht geteilt.
    fn switch_pane(&self) -> bool {
        let tab = self.tab();
        if !tab.is_split() {
            return false;
        }
        let other = 1 - tab.active_index();
        tab.panels()[other].pane.focus_list();
        // Fokus-Signal macht ihn aktiv; falls die Liste den Fokus schon hatte, hier sicherstellen
        if tab.activate(other) {
            self.update_tab(&tab);
            self.refresh();
        }
        true
    }

    fn activate_pane(&self, pane: &Rc<Pane>) {
        let tab = self.tab();
        if let Some(i) = tab.contains(pane)
            && tab.activate(i)
        {
            self.update_tab(&tab);
            self.refresh();
        }
    }

    fn pane_changed(&self, pane: &Rc<Pane>) {
        let Some(tab) = self.tabs.borrow().iter().find(|t| t.contains(pane).is_some()).cloned() else { return };
        tab.compare.schedule();
        for p in tab.panels() {
            p.sync();
        }
        self.update_tab(&tab);
        if Rc::ptr_eq(&tab, &self.tab()) {
            self.refresh();
        }
    }

    /// Reiter beschriften: Ort des aktiven Bereichs.
    fn update_tab(&self, tab: &Rc<Tab>) {
        let Some(i) = self.tabs.borrow().iter().position(|t| Rc::ptr_eq(t, tab)) else { return };
        let loc = tab.active_panel().pane.location();
        self.tabbar.set_tab(i, &folder_name(&loc), &loc.parse_name(), place_icon(&loc));
    }

    /// Kopfleiste, Befehlsleiste und Statuszeile an den Zustand des aktiven Bereichs angleichen.
    fn refresh(&self) {
        let tab = self.tab();
        let split = tab.is_split();
        let pane = self.pane();
        let loc = pane.location();
        // Der Baum zeigt versteckte Ordner wie die Liste des aktiven Bereichs (vor dem Aufklappen zum Ort)
        self.sidebar.set_show_hidden(pane.show_hidden());
        let moved = !self
            .shown
            .borrow()
            .as_ref()
            .is_some_and(|(p, l)| std::ptr::eq(*p, Rc::as_ptr(&pane)) && l.equal(&loc));
        let name = folder_name(&loc);
        if moved {
            *self.shown.borrow_mut() = Some((Rc::as_ptr(&pane), loc.clone()));
            crate::settings::update(|s| s.last_folder = loc.uri().to_string());
            self.pathbar.set_location(&loc);
            self.sidebar.set_location(&loc);
            // Jeder Bereich hat seinen Suchtext; nach einem Ordnerwechsel ist er leer
            self.search.set_text(&pane.filter_text());
            self.window.set_title(Some(&name));
        }
        // Geteilt wie im Entwurf: Titel „links ⇄ rechts“ statt der Pfadleiste, „Hoch“ je Bereich
        self.pathbar.root.set_visible(!split);
        self.title.set_visible(split);
        self.up.set_visible(!split);
        self.reload.set_visible(!split);
        let panes: Vec<Rc<Pane>> = tab.panels().iter().map(|p| p.pane.clone()).collect();
        if split {
            self.title.set_text(&format!("{} ⇄ {}", folder_name(&panes[0].location()), folder_name(&panes[1].location())));
            self.search.set_placeholder_text(Some(&tr!("head-search-split")));
        } else {
            let hint = if pane.is_trash_root() { tr!("head-search-trash") } else { tr!("head-search", name = name.as_str()) };
            self.search.set_placeholder_text(Some(&hint));
        }
        if let Some(t) = self.search.placeholder_text() {
            crate::access::name(&self.search, &t);
        }
        // Befehlsleiste: im Papierkorb nur, was dort geht
        let trash = pane.is_trash();
        if self.trash_cmds.is_visible() != trash {
            self.cmds.set_visible(!trash);
            self.trash_cmds.set_visible(trash);
            self.show_sort_texts();
        }
        let columns = if pane.is_trash_root() { "trash" } else { "" };
        if self.sort_btn.widget_name() != columns {
            self.sort_btn.set_widget_name(columns);
            self.sort_btn.set_menu_model(Some(&sort_menu(pane.is_trash_root())));
        }
        self.back.set_sensitive(pane.can_go_back());
        self.forward.set_sensitive(pane.can_go_forward());
        self.up.set_sensitive(loc.parent().is_some());
        self.sync_action_states();

        let s = pane.status();
        if split {
            // Wie im Entwurf: „Links: …“ und „Rechts: …“, der aktive in voller Schrift
            for (i, label) in [&self.status, &self.status2].into_iter().enumerate() {
                let status = status_text(&panes[i]);
                label.set_text(&if i == 0 { tr!("status-left", status = status) } else { tr!("status-right", status = status) });
                if i == tab.active_index() {
                    label.add_css_class("dm-status-main");
                } else {
                    label.remove_css_class("dm-status-main");
                }
            }
        } else {
            self.status.set_text(&status_text(&pane));
            self.status.add_css_class("dm-status-main");
        }
        self.status2.set_visible(split);
        self.keys.set_visible(split && self.room.get() == Room::Wide);
        self.free.set_visible(!split);
        self.timing.set_visible(!split);
        self.free.set_text(&match (pane.trash_bytes(), s.free) {
            (Some(b), _) if s.total > 0 => tr!("status-trash", size = glib::format_size(b).as_str()),
            (None, Some(f)) => tr!("status-free", size = glib::format_size(f).as_str()),
            _ => String::new(),
        });
        self.timing.set_text(&match (s.loading, s.elapsed) {
            (true, _) => tr!("status-loading"),
            (false, Some(e)) => tr!("status-read", ms = e.as_millis()),
            _ => String::new(),
        });
        let kind = pane.kind_filter();
        self.filter_label.set_text(&if kind == KindFilter::All { tr!("bar-filter") } else { kind.label() });

        // Vorschau: geteilt nicht (der Entwurf zeigt dort keine; die Bereiche brauchen die Breite)
        let room = self.room.get() == Room::Wide;
        let want = self.preview_on.get() && !split && room;
        if self.preview.is_active() != want {
            self.preview.set_active(want);
        }
        self.preview_toggle.set_sensitive(!split && room);
        self.preview_toggle.set_tooltip_text(Some(&if split {
            tr!("bar-preview-split")
        } else if !room {
            tr!("bar-preview-narrow")
        } else {
            tr!("bar-preview")
        }));
        // Die Schnellansicht liegt darüber: dasselbe Bild nicht zweimal lesen
        if self.quick.is_open() {
            self.sync_quick();
        } else if want {
            let sel = match (s.selected, pane.single_selected()) {
                (1, Some((file, entry))) => Selection::One { file, entry },
                (0, _) => Selection::Folder { name, file: loc, count: s.shown },
                (n, _) => Selection::Many { count: n, bytes: s.selected_bytes },
            };
            self.preview.show(sel);
        }
    }

    fn sync_action_states(&self) {
        let pane = self.pane();
        let (col, desc) = pane.sort_state();
        set_state(&self.window, "sort-by", crate::settings::sort_id(col).to_variant());
        set_state(&self.window, "sort-desc", desc.to_variant());
        set_state(&self.window, "hidden", pane.show_hidden().to_variant());
        set_state(&self.window, "kind", pane.kind_filter().id().to_variant());
        set_state(&self.window, "split", self.tab().is_split().to_variant());
        set_state(&self.window, "compare", self.tab().compare.is_on().to_variant());
        set_state(&self.window, "view", pane.view_mode().id().to_variant());
        self.update_file_actions();
    }

    /// Dateibefehle je nach Auswahl, Ort und Fokus ein- oder ausschalten (Knöpfe und Tasten folgen).
    fn update_file_actions(&self) {
        // Suche oder Schnellansicht offen: alles bleibt gesperrt (beim Schließen wird neu entschieden)
        if self.search_open() || self.quick.is_open() {
            return;
        }
        let pane = self.pane();
        let typing = gtk::prelude::GtkWindowExt::focus(&self.window).is_some_and(|f| f.is::<gtk::Text>());
        let n = pane.selected_count();
        let virt = pane.is_virtual();
        let enable = |name: &str, on: bool| {
            if let Some(a) = self.window.lookup_action(name).and_downcast::<gio::SimpleAction>() {
                a.set_enabled(on);
            }
        };
        enable("new-folder", !virt);
        enable("new-file", !virt);
        self.new_btn.set_sensitive(!virt);
        enable("rename", !typing && n > 0 && !virt);
        // Im Papierkorb heißt Löschen „endgültig“ (nicht in Ordnern darin); „Zuletzt verwendet“ zeigt nur Verweise
        enable("trash", !typing && n > 0 && (!virt || pane.is_trash_root()));
        enable("delete", !typing && n > 0 && (!virt || pane.is_trash_root()));
        enable("restore", !typing && n > 0 && pane.is_trash_root());
        enable("empty-trash", !pane.is_trash_root() || pane.status().total > 0);
        enable("undo", !typing && crate::fileops::can_undo());
        enable("redo", !typing && crate::fileops::can_redo());
        // 7.3
        enable("new-from", !virt);
        enable("duplicate", !typing && n > 0 && !virt);
        enable("link", !typing && n > 0 && !virt && pane.location().is_native());
        // Zwischenablage (2.2); im Papierkorb und in „Zuletzt verwendet“ wird nichts eingefügt
        enable("copy", !typing && n > 0 && !pane.is_trash());
        enable("cut", !typing && n > 0 && !virt);
        enable("paste", !typing && !virt && self.clip_files.get());
        let other = self.other_pane().is_some_and(|o| !o.is_virtual());
        enable("copy-to-other", !typing && n > 0 && other && !pane.is_trash());
        enable("move-to-other", !typing && n > 0 && other && !virt);
        // Kontextmenü (2.4)
        let sel = if n > 0 && n < 10_000 { pane.selected() } else { Vec::new() };
        enable("open", n > 0);
        enable("run-terminal", !typing && n == 1);
        enable("open-tab", sel.iter().any(|(_, e)| e.is_dir()));
        enable("terminal", !typing && (pane.location().path().is_some() || n > 0));
        enable("copy-path", !typing && (n > 0 || !virt));
        enable("compress", !typing && n > 0 && !virt && pane.location().path().is_some());
        let archives = !virt && pane.location().path().is_some() && crate::fileops::all_archives(&sel);
        enable("extract", !typing && archives);
        enable("extract-to", !typing && archives);
        self.extract.set_visible(archives);
        enable("properties", !typing && (n > 0 || !virt));
        enable("context-menu", !typing);
        enable("quick-look", !typing && n > 0);
    }

    /// Der nicht aktive Bereich, wenn geteilt.
    fn other_pane(&self) -> Option<Rc<Pane>> {
        let tab = self.tab();
        if !tab.is_split() {
            return None;
        }
        let active = tab.active_index();
        tab.panels().into_iter().enumerate().find(|(i, _)| *i != active).map(|(_, p)| p.pane.clone())
    }

    fn all_panes(&self) -> Vec<Rc<Pane>> {
        self.tabs.borrow().iter().flat_map(|t| t.panels()).map(|p| p.pane.clone()).collect()
    }
}

/// Zeile der Statusleiste für einen Bereich: Anzahl, Auswahl mit Größe, ggf. Fehler oder „lädt …“.
fn status_text(pane: &Pane) -> String {
    let s = pane.status();
    if let Some(err) = &s.error {
        return err.clone();
    }
    if s.loading && s.total == 0 {
        return tr!("status-loading");
    }
    let mut t = if s.shown == s.total {
        tr!("count-items", n = s.shown)
    } else {
        tr!("status-filtered", shown = s.shown, total = s.total)
    };
    if s.selected > 0 {
        t.push_str(" · ");
        t.push_str(&if s.selected_bytes > 0 {
            tr!("status-selected-size", n = s.selected, size = glib::format_size(s.selected_bytes).as_str())
        } else {
            tr!("status-selected", n = s.selected)
        });
    }
    if pane.show_hidden() {
        t.push_str(" · ");
        t.push_str(&tr!("status-hidden"));
    }
    t
}

fn set_state(window: &adw::ApplicationWindow, name: &str, value: glib::Variant) {
    if let Some(a) = window.lookup_action(name).and_downcast::<gio::SimpleAction>()
        && a.state().as_ref() != Some(&value)
    {
        a.set_state(&value);
    }
}

pub fn folder_name(f: &gio::File) -> String {
    if f.path().is_some_and(|p| p == glib::home_dir()) {
        return tr!("place-home");
    }
    if f.parent().is_none()
        && let Some((name, _)) = special_place(f)
    {
        return name;
    }
    f.basename()
        .map(|b| b.to_string_lossy().into_owned())
        .filter(|b| b != "/")
        .unwrap_or_else(|| if f.has_uri_scheme("file") { tr!("place-computer") } else { crate::pathbar::net_root_label(f) })
}

/// Knopf der Kopfleiste (auch der Bereiche der geteilten Ansicht) mit Strichsymbol.
pub(crate) fn head_button(path: &str, name: &str) -> gtk::Button {
    let b = gtk::Button::new();
    line_button(&b, path, 16, 2.0, name);
    b
}

/// Inhalt eines Menüknopfs der Befehlsleiste: Strichsymbol, Beschriftung, Winkel nach unten.
pub(crate) fn labeled(icon: icons::LineIcon, text: &str) -> (gtk::Box, gtk::Label) {
    let b = gtk::Box::new(gtk::Orientation::Horizontal, 6);
    let l = gtk::Label::new(Some(text));
    b.append(&icon);
    b.append(&l);
    b.append(&icons::widget(draw::DOWN, 12, 2.0));
    (b, l)
}

/// Strichsymbol als Inhalt eines Knopfs der Kopf- oder Befehlsleiste; `name` als Hinweis und für Vorleseprogramme.
pub(crate) fn line_button(b: &impl IsA<gtk::Button>, path: &str, size: i32, width: f32, name: &str) {
    let b = b.upcast_ref::<gtk::Button>();
    b.set_child(Some(&icons::widget(path, size, width)));
    // Abstände wie bei Knöpfen mit Systemsymbol
    b.add_css_class("image-button");
    b.set_tooltip_text(Some(name));
    crate::access::name(b, name);
}

/// Befehlsleiste wie im Entwurf, mit dessen Strichsymbolen.
struct CommandBar {
    bar: gtk::Box,
    filter_label: gtk::Label,
    preview: gtk::ToggleButton,
    new_btn: gtk::MenuButton,
    extract: gtk::Box,
    cmds: gtk::Box,
    trash_cmds: gtk::Box,
    sort_btn: gtk::MenuButton,
    sort_label: gtk::Label,
    /// Beschriftungen, die im schmalen Fenster entfallen
    texts: Vec<gtk::Label>,
}

/// Menü „Sortieren“; im Papierkorb mit dessen Spalten.
pub(crate) fn sort_menu(trash: bool) -> gio::Menu {
    let columns = if trash {
        [(tr!("field-name"), "name"), (tr!("field-origin"), "origin"), (tr!("field-deleted"), "deleted"), (tr!("field-size"), "size")]
    } else {
        [(tr!("field-name"), "name"), (tr!("field-modified"), "modified"), (tr!("field-size"), "size"), (tr!("field-type"), "type")]
    };
    let menu = gio::Menu::new();
    let cols = gio::Menu::new();
    for (label, id) in columns {
        let item = gio::MenuItem::new(Some(&label), None);
        item.set_action_and_target_value(Some("win.sort-by"), Some(&id.to_variant()));
        cols.append_item(&item);
    }
    menu.append_section(None, &cols);
    let dir = gio::Menu::new();
    dir.append(Some(&tr!("bar-sort-desc")), Some("win.sort-desc"));
    menu.append_section(None, &dir);
    menu
}

/// Befehle im Papierkorb (7.1): statt „Neu“, Ausschneiden usw., die dort nicht gehen.
fn trash_commands(texts: &mut Vec<gtk::Label>) -> gtk::Box {
    let group = gtk::Box::new(gtk::Orientation::Horizontal, 4);
    let mut button = |icon: &str, text: &str, action: &str, tip: &str, class: Option<&str>| {
        let child = gtk::Box::new(gtk::Orientation::Horizontal, 8);
        child.append(&icons::widget(icon, 16, 1.8));
        let label = gtk::Label::new(Some(text));
        child.append(&label);
        texts.push(label);
        let b = gtk::Button::builder().child(&child).action_name(action).tooltip_text(tip).focus_on_click(false).build();
        crate::access::name(&b, text);
        b.add_css_class("dm-trashcmd");
        if let Some(c) = class {
            b.add_css_class(c);
        }
        b
    };
    group.append(&button(draw::RESTORE, &tr!("action-restore"), "win.restore", &tr!("bar-restore-tip"), None));
    group.append(&button(draw::CLOSE, &tr!("action-delete-forever"), "win.delete", &tr!("bar-delete-tip"), Some("flat")));
    group.append(&separator());
    let empty = button(draw::TRASH, &tr!("action-empty-trash"), "win.empty-trash", &tr!("bar-empty-trash-tip"), Some("flat"));
    empty.add_css_class("dm-danger");
    group.append(&empty);
    group.append(&separator());
    group.set_visible(false);
    group
}

/// Menü „Neu“: Ordner, leere Datei, darunter die Vorlagen (Unterordner als Untermenü).
fn fill_new_menu(menu: &gio::Menu, templates: &[Template]) {
    fn add(menu: &gio::Menu, templates: &[Template]) {
        for t in templates {
            // Unterstriche sind im Menütext sonst Kürzelzeichen
            let label = t.name().replace('_', "__");
            match t {
                Template::File(p) => {
                    let item = gio::MenuItem::new(Some(&label), None);
                    let uri = gio::File::for_path(p).uri().to_string();
                    item.set_action_and_target_value(Some("win.new-from"), Some(&uri.to_variant()));
                    menu.append_item(&item);
                }
                Template::Folder(_, inner) => {
                    let sub = gio::Menu::new();
                    add(&sub, inner);
                    menu.append_submenu(Some(&label), &sub);
                }
            }
        }
    }
    menu.remove_all();
    let basic = gio::Menu::new();
    basic.append(Some(&tr!("new-folder")), Some("win.new-folder"));
    basic.append(Some(&tr!("new-file")), Some("win.new-file"));
    menu.append_section(None, &basic);
    if dm_core::templates::dir().is_some_and(|d| d.is_dir()) {
        let from = gio::Menu::new();
        add(&from, templates);
        from.append(Some(&tr!("new-templates-open")), Some("win.open-templates"));
        menu.append_section(Some(&tr!("new-templates")), &from);
    }
}

fn command_bar() -> CommandBar {
    let bar = gtk::Box::new(gtk::Orientation::Horizontal, 4);
    bar.add_css_class("dm-commandbar");

    let mut texts = Vec::new();
    let (child, text) = labeled(icons::widget(draw::PLUS, 15, 2.0), &tr!("bar-new"));
    texts.push(text);
    let new_menu = gio::Menu::new();
    fill_new_menu(&new_menu, &crate::fileops::templates());
    let new_btn = gtk::MenuButton::builder()
        .child(&child)
        .menu_model(&new_menu)
        .tooltip_text(tr!("bar-new-tip"))
        .build();
    new_btn.add_css_class("dm-new");
    crate::access::name(&new_btn, &tr!("bar-new"));
    // Vorlagen: einmal gleich, dann bei jedem Öffnen neu lesen (das Menü zieht nach, falls sich etwas geändert hat)
    let reload = move || {
        let menu = new_menu.clone();
        glib::spawn_future_local(async move {
            let before = crate::fileops::templates();
            let now = crate::fileops::load_templates().await;
            if now != before {
                fill_new_menu(&menu, &now);
            }
        });
    };
    reload();
    new_btn.connect_active_notify(move |b| {
        if b.is_active() {
            reload();
        }
    });
    let cmds = gtk::Box::new(gtk::Orientation::Horizontal, 4);
    cmds.append(&new_btn);
    cmds.append(&separator());

    for (icon, tip, action) in [
        (draw::CUT, tr!("bar-cut"), Some("win.cut")),
        (draw::COPY, tr!("bar-copy"), Some("win.copy")),
        (draw::PASTE, tr!("bar-paste"), Some("win.paste")),
        (draw::RENAME, tr!("bar-rename"), Some("win.rename")),
        (draw::TRASH, tr!("bar-trash"), Some("win.trash")),
    ] {
        let b = gtk::Button::new();
        line_button(&b, icon, 17, 1.8, &tip);
        b.add_css_class("flat");
        // Der Fokus bleibt in der Liste, auf die sich der Befehl bezieht
        b.set_focus_on_click(false);
        match action {
            Some(a) => b.set_action_name(Some(a)),
            None => b.set_sensitive(false),
        }
        cmds.append(&b);
    }
    cmds.append(&separator());
    bar.append(&cmds);
    let trash_cmds = trash_commands(&mut texts);
    bar.append(&trash_cmds);

    let (child, text) = labeled(icons::widget(draw::SORT, 16, 1.8), &tr!("bar-sort"));
    let sort_label = text;
    let sort_btn = gtk::MenuButton::builder().child(&child).menu_model(&sort_menu(false)).tooltip_text(tr!("bar-sort")).build();
    crate::access::name(&sort_btn, &tr!("bar-sort"));
    sort_btn.add_css_class("flat");
    bar.append(&sort_btn);

    let filter_menu = gio::Menu::new();
    filter_menu.append(Some(&tr!("menu-hidden")), Some("win.hidden"));
    let kinds = gio::Menu::new();
    for k in KindFilter::ALL {
        let item = gio::MenuItem::new(Some(&k.label()), None);
        item.set_action_and_target_value(Some("win.kind"), Some(&k.id().to_variant()));
        kinds.append_item(&item);
    }
    filter_menu.append_section(Some(&tr!("bar-filter-kind")), &kinds);
    let (child, filter_label) = labeled(icons::widget(draw::FILTER, 16, 1.8), &tr!("bar-filter"));
    let filter_btn = gtk::MenuButton::builder()
        .child(&child)
        .menu_model(&filter_menu)
        .tooltip_text(tr!("bar-filter-tip"))
        .build();
    filter_btn.add_css_class("flat");
    bar.append(&filter_btn);

    // Nicht im Entwurf (Wunsch des Nutzers, Schritt 6.2). Ganz hinten, damit beim Erscheinen nichts verrutscht
    let extract = gtk::Box::new(gtk::Orientation::Horizontal, 4);
    extract.append(&separator());
    let child = gtk::Box::new(gtk::Orientation::Horizontal, 6);
    child.append(&icons::widget(draw::EXTRACT, 16, 1.8));
    let text = gtk::Label::new(Some(&tr!("action-extract")));
    child.append(&text);
    texts.push(text);
    let b = gtk::Button::builder()
        .child(&child)
        .action_name("win.extract")
        .tooltip_text(tr!("bar-extract-tip"))
        .focus_on_click(false)
        .build();
    crate::access::name(&b, &tr!("action-extract"));
    b.add_css_class("flat");
    extract.append(&b);
    extract.set_visible(false);
    bar.append(&extract);

    let spacer = gtk::Box::new(gtk::Orientation::Horizontal, 0);
    spacer.set_hexpand(true);
    bar.append(&spacer);

    let views = gtk::Box::new(gtk::Orientation::Horizontal, 2);
    views.add_css_class("dm-viewswitch");
    for (icon, tip, id) in [
        (draw::DETAILS, tr!("bar-details"), "details"),
        (draw::LIST, tr!("bar-list"), "list"),
        (draw::APPS, tr!("bar-icons"), "icons"),
    ] {
        let b = gtk::ToggleButton::new();
        line_button(&b, icon, 16, 1.8, &tip);
        b.set_action_name(Some("win.view"));
        b.set_action_target_value(Some(&id.to_variant()));
        views.append(&b);
    }
    bar.append(&views);

    let preview = gtk::ToggleButton::builder().action_name("win.preview").build();
    line_button(&preview, draw::PREVIEW, 17, 1.8, &tr!("bar-preview"));
    preview.add_css_class("flat");
    preview.add_css_class("dm-toggle");
    bar.append(&preview);
    let split = gtk::ToggleButton::builder().action_name("win.split").build();
    line_button(&split, draw::SPLIT, 17, 1.8, &tr!("bar-split"));
    split.add_css_class("flat");
    split.add_css_class("dm-toggle");
    bar.append(&split);
    CommandBar { bar, filter_label, preview, new_btn, extract, cmds, trash_cmds, sort_btn, sort_label, texts }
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
    // Strg+L: geteilt die Pfadleiste des aktiven Bereichs, sonst die in der Kopfleiste
    add("location", |w| {
        let tab = w.tab();
        if tab.is_split() {
            tab.active_panel().edit_location();
        } else {
            w.pathbar.edit();
        }
    });
    add("filter", |w| {
        w.search.grab_focus();
    });
    add("reload", |w| w.pane().reload());
    add("close-tab", |w| w.close_tab(w.active.get()));
    add("close-window", |w| w.window.close());
    add("next-tab", |w| w.cycle_tab(1));
    add("prev-tab", |w| w.cycle_tab(-1));
    // Strg+Umschalt+Bild↑/↓: aktiven Tab nach links bzw. rechts (wie in Nautilus und im Browser)
    add("move-tab-left", |w| {
        let i = w.active.get();
        if i > 0 {
            w.move_tab(i, i - 1);
        }
    });
    add("move-tab-right", |w| {
        let i = w.active.get();
        w.move_tab(i, i + 1);
    });
    add("new-window", |w| {
        if let Some(app) = w.window.application().and_downcast::<adw::Application>() {
            open(&app, &[]);
        }
    });
    // Anderer Bereich der geteilten Ansicht (in der Liste auch per Tab)
    add("other-pane", |w| {
        w.switch_pane();
    });
    add("sidebar", |w| w.sidebar_toggle.set_active(!w.sidebar_toggle.is_active()));
    add("settings", |w| {
        let toasts = w.toasts.clone();
        crate::prefs::show(&w.window, Rc::new(move |t| crate::access::toast(&toasts, adw::Toast::new(t))));
    });
    add("shortcuts", |w| crate::shortcuts::show(&w.window));
    add("about", |w| {
        adw::AboutDialog::builder()
            .application_name("openfileman")
            .application_icon(crate::APP_ID)
            .comments(tr!("about-comments"))
            .version(env!("CARGO_PKG_VERSION"))
            .license_type(gtk::License::Custom)
            .license("MIT OR Apache-2.0")
            .build()
            .present(Some(&w.window));
    });

    // Neuer Tab: der eingestellte Startordner wie bei einem neuen Fenster (9.4), rechts neben dem aktiven
    let action = gio::SimpleAction::new("new-tab", None);
    let weak = Rc::downgrade(win);
    action.connect_activate(move |_, _| {
        if let Some(w) = weak.upgrade() {
            w.add_tab(crate::settings::start_folder(), w.active.get() + 1, true);
        }
    });
    window.add_action(&action);
    // Strg+Umschalt+T: zuletzt geschlossenen Tab wiederherstellen
    let action = gio::SimpleAction::new("restore-tab", None);
    let weak = Rc::downgrade(win);
    action.connect_activate(move |_, _| {
        if let Some(w) = weak.upgrade() {
            w.restore_tab();
        }
    });
    window.add_action(&action);
    // Alt+1 … Alt+9: Tab Nummer n (Alt+9 der letzte)
    let action = gio::SimpleAction::new("select-tab", Some(glib::VariantTy::INT32));
    let weak = Rc::downgrade(win);
    action.connect_activate(move |_, v| {
        let (Some(w), Some(n)) = (weak.upgrade(), v.and_then(|v| v.get::<i32>())) else { return };
        let len = w.tabs.borrow().len();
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
    stateful("sort-by", crate::settings::sort_id(col).to_variant(), Some(glib::VariantTy::STRING), |w, v| {
        let (_, desc) = w.pane().sort_state();
        w.pane().set_sort(crate::settings::sort_from_id(v.str().unwrap_or("name")), desc);
    });
    stateful("sort-desc", desc.to_variant(), None, |w, v| {
        let (col, _) = w.pane().sort_state();
        w.pane().set_sort(col, v.get::<bool>().unwrap_or(false));
    });
    stateful("hidden", crate::settings::get().hidden.to_variant(), None, |w, v| w.pane().set_show_hidden(v.get::<bool>().unwrap_or(false)));
    // Vorschau rechts, wie im Entwurf anfangs sichtbar
    stateful("preview", crate::settings::get().preview.to_variant(), None, |w, v| {
        let on = v.get::<bool>().unwrap_or(true);
        crate::settings::update(|s| s.preview = on);
        w.preview_on.set(on);
        w.refresh();
    });
    // Strg+1/2/3: Details, Liste, Symbole (je Bereich)
    let action = gio::SimpleAction::new_stateful("view", Some(glib::VariantTy::STRING), &ViewMode::Details.id().to_variant());
    let weak = Rc::downgrade(win);
    action.connect_change_state(move |a, v| {
        let (Some(w), Some(v)) = (weak.upgrade(), v) else { return };
        a.set_state(v);
        w.pane().set_view_mode(ViewMode::from_id(v.str().unwrap_or("")));
    });
    window.add_action(&action);
    // Strg+F3: Ordnervergleich (2.6); schaltet die geteilte Ansicht mit ein
    let action = gio::SimpleAction::new_stateful("compare", None, &false.to_variant());
    let weak = Rc::downgrade(win);
    action.connect_change_state(move |a, v| {
        let (Some(w), Some(v)) = (weak.upgrade(), v) else { return };
        let on = v.get::<bool>().unwrap_or(false);
        if on {
            w.set_split(true);
        }
        w.tab().set_compare(on);
        a.set_state(&w.tab().compare.is_on().to_variant());
    });
    window.add_action(&action);
    add("compare-copy", |w| {
        let tab = w.tab();
        let Some(other) = w.other_pane() else { return };
        tab.compare.copy(&w.ops, &w.pane(), &other);
    });
    // F3 und Strg+F3 selbst unterscheiden: unter Wayland gilt Strg bei den F-Tasten als verbraucht, für GTK
    // passen dann beide Kürzel, und Strg+F3 würde nur teilen. Die Kürzel in main.rs bleiben für die Menüs.
    let keys = gtk::EventControllerKey::new();
    keys.set_propagation_phase(gtk::PropagationPhase::Capture);
    let weak = window.downgrade();
    keys.connect_key_pressed(move |_, key, _, mods| {
        use gtk::gdk::{Key, ModifierType as M};
        if weak.upgrade().is_some_and(|w| crate::folderpick::key(w.upcast_ref(), key, mods)) {
            return glib::Propagation::Stop;
        }
        if key != Key::F3 {
            return glib::Propagation::Proceed;
        }
        let name = match mods & (M::SHIFT_MASK | M::CONTROL_MASK | M::ALT_MASK | M::SUPER_MASK) {
            M::CONTROL_MASK => "compare",
            m if m.is_empty() => "split",
            _ => return glib::Propagation::Proceed,
        };
        if let Some(w) = weak.upgrade() {
            gio::prelude::ActionGroupExt::activate_action(&w, name, None);
        }
        glib::Propagation::Stop
    });
    window.add_controller(keys);
    // F3: geteilte Ansicht im aktiven Tab
    let action = gio::SimpleAction::new_stateful("split", None, &false.to_variant());
    let weak = Rc::downgrade(win);
    action.connect_change_state(move |a, v| {
        let (Some(w), Some(v)) = (weak.upgrade(), v) else { return };
        a.set_state(v);
        w.set_split(v.get::<bool>().unwrap_or(false));
    });
    window.add_action(&action);
    stateful("kind", KindFilter::All.id().to_variant(), Some(glib::VariantTy::STRING), |w, v| {
        w.pane().set_kind_filter(KindFilter::from_id(v.str().unwrap_or("")).unwrap_or_default());
    });
    // Dateioperationen (2.1)
    add("new-folder", |w| crate::fileops::create(&w.ops, &w.pane(), w.new_btn.upcast_ref(), New::Folder));
    add("new-file", |w| crate::fileops::create(&w.ops, &w.pane(), w.new_btn.upcast_ref(), New::File));
    // Neu aus einer Vorlage (7.3), Ziel: URI der Vorlage
    let action = gio::SimpleAction::new("new-from", Some(glib::VariantTy::STRING));
    let weak = Rc::downgrade(win);
    action.connect_activate(move |_, v| {
        let (Some(w), Some(uri)) = (weak.upgrade(), v.and_then(|v| v.str())) else { return };
        if let Some(p) = gio::File::for_uri(uri).path() {
            crate::fileops::create(&w.ops, &w.pane(), w.new_btn.upcast_ref(), New::Template(p));
        }
    });
    window.add_action(&action);
    let action = gio::SimpleAction::new("open-templates", None);
    let weak = Rc::downgrade(win);
    action.connect_activate(move |_, _| {
        if let (Some(w), Some(d)) = (weak.upgrade(), dm_core::templates::dir()) {
            w.add_tab(gio::File::for_path(d), w.active.get() + 1, true);
        }
    });
    window.add_action(&action);
    add("duplicate", |w| crate::fileops::duplicate(&w.ops, &w.pane()));
    add("link", |w| crate::fileops::link(&w.ops, &w.pane()));
    add("rename", |w| crate::fileops::rename(&w.ops, &w.pane()));
    add("trash", |w| crate::fileops::trash(&w.ops, &w.pane()));
    add("delete", |w| crate::fileops::delete(&w.ops, &w.pane()));
    add("restore", |w| crate::fileops::restore(&w.ops, &w.pane()));
    add("empty-trash", |w| crate::fileops::empty_trash(&w.ops));
    add("undo", |w| crate::fileops::undo(&w.ops, w.all_panes()));
    add("redo", |w| crate::fileops::redo(&w.ops, w.all_panes()));
    // Schnellansicht (5.2); die Leertaste selbst fängt die Liste ab, ein Kürzel gälte auch in Textfeldern
    add("quick-look", |w| {
        w.open_quick();
        w.test_quick_keys();
    });
    // Kontextmenü und seine Einträge (2.4)
    add("context-menu", |w| w.pane().context_from_keyboard());
    add("terminal", |w| {
        let pane = w.pane();
        let sel = pane.selected();
        // Ein Ordner markiert: dort; sonst im Ordner der Auswahl bzw. im angezeigten Ordner
        let dir = match sel.as_slice() {
            [(f, e)] if e.is_dir() => f.clone(),
            [(f, _), ..] => f.parent().unwrap_or_else(|| pane.location()),
            [] => pane.location(),
        };
        match dir.path() {
            Some(p) => {
                if let Err(e) = crate::launch::open_terminal(&p) {
                    w.ops.toast(&e);
                }
            }
            None => w.ops.toast(&tr!("toast-no-terminal")),
        }
    });
    // Markiertes Programm oder Skript im Terminal ausführen (Kontextmenü, nur dort angeboten)
    add("run-terminal", |w| {
        let Some((file, _)) = w.pane().single_selected() else { return };
        let ops = w.ops.clone();
        glib::spawn_future_local(async move {
            if crate::launch::detect(&file).await.is_none() {
                ops.toast(&tr!("toast-not-executable"));
            } else if let Some(p) = file.path()
                && let Err(e) = crate::launch::run_in_terminal(&p)
            {
                ops.toast(&e);
            }
        });
    });
    add("copy-path", |w| {
        let pane = w.pane();
        let sel = pane.selected();
        let paths: Vec<String> = if sel.is_empty() {
            vec![pane.location().parse_name().to_string()]
        } else {
            sel.iter().map(|(f, _)| f.parse_name().to_string()).collect()
        };
        w.window.clipboard().set_text(&paths.join("\n"));
        w.ops.toast(&tr!("toast-path-copied", n = paths.len()));
    });
    add("extract", |w| crate::fileops::extract(&w.ops, &w.pane()));
    add("extract-to", |w| crate::fileops::extract_to(&w.ops, &w.pane()));
    add("compress", |w| crate::fileops::compress(&w.ops, &w.pane()));
    // Eigenschaften (2.5); nach geänderten Rechten die Vorschau neu lesen
    let action = gio::SimpleAction::new("properties", None);
    let weak = Rc::downgrade(win);
    action.connect_activate(move |_, _| {
        let Some(w) = weak.upgrade() else { return };
        let weak = weak.clone();
        crate::properties::show(&w.ops, &w.pane(), move || {
            if let Some(w) = weak.upgrade() {
                w.preview.invalidate();
                w.refresh();
            }
        });
    });
    window.add_action(&action);
    // Sofortsuche (4.2)
    add("search-everywhere", |w| w.open_search(None));
    // Mit Server verbinden (Phase 3): öffnet die Adresse im aktiven Bereich
    add("connect-server", |w| {
        let weak = Rc::downgrade(&w.pane());
        crate::connect::dialog(&w.window, w.sidebar.saved_connections(), move |file| {
            if let Some(p) = weak.upgrade() {
                p.navigate(file);
                p.focus_list();
            }
        });
    });
    // Öffnen aus dem Menü: ein Eintrag wie Doppelklick, mehrere Ordner in neuen Tabs
    for (name, tabs_only) in [("open", false), ("open-tab", true)] {
        let action = gio::SimpleAction::new(name, None);
        let weak = Rc::downgrade(win);
        action.connect_activate(move |_, _| {
            let Some(w) = weak.upgrade() else { return };
            let pane = w.pane();
            let sel = pane.selected();
            let single = sel.len() == 1 && !tabs_only;
            for (f, e) in sel {
                let f = if e.is_dir() { pane.folder_of(&e) } else { f };
                if e.is_dir() && !single {
                    w.add_tab(f, w.active.get() + 1, false);
                } else if !tabs_only {
                    pane.open(f, e.is_dir());
                }
            }
        });
        window.add_action(&action);
    }
    // Übertragungskarte öffnen (wenn der Knopf zu sehen ist)
    add("transfers", |w| {
        if w.transfers.button.is_visible() {
            w.transfers.button.popup();
        }
    });
    // Zwischenablage und „nach drüben“ (2.2)
    add("copy", |w| crate::fileops::to_clipboard(&w.ops, &w.pane(), false));
    add("cut", |w| crate::fileops::to_clipboard(&w.ops, &w.pane(), true));
    add("paste", |w| crate::fileops::paste(&w.ops, &w.pane()));
    add("copy-to-other", |w| {
        if let Some(o) = w.other_pane() {
            crate::fileops::to_other(&w.ops, &w.pane(), &o, false);
        }
    });
    add("move-to-other", |w| {
        if let Some(o) = w.other_pane() {
            crate::fileops::to_other(&w.ops, &w.pane(), &o, true);
        }
    });
}

/// Nur für den Prüfmodus: offene Menüs vor dem Beenden schließen. GNOME Shell 46 stürzt unter Wayland ab, wenn ein
/// Programm mit offenem Menü hart endet (im Betrieb nicht möglich: ein offenes Menü nimmt Strg+Q und Alt+F4 nicht an).
fn close_popovers() {
    for w in gtk::Window::list_toplevels() {
        for _ in 0..20 {
            let Some(p) = find_popover(&w) else { break };
            p.set_visible(false);
        }
    }
}

pub(crate) fn find_popover(w: &gtk::Widget) -> Option<gtk::Popover> {
    let mut child = w.first_child();
    while let Some(c) = child {
        if let Some(p) = c.downcast_ref::<gtk::Popover>()
            && p.is_visible()
        {
            return Some(p.clone());
        }
        if let Some(p) = find_popover(&c) {
            return Some(p);
        }
        child = c.next_sibling();
    }
    None
}

/// Nur zum Prüfen gegen den Entwurf: Fenster als PNG speichern und beenden (`DM_SCHNAPPSCHUSS=datei.png`).
pub(crate) fn snapshot_and_quit(window: &adw::ApplicationWindow, path: std::path::PathBuf) {
    let w = window.clone();
    let ms = std::env::var("DM_SCHNAPPSCHUSS_MS").ok().and_then(|v| v.parse().ok()).unwrap_or(1500);
    glib::timeout_add_local_once(std::time::Duration::from_millis(ms), move || {
        // DM_SCHNAPPSCHUSS_DIALOG=1: statt des Hauptfensters ein eigenes Fenster wie die Kürzel-Übersicht
        let target: gtk::Window = if std::env::var_os("DM_SCHNAPPSCHUSS_DIALOG").is_some() {
            gtk::Window::toplevels()
                .iter::<glib::Object>()
                .flatten()
                .filter_map(|o| o.downcast::<gtk::Window>().ok())
                .find(|t| t.is_visible() && t != w.upcast_ref::<gtk::Window>())
                .unwrap_or_else(|| w.clone().upcast())
        } else {
            w.clone().upcast()
        };
        // DM_MASSE=1: Fenstergröße und was die Mindestbreite bestimmt
        if std::env::var_os("DM_MASSE").is_some() {
            println!("Fenster {}×{}", target.width(), target.height());
            if let Some(c) = w.content() {
                let (min, ..) = c.measure(gtk::Orientation::Horizontal, -1);
                if min > w.width() {
                    println!("ZU BREIT: braucht {min}");
                }
                crate::masse::min_widths(&c, 0);
            }
            // Ein offener Dialog wird nicht schmaler als sein Inhalt und ragt dann aus dem Fenster
            if let Some(c) = w.visible_dialog().and_then(|d| d.child()) {
                let (min, ..) = c.measure(gtk::Orientation::Horizontal, -1);
                if min > w.width() || c.width() > w.width() {
                    println!("DIALOG ZU BREIT: braucht {min}, ist {}", c.width());
                }
                crate::masse::min_widths(&c, 0);
            }
        }
        // DM_MASSE=2: dazu Reihen, deren Teile nicht auf einer Höhe stehen oder fast, aber nicht ganz gleich hoch sind
        if std::env::var("DM_MASSE").is_ok_and(|v| v == "2") {
            crate::masse::rows(target.upcast_ref(), target.upcast_ref());
        }
        // Zeichnet das Fenster gerade neu, kommt nichts zurück: kurz warten und wiederholen
        let main = glib::MainContext::default();
        let node = (0..40).find_map(|_| {
            let paintable = gtk::WidgetPaintable::new(Some(&target));
            let snap = gtk::Snapshot::new();
            paintable.snapshot(&snap, target.width() as f64, target.height() as f64);
            let node = snap.to_node();
            if node.is_none() {
                let end = std::time::Instant::now() + std::time::Duration::from_millis(50);
                while std::time::Instant::now() < end {
                    main.iteration(false);
                }
            }
            node
        });
        if node.is_none() {
            eprintln!("Schnappschuss fehlgeschlagen: kein Bild vom Fenster");
        }
        if let (Some(node), Some(renderer)) = (node, target.renderer()) {
            let tex = renderer.render_texture(&node, None);
            if let Err(e) = tex.save_to_png(&path) {
                eprintln!("Schnappschuss fehlgeschlagen: {e}");
            }
        }
        // Offene Popover (eigene Oberflächen) zusätzlich als „…-popover.png“
        if let Some(pop) = find_popover(target.upcast_ref()) {
            let paintable = gtk::WidgetPaintable::new(Some(&pop));
            let snap = gtk::Snapshot::new();
            paintable.snapshot(&snap, pop.width() as f64, pop.height() as f64);
            if let (Some(node), Some(renderer)) = (snap.to_node(), pop.renderer()) {
                let p = path.with_file_name(format!(
                    "{}-popover.png",
                    path.file_stem().map(|s| s.to_string_lossy()).unwrap_or_default()
                ));
                let _ = renderer.render_texture(&node, None).save_to_png(p);
            }
        }
        if let Some(app) = w.application() {
            close_popovers();
            if let Some(d) = gtk::gdk::Display::default() {
                d.sync();
            }
            app.quit();
        }
    });
}
