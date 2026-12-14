//! Auswahldialog für andere Programme (10.1): „Datei öffnen“, „Speichern unter“, „Ordner wählen“. Gerufen wird er über
//! das Portal (`portal.rs`), gebaut ist er aus denselben Teilen wie das Hauptfenster.
//!
//! Was man hier umstellt (Ansicht, Sortierung, Vorschau, Größe), gilt nur für diesen Dialog.

use std::cell::{Cell, RefCell};
use std::path::{Path, PathBuf};
use std::rc::{Rc, Weak};
use std::time::{Duration, Instant};

use adw::prelude::*;
use dm_core::choose::{self, Filter};
use dm_core::ops::{self, Job};
use dm_core::{Category, Entry};
use dm_i18n::tr;
use gtk::{gdk, gio, glib, pango};

use crate::access;
use crate::icons::{self, draw};
use crate::pane::{self, Pane, ViewMode};
use crate::pathbar::{self, PathBar};
use crate::preview::{Preview, Selection};
use crate::quicklook::{Event as QuickEvent, QuickLook, Subject};
use crate::search::{NameHit, NameHits, Place};
use crate::sidebar::{self, Sidebar};
use crate::window::{folder_name, head_button, labeled, line_button};

const PREVIEW_WIDTH: i32 = 216;
const SIDE_WIDTH: i32 = 216;
const MIN_WIDTH: i32 = 660;
const MIN_HEIGHT: i32 = 440;
/// Darunter ohne Vorschau
const PREVIEW_FROM: i32 = 820;
/// Nach dem letzten Zeichen kurz warten, dann suchen
const SEARCH_DELAY: Duration = Duration::from_millis(60);

#[derive(Clone, PartialEq)]
pub enum Kind {
    Open { multiple: bool },
    Folder { multiple: bool },
    Save,
    /// Mehrere Dateien mit diesen Namen in einen Ordner
    SaveFiles(Vec<String>),
}

/// Zusätzliche Auswahl des Programms, z. B. eine Kodierung; ohne `options` ein Häkchen mit „true“ oder „false“.
pub struct Extra {
    pub id: String,
    pub label: String,
    pub options: Vec<(String, String)>,
    pub initial: String,
}

/// Was ein Programm wissen will.
pub struct Ask {
    pub kind: Kind,
    pub title: String,
    /// Name des Programms
    pub app: Option<String>,
    /// Beschriftung des Knopfs
    pub accept: String,
    pub filters: Vec<Filter>,
    pub filter: usize,
    pub folder: Option<PathBuf>,
    /// Vorgeschlagener Dateiname
    pub name: String,
    pub extras: Vec<Extra>,
    /// Fenster des Programms, wie es das Portal nennt („wayland:…“)
    pub parent: String,
    pub modal: bool,
    /// Startkennung, damit das Fenster nach vorn kommen darf
    pub token: String,
}

pub struct Answer {
    pub uris: Vec<String>,
    /// Gewählter Dateityp (Stelle in [`Ask::filters`])
    pub filter: usize,
    pub extras: Vec<(String, String)>,
}

/// Antwort; `None`: abgebrochen
type Reply = Box<dyn FnOnce(Option<Answer>)>;

/// Was es unter dem eingegebenen Namen schon gibt
#[derive(Clone, Copy, PartialEq)]
enum Taken {
    No,
    File,
    Folder,
}

enum ExtraRow {
    Check(gtk::CheckButton),
    List(gtk::DropDown, Vec<String>),
}

struct Chooser {
    kind: Kind,
    window: adw::ApplicationWindow,
    toasts: adw::ToastOverlay,
    outer: gtk::Box,
    quick: Rc<QuickLook>,
    pane: Rc<Pane>,
    sidebar: Rc<Sidebar>,
    pathbar: Rc<PathBar>,
    preview: Rc<Preview>,
    preview_on: Cell<bool>,
    preview_btn: gtk::ToggleButton,
    search: gtk::SearchEntry,
    /// „Neuer Ordner“, „Sortieren“
    usual: gtk::Box,
    /// „Suchen in …“
    places: gtk::Box,
    scopes: [gtk::ToggleButton; 3],
    views: gtk::Box,
    stack: gtk::Stack,
    hits: gio::ListStore,
    hits_sel: gtk::SelectionModel,
    hits_view: gtk::ColumnView,
    hits_note: gtk::Label,
    new_btn: gtk::Button,
    name: gtk::Entry,
    /// Warnzeichen vor der Zeile unten
    warn: gtk::Image,
    status: gtk::Label,
    free_name: gtk::Button,
    accept: gtk::Button,
    accept_label: String,
    filters: Vec<Filter>,
    filter: Rc<Cell<usize>>,
    /// Geht es um Bilder? Dann hat die Ansicht ihre eigene Einstellung
    pictures: bool,
    extras: Vec<(String, ExtraRow)>,
    shown: RefCell<Option<gio::File>>,
    /// Darf im geöffneten Ordner geschrieben werden? `None`: wird noch geprüft
    writable: Cell<Option<bool>>,
    taken: Cell<Taken>,
    /// Zählen hoch: ältere Ergebnisse gelten nicht mehr
    place_generation: Cell<u32>,
    name_generation: Cell<u32>,
    search_generation: Cell<u32>,
    /// Es wird nur der Ordner gefiltert, weil der Index noch lädt
    index_loading: Cell<bool>,
    /// Name der zuletzt angeklickten Datei (beim Speichern)
    picked: RefCell<Option<String>>,
    typed: Cell<Option<Instant>>,
    quick_at: Cell<u32>,
    refresh_search: RefCell<Option<Rc<dyn Fn()>>>,
    reply: RefCell<Option<Reply>>,
}

thread_local! {
    static OPEN: RefCell<Vec<Rc<Chooser>>> = const { RefCell::new(Vec::new()) };
}

/// Zum Schließen von außen (das Programm hat es sich anders überlegt oder ist weg).
pub struct Handle(Weak<Chooser>);

impl Handle {
    pub fn cancel(&self) {
        if let Some(c) = self.0.upgrade() {
            c.finish(None);
        }
    }
}

/// Gehört das Fenster zu einem Auswahldialog? Die zählen nicht als Fenster des Dateimanagers.
pub fn is_chooser(w: &impl IsA<gtk::Window>) -> bool {
    OPEN.with(|o| o.borrow().iter().any(|c| c.window.upcast_ref::<gtk::Window>() == w.upcast_ref::<gtk::Window>()))
}

pub fn show(app: &adw::Application, ask: Ask, reply: impl FnOnce(Option<Answer>) + 'static) -> Handle {
    let c = Chooser::new(app, ask, Box::new(reply));
    OPEN.with(|o| o.borrow_mut().push(c.clone()));
    Handle(Rc::downgrade(&c))
}

/// Ordner, in dem es losgeht: was das Programm nennt, sonst der zuletzt benutzte, sonst Downloads bzw. der persönliche.
fn start_folder(ask: &Ask) -> gio::File {
    let home = || gio::File::for_path(glib::home_dir());
    let usable = |p: &Path| p.is_absolute() && (crate::search::is_gvfs(p) || p.is_dir());
    if let Some(p) = ask.folder.as_ref().filter(|p| usable(p)) {
        return gio::File::for_path(p);
    }
    let last = crate::settings::get().choose_folder.clone();
    if !last.is_empty() {
        let f = gio::File::for_uri(&last);
        // Netzorte nicht: die könnten gerade nicht erreichbar sein
        if f.is_native() && f.path().is_some_and(|p| p.is_dir()) {
            return f;
        }
    }
    match ask.kind {
        Kind::Save => glib::user_special_dir(glib::UserDirectory::Downloads).filter(|p| p.is_dir()).map_or_else(home, gio::File::for_path),
        _ => home(),
    }
}

impl Kind {
    fn saves(&self) -> bool {
        matches!(self, Kind::Save | Kind::SaveFiles(_))
    }

    /// Gewählt wird ein Ordner
    fn folder(&self) -> bool {
        matches!(self, Kind::Folder { .. } | Kind::SaveFiles(_))
    }
}

impl Chooser {
    fn new(app: &adw::Application, ask: Ask, reply: Reply) -> Rc<Self> {
        let start = start_folder(&ask);
        let set = crate::settings::get().clone();
        let filter = Rc::new(Cell::new(ask.filter.min(ask.filters.len().saturating_sub(1))));
        let pictures = matches!(ask.kind, Kind::Open { .. }) && ask.filters.get(filter.get()).is_some_and(Filter::pictures);
        let filters = ask.filters.clone();

        let toasts = adw::ToastOverlay::new();
        let t = toasts.clone();
        let notify = move |msg: &str| access::toast(&t, adw::Toast::new(msg));

        let me: Rc<RefCell<Weak<Chooser>>> = Rc::default();
        let multiple = matches!(ask.kind, Kind::Open { multiple: true } | Kind::Folder { multiple: true });
        let (f2, at) = (filters.clone(), filter.clone());
        let m = me.clone();
        let choice = pane::Choice {
            multiple,
            pale_files: ask.kind.folder() || ask.kind == Kind::Save,
            accepts: Box::new(move |e| f2.get(at.get()).is_none_or(|f| f.accepts(&e.display, &e.content_type))),
            on_file: Box::new(move |file, entry| {
                if let Some(c) = m.borrow().upgrade() {
                    c.activated(file, &entry);
                }
            }),
            on_sort: Box::new(|col, desc| {
                crate::settings::update(|s| {
                    s.choose_sort = col;
                    s.choose_sort_desc = desc;
                })
            }),
        };
        let view = match if pictures { set.choose_pictures } else { set.choose_view } {
            ViewMode::Icons => ViewMode::Icons,
            _ => ViewMode::Details,
        };
        let pane = Pane::for_choice(start.clone(), notify.clone(), choice, view, (set.choose_sort, set.choose_sort_desc));
        pane.set_compact(true);

        // ─── Titel ───
        let title = gtk::Label::builder().label(&ask.title).ellipsize(pango::EllipsizeMode::End).build();
        title.add_css_class("dm-choose-title");
        let titles = gtk::Box::new(gtk::Orientation::Horizontal, 8);
        titles.set_hexpand(true);
        titles.append(&title);
        if let Some(app) = &ask.app {
            let l = gtk::Label::builder().label(tr!("choose-for", app = app.as_str())).ellipsize(pango::EllipsizeMode::End).build();
            l.add_css_class("dm-choose-app");
            titles.append(&l);
        }
        let controls = gtk::WindowControls::builder().side(gtk::PackType::End).decoration_layout(":close").build();
        let head = gtk::Box::new(gtk::Orientation::Horizontal, 8);
        head.add_css_class("dm-choose-head");
        head.append(&titles);
        head.append(&controls);
        let head = gtk::WindowHandle::builder().child(&head).build();

        // ─── Adresszeile ───
        let bar = gtk::Box::new(gtk::Orientation::Horizontal, 4);
        bar.add_css_class("dm-header");
        for (icon, name, action) in [
            (draw::BACK, tr!("head-back"), "win.back"),
            (draw::FORWARD, tr!("head-forward"), "win.forward"),
            (draw::UP, tr!("head-up"), "win.up"),
        ] {
            let b = head_button(icon, &name);
            b.set_action_name(Some(action));
            b.add_css_class("flat");
            bar.append(&b);
        }
        let pathbar = PathBar::new();
        pathbar.set_compact();
        pathbar.root.set_margin_start(4);
        pathbar.root.set_margin_end(4);
        bar.append(&pathbar.root);
        let search = gtk::SearchEntry::builder()
            .width_chars(14)
            .max_width_chars(24)
            .placeholder_text(tr!("choose-search", key = crate::shortcuts::spell("Ctrl+F")))
            .valign(gtk::Align::Center)
            .build();
        search.add_css_class("dm-search");
        bar.append(&search);

        // ─── Befehlsleiste ───
        let cmd = gtk::Box::new(gtk::Orientation::Horizontal, 4);
        cmd.add_css_class("dm-commandbar");
        let usual = gtk::Box::new(gtk::Orientation::Horizontal, 4);
        let inner = gtk::Box::new(gtk::Orientation::Horizontal, 6);
        inner.append(&icons::widget(draw::NEW_FOLDER, 16, 1.8));
        inner.append(&gtk::Label::new(Some(&tr!("create-folder"))));
        let new_btn = gtk::Button::builder().child(&inner).tooltip_text(tr!("pick-new")).action_name("win.new-folder").build();
        new_btn.add_css_class("flat");
        access::name(&new_btn, &tr!("create-folder"));
        usual.append(&new_btn);
        let (inner, _) = labeled(icons::widget(draw::SORT, 16, 1.8), &tr!("bar-sort"));
        let sort = gtk::MenuButton::builder().child(&inner).menu_model(&crate::window::sort_menu(false)).tooltip_text(tr!("bar-sort")).build();
        sort.add_css_class("flat");
        access::name(&sort, &tr!("bar-sort"));
        usual.append(&sort);
        cmd.append(&usual);
        // Beim Suchen stattdessen: wo
        let places = gtk::Box::new(gtk::Orientation::Horizontal, 4);
        places.add_css_class("dm-choose-scopes");
        places.set_visible(false);
        places.append(&gtk::Label::new(Some(&tr!("choose-search-in"))));
        let scopes = ["", &tr!("place-home"), &tr!("choose-everywhere")].map(|text| {
            let label = gtk::Label::builder().label(text).ellipsize(pango::EllipsizeMode::End).build();
            gtk::ToggleButton::builder().child(&label).build()
        });
        scopes[1].set_group(Some(&scopes[0]));
        scopes[2].set_group(Some(&scopes[0]));
        scopes[0].set_active(true);
        for s in &scopes {
            places.append(s);
        }
        cmd.append(&places);
        let spacer = gtk::Box::new(gtk::Orientation::Horizontal, 0);
        spacer.set_hexpand(true);
        cmd.append(&spacer);
        let views = gtk::Box::new(gtk::Orientation::Horizontal, 2);
        views.add_css_class("dm-viewswitch");
        for (icon, tip, id) in [(draw::DETAILS, tr!("bar-details"), "details"), (draw::APPS, tr!("bar-icons"), "icons")] {
            let b = gtk::ToggleButton::new();
            line_button(&b, icon, 16, 1.8, &tip);
            b.set_action_name(Some("win.view"));
            b.set_action_target_value(Some(&id.to_variant()));
            views.append(&b);
        }
        cmd.append(&views);
        let preview_btn = gtk::ToggleButton::builder().action_name("win.preview").build();
        line_button(&preview_btn, draw::PREVIEW, 17, 1.8, &tr!("bar-preview"));
        preview_btn.add_css_class("flat");
        preview_btn.add_css_class("dm-toggle");
        cmd.append(&preview_btn);

        // ─── Mitte ───
        let side = Sidebar::for_choice(sidebar::Choice {
            recent: matches!(ask.kind, Kind::Open { .. }),
            open: crate::window::open_places().iter().map(|u| gio::File::for_uri(u)).collect(),
        });
        let hits = gio::ListStore::new::<glib::BoxedAnyObject>();
        let hits_sel: gtk::SelectionModel = if multiple {
            gtk::MultiSelection::new(Some(hits.clone())).upcast()
        } else {
            gtk::SingleSelection::builder().model(&hits).autoselect(false).can_unselect(true).build().upcast()
        };
        let hits_view = hit_list(&hits_sel);
        let hits_note = gtk::Label::builder().wrap(true).justify(gtk::Justification::Center).build();
        hits_note.add_css_class("dim-label");
        hits_note.set_can_target(false);
        let scroller = gtk::ScrolledWindow::builder().child(&hits_view).hscrollbar_policy(gtk::PolicyType::Never).vexpand(true).build();
        scroller.add_css_class("view");
        let area = gtk::Overlay::builder().child(&scroller).build();
        area.add_overlay(&hits_note);
        let stack = gtk::Stack::builder().hexpand(true).vexpand(true).transition_type(gtk::StackTransitionType::None).build();
        stack.add_named(&pane.root, Some("files"));
        stack.add_named(&area, Some("hits"));
        search.set_key_capture_widget(Some(&stack));
        let preview = Preview::new(notify);
        preview.set_plain(access::scaled(PREVIEW_WIDTH));
        let middle = gtk::Box::new(gtk::Orientation::Horizontal, 0);
        middle.append(&stack);
        middle.append(&preview.root);
        toasts.set_child(Some(&middle));
        let split = gtk::Paned::builder()
            .start_child(&side.root)
            .end_child(&toasts)
            .resize_start_child(false)
            .shrink_start_child(false)
            .shrink_end_child(false)
            .position(access::scaled(SIDE_WIDTH))
            .vexpand(true)
            .build();
        split.add_css_class("dm-split");

        // ─── Fuß ───
        let foot = gtk::Box::new(gtk::Orientation::Vertical, 10);
        foot.add_css_class("dm-choose-foot");
        let name = gtk::Entry::builder().hexpand(true).activates_default(false).build();
        access::name(&name, &tr!("field-name"));
        let types = (!filters.is_empty()).then(|| {
            let labels: Vec<String> = filters.iter().map(Filter::label).collect();
            let d = gtk::DropDown::from_strings(&labels.iter().map(String::as_str).collect::<Vec<_>>());
            d.set_selected(filter.get() as u32);
            d.set_tooltip_text(Some(&tr!("choose-type")));
            access::name(&d, &tr!("choose-type"));
            d.add_css_class("dm-choose-type");
            d.set_factory(Some(&type_factory()));
            d.set_list_factory(Some(&type_list_factory()));
            d
        });
        let warn = gtk::Image::builder().icon_name("dialog-warning-symbolic").visible(false).build();
        warn.add_css_class("warning");
        let status = gtk::Label::builder().xalign(0.0).ellipsize(pango::EllipsizeMode::Middle).build();
        status.add_css_class("dm-choose-status");
        let free_name = gtk::Button::builder().label(tr!("choose-free-name")).visible(false).build();
        free_name.add_css_class("flat");
        free_name.add_css_class("dm-choose-free");
        let cancel = gtk::Button::with_label(&tr!("action-cancel"));
        let accept = gtk::Button::with_label(&ask.accept);
        accept.add_css_class("suggested-action");
        let buttons = gtk::Box::new(gtk::Orientation::Horizontal, 8);
        let info = gtk::Box::new(gtk::Orientation::Horizontal, 8);
        info.set_hexpand(true);
        for w in [warn.upcast_ref::<gtk::Widget>(), status.upcast_ref(), free_name.upcast_ref()] {
            info.append(w);
        }
        buttons.append(&info);
        let mut extras = Vec::new();
        if !ask.extras.is_empty() {
            let row = gtk::Box::new(gtk::Orientation::Horizontal, 16);
            for x in ask.extras {
                extras.push((x.id.clone(), extra_row(&row, x)));
            }
            foot.append(&row);
        }
        if ask.kind == Kind::Save {
            let row = gtk::Box::new(gtk::Orientation::Horizontal, 10);
            let label = gtk::Label::builder().label(tr!("field-name")).mnemonic_widget(&name).build();
            label.add_css_class("dm-choose-status");
            row.append(&label);
            row.append(&name);
            if let Some(t) = &types {
                row.append(t);
            }
            foot.append(&row);
        } else if let Some(t) = &types {
            buttons.append(t);
        }
        buttons.append(&cancel);
        buttons.append(&accept);
        foot.append(&buttons);

        let outer = gtk::Box::new(gtk::Orientation::Vertical, 0);
        outer.append(&head);
        outer.append(&bar);
        outer.append(&cmd);
        outer.append(&split);
        outer.append(&foot);
        let quick = QuickLook::new();
        quick.set_choosing(matches!(ask.kind, Kind::Open { .. }));
        let layers = gtk::Overlay::builder().child(&outer).build();
        layers.add_overlay(&quick.root);

        let window = adw::ApplicationWindow::builder()
            .application(app)
            .title(&ask.title)
            .default_width(access::scaled(set.choose_width))
            .default_height(access::scaled(set.choose_height))
            .modal(ask.modal)
            .content(&layers)
            .build();
        access::on_text_scale(&window, |w| w.set_size_request(access::scaled(MIN_WIDTH), access::scaled(MIN_HEIGHT)));
        window.add_css_class("dm-choose");
        // Eigene Gruppe: ein Dialog für den Browser darf die Fenster des Dateimanagers nicht sperren
        gtk::WindowGroup::new().add_window(&window);

        let c = Rc::new(Chooser {
            kind: ask.kind,
            window,
            toasts,
            outer,
            quick,
            pane,
            sidebar: side,
            pathbar,
            preview,
            preview_on: Cell::new(set.choose_preview),
            preview_btn,
            search,
            usual,
            places,
            scopes,
            views,
            stack,
            hits,
            hits_sel,
            hits_view,
            hits_note,
            new_btn,
            name,
            warn,
            status,
            free_name,
            accept,
            accept_label: ask.accept,
            filters,
            filter,
            pictures,
            extras,
            shown: RefCell::new(None),
            writable: Cell::new(None),
            taken: Cell::new(Taken::No),
            place_generation: Cell::new(0),
            name_generation: Cell::new(0),
            search_generation: Cell::new(0),
            index_loading: Cell::new(false),
            picked: RefCell::new(None),
            typed: Cell::new(None),
            quick_at: Cell::new(0),
            refresh_search: RefCell::new(None),
            reply: RefCell::new(Some(reply)),
        });
        me.replace(Rc::downgrade(&c));
        c.add_actions();
        c.connect(&cancel, types.as_ref());
        if c.kind == Kind::Save {
            c.name.set_text(&ask.name);
        }
        c.refresh();
        if !ask.token.is_empty() {
            c.window.set_startup_id(&ask.token);
        }
        attach(&c.window, &ask.parent);
        c.window.present();
        if c.kind == Kind::Save {
            c.name.grab_focus();
            c.select_stem();
        } else {
            c.pane.focus_list();
        }
        c
    }

    fn add_actions(self: &Rc<Self>) {
        let add = |name: &str, f: fn(&Rc<Self>)| {
            let a = gio::SimpleAction::new(name, None);
            let w = Rc::downgrade(self);
            a.connect_activate(move |_, _| {
                if let Some(c) = w.upgrade() {
                    f(&c);
                }
            });
            self.window.add_action(&a);
        };
        add("back", |c| c.leave_search(|c| c.pane.go_back()));
        add("forward", |c| c.leave_search(|c| c.pane.go_forward()));
        add("up", |c| c.leave_search(|c| c.pane.go_up()));
        add("home", |c| c.leave_search(|c| c.pane.go_home()));
        add("reload", |c| c.pane.reload());
        add("location", |c| c.pathbar.edit());
        add("filter", |c| {
            c.search.grab_focus();
        });
        add("close-tab", |c| c.finish(None));
        add("close-window", |c| c.finish(None));
        add("new-folder", |c| c.new_folder());

        let stateful = |name: &str, kind: Option<&glib::VariantTy>, state: glib::Variant, f: fn(&Rc<Self>, &glib::Variant)| {
            let a = gio::SimpleAction::new_stateful(name, kind, &state);
            let w = Rc::downgrade(self);
            a.connect_activate(move |a, arg| {
                let Some(c) = w.upgrade() else { return };
                let value = match (arg, a.state().and_then(|s| s.get::<bool>())) {
                    (Some(v), _) => v.clone(),
                    (None, Some(on)) => (!on).to_variant(),
                    _ => return,
                };
                f(&c, &value);
                c.sync_states();
            });
            self.window.add_action(&a);
        };
        let text = Some(glib::VariantTy::STRING);
        stateful("view", text, "".to_variant(), |c, v| {
            let mode = if v.str() == Some("icons") { ViewMode::Icons } else { ViewMode::Details };
            c.pane.set_view_mode(mode);
            let pictures = c.pictures;
            crate::settings::update(|s| if pictures { s.choose_pictures = mode } else { s.choose_view = mode });
        });
        stateful("sort-by", text, "".to_variant(), |c, v| {
            let desc = c.pane.sort_state().1;
            c.pane.set_sort(crate::settings::sort_from_id(v.str().unwrap_or_default()), desc);
        });
        stateful("sort-desc", None, false.to_variant(), |c, v| c.pane.set_sort(c.pane.sort_state().0, v.get() == Some(true)));
        stateful("hidden", None, false.to_variant(), |c, v| {
            c.pane.set_show_hidden(v.get() == Some(true));
            c.run_search();
        });
        stateful("preview", None, self.preview_on.get().to_variant(), |c, v| {
            let on = v.get() == Some(true);
            c.preview_on.set(on);
            crate::settings::update(|s| s.choose_preview = on);
            c.show_preview();
        });
        self.sync_states();
    }

    fn sync_states(&self) {
        let (col, desc) = self.pane.sort_state();
        let view = if self.pane.view_mode() == ViewMode::Icons { "icons" } else { "details" };
        for (name, state) in [
            ("view", view.to_variant()),
            ("sort-by", crate::settings::sort_id(col).to_variant()),
            ("sort-desc", desc.to_variant()),
            ("hidden", self.pane.show_hidden().to_variant()),
            ("preview", self.preview_on.get().to_variant()),
        ] {
            if let Some(a) = self.window.lookup_action(name).and_downcast::<gio::SimpleAction>() {
                a.set_state(&state);
            }
        }
    }

    fn connect(self: &Rc<Self>, cancel: &gtk::Button, types: Option<&gtk::DropDown>) {
        let with = |f: fn(&Rc<Self>)| {
            let w = Rc::downgrade(self);
            move || {
                if let Some(c) = w.upgrade() {
                    f(&c);
                }
            }
        };
        let f = with(|c| c.finish(None));
        cancel.connect_clicked(move |_| f());
        let f = with(|c| c.finish(None));
        self.window.connect_close_request(move |_| {
            f();
            glib::Propagation::Stop
        });
        // Von anderer Stelle geschlossen (Beenden, Sitzung endet): auch das ist „abgebrochen“
        let f = with(|c| c.finish(None));
        self.window.connect_destroy(move |_| f());
        let f = with(Self::accept);
        self.accept.connect_clicked(move |_| f());
        let f = with(Self::refresh);
        self.pane.connect_changed(f);
        let f = with(|c| c.pane.reload());
        let toasts = self.toasts.clone();
        let f = Rc::new(f);
        self.pane.connect_offline(move |text| {
            let toast = adw::Toast::builder().title(text).button_label(tr!("action-retry")).timeout(10).build();
            let f = f.clone();
            toast.connect_button_clicked(move |_| f());
            access::toast(&toasts, toast);
        });

        let w = Rc::downgrade(self);
        let go = move |target: gio::File| {
            if let Some(c) = w.upgrade() {
                c.leave_search(|_| ());
                c.pane.navigate(target);
                c.pane.focus_list();
            }
        };
        self.pathbar.connect_navigate(go.clone());
        self.sidebar.connect_navigate(go);
        let f = with(|c| c.pane.focus_list());
        self.pathbar.connect_cancel(f);
        let t = self.toasts.clone();
        self.sidebar.connect_notify(move |text| access::toast(&t, adw::Toast::new(text)));

        // Dateityp
        if let Some(d) = types {
            let w = Rc::downgrade(self);
            d.connect_selected_notify(move |d| {
                if let Some(c) = w.upgrade() {
                    c.set_type(d.selected() as usize);
                }
            });
        }

        // Name beim Speichern
        let f = with(|c| {
            c.check_name();
            c.show_status();
        });
        self.name.connect_changed(move |_| f());
        let f = with(Self::accept);
        self.name.connect_activate(move |_| f());
        let f = with(Self::take_free_name);
        self.free_name.connect_clicked(move |_| f());

        // Suche
        let f = with(|c| c.typed.set((!c.search.text().is_empty()).then(Instant::now)));
        self.search.connect_changed(move |_| f());
        let f = with(Self::run_search);
        self.search.connect_search_changed(move |_| f());
        for s in &self.scopes {
            let f = with(Self::run_search);
            s.connect_toggled(move |s| {
                if s.is_active() {
                    f();
                }
            });
        }
        // Der Index ist fertig geladen oder nachgezogen
        let f: Rc<dyn Fn()> = Rc::new(with(|c| {
            if c.in_hits() || c.index_loading.get() {
                c.run_search();
            }
        }));
        crate::search::subscribe(&f);
        self.refresh_search.replace(Some(f));
        let f = with(|c| {
            c.show_status();
            c.show_preview();
        });
        self.hits_sel.connect_selection_changed(move |_, _, _| f());
        let w = Rc::downgrade(self);
        self.hits_view.connect_activate(move |_, pos| {
            if let Some(c) = w.upgrade()
                && let Some((file, entry)) = c.hit(pos)
            {
                c.open_hit(file, &entry);
            }
        });
        let w = Rc::downgrade(self);
        self.search.connect_activate(move |_| {
            let Some(c) = w.upgrade().filter(|c| !c.search.text().is_empty()) else { return };
            let sel = if c.in_hits() { &c.hits_sel } else { return c.pane.focus_list() };
            if sel.selection().is_empty() && sel.n_items() > 0 {
                sel.select_item(0, true);
            }
            c.focus_hits();
        });

        // Schnellansicht
        let w = Rc::downgrade(self);
        self.quick.connect(move |e| {
            let Some(c) = w.upgrade() else { return };
            match e {
                QuickEvent::Step(by) => c.quick_step(by),
                QuickEvent::Close => c.close_quick(),
                QuickEvent::Open => {
                    c.close_quick();
                    c.accept();
                }
            }
        });

        let keys = gtk::EventControllerKey::new();
        keys.set_propagation_phase(gtk::PropagationPhase::Capture);
        let w = Rc::downgrade(self);
        keys.connect_key_pressed(move |_, key, _, mods| match w.upgrade() {
            Some(c) if c.key(key, mods) => glib::Propagation::Stop,
            _ => glib::Propagation::Proceed,
        });
        self.window.add_controller(keys);
        // Schmal bleibt kein Platz für die Vorschau
        let condition = adw::BreakpointCondition::new_length(
            adw::BreakpointConditionLengthType::MaxWidth,
            f64::from(PREVIEW_FROM),
            adw::LengthUnit::Sp,
        );
        let point = adw::Breakpoint::new(condition);
        let f = with(|c| c.set_narrow(true));
        point.connect_apply(move |_| f());
        let f = with(|c| c.set_narrow(false));
        point.connect_unapply(move |_| f());
        self.window.add_breakpoint(point);
    }

    fn set_narrow(self: &Rc<Self>, narrow: bool) {
        self.preview_btn.set_sensitive(!narrow);
        self.preview_btn.set_tooltip_text(Some(&if narrow { tr!("bar-preview-narrow") } else { tr!("bar-preview") }));
        self.show_preview();
    }

    // ─── Anzeige ───

    /// Ort, Auswahl oder Inhalt haben sich geändert.
    fn refresh(self: &Rc<Self>) {
        let loc = self.pane.location();
        if !self.shown.borrow().as_ref().is_some_and(|l| l.equal(&loc)) {
            self.shown.replace(Some(loc.clone()));
            self.sidebar.set_show_hidden(self.pane.show_hidden());
            self.pathbar.set_location(&loc);
            self.sidebar.set_location(&loc);
            self.search.set_text("");
            self.picked.replace(None);
            if let Some(l) = self.scopes[0].child().and_downcast::<gtk::Label>() {
                l.set_text(&tr!("choose-this-folder", name = folder_name(&loc)));
            }
            self.check_place();
            self.check_name();
        }
        for (name, on) in [("back", self.pane.can_go_back()), ("forward", self.pane.can_go_forward()), ("up", loc.parent().is_some())] {
            self.enable(name, on);
        }
        // Angeklickte Datei beim Speichern: ihr Name
        if self.kind == Kind::Save {
            let now = self.pane.single_selected().filter(|(_, e)| !e.is_dir()).map(|(_, e)| e.display);
            if now != *self.picked.borrow() {
                self.picked.replace(now.clone());
                if let Some(n) = now {
                    self.name.set_text(&n);
                }
            }
        }
        self.sync_states();
        self.show_status();
        self.show_preview();
        if self.quick.is_open() {
            match self.quick_subject() {
                Some(s) => self.quick.show(s),
                None => self.close_quick(),
            }
        }
    }

    fn enable(&self, action: &str, on: bool) {
        if let Some(a) = self.window.lookup_action(action).and_downcast::<gio::SimpleAction>() {
            a.set_enabled(on);
        }
    }

    /// Darf im geöffneten Ordner geschrieben werden? Klärt sich im Hintergrund.
    fn check_place(self: &Rc<Self>) {
        let g = self.place_generation.get() + 1;
        self.place_generation.set(g);
        self.writable.set(None);
        self.enable("new-folder", false);
        if self.pane.is_virtual() {
            self.writable.set(Some(false));
            return;
        }
        let loc = self.pane.location();
        let w = Rc::downgrade(self);
        glib::spawn_future_local(async move {
            let info = loc.query_info_future("access::can-write", gio::FileQueryInfoFlags::NONE, glib::Priority::DEFAULT).await;
            let Some(c) = w.upgrade().filter(|c| c.place_generation.get() == g) else { return };
            let on = info.is_ok_and(|i| !i.has_attribute("access::can-write") || i.boolean("access::can-write"));
            c.writable.set(Some(on));
            c.enable("new-folder", on);
            c.show_status();
        });
    }

    /// Gibt es den eingegebenen Namen hier schon?
    fn check_name(self: &Rc<Self>) {
        let g = self.name_generation.get() + 1;
        self.name_generation.set(g);
        self.taken.set(Taken::No);
        let name = self.name.text();
        if self.kind != Kind::Save || self.pane.is_virtual() || ops::check_name(&name).is_err() {
            return;
        }
        let file = self.pane.location().child(name.as_str());
        let w = Rc::downgrade(self);
        glib::spawn_future_local(async move {
            let taken = what_is(&file).await;
            let Some(c) = w.upgrade().filter(|c| c.name_generation.get() == g) else { return };
            c.taken.set(taken);
            c.show_status();
        });
    }

    /// Zeile unten und der Knopf daneben.
    fn show_status(&self) {
        let s = self.pane.status();
        let loc = self.pane.location();
        let place = folder_name(&loc);
        let usable = !self.pane.is_virtual() && loc.path().is_some() && s.error.is_none();
        let (mut warn, mut free, mut label) = (false, false, None);
        let (text, ok) = match &self.kind {
            Kind::Open { .. } => {
                let picks = self.picks();
                let files: Vec<&Entry> = picks.iter().map(|p| &p.1).filter(|e| !e.is_dir()).collect();
                let size: u64 = files.iter().map(|e| e.size).sum();
                let size = glib::format_size(size);
                match &files[..] {
                    [] if self.in_hits() => (tr!("choose-hits", n = self.hits.n_items()), !picks.is_empty()),
                    [] if self.index_loading.get() => (tr!("choose-index-loading"), !picks.is_empty()),
                    [] if s.error.is_none() && s.shown == 0 && s.total > 0 => (tr!("choose-none-fit"), false),
                    [] => (s.error.clone().unwrap_or_else(|| tr!("count-items", n = s.shown)), !picks.is_empty()),
                    [one] => (format!("{} · {size}", one.display), true),
                    many => (tr!("choose-files", n = many.len() as u32, size = size.as_str()), true),
                }
            }
            Kind::Folder { .. } => {
                let dirs = self.chosen_folders();
                let ok = !dirs.is_empty() && (usable || !self.picks().is_empty());
                match &dirs[..] {
                    [one] if ok => (tr!("choose-folder", path = pathbar::display_path(one)), true),
                    [] | [_] => (tr!("choose-no-folder"), false),
                    many => (tr!("choose-folders", n = many.len() as u32), true),
                }
            }
            Kind::SaveFiles(names) => (tr!("choose-saves-files", n = names.len() as u32, folder = place), usable),
            Kind::Save => {
                let name = self.name.text();
                match ops::check_name(&name) {
                    Err(_) if name.is_empty() => (tr!("choose-saves", folder = place), false),
                    Err(e) => {
                        warn = true;
                        (e, false)
                    }
                    Ok(()) if self.taken.get() == Taken::Folder => {
                        (warn, free) = (true, true);
                        (tr!("choose-taken-folder"), false)
                    }
                    Ok(()) if self.taken.get() == Taken::File => {
                        (warn, free) = (true, true);
                        label = Some(tr!("choose-replace"));
                        (tr!("choose-taken"), usable)
                    }
                    Ok(()) => (tr!("choose-saves", folder = place), usable),
                }
            }
        };
        // Wo nicht geschrieben werden darf, zählt nur das
        let (mut text, mut ok) = (text, ok);
        if self.kind.saves() && (self.writable.get() == Some(false) || !usable && !s.loading) {
            (warn, free, ok, label) = (true, false, false, None);
            text = if usable { tr!("choose-read-only", folder = folder_name(&loc)) } else { tr!("choose-no-save-here") };
        }
        self.warn.set_visible(warn);
        self.status.set_text(&text);
        self.status.set_tooltip_text(Some(&text));
        self.free_name.set_visible(free);
        let label = label.unwrap_or_else(|| self.accept_label.clone());
        if self.accept.label().as_deref() != Some(&label) {
            self.accept.set_label(&label);
        }
        self.accept.set_sensitive(ok);
    }

    fn show_preview(self: &Rc<Self>) {
        let want = self.preview_on.get() && self.preview_btn.is_sensitive();
        if self.preview.is_active() != want {
            self.preview.set_active(want);
        }
        if !want || self.quick.is_open() {
            return;
        }
        let picks = self.picks();
        let sel = match &picks[..] {
            [(file, entry)] => Selection::One { file: file.clone(), entry: entry.clone() },
            [] => {
                let file = self.pane.location();
                Selection::Folder { name: folder_name(&file), file, count: self.pane.status().shown }
            }
            many => Selection::Many { count: many.len() as u32, bytes: many.iter().map(|p| p.1.size).sum() },
        };
        self.preview.show(sel);
    }

    // ─── Auswahl ───

    fn in_hits(&self) -> bool {
        self.stack.visible_child_name().is_some_and(|n| n == "hits")
    }

    fn hit(&self, pos: u32) -> Option<(gio::File, Entry)> {
        let o = self.hits.item(pos).and_downcast::<glib::BoxedAnyObject>()?;
        let h = o.borrow::<NameHit>();
        Some((gio::File::for_path(&h.path), h.entry.clone()))
    }

    /// Was gerade markiert ist, in der Liste oder in den Treffern.
    fn picks(&self) -> Vec<(gio::File, Entry)> {
        if !self.in_hits() {
            return self.pane.selected();
        }
        let bits = self.hits_sel.selection();
        (0..bits.size()).filter_map(|i| self.hit(bits.nth(i as u32))).collect()
    }

    /// Markierte Ordner, sonst der geöffnete.
    fn chosen_folders(&self) -> Vec<gio::File> {
        let dirs: Vec<gio::File> = self.picks().into_iter().filter(|p| p.1.is_dir()).map(|p| p.0).collect();
        if dirs.is_empty() && !self.pane.is_virtual() { vec![self.pane.location()] } else { dirs }
    }

    /// Doppelklick oder Enter auf eine Datei.
    fn activated(self: &Rc<Self>, file: gio::File, entry: &Entry) {
        match self.kind {
            Kind::Open { .. } => {
                let picks = self.picks();
                // Enter mit mehreren markierten nimmt alle
                if picks.len() > 1 && picks.iter().any(|p| p.0.equal(&file)) { self.accept() } else { self.give(&[file]) }
            }
            Kind::Save => {
                self.name.set_text(&entry.display);
                self.accept();
            }
            _ => {}
        }
    }

    fn open_hit(self: &Rc<Self>, file: gio::File, entry: &Entry) {
        if entry.is_dir() {
            self.leave_search(|_| ());
            self.pane.navigate(file);
            self.pane.focus_list();
        } else if self.kind == Kind::Save {
            // Dorthin, mit ihrem Namen; ersetzt wird erst auf den Knopf
            let Some(dir) = file.parent() else { return };
            self.leave_search(|_| ());
            self.pane.navigate(dir);
            self.name.set_text(&entry.display);
            self.name.grab_focus();
        } else {
            self.activated(file, entry);
        }
    }

    /// Der blaue Knopf.
    fn accept(self: &Rc<Self>) {
        if !self.accept.is_sensitive() {
            return;
        }
        match &self.kind {
            Kind::Open { .. } => {
                let picks = self.picks();
                let files: Vec<gio::File> = picks.iter().filter(|p| !p.1.is_dir()).map(|p| p.0.clone()).collect();
                match (files.is_empty(), picks.first()) {
                    // Nur ein Ordner markiert: hinein
                    (true, Some((dir, _))) => {
                        let dir = dir.clone();
                        self.leave_search(|_| ());
                        self.pane.navigate(dir);
                        self.pane.focus_list();
                    }
                    _ => self.give(&files),
                }
            }
            Kind::Folder { .. } => self.give(&self.chosen_folders()),
            Kind::SaveFiles(names) => {
                let (names, dir) = (names.clone(), self.pane.location());
                let w = Rc::downgrade(self);
                glib::spawn_future_local(async move {
                    // Vorhandene nie überschreiben: das Programm hat die Namen vorgegeben, nicht der Mensch
                    let d = dir.clone();
                    let free = gio::spawn_blocking(move || {
                        choose::free_names(&names, |n| d.child(n).query_exists(gio::Cancellable::NONE))
                    });
                    let (Ok(free), Some(c)) = (free.await, w.upgrade()) else { return };
                    c.give(&free.iter().map(|n| dir.child(n)).collect::<Vec<_>>());
                });
            }
            Kind::Save => {
                let name = self.name.text().to_string();
                let file = self.pane.location().child(&name);
                let w = Rc::downgrade(self);
                glib::spawn_future_local(async move {
                    // Frisch nachsehen, die Anzeige könnte eben noch geprüft werden
                    let taken = what_is(&file).await;
                    let Some(c) = w.upgrade().filter(|c| c.name.text() == name) else { return };
                    match taken {
                        Taken::No => c.give(&[file]),
                        Taken::Folder => {
                            c.taken.set(taken);
                            c.show_status();
                        }
                        Taken::File => c.ask_replace(file, &name),
                    }
                });
            }
        }
    }

    fn ask_replace(self: &Rc<Self>, file: gio::File, name: &str) {
        let body = tr!("choose-replace-body", folder = folder_name(&self.pane.location()));
        let d = adw::AlertDialog::new(Some(&tr!("choose-replace-title", name = name)), Some(&body));
        d.add_response("cancel", &tr!("action-cancel"));
        d.add_response("replace", &tr!("choose-replace-do"));
        d.set_response_appearance("replace", adw::ResponseAppearance::Destructive);
        d.set_default_response(Some("cancel"));
        d.set_close_response("cancel");
        let w = Rc::downgrade(self);
        d.connect_response(Some("replace"), move |_, _| {
            if let Some(c) = w.upgrade() {
                c.give(std::slice::from_ref(&file));
            }
        });
        d.present(Some(&self.window));
        crate::fileops::test_answer(&d);
    }

    /// Dateien übergeben. Andere Programme kennen nur Pfade auf diesem Rechner (Netzorte sind dort eingehängt).
    fn give(self: &Rc<Self>, files: &[gio::File]) {
        let Some(uris) = files.iter().map(choose::local_uri).collect::<Option<Vec<_>>>() else {
            return access::toast(&self.toasts, adw::Toast::new(&tr!("choose-no-path")));
        };
        if uris.is_empty() {
            return;
        }
        let folder = if self.kind.folder() && !matches!(self.kind, Kind::SaveFiles(_)) { files[0].clone() } else { files[0].parent().unwrap_or_else(|| files[0].clone()) };
        crate::settings::update(|s| s.choose_folder = folder.uri().to_string());
        let extras = self.extras.iter().map(|(id, row)| {
            let value = match row {
                ExtraRow::Check(b) => b.is_active().to_string(),
                ExtraRow::List(d, ids) => ids.get(d.selected() as usize).cloned().unwrap_or_default(),
            };
            (id.clone(), value)
        });
        self.finish(Some(Answer { uris, filter: self.filter.get(), extras: extras.collect() }));
    }

    fn finish(self: &Rc<Self>, answer: Option<Answer>) {
        let Some(reply) = self.reply.take() else { return };
        if !self.window.is_maximized() {
            let (w, h) = self.window.default_size();
            let scale = access::text_scale().max(1.0);
            if w > 0 && h > 0 {
                crate::settings::update(|s| {
                    s.choose_width = (f64::from(w) / scale).round() as i32;
                    s.choose_height = (f64::from(h) / scale).round() as i32;
                });
            }
        }
        reply(answer);
        self.quick.close();
        self.window.destroy();
        let me = self.clone();
        // Nicht mitten in einer Rückmeldung des Fensters aufräumen
        glib::idle_add_local_once(move || {
            OPEN.with(|o| o.borrow_mut().retain(|c| !Rc::ptr_eq(c, &me)));
            // Sicher: das Fenster ist zerstört und kommt nicht wieder
            unsafe { me.window.run_dispose() };
            drop(me);
            crate::service::release_memory();
        });
    }

    // ─── Speichern ───

    fn select_stem(&self) {
        let name = self.name.text();
        let stem = ops::split_ext(&name).0.chars().count() as i32;
        self.name.select_region(0, stem);
    }

    fn set_type(self: &Rc<Self>, at: usize) {
        let Some(f) = self.filters.get(at) else { return };
        self.filter.set(at);
        self.pane.refilter();
        if self.kind == Kind::Save {
            let name = self.name.text();
            let new = choose::name_for(&name, &self.filters, f);
            if new != name {
                self.name.set_text(&new);
            }
        }
        self.run_search();
    }

    fn take_free_name(self: &Rc<Self>) {
        let (name, dir) = (self.name.text().to_string(), self.pane.location());
        let w = Rc::downgrade(self);
        glib::spawn_future_local(async move {
            let free = gio::spawn_blocking(move || ops::unique_name(&dir, &name)).await;
            if let (Ok(free), Some(c)) = (free, w.upgrade()) {
                c.name.set_text(&free);
                c.name.grab_focus();
                c.select_stem();
            }
        });
    }

    fn new_folder(self: &Rc<Self>) {
        let taken = {
            let w = Rc::downgrade(self);
            move |n: &str| w.upgrade().is_some_and(|c| c.pane.has_name(n))
        };
        let initial = ops::unique_with(&tr!("name-folder"), &taken);
        let w = Rc::downgrade(self);
        crate::fileops::name_popover(
            self.new_btn.upcast_ref(),
            &tr!("create-folder"),
            &initial,
            false,
            &tr!("create-do"),
            move |name| taken(name).then(|| tr!("name-taken", name = name)),
            move |name| {
                let Some(c) = w.upgrade() else { return };
                let here = c.pane.location();
                let w = w.clone();
                crate::fileops::run(Job::CreateFolder { parent: here.uri().to_string(), name: name.clone() }, move |r| {
                    let Some(c) = w.upgrade().filter(|c| c.pane.location().equal(&here)) else { return };
                    match r.errors.first() {
                        Some(e) => access::toast(&c.toasts, adw::Toast::new(e)),
                        // Gleich hinein: dafür wurde er angelegt
                        None => {
                            c.pane.navigate(here.child(&name));
                            if c.kind == Kind::Save { c.name.grab_focus_without_selecting() } else { c.pane.focus_list(); true };
                        }
                    }
                });
            },
        );
    }

    // ─── Suche ───

    /// Suche beenden, dann `go`.
    fn leave_search(self: &Rc<Self>, go: impl Fn(&Rc<Self>)) {
        if !self.search.text().is_empty() {
            self.search.set_text("");
            self.run_search();
        }
        go(self);
    }

    fn run_search(self: &Rc<Self>) {
        let g = self.search_generation.get() + 1;
        self.search_generation.set(g);
        let text = self.search.text().trim().to_string();
        if text.is_empty() {
            self.index_loading.set(false);
            return self.filter_here("", false);
        }
        let loc = self.pane.location();
        let here = loc.path().filter(|_| !self.pane.is_virtual());
        self.scopes[0].set_sensitive(true);
        let place = match self.scopes.iter().position(|s| s.is_active()) {
            Some(1) => Place::Home,
            Some(2) => Place::Computer,
            _ => match here {
                Some(p) => Place::Folder(p),
                // „Zuletzt verwendet“ steht nicht im Index
                None => return self.filter_here(&text, true),
            },
        };
        let in_folder = matches!(place, Place::Folder(_));
        let (filters, at, kind) = (self.filters.clone(), self.filter.get(), self.kind.clone());
        let hidden = self.pane.show_hidden();
        let w = Rc::downgrade(self);
        glib::spawn_future_local(async move {
            glib::timeout_future(SEARCH_DELAY).await;
            let current = |w: &Weak<Self>| w.upgrade().filter(|c| c.search_generation.get() == g);
            if current(&w).is_none() {
                return;
            }
            let found = crate::search::by_name(&text, place, hidden, |e| {
                !kind.folder() && filters.get(at).is_none_or(|f| f.accepts(&e.display, &e.content_type))
            })
            .await;
            let Some(c) = current(&w) else { return };
            c.index_loading.set(matches!(found, NameHits::Loading));
            match found {
                NameHits::Found(list) => c.show_hits(list),
                // Ohne Index wenigstens die Namen in diesem Ordner
                NameHits::Off => c.filter_here(&text, false),
                NameHits::Loading | NameHits::Unknown if in_folder => c.filter_here(&text, true),
                NameHits::Loading => c.say_hits(&tr!("choose-index-loading")),
                NameHits::Unknown => c.say_hits(&tr!("choose-no-hits")),
            }
        });
    }

    /// Nur die Liste des Ordners filtern. `scopes`: die Wahl, wo gesucht wird, bleibt stehen.
    fn filter_here(self: &Rc<Self>, text: &str, scopes: bool) {
        let typing = self.typing_in_list();
        self.pane.set_filter_text(text);
        self.set_searching(scopes);
        self.stack.set_visible_child_name("files");
        self.hits.remove_all();
        self.keep_typing(typing);
        self.show_status();
        self.show_preview();
    }

    fn show_hits(self: &Rc<Self>, list: Vec<NameHit>) {
        let items: Vec<glib::BoxedAnyObject> = list.into_iter().map(glib::BoxedAnyObject::new).collect();
        let empty = items.is_empty();
        let typing = self.typing_in_list();
        self.hits.splice(0, self.hits.n_items(), &items);
        self.say(if empty { tr!("choose-no-hits") } else { String::new() });
        self.open_hits(typing);
    }

    fn say_hits(self: &Rc<Self>, text: &str) {
        let typing = self.typing_in_list();
        self.hits.remove_all();
        self.say(text.to_string());
        self.open_hits(typing);
    }

    fn say(&self, text: String) {
        self.hits_note.set_visible(!text.is_empty());
        self.hits_note.set_text(&text);
    }

    fn open_hits(self: &Rc<Self>, typing: bool) {
        self.set_searching(true);
        self.stack.set_visible_child_name("hits");
        self.keep_typing(typing);
        self.show_status();
        self.show_preview();
    }

    fn set_searching(&self, on: bool) {
        self.places.set_visible(on);
        self.usual.set_visible(!on);
        // Treffer stehen immer als Liste da
        self.views.set_sensitive(!on);
    }

    fn typing_in_list(&self) -> bool {
        self.focus().is_some_and(|f| f.is_ancestor(&self.stack))
    }

    /// Die Liste, in der getippt wurde, ist womöglich weg: im Suchfeld weiter, sonst ginge das nächste Zeichen ins Leere.
    fn keep_typing(&self, typing: bool) {
        if typing && !self.search.text().is_empty() {
            self.search.grab_focus();
            self.search.set_position(-1);
        }
    }

    fn focus(&self) -> Option<gtk::Widget> {
        gtk::prelude::GtkWindowExt::focus(&self.window)
    }

    fn focus_hits(&self) {
        let bits = self.hits_sel.selection();
        let at = if bits.is_empty() { 0 } else { bits.nth(0) };
        if self.hits.n_items() > 0 {
            self.hits_view.scroll_to(at, None, gtk::ListScrollFlags::FOCUS | gtk::ListScrollFlags::SELECT, None);
        }
        self.hits_view.grab_focus();
    }

    // ─── Schnellansicht und Tasten ───

    fn quick_subject(&self) -> Option<Subject> {
        let (n, name) = (self.pane.status().shown, folder_name(&self.pane.location()));
        if self.in_hits() {
            let bits = self.hits_sel.selection();
            let pos = (!bits.is_empty()).then(|| bits.nth(self.quick_at.get().min(bits.size() as u32 - 1)))?;
            let (file, entry) = self.hit(pos)?;
            let position = (tr!("quick-position", at = pos + 1, n = self.hits.n_items()), tr!("quick-of-results"));
            return Some(Subject { file, entry, position });
        }
        let count = self.pane.selected_count() as u32;
        let at = self.quick_at.get().min(count.saturating_sub(1));
        let (file, entry, pos) = self.pane.selected_at(at)?;
        let position = if count > 1 {
            (tr!("quick-position", at = at + 1, n = count), tr!("quick-of-selected"))
        } else {
            (tr!("quick-position", at = pos + 1, n = n), tr!("quick-of-folder", name = name))
        };
        Some(Subject { file, entry, position })
    }

    fn open_quick(&self) {
        self.quick_at.set(0);
        if let Some(s) = self.quick_subject() {
            self.outer.set_can_focus(false);
            self.quick.show(s);
        }
    }

    fn close_quick(self: &Rc<Self>) {
        if !self.quick.is_open() {
            return;
        }
        self.quick.close();
        self.outer.set_can_focus(true);
        if self.in_hits() { self.focus_hits() } else { self.pane.focus_selected() }
        self.show_preview();
    }

    fn quick_step(self: &Rc<Self>, by: i32) {
        let bits = self.hits_sel.selection();
        let count = if self.in_hits() { bits.size() } else { self.pane.selected_count() } as u32;
        if count > 1 {
            self.quick_at.set(self.quick_at.get().min(count - 1).saturating_add_signed(by).min(count - 1));
        } else if !self.in_hits() {
            // Die Anzeige zieht `refresh` nach
            return self.pane.select_neighbour(by);
        } else if count == 1 && self.hits.n_items() > 0 {
            let next = bits.nth(0).saturating_add_signed(by).min(self.hits.n_items() - 1);
            self.hits_sel.select_item(next, true);
        }
        if let Some(s) = self.quick_subject() {
            self.quick.show(s);
        }
    }

    /// Tasten vor allen anderen; `true`: erledigt.
    fn key(self: &Rc<Self>, key: gdk::Key, mods: gdk::ModifierType) -> bool {
        use gdk::{Key, ModifierType as M};
        if self.window.visible_dialog().is_some() {
            return false;
        }
        if self.quick.is_open() {
            return self.quick.key(key, mods);
        }
        let mods = mods & (M::SHIFT_MASK | M::CONTROL_MASK | M::ALT_MASK | M::SUPER_MASK);
        let focus = self.focus();
        let within = |w: &gtk::Widget| focus.as_ref().is_some_and(|f| f == w || f.is_ancestor(w));
        if focus.as_ref().is_some_and(|f| f.ancestor(gtk::Popover::static_type()).is_some()) {
            return false;
        }
        let ctrl = mods == M::CONTROL_MASK;
        let searching = within(self.search.upcast_ref());
        let in_text = focus.as_ref().is_some_and(|f| f.is::<gtk::Text>());
        match key.to_lower() {
            // Nicht das ganze Programm beenden
            Key::q if ctrl => self.finish(None),
            Key::Return | Key::KP_Enter if ctrl => self.accept(),
            Key::Escape if mods.is_empty() => {
                // Die Pfadeingabe bricht sich selbst ab
                if within(self.pathbar.root.upcast_ref()) && in_text {
                    return false;
                }
                if self.search.text().is_empty() && !searching {
                    self.finish(None);
                } else {
                    self.leave_search(|c| c.pane.focus_list());
                }
            }
            // Auch von „Suchen in …“ aus, nach einem Klick dort
            Key::Down | Key::KP_Down if (searching || within(self.places.upcast_ref())) && mods.is_empty() => {
                if self.in_hits() { self.focus_hits() } else { self.pane.focus_list() }
            }
            Key::BackSpace if mods.is_empty() && !in_text && self.search.text().is_empty() => self.pane.go_up(),
            Key::space | Key::KP_Space if mods.is_empty() && !in_text && within(self.stack.upcast_ref()) => {
                if self.typed.get().is_some_and(|t| t.elapsed() < crate::window::TYPING) {
                    let mut end = -1;
                    self.search.insert_text(" ", &mut end);
                } else if self.picks().is_empty() {
                    // GTK markiert damit den Eintrag mit dem Fokus, den dann zeigen
                    let w = Rc::downgrade(self);
                    glib::idle_add_local_once(move || {
                        if let Some(c) = w.upgrade() {
                            c.open_quick();
                        }
                    });
                    return false;
                } else {
                    self.open_quick();
                }
            }
            _ => return false,
        }
        true
    }
}

async fn what_is(file: &gio::File) -> Taken {
    let info = file.query_info_future("standard::type", gio::FileQueryInfoFlags::NONE, glib::Priority::DEFAULT).await;
    match info {
        Ok(i) if i.file_type() == gio::FileType::Directory => Taken::Folder,
        Ok(_) => Taken::File,
        Err(_) => Taken::No,
    }
}

/// Zum Fenster des Programms gehören, das gefragt hat: bleibt davor und sperrt es. Ohne gültige Angabe ein Fenster für sich.
fn attach(window: &adw::ApplicationWindow, parent: &str) {
    unsafe extern "C" {
        fn gdk_wayland_toplevel_set_transient_for_exported(
            toplevel: *mut std::ffi::c_void,
            handle: *const std::ffi::c_char,
        ) -> glib::ffi::gboolean;
    }
    let Some(handle) = parent.strip_prefix("wayland:").filter(|h| !h.is_empty()) else { return };
    let Ok(handle) = std::ffi::CString::new(handle) else { return };
    gtk::prelude::WidgetExt::realize(window);
    let Some(surface) = window.surface() else { return };
    if surface.type_().name() != "GdkWaylandToplevel" {
        return;
    }
    // Sicher: die Oberfläche ist vom geprüften Typ und lebt, der Text endet mit Null; GDK kopiert, was es braucht
    unsafe { gdk_wayland_toplevel_set_transient_for_exported(surface.as_ptr().cast(), handle.as_ptr()) };
}

fn extra_row(to: &gtk::Box, x: Extra) -> ExtraRow {
    if x.options.is_empty() {
        let b = gtk::CheckButton::builder().label(&x.label).active(x.initial == "true").build();
        to.append(&b);
        return ExtraRow::Check(b);
    }
    let labels: Vec<&str> = x.options.iter().map(|o| o.1.as_str()).collect();
    let d = gtk::DropDown::from_strings(&labels);
    d.set_selected(x.options.iter().position(|o| o.0 == x.initial).unwrap_or(0) as u32);
    access::name(&d, &x.label);
    let b = gtk::Box::new(gtk::Orientation::Horizontal, 8);
    b.append(&gtk::Label::new(Some(&x.label)));
    b.append(&d);
    to.append(&b);
    ExtraRow::List(d, x.options.into_iter().map(|o| o.0).collect())
}

/// Dateityp im Knopf: lange Aufzählungen („*.jpg, *.jpeg, …“) kürzen.
fn type_factory() -> gtk::SignalListItemFactory {
    text_factory(22, pango::EllipsizeMode::End)
}

/// In der aufgeklappten Liste mehr davon.
fn type_list_factory() -> gtk::SignalListItemFactory {
    text_factory(48, pango::EllipsizeMode::End)
}

fn text_factory(chars: i32, cut: pango::EllipsizeMode) -> gtk::SignalListItemFactory {
    let f = gtk::SignalListItemFactory::new();
    f.connect_setup(move |_, o| {
        let Some(item) = o.downcast_ref::<gtk::ListItem>() else { return };
        item.set_child(Some(&gtk::Label::builder().xalign(0.0).ellipsize(cut).max_width_chars(chars).build()));
    });
    f.connect_bind(|_, o| {
        let Some(item) = o.downcast_ref::<gtk::ListItem>() else { return };
        let Some(text) = item.item().and_downcast::<gtk::StringObject>().map(|s| s.string()) else { return };
        if let Some(l) = item.child().and_downcast::<gtk::Label>() {
            l.set_text(&text);
            l.set_tooltip_text(Some(&text));
        }
    });
    f
}

// ─── Trefferliste ───

fn hit_list(sel: &gtk::SelectionModel) -> gtk::ColumnView {
    let view = gtk::ColumnView::builder().model(sel).hexpand(true).build();
    view.add_css_class("dm-list");
    access::name(&view, &tr!("choose-hits-name"));
    let column = |title: String, big: bool, width: i32, make: fn() -> gtk::Widget, fill: fn(&gtk::Widget, &NameHit)| {
        let f = gtk::SignalListItemFactory::new();
        f.connect_setup(move |_, o| {
            if let Some(li) = o.downcast_ref::<gtk::ListItem>() {
                li.set_child(Some(&make()));
            }
        });
        f.connect_bind(move |_, o| {
            let Some(li) = o.downcast_ref::<gtk::ListItem>() else { return };
            if let (Some(w), Some(item)) = (li.child(), li.item().and_downcast::<glib::BoxedAnyObject>()) {
                fill(&w, &item.borrow::<NameHit>());
            }
        });
        let col = gtk::ColumnViewColumn::new(Some(&title), Some(f));
        col.set_expand(big);
        if width > 0 {
            access::on_text_scale(&col, move |c| c.set_fixed_width(access::scaled(width)));
        }
        view.append_column(&col);
    };
    column(
        tr!("field-name"),
        true,
        0,
        || {
            let row = gtk::Box::new(gtk::Orientation::Horizontal, 10);
            row.append(&gtk::Image::builder().pixel_size(18).build());
            row.append(&gtk::Label::builder().xalign(0.0).ellipsize(pango::EllipsizeMode::Middle).build());
            row.upcast()
        },
        |w, h| {
            let dark = adw::StyleManager::default().is_dark();
            if let Some(i) = w.first_child().and_downcast::<gtk::Image>() {
                i.set_paintable(icons::file(Category::of(&h.entry), dark).as_ref());
            }
            if let Some(l) = w.last_child().and_downcast::<gtk::Label>() {
                l.set_markup(&markup(&h.entry.display, h.mark, dark));
            }
            w.set_tooltip_text(Some(&h.entry.display));
        },
    );
    column(
        tr!("field-place"),
        true,
        0,
        || gtk::Label::builder().xalign(0.0).ellipsize(pango::EllipsizeMode::End).css_classes(["dm-dim"]).build().upcast(),
        |w, h| {
            if let Some(l) = w.downcast_ref::<gtk::Label>() {
                l.set_text(&h.place);
                l.set_tooltip_text(Some(&h.place));
            }
        },
    );
    column(
        tr!("field-size"),
        false,
        100,
        || gtk::Label::builder().xalign(1.0).margin_end(8).css_classes(["dm-dim", "numeric"]).build().upcast(),
        |w, h| {
            if let Some(l) = w.downcast_ref::<gtk::Label>() {
                l.set_text(&if h.entry.is_dir() { String::new() } else { glib::format_size(h.entry.size).to_string() });
            }
        },
    );
    access::numeric_title(&view);
    view
}

/// Fundstelle im Namen fett und in der Akzentfarbe (Entwurf).
fn markup(text: &str, mark: Option<(usize, usize)>, dark: bool) -> String {
    let parts = mark.and_then(|(a, b)| Some((text.get(..a)?, text.get(a..b)?, text.get(b..)?)));
    let Some((before, hit, after)) = parts else { return glib::markup_escape_text(text).to_string() };
    let color = if dark { "#8ab8f5" } else { "#1a5fb4" };
    let [before, hit, after] = [before, hit, after].map(glib::markup_escape_text);
    format!("{before}<span weight=\"bold\" foreground=\"{color}\">{hit}</span>{after}")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fundstelle() {
        assert_eq!(markup("a<b", None, false), "a&lt;b");
        let m = markup("Rüge & Co", Some((0, 5)), false);
        assert!(m.starts_with("<span") && m.contains(">Rüge</span> &amp; Co"));
        // Passt die Stelle nicht zum Text, dann eben ohne
        assert_eq!(markup("ü", Some((0, 1)), false), "ü");
    }
}
