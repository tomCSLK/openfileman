//! Ein Ansichtsbereich: die Liste eines Ordners mit Verlauf, Filter und Sortierung. Kopfleiste, Befehlsleiste
//! und Statuszeile gehören dem Fenster und lesen den Zustand über [`Pane::status`]; Änderungen meldet der
//! Bereich über [`Pane::connect_changed`]. Später gibt es mehrere Bereiche (Tabs, geteilte Ansicht).
//!
//! Grundsatz: Die Oberfläche wartet nie auf das Dateisystem. Gelesen wird im Hintergrund
//! ([`dm_core::listing`]), eingefügt in wenigen vorsortierten Stapeln, nachsortiert schrittweise.

use std::cell::{Cell, RefCell};
use std::collections::{HashMap, HashSet};
use std::ffi::OsString;
use std::rc::{Rc, Weak};
use std::time::Duration;

use adw::prelude::*;
use dm_core::compare::Mark;
use dm_core::{Category, Cancel, Event, KindFilter, SortColumn, Source, sort};
use dm_i18n::tr;
use gtk::{gdk, gio, glib};

use crate::format;
use crate::icons;
use crate::item::{Fill, Item, entry_of};

type OpenFn = Rc<dyn Fn(gio::File)>;

/// Ordnervergleich (2.6): Zeichen je Name und ob dieser Bereich rechts steht („nur rechts“).
#[derive(Clone)]
pub struct CompareMarks {
    pub marks: Rc<HashMap<OsString, Mark>>,
    pub right: bool,
}

/// Bereich im Auswahldialog (10.1): hier wird nichts geöffnet und nichts abgelegt, und was man umstellt, gilt nur dort.
pub struct Choice {
    /// Mehrere Dateien auf einmal
    pub multiple: bool,
    /// Dateien blass: gewählt wird ein Ordner bzw. ein neuer Name
    pub pale_files: bool,
    /// Lässt der gewählte Dateityp diese Datei zu?
    pub accepts: Box<dyn Fn(&dm_core::Entry) -> bool>,
    /// Doppelklick oder Enter auf eine Datei
    pub on_file: Box<dyn Fn(gio::File, dm_core::Entry)>,
    /// Sortierung geändert (Spalte, absteigend?)
    pub on_sort: Box<dyn Fn(SortColumn, bool)>,
}

/// Name der Abzeichen-Widgets; in den Kacheln mit Zusatz, dort ohne „gleich“ (Entwurf)
const BADGE: &str = "dm-cmp";
const BADGE_TILE: &str = "dm-cmp-tile";

fn new_badge(tile: bool) -> gtk::Label {
    let b = gtk::Label::builder().visible(false).build();
    b.set_widget_name(if tile { BADGE_TILE } else { BADGE });
    b.add_css_class("dm-cmp");
    b
}

/// Abzeichen nach dem Zeichen setzen (oder ausblenden).
fn paint_badge(badge: &gtk::Label, cmp: Option<&CompareMarks>, name: &std::ffi::OsStr) {
    let mark = cmp.and_then(|c| c.marks.get(name).copied());
    let tile = badge.widget_name() == BADGE_TILE;
    let (text, class) = match mark {
        Some(Mark::Same) if !tile => (tr!("mark-same"), "same"),
        Some(Mark::Only) if cmp.is_some_and(|c| c.right) => (tr!("mark-only-right"), "only-r"),
        Some(Mark::Only) => (tr!("mark-only-left"), "only-l"),
        Some(Mark::Newer) => (tr!("mark-newer"), "newer"),
        Some(Mark::Older) => (tr!("mark-older"), "older"),
        Some(Mark::Differs) => (tr!("mark-differs"), "differs"),
        Some(Mark::Inside(s)) => (tr!("mark-inside", n = s.differences()), "newer"),
        Some(Mark::Unclear) => (tr!("mark-unclear"), "older"),
        _ => (String::new(), ""),
    };
    badge.set_tooltip_text(match mark {
        Some(Mark::Inside(s)) => Some(tr!("mark-inside-tip", counts = crate::compare::counts(&s))),
        Some(Mark::Unclear) => Some(tr!("mark-unclear-tip")),
        _ => None,
    }
    .as_deref());
    for c in ["same", "only-r", "only-l", "newer", "older", "differs"] {
        badge.remove_css_class(c);
    }
    badge.set_visible(!text.is_empty());
    if !text.is_empty() {
        badge.set_text(&text);
        badge.add_css_class(class);
    }
}

/// Das Abzeichen in einer Zelle suchen (höchstens drei Ebenen tief).
fn find_badge(w: &gtk::Widget, depth: u32) -> Option<gtk::Label> {
    if w.widget_name() == BADGE || w.widget_name() == BADGE_TILE {
        return w.clone().downcast::<gtk::Label>().ok();
    }
    if depth == 0 {
        return None;
    }
    let mut child = w.first_child();
    while let Some(c) = child {
        if let Some(b) = find_badge(&c, depth - 1) {
            return Some(b);
        }
        child = c.next_sibling();
    }
    None
}

/// Ansicht der Liste (Strg+1/2/3). Alle drei zeigen dasselbe Modell: Auswahl und Sortierung bleiben beim
/// Wechsel erhalten.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum ViewMode {
    /// Spalten Name, Geändert, Größe, Typ
    #[default]
    Details,
    /// Kleine Symbole, Namen in Spalten von oben nach unten (wie „Liste“ im Windows-Explorer)
    List,
    /// Große Symbole in Kacheln
    Icons,
}

impl ViewMode {
    pub fn id(self) -> &'static str {
        match self {
            ViewMode::Details => "details",
            ViewMode::List => "list",
            ViewMode::Icons => "icons",
        }
    }

    pub fn from_id(id: &str) -> Self {
        match id {
            "list" => ViewMode::List,
            "icons" => ViewMode::Icons,
            _ => ViewMode::Details,
        }
    }
}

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

/// Zelle und ihr Listeneintrag (beide schwach)
type CellRef = (glib::WeakRef<gtk::Widget>, glib::WeakRef<gtk::ListItem>);

pub struct Pane {
    /// Wurzel-Widget, wird in Fenster, Tab oder geteilte Ansicht gesetzt
    pub root: gtk::ScrolledWindow,
    view: gtk::ColumnView,
    /// „Liste“ und „Symbole“ (Strg+2/3), über demselben Auswahlmodell wie `view`
    list_grid: gtk::GridView,
    icon_grid: gtk::GridView,
    mode: Cell<ViewMode>,
    store: gio::ListStore,
    filter: gtk::CustomFilter,
    sorted: gtk::SortListModel,
    selection: gtk::SelectionModel,
    columns: RefCell<Vec<(gtk::ColumnViewColumn, SortColumn)>>,
    state: RefCell<State>,
    show_hidden: Cell<bool>,
    /// Spalte „Typ“ ausblenden: in der geteilten Ansicht immer, sonst wenn der Bereich zu schmal ist
    compact_split: Cell<bool>,
    /// Wie viele Stufen von Spalten aus Platzmangel fehlen, siehe `update_narrow`
    compact_narrow: Cell<u8>,
    /// Nach Anlegen/Umbenennen: diese Namen markieren, sobald sie in der Liste stehen
    select_pending: RefCell<Vec<OsString>>,
    /// Nach Papierkorb/Löschen: den Eintrag an dieser Stelle markieren, sobald die Auswahl weg ist
    removal_pos: Cell<Option<u32>>,
    kind: Cell<KindFilter>,
    /// Meldungen gehen an das Fenster (Toast)
    notify: Rc<dyn Fn(&str)>,
    listeners: RefCell<Vec<Rc<dyn Fn()>>>,
    change_pending: Cell<bool>,
    live: RefCell<Live>,
    /// Name → Eintrag, damit Live-Änderungen ihren Eintrag finden, ohne die ganze Liste abzusuchen
    index: RefCell<HashMap<OsString, Item>>,
    /// Mittelklick auf einen Ordner: im neuen Tab öffnen (setzt das Fenster)
    on_open_tab: RefCell<Option<OpenFn>>,
    /// Zelle → Listeneintrag (Zeiger als Schlüssel), damit das Ablegen den Eintrag unter dem Mauszeiger findet
    cells: RefCell<HashMap<usize, CellRef>>,
    /// Rechtsklick (setzt das Fenster): Widget, Stelle darin, auf einem Eintrag?
    on_context: RefCell<Option<ContextFn>>,
    /// Netzort nicht erreichbar (setzt das Fenster: Hinweis mit „Erneut versuchen“)
    on_offline: RefCell<Option<TextFn>>,
    /// Ordnervergleich (2.6): Zeichen, Spalte „Vergleich“, nur Unterschiede zeigen
    compare: RefCell<Option<CompareMarks>>,
    compare_col: RefCell<Option<gtk::ColumnViewColumn>>,
    only_diff: Cell<bool>,
    /// Zählt Dateioperationen, die hier oder in Unterordnern etwas geändert haben können
    touched: Cell<u32>,
    /// Papierkorb (7.1): eigene Spalten und Sortierung. Nach Löschdatum sortiert stehen Ordner nicht vorn (`mixed`)
    trash_mode: Cell<bool>,
    mixed: Rc<Cell<bool>>,
    dirs_sorter: gtk::CustomSorter,
    /// Belegung des Papierkorbs und für welche Anzahl von Einträgen sie gilt
    trash_bytes: Cell<Option<u64>>,
    trash_seen: Cell<Option<u32>>,
    choice: Option<Choice>,
}

type ContextFn = Rc<dyn Fn(&gtk::Widget, f64, f64, bool)>;

impl Drop for Pane {
    /// Tab geschlossen: Laden abbrechen, Überwachung beenden.
    fn drop(&mut self) {
        if let Some(c) = self.state.get_mut().cancel.take() {
            c.cancel();
        }
        if let Some(m) = self.live.get_mut().monitor.take() {
            m.cancel();
        }
        if std::env::var_os("DM_ZEIT").is_some() {
            eprintln!("Bereich freigegeben: {}", self.state.get_mut().location.parse_name());
        }
    }
}

/// Live-Aktualisierung: Ordnerüberwachung und gesammelte, noch nicht eingepflegte Änderungen.
#[derive(Default)]
struct Live {
    monitor: Option<gio::FileMonitor>,
    /// Namen, die neu gelesen werden müssen (neu, geändert oder weg)
    dirty: HashSet<OsString>,
    /// Umbenennungen (alt, neu); der Eintrag behält sein Objekt und damit die Markierung
    renames: Vec<(OsString, OsString)>,
    scheduled: bool,
    /// Ein Nachlesen läuft; das nächste wartet, damit Ergebnisse nicht überholt werden
    busy: bool,
}

/// Wartezeit, in der Änderungen gesammelt werden (z. B. beim Kopieren vieler Dateien).
const LIVE_DELAY: Duration = Duration::from_millis(150);
/// Höchstzahl der Zeilen in „Liste“ bzw. Spalten in „Symbole“. GTK 4.14 legt Arbeit je möglicher Spalte an:
/// mit 1000 hing das Umschalten bei 20 000 Einträgen fast 9 s, mit 32 bzw. 16 dauert es 60–140 ms. Reicht für
/// über 1100 px hohe Listen bzw. rund 2000 px breite Symbolansichten.
const LIST_MAX_ROWS: u32 = 32;
/// Platz, den die Namensspalte mindestens behält, bevor „Typ“ weicht.
const NAME_MIN: i32 = 220;
/// Ebenso im Papierkorb, bevor „Ursprungsort“ weicht (der steht dann im Hinweis beim Überfahren)
const NAME_MIN_TRASH: i32 = 160;
/// Ebenso, bevor „Größe“ und danach das Datum weicht
const NAME_TIGHT: i32 = 130;
const ICONS_MAX_COLUMNS: u32 = 16;
/// Mehr gesammelte Änderungen auf einmal: Ordner neu laden statt einzeln einpflegen.
const LIVE_MAX: usize = 5000;

struct State {
    location: gio::File,
    back: Vec<gio::File>,
    forward: Vec<gio::File>,
    cancel: Option<Cancel>,
    generation: u64,
    needle: String,
    /// Suchtext wie eingegeben (für das Suchfeld beim Tabwechsel)
    needle_raw: String,
    /// Nach dem Laden diesen Eintrag markieren (beim Hochgehen: der Ordner, aus dem man kam)
    focus_name: Option<OsString>,
    /// Nach dem Laden den Fokus auf den ersten Eintrag setzen (wenn nichts anderes gemerkt ist)
    focus_first: Option<()>,
    loading: bool,
    elapsed: Option<Duration>,
    error: Option<String>,
    free: Option<u64>,
    /// Netzort (Phase 3): „smb · 4 ms“ nach der Probe; `false` = nicht erreichbar
    net: Option<(String, bool)>,
}

type TextFn = Rc<dyn Fn(&str)>;

/// Wie lange ein Netzort ohne Antwort lesen darf, bis er als „antwortet nicht“ gemeldet wird.
const NET_STALL: Duration = Duration::from_secs(8);

thread_local! {
    /// Zuletzt mit Einfachklick geöffnet
    static CLICKED: Cell<Option<std::time::Instant>> = const { Cell::new(None) };
}

/// Öffnete gerade eben ein Einfachklick? Dann gehört dieser Klick noch dazu (gewohnter Doppelklick): er öffnete sonst
/// dieselbe Datei zweimal oder im neuen Ordner, was dort unter dem Mauszeiger liegt.
pub fn just_clicked() -> bool {
    let time = gtk::Settings::default().map_or(400, |s| s.gtk_double_click_time()).max(0) as u64;
    CLICKED.get().is_some_and(|t| t.elapsed() < std::time::Duration::from_millis(time))
}

/// Öffnen mit Einfachklick, wenn es so eingestellt ist; mit Strg oder Umschalt wird weiter markiert. Nicht GTKs eigenes
/// `single-click-activate`: das markiert schon, worüber der Mauszeiger fährt, und hebt damit die Auswahl auf.
pub fn single_click(cell: &impl IsA<gtk::Widget>, li: &gtk::ListItem, open: impl Fn(u32) + Clone + 'static) {
    let click = gtk::GestureClick::builder().button(1).build();
    let li = li.downgrade();
    click.connect_released(move |g, _, x, y| {
        use gdk::ModifierType as M;
        let held = M::CONTROL_MASK | M::SHIFT_MASK | M::ALT_MASK | M::SUPER_MASK;
        if !crate::settings::get().single_click || g.current_event_state().intersects(held) || just_clicked() {
            return;
        }
        // Erst daneben losgelassen: doch nicht öffnen
        if !g.widget().is_some_and(|w| w.contains(x, y)) {
            return;
        }
        let Some(pos) = li.upgrade().map(|l| l.position()).filter(|p| *p != gtk::INVALID_LIST_POSITION) else { return };
        CLICKED.set(Some(std::time::Instant::now()));
        // Nach der Liste, die beim Loslassen noch markiert
        glib::idle_add_local_once({
            let open = open.clone();
            move || open(pos)
        });
    });
    cell.add_controller(click);
}

/// `bind` füllt die Zelle und meldet sie am Eintrag an, damit sie sich nach einer Änderung neu füllt (11.1);
/// `unbind` meldet sie wieder ab und löst die Zelle vom Eintrag.
fn bind_fill(factory: &gtk::SignalListItemFactory, fill: Fill) {
    factory.connect_bind(move |_, obj| {
        let li = obj.downcast_ref::<gtk::ListItem>().expect("ListItem");
        fill(li);
        if let Some(item) = li.item().and_downcast::<Item>() {
            item.watch(li, &fill);
        }
    });
    factory.connect_unbind(|_, obj| {
        let li = obj.downcast_ref::<gtk::ListItem>().expect("ListItem");
        if let Some(item) = li.item().and_downcast::<Item>() {
            item.unwatch(li);
            if let Some(w) = li.child() {
                item.clear_widget(&w);
            }
        }
    });
}

impl Pane {
    pub fn new(start: gio::File, notify: impl Fn(&str) + 'static) -> Rc<Self> {
        let s = crate::settings::get();
        Self::build(start, Rc::new(notify), None, s.fixed_view.unwrap_or(s.view), (s.sort, s.sort_desc))
    }

    /// Für den Auswahldialog (10.1), mit eigener Ansicht und Sortierung.
    pub fn for_choice(start: gio::File, notify: impl Fn(&str) + 'static, choice: Choice, view: ViewMode, sort: (SortColumn, bool)) -> Rc<Self> {
        Self::build(start, Rc::new(notify), Some(choice), view, sort)
    }

    fn build(start: gio::File, notify: Rc<dyn Fn(&str)>, choice: Option<Choice>, view_mode: ViewMode, sort_by: (SortColumn, bool)) -> Rc<Self> {
        let several = choice.as_ref().is_none_or(|c| c.multiple);
        let store = gio::ListStore::new::<Item>();
        let filter = gtk::CustomFilter::new(|_| true);
        let filtered = gtk::FilterListModel::new(Some(store.clone()), Some(filter.clone()));

        let sorter = gtk::MultiSorter::new();
        let mixed = Rc::new(Cell::new(false));
        let m = mixed.clone();
        let dirs_sorter = gtk::CustomSorter::new(move |a, b| {
            if m.get() { gtk::Ordering::Equal } else { sort::dirs_first(&entry_of(a), &entry_of(b)).into() }
        });
        sorter.append(dirs_sorter.clone());
        let sorted = gtk::SortListModel::new(Some(filtered), Some(sorter.clone()));
        // Nachsortieren in kleinen Schritten zwischen den Bildern, statt die Oberfläche anzuhalten
        sorted.set_incremental(true);
        let selection: gtk::SelectionModel = if several {
            gtk::MultiSelection::new(Some(sorted.clone())).upcast()
        } else {
            gtk::SingleSelection::builder().model(&sorted).autoselect(false).can_unselect(true).build().upcast()
        };

        let view = gtk::ColumnView::new(Some(selection.clone()));
        view.set_show_column_separators(false);
        view.set_reorderable(false);
        view.set_enable_rubberband(several);
        view.add_css_class("dm-list");

        // Liste: waagerecht laufend, Spalten von oben nach unten gefüllt. Die Raster bekommen das Modell erst,
        // wenn sie gezeigt werden: eine unsichtbare Ansicht am Modell arbeitet sonst jede Änderung mit (bei
        // 20 000 Einträgen dauerte das Laden und Schließen ein Vielfaches)
        let list_grid = gtk::GridView::builder()
            .orientation(gtk::Orientation::Horizontal)
            .max_columns(LIST_MAX_ROWS)
            .enable_rubberband(several)
            .build();
        list_grid.add_css_class("dm-grid");
        list_grid.add_css_class("dm-listmode");
        let icon_grid = gtk::GridView::builder().max_columns(ICONS_MAX_COLUMNS).enable_rubberband(several).build();
        icon_grid.add_css_class("dm-grid");
        icon_grid.add_css_class("dm-icons");

        crate::access::name_columns(&view, &tr!("list-name"));
        crate::access::name(&list_grid, &tr!("list-name"));
        crate::access::name(&icon_grid, &tr!("list-name"));
        let root = gtk::ScrolledWindow::builder().child(&view).vexpand(true).hexpand(true).build();

        let pane = Rc::new(Self {
            root,
            view,
            list_grid,
            icon_grid,
            mode: Cell::new(ViewMode::Details),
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
                needle_raw: String::new(),
                focus_name: None,
                focus_first: None,
                loading: false,
                elapsed: None,
                error: None,
                free: None,
                net: None,
            }),
            // Versteckte Dateien wie zuletzt gewählt (1.10)
            show_hidden: Cell::new(crate::settings::get().hidden),
            compact_split: Cell::new(false),
            compact_narrow: Cell::new(0),
            select_pending: RefCell::new(Vec::new()),
            removal_pos: Cell::new(None),
            kind: Cell::new(KindFilter::All),
            notify,
            listeners: RefCell::new(Vec::new()),
            change_pending: Cell::new(false),
            live: RefCell::new(Live::default()),
            index: RefCell::new(HashMap::new()),
            on_open_tab: RefCell::new(None),
            cells: RefCell::new(HashMap::new()),
            on_context: RefCell::new(None),
            on_offline: RefCell::new(None),
            compare: RefCell::new(None),
            compare_col: RefCell::new(None),
            only_diff: Cell::new(false),
            touched: Cell::new(0),
            trash_mode: Cell::new(false),
            mixed,
            dirs_sorter,
            trash_bytes: Cell::new(None),
            trash_seen: Cell::new(None),
            choice,
        });

        pane.add_columns();
        pane.apply_compact();
        pane.add_grid_factories();
        if let Some(s) = pane.view.sorter() {
            sorter.append(s);
        }
        // Ansicht und Sortierung wie zuletzt gewählt (1.10)
        pane.set_sort(sort_by.0, sort_by.1);
        pane.connect_signals();
        if pane.choice.is_none() {
            pane.drop_target();
        }
        pane.background_click();
        pane.switch_view(view_mode);
        pane.load(start);
        pane
    }

    // ─── Aufbau ───────────────────────────────────────────────────────────────

    fn add_columns(self: &Rc<Self>) {
        let factory = gtk::SignalListItemFactory::new();
        let weak = Rc::downgrade(self);
        factory.connect_setup(move |_, obj| {
            let li = obj.downcast_ref::<gtk::ListItem>().expect("ListItem");
            let row = gtk::Box::new(gtk::Orientation::Horizontal, 10);
            let image = gtk::Image::new();
            image.set_pixel_size(18);
            row.append(&image);
            row.append(&gtk::Label::builder().xalign(0.0).ellipsize(gtk::pango::EllipsizeMode::Middle).build());
            Self::setup_cell(&weak, &row, li);
            li.set_child(Some(&row));
        });
        let weak = Rc::downgrade(self);
        let fill: Fill = Rc::new(move |li| {
            let Some(item) = li.item().and_downcast::<Item>() else { return };
            let e = item.entry();
            let pale = weak.upgrade().is_some_and(|p| p.is_pale(&e));
            let row = li.child().and_downcast::<gtk::Box>().expect("Box");
            let image = row.first_child().and_downcast::<gtk::Image>().expect("Image");
            let dark = adw::StyleManager::default().is_dark();
            match icons::file(Category::of(&e), dark) {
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
            set_pale(&row, pale);
            let tip = if e.trashed.is_some() {
                Some(format!("{}\n{}", e.display, tr!("list-from", place = format::origin(&e))))
            } else {
                e.symlink.then(|| tr!("list-link", name = e.display.as_str()))
            };
            row.set_tooltip_text(tip.as_deref());
            drop(e);
            item.set_widget(&row);
        });
        bind_fill(&factory, fill);
        let col = gtk::ColumnViewColumn::new(Some(&tr!("field-name")), Some(factory));
        col.set_expand(true);
        col.set_resizable(true);
        col.set_sorter(Some(&column_sorter(SortColumn::Name)));
        self.view.append_column(&col);
        self.columns.borrow_mut().push((col, SortColumn::Name));

        // Reihenfolge und Breiten wie im Entwurf
        // Nur im Papierkorb (7.1)
        self.text_column(&tr!("field-origin"), 170, 0.0, SortColumn::Origin, format::origin);
        self.text_column(&tr!("field-deleted"), format::modified_width(), 0.0, SortColumn::Deleted, format::deleted);
        self.text_column(&tr!("field-modified"), format::modified_width(), 0.0, SortColumn::Modified, |e| format::modified(e.mtime));
        self.text_column(&tr!("field-size"), 100, 1.0, SortColumn::Size, format::size);
        self.text_column(&tr!("field-type"), 180, 0.0, SortColumn::Type, format::kind);

        // „Vergleich“ (2.6): nur im Ordnervergleich sichtbar
        let factory = gtk::SignalListItemFactory::new();
        let weak = Rc::downgrade(self);
        factory.connect_setup(move |_, obj| {
            let li = obj.downcast_ref::<gtk::ListItem>().expect("ListItem");
            let cell = gtk::Box::new(gtk::Orientation::Horizontal, 0);
            let badge = new_badge(false);
            badge.set_valign(gtk::Align::Center);
            cell.append(&badge);
            Self::setup_cell(&weak, &cell, li);
            li.set_child(Some(&cell));
        });
        let weak = Rc::downgrade(self);
        let fill: Fill = Rc::new(move |li| {
            let (Some(p), Some(item)) = (weak.upgrade(), li.item().and_downcast::<Item>()) else { return };
            if let Some(b) = li.child().and_then(|c| c.first_child()).and_downcast::<gtk::Label>() {
                paint_badge(&b, p.compare.borrow().as_ref(), &item.entry().name);
            }
        });
        bind_fill(&factory, fill);
        let col = gtk::ColumnViewColumn::new(Some(&tr!("field-compare")), Some(factory));
        crate::access::on_text_scale(&col, |c| c.set_fixed_width(crate::access::scaled(100)));
        col.set_visible(false);
        self.view.append_column(&col);
        self.compare_col.replace(Some(col));
    }

    /// Zellen für „Liste“ (kleines Symbol, Name) und „Symbole“ (großes Symbol, Name darunter).
    fn add_grid_factories(self: &Rc<Self>) {
        for (grid, big) in [(&self.list_grid, false), (&self.icon_grid, true)] {
            let factory = gtk::SignalListItemFactory::new();
            let weak = Rc::downgrade(self);
            factory.connect_setup(move |_, obj| {
                let li = obj.downcast_ref::<gtk::ListItem>().expect("ListItem");
                let (cell, image, label) = if big {
                    let cell = gtk::Box::new(gtk::Orientation::Vertical, 6);
                    // Breit genug für übliche Namen wie „IMG_4801.jpg“; übriger Platz geht gleichmäßig an die Spalten
                    let image = crate::thumbs::Tile::default();
                    image.set_halign(gtk::Align::Center);
                    let label = gtk::Label::builder()
                        .ellipsize(gtk::pango::EllipsizeMode::End)
                        .max_width_chars(16)
                        .justify(gtk::Justification::Center)
                        .build();
                    label.add_css_class("dm-icon-name");
                    (cell, image.upcast::<gtk::Widget>(), label)
                } else {
                    let cell = gtk::Box::new(gtk::Orientation::Horizontal, 8);
                    cell.set_width_request(crate::access::scaled(240));
                    let image = gtk::Image::new();
                    image.set_pixel_size(18);
                    let label = gtk::Label::builder().xalign(0.0).hexpand(true).ellipsize(gtk::pango::EllipsizeMode::End).build();
                    (cell, image.upcast(), label)
                };
                if big {
                    // Abzeichen oben rechts auf dem Symbol (Entwurf)
                    let overlay = gtk::Overlay::new();
                    overlay.set_child(Some(&image));
                    let badge = new_badge(true);
                    badge.set_halign(gtk::Align::End);
                    badge.set_valign(gtk::Align::Start);
                    overlay.add_overlay(&badge);
                    cell.append(&overlay);
                    cell.append(&label);
                } else {
                    cell.append(&image);
                    cell.append(&label);
                    let badge = new_badge(false);
                    badge.set_valign(gtk::Align::Center);
                    cell.append(&badge);
                }
                Self::setup_cell(&weak, &cell, li);
                li.set_child(Some(&cell));
            });
            let weak = Rc::downgrade(self);
            let fill: Fill = Rc::new(move |li| {
                let Some(item) = li.item().and_downcast::<Item>() else { return };
                let e = item.entry();
                let cell = li.child().and_downcast::<gtk::Box>().expect("Box");
                let first = cell.first_child().expect("Symbol");
                let pane = weak.upgrade();
                if let (Some(p), Some(b)) = (&pane, find_badge(cell.upcast_ref(), 2)) {
                    paint_badge(&b, p.compare.borrow().as_ref(), &e.name);
                }
                let dark = adw::StyleManager::default().is_dark();
                if let Some(tile) = tile_of(&first) {
                    // Erst das Symbol, das Vorschaubild kommt nach (liegt es im Speicher, gleich)
                    tile.set_icon(icons::file_sized(Category::of(&e), dark, 128));
                    if let Some(p) = &pane {
                        let (t, kind) = (tile.downgrade(), e.content_type.clone());
                        crate::thumbs::request(&tile, &p.file_of(&e), &e, crate::thumbs::TILE, move |texture| {
                            if let Some(t) = t.upgrade() {
                                t.set_thumb(texture, &kind);
                            }
                        });
                    }
                } else if let Some(image) = first.downcast_ref::<gtk::Image>() {
                    match icons::file(Category::of(&e), dark) {
                        Some(t) => image.set_paintable(Some(&t)),
                        None => image.set_from_gicon(&gio::content_type_get_symbolic_icon(&e.content_type)),
                    }
                }
                first.next_sibling().and_downcast::<gtk::Label>().expect("Label").set_text(&e.display);
                if e.hidden {
                    cell.add_css_class("dim-label");
                } else {
                    cell.remove_css_class("dim-label");
                }
                set_pale(&cell, pane.as_ref().is_some_and(|p| p.is_pale(&e)));
                item.set_widget(&cell);
                // Voller Name als Hinweis (in den Ansichten oft gekürzt)
                let tip = if e.trashed.is_some() {
                    format!("{}\n{}", e.display, tr!("list-from", place = format::origin(&e)))
                } else if e.symlink { tr!("list-link", name = e.display.as_str()) } else { e.display.clone() };
                cell.set_tooltip_text(Some(&tip));
            });
            bind_fill(&factory, fill);
            factory.connect_unbind(|_, obj| {
                let li = obj.downcast_ref::<gtk::ListItem>().expect("ListItem");
                if let Some(tile) = li.child().and_then(|c| c.first_child()).and_then(|f| tile_of(&f)) {
                    crate::thumbs::cancel(&tile);
                }
            });
            grid.set_factory(Some(&factory));
        }
    }

    fn text_column(
        self: &Rc<Self>,
        title: &str,
        width: i32,
        xalign: f32,
        column: SortColumn,
        text: fn(&dm_core::Entry) -> String,
    ) {
        let factory = gtk::SignalListItemFactory::new();
        let weak = Rc::downgrade(self);
        factory.connect_setup(move |_, obj| {
            let li = obj.downcast_ref::<gtk::ListItem>().expect("ListItem");
            let label = gtk::Label::builder().xalign(xalign).ellipsize(gtk::pango::EllipsizeMode::End).build();
            label.add_css_class("dm-dim");
            if xalign > 0.5 {
                label.add_css_class("numeric");
                label.set_margin_end(8);
            }
            Self::setup_cell(&weak, &label, li);
            li.set_child(Some(&label));
        });
        let fill: Fill = Rc::new(move |li| {
            let Some(item) = li.item().and_downcast::<Item>() else { return };
            li.child().and_downcast::<gtk::Label>().expect("Label").set_text(&text(&item.entry()));
        });
        bind_fill(&factory, fill);
        let col = gtk::ColumnViewColumn::new(Some(title), Some(factory));
        crate::access::on_text_scale(&col, move |c| c.set_fixed_width(crate::access::scaled(width)));
        col.set_resizable(true);
        col.set_sorter(Some(&column_sorter(column)));
        self.view.append_column(&col);
        if xalign > 0.5 {
            crate::access::numeric_title(&self.view);
        }
        self.columns.borrow_mut().push((col, column));
    }

    fn connect_signals(self: &Rc<Self>) {
        // Schmaler Bereich: „Typ“ weg, damit der Name lesbar bleibt (Breite = sichtbarer Teil der Liste)
        let w = Rc::downgrade(self);
        // Vorschaubilder für das, was jetzt zu sehen ist
        self.root.vadjustment().connect_value_changed(|_| crate::thumbs::pump());
        self.root.vadjustment().connect_page_size_notify(|_| crate::thumbs::pump());
        self.root.connect_map(|_| crate::thumbs::pump());
        self.root.hadjustment().connect_page_size_notify(move |adj| {
            let width = adj.page_size();
            let w = w.clone();
            // Nicht mitten in der Größenberechnung umbauen
            glib::idle_add_local_once(move || with(&w, |p| p.update_narrow(width)));
        });
        let weak = Rc::downgrade(self);
        self.filter.set_filter_func(move |obj| {
            let Some(pane) = weak.upgrade() else { return true };
            let e = entry_of(obj);
            if e.hidden && !pane.show_hidden.get() {
                return false;
            }
            if !pane.kind.get().matches(&e) {
                return false;
            }
            if !e.is_dir() && pane.choice.as_ref().is_some_and(|c| !(c.accepts)(&e)) {
                return false;
            }
            // Nur Unterschiede: „gleich“ weg, ebenso Ordner auf beiden Seiten ohne Zeichen (nicht hineinverglichen)
            if pane.only_diff.get()
                && let Some(c) = pane.compare.borrow().as_ref()
                && !matches!(c.marks.get(&e.name), Some(m) if *m != Mark::Same)
            {
                return false;
            }
            let st = pane.state.borrow();
            st.needle.is_empty() || e.key.contains(st.needle.as_str())
        });

        let w = Rc::downgrade(self);
        self.view.connect_activate(move |_, pos| with(&w, |p| p.activate_from_view(pos)));
        for grid in [&self.list_grid, &self.icon_grid] {
            let w = Rc::downgrade(self);
            grid.connect_activate(move |_, pos| with(&w, |p| p.activate_from_view(pos)));
        }


        // Rücktaste = hoch, nur wenn die Liste den Fokus hat (in Textfeldern löscht sie)
        for widget in [self.view.upcast_ref::<gtk::Widget>(), self.list_grid.upcast_ref(), self.icon_grid.upcast_ref()] {
            let shortcuts = gtk::ShortcutController::new();
            let w = Rc::downgrade(self);
            shortcuts.add_shortcut(gtk::Shortcut::new(
                gtk::ShortcutTrigger::parse_string("BackSpace"),
                Some(gtk::CallbackAction::new(move |_, _| {
                    with(&w, |p| p.go_up());
                    glib::Propagation::Stop
                })),
            ));
            widget.add_controller(shortcuts);
        }

        let w = Rc::downgrade(self);
        self.sorted.connect_items_changed(move |_, _, _, _| with(&w, |p| p.emit_changed()));
        let w = Rc::downgrade(self);
        self.selection.connect_selection_changed(move |_, _, _| with(&w, |p| p.emit_changed()));
        if let Some(s) = self.view.sorter() {
            let w = Rc::downgrade(self);
            s.connect_changed(move |_, _| {
                with(&w, |p| {
                    // Zuletzt gewählte Sortierung merken (Kopfzeile oder Menü)
                    let (col, desc) = p.sort_state();
                    // Der Papierkorb hat seine eigene Sortierung, sie gilt nur dort
                    if let Some(c) = &p.choice {
                        (c.on_sort)(col, desc);
                    } else if !p.trash_mode.get() {
                        crate::settings::update(|s| {
                            s.sort = col;
                            s.sort_desc = desc;
                        });
                    }
                    let mixed = p.trash_mode.get() && col == SortColumn::Deleted;
                    if p.mixed.replace(mixed) != mixed {
                        p.dirs_sorter.changed(gtk::SorterChange::Different);
                    }
                    p.emit_changed();
                })
            });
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
        adw::StyleManager::default().connect_dark_notify(move |_| with(&w, |p| p.repaint()));
    }

    /// Alle Zellen neu füllen (Farbschema, Vorschaubilder ein/aus). Eine Änderungsmeldung des Modells reicht nicht: GTK
    /// behält Zellen, deren Eintrag derselbe geblieben ist. Stelle und Auswahl bleiben.
    pub fn repaint(&self) {
        match self.mode.get() {
            ViewMode::Details => {
                for (col, _) in self.columns.borrow().iter() {
                    let f = col.factory();
                    col.set_factory(None::<&gtk::ListItemFactory>);
                    col.set_factory(f.as_ref());
                }
            }
            mode => {
                let grid = if mode == ViewMode::List { &self.list_grid } else { &self.icon_grid };
                let f = grid.factory();
                grid.set_factory(None::<&gtk::ListItemFactory>);
                grid.set_factory(f.as_ref());
            }
        }
    }

    pub fn connect_open_tab(&self, f: impl Fn(gio::File) + 'static) {
        *self.on_open_tab.borrow_mut() = Some(Rc::new(f));
    }

    /// Mittelklick auf eine Zelle öffnet einen Ordner in einem neuen Tab (im Hintergrund, wie im Browser).
    /// Je Zelle: Mittelklick (im neuen Tab öffnen), Ziehen, Eintrag für das Ablegen merken.
    fn setup_cell(weak: &Weak<Self>, cell: &impl IsA<gtk::Widget>, li: &gtk::ListItem) {
        let w = weak.clone();
        single_click(cell, li, move |pos| with(&w, |p| p.activate(pos)));
        Self::middle_click(weak, cell, li);
        Self::right_click(weak, cell, li);
        if let Some(p) = weak.upgrade() {
            if p.choice.is_none() {
                Self::drag_source(weak, cell, li);
            }
            let mut cells = p.cells.borrow_mut();
            if cells.len() > 4000 {
                cells.retain(|_, (w, l)| w.upgrade().is_some() && l.upgrade().is_some());
            }
            let w = cell.upcast_ref::<gtk::Widget>();
            cells.insert(w.as_ptr() as usize, (w.downgrade(), li.downgrade()));
        }
    }

    /// Ziehen aus der Liste: die Auswahl (bzw. der Eintrag unter dem Mauszeiger, wenn er nicht markiert ist).
    fn drag_source(weak: &Weak<Self>, cell: &impl IsA<gtk::Widget>, li: &gtk::ListItem) {
        let source = gtk::DragSource::new();
        source.set_actions(crate::dnd::ACTIONS);
        let (w, l) = (weak.clone(), li.downgrade());
        source.connect_prepare(move |_, _, _| {
            let (pane, li) = (w.upgrade()?, l.upgrade()?);
            let pos = li.position();
            if pos == gtk::INVALID_LIST_POSITION {
                return None;
            }
            if !pane.selection.is_selected(pos) {
                pane.selection.select_item(pos, true);
            }
            let files: Vec<gio::File> = pane.selected().into_iter().map(|(f, _)| f).collect();
            if files.is_empty() {
                return None;
            }
            crate::dnd::start_drag(files.iter().map(|f| f.uri().to_string()).collect());
            Some(gdk::ContentProvider::for_value(&gdk::FileList::from_array(&files).to_value()))
        });
        let (w, l) = (weak.clone(), li.downgrade());
        source.connect_drag_begin(move |_, drag| {
            let Some(pane) = w.upgrade() else { return };
            let n = pane.selected_count() as usize;
            let entry = l.upgrade().and_then(|li| li.item()).and_downcast::<Item>().map(|i| i.entry().clone());
            let dark = adw::StyleManager::default().is_dark();
            let paintable = entry.and_then(|e| icons::file_sized(Category::of(&e), dark, 96)).map(|t| t.upcast());
            crate::dnd::drag_icon(drag, paintable, n);
        });
        source.connect_drag_end(|_, _, _| crate::dnd::end_drag());
        cell.add_controller(source);
    }

    /// Ablegen auf den Bereich: auf eine Ordnerzeile in diesen Ordner, sonst in den angezeigten Ordner.
    fn drop_target(self: &Rc<Self>) {
        let w = Rc::downgrade(self);
        crate::dnd::dynamic_target(&self.root, move |x, y| {
            let pane = w.upgrade()?;
            let location = pane.location();
            if let Some((item, row)) = pane.item_at(x, y)
                && item.entry().is_dir()
                // Im Papierkorb gibt es nur „hineinwerfen“
                && !pane.is_trash()
            {
                let file = pane.file_of(&item.entry());
                return Some((file, row));
            }
            Some((location, pane.root.clone().upcast()))
        }, {
            // Verweilen beim Ziehen über einem Ordner: ihn öffnen (4b.1)
            let w = Rc::downgrade(self);
            move |dest| {
                if let Some(pane) = w.upgrade()
                    && !pane.location().equal(&dest)
                {
                    pane.navigate(dest);
                }
            }
        });
    }

    /// Eintrag und Zeilen-Widget unter einem Punkt (in Koordinaten von `root`).
    fn item_at(&self, x: f64, y: f64) -> Option<(Item, gtk::Widget)> {
        let view = self.current_view();
        let p = self.root.compute_point(&view, &gtk::graphene::Point::new(x as f32, y as f32))?;
        let mut cur = view.pick(p.x() as f64, p.y() as f64, gtk::PickFlags::DEFAULT);
        let mut item: Option<Item> = None;
        let cells = self.cells.borrow();
        while let Some(w) = cur {
            if w == view {
                return None;
            }
            if item.is_none()
                && let Some((ww, li)) = cells.get(&(w.as_ptr() as usize))
                && ww.upgrade().as_ref() == Some(&w)
            {
                item = li.upgrade().and_then(|li| li.item()).and_downcast::<Item>();
            }
            let parent = w.parent();
            // Zeile: Kind der Liste (Details) bzw. des Rasters
            if parent.as_ref().is_some_and(|p| p.is::<gtk::ListView>() || p.is::<gtk::GridView>()) {
                return item.map(|i| (i, w));
            }
            cur = parent;
        }
        None
    }

    /// Rechtsklick auf einen Eintrag: ihn markieren, wenn er es nicht ist, dann das Kontextmenü (2.4).
    fn right_click(weak: &Weak<Self>, cell: &impl IsA<gtk::Widget>, li: &gtk::ListItem) {
        let right = gtk::GestureClick::builder().button(3).build();
        let (w, l) = (weak.clone(), li.downgrade());
        right.connect_pressed(move |g, _, x, y| {
            let (Some(pane), Some(li)) = (w.upgrade(), l.upgrade()) else { return };
            let pos = li.position();
            if pos == gtk::INVALID_LIST_POSITION {
                return;
            }
            g.set_state(gtk::EventSequenceState::Claimed);
            if !pane.selection.is_selected(pos) {
                pane.selection.select_item(pos, true);
            }
            if let Some(widget) = g.widget() {
                pane.context(&widget, x, y, true);
            }
        });
        cell.add_controller(right);
    }

    /// Liegt der Punkt (in Koordinaten von `root`) auf freier Fläche der Liste? Nicht auf einer Zeile oder Kachel,
    /// nicht auf den Spaltenköpfen oder Bildlaufleisten.
    fn empty_at(&self, x: f64, y: f64) -> bool {
        let view = self.current_view();
        let Some(p) = self.root.compute_point(&view, &gtk::graphene::Point::new(x as f32, y as f32)) else { return false };
        let mut cur = view.pick(p.x() as f64, p.y() as f64, gtk::PickFlags::DEFAULT);
        while let Some(w) = cur {
            if w.is::<gtk::ListView>() || w.is::<gtk::GridView>() {
                return true;
            }
            let parent = w.parent();
            // Zeile bzw. Kachel (auch ihr Rand zwischen den Zellen)
            if parent.as_ref().is_some_and(|p| p.is::<gtk::ListView>() || p.is::<gtk::GridView>()) || w == view {
                return false;
            }
            cur = parent;
        }
        false
    }

    /// Rechtsklick ins Leere: Auswahl aufheben, Menü für den Ordner. Linksklick ins Leere ohne Strg/Umschalt hebt
    /// die Auswahl auf wie in „Dateien“ (11.2); ein aufgezogener Rahmen meldet kein Loslassen und bleibt unberührt.
    fn background_click(self: &Rc<Self>) {
        let left = gtk::GestureClick::builder().button(1).build();
        let w = Rc::downgrade(self);
        left.connect_released(move |g, n, x, y| {
            use gdk::ModifierType as M;
            let Some(pane) = w.upgrade() else { return };
            if n != 1 || g.current_event_state().intersects(M::CONTROL_MASK | M::SHIFT_MASK) || !pane.empty_at(x, y) {
                return;
            }
            pane.selection.unselect_all();
        });
        self.root.add_controller(left);

        let right = gtk::GestureClick::builder().button(3).build();
        let w = Rc::downgrade(self);
        right.connect_pressed(move |g, _, x, y| {
            let Some(pane) = w.upgrade() else { return };
            g.set_state(gtk::EventSequenceState::Claimed);
            pane.selection.unselect_all();
            pane.context(&pane.root.clone().upcast(), x, y, false);
        });
        self.root.add_controller(right);
    }

    pub fn connect_context(&self, f: impl Fn(&gtk::Widget, f64, f64, bool) + 'static) {
        *self.on_context.borrow_mut() = Some(Rc::new(f));
    }

    fn context(&self, widget: &gtk::Widget, x: f64, y: f64, on_item: bool) {
        let cb = self.on_context.borrow().clone();
        if let Some(cb) = cb {
            cb(widget, x, y, on_item);
        }
    }

    /// Menütaste / Umschalt+F10: Menü am markierten Eintrag bzw. oben links im Bereich.
    pub fn context_from_keyboard(&self) {
        match self.widget_of_selected() {
            Some(w) => {
                let (wd, ht) = (w.width() as f64, w.height() as f64);
                self.context(&w, (wd / 2.0).min(60.0), ht, true);
            }
            None => self.context(&self.root.clone().upcast(), 24.0, 40.0, self.selected_count() > 0),
        }
    }

    fn middle_click(weak: &Weak<Self>, cell: &impl IsA<gtk::Widget>, li: &gtk::ListItem) {
        let middle = gtk::GestureClick::builder().button(2).build();
        let w = weak.clone();
        let li = li.downgrade();
        middle.connect_released(move |g, _, _, _| {
            let Some(item) = li.upgrade().and_then(|li| li.item()).and_downcast::<Item>() else { return };
            g.set_state(gtk::EventSequenceState::Claimed);
            with(&w, |p| p.open_in_tab(&item));
        });
        cell.add_controller(middle);
    }

    fn open_in_tab(&self, item: &Item) {
        let e = item.entry();
        if !e.is_dir() {
            return;
        }
        let file = self.folder_of(&e);
        drop(e);
        let cb = self.on_open_tab.borrow().clone();
        if let Some(cb) = cb {
            cb(file);
        }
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
            p.measure_trash();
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

    /// Verlauf (zurück, vor), etwa um einen geschlossenen Tab wiederherzustellen.
    pub fn history(&self) -> (Vec<gio::File>, Vec<gio::File>) {
        let st = self.state.borrow();
        (st.back.clone(), st.forward.clone())
    }

    pub fn set_history(&self, back: Vec<gio::File>, forward: Vec<gio::File>) {
        let mut st = self.state.borrow_mut();
        st.back = back;
        st.forward = forward;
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
            self.removal_pos.set(None);
            st.loading = true;
            st.elapsed = None;
            st.error = None;
            st.free = None;
            st.net = None;
            st.needle.clear();
            st.needle_raw.clear();
            let cancel = Cancel::default();
            st.cancel = Some(cancel.clone());
            (st.generation, cancel)
        };
        self.store.remove_all();
        self.index.borrow_mut().clear();
        self.set_trash_mode(location.uri() == dm_core::trash::ROOT);
        self.trash_seen.set(None);
        self.filter.changed(gtk::FilterChange::LessStrict);
        self.emit_changed();
        // Netzort (Phase 3): erst prüfen, ob der Server antwortet, dann bei Bedarf einbinden, dann lesen
        if let Some(target) = dm_core::net::target_of(&location.uri()) {
            self.connect_then_list(location, generation, cancel, target);
            return;
        }
        self.list(location, generation, cancel);
    }

    /// Papierkorb betreten oder verlassen: andere Spalten, zuletzt Gelöschtes zuerst; draußen wieder wie eingestellt.
    fn set_trash_mode(&self, on: bool) {
        if self.trash_mode.replace(on) == on {
            return;
        }
        self.update_narrow(self.root.hadjustment().page_size());
        self.apply_compact();
        if on {
            self.set_sort(SortColumn::Deleted, true);
        } else {
            self.trash_bytes.set(None);
            let s = crate::settings::get();
            self.set_sort(s.sort, s.sort_desc);
        }
    }

    /// Belegung des Papierkorbs zählen, sobald sich die Anzahl der Einträge geändert hat (im Hintergrund).
    fn measure_trash(self: &Rc<Self>) {
        let n = self.store.n_items();
        if !self.trash_mode.get() || self.state.borrow().loading || self.trash_seen.replace(Some(n)) == Some(n) {
            return;
        }
        let w = Rc::downgrade(self);
        glib::spawn_future_local(async move {
            let total = gio::spawn_blocking(|| dm_core::trash::total(&Default::default())).await;
            if let (Some(p), Ok(t)) = (w.upgrade(), total)
                && p.trash_seen.get() == Some(n)
            {
                p.trash_bytes.set(Some(t.bytes));
                p.emit_changed();
            }
        });
    }

    /// Belegung des Papierkorbs, wenn er gezeigt wird und gezählt ist.
    pub fn trash_bytes(&self) -> Option<u64> {
        self.trash_bytes.get().filter(|_| self.trash_mode.get())
    }

    /// Netzort: Probe (Hintergrund, Zeitlimit), Einbinden mit Passwortabfrage (gvfs), dann Lesen.
    fn connect_then_list(self: &Rc<Self>, location: gio::File, generation: u64, cancel: Cancel, target: dm_core::net::Target) {
        let weak = Rc::downgrade(self);
        glib::spawn_future_local(async move {
            let t = target.clone();
            let probed = gio::spawn_blocking(move || dm_core::net::probe(&t)).await;
            let Some(pane) = weak.upgrade() else { return };
            if pane.state.borrow().generation != generation {
                return;
            }
            let latency = match probed {
                Ok(Ok(d)) => d,
                Ok(Err(e)) => {
                    pane.net_failed(&target, &e.describe());
                    return;
                }
                Err(_) => {
                    pane.net_failed(&target, &tr!("net-unreachable"));
                    return;
                }
            };
            pane.state.borrow_mut().net = Some((format!("{} · {} ms", target.scheme, latency.as_millis().max(1)), true));
            pane.emit_changed();
            // Schon eingebunden? Sonst einbinden (fragt bei Bedarf nach Benutzer und Passwort)
            // Aus dem Verzeichnis der Einbindungen (schon im Speicher, fragt kein Netz)
            let mounted = gio::VolumeMonitor::get()
                .mounts()
                .iter()
                .any(|m| { let r = m.root(); location.equal(&r) || location.has_prefix(&r) });
            if !mounted {
                let parent = pane.root.root().map(|r| r.upcast::<gtk::Widget>());
                let header = crate::login::Header::of(&location, None);
                drop(pane);
                let result = crate::login::mount_location(&location, parent, header).await;
                let Some(pane) = weak.upgrade() else { return };
                if pane.state.borrow().generation != generation {
                    return;
                }
                if let Err(e) = result {
                    // Schon eingebunden (z. B. gleichzeitig von anderswo) ist kein Fehler
                    if !e.matches(gio::IOErrorEnum::AlreadyMounted) {
                        let text = if crate::login::quiet(&e) {
                            tr!("net-cancelled")
                        } else {
                            tr!("net-failed", host = target.host.as_str(), error = e.message())
                        };
                        pane.fail(&text, false);
                        return;
                    }
                }
            }
            let Some(pane) = weak.upgrade() else { return };
            if pane.state.borrow().generation != generation {
                return;
            }
            pane.list(location.clone(), generation, cancel);
            // Antwortet der Server beim Lesen nicht mehr, nicht ewig „lädt …“ ohne Hinweis
            let weak = Rc::downgrade(&pane);
            glib::timeout_add_local_once(NET_STALL, move || {
                let Some(p) = weak.upgrade() else { return };
                let st = p.state.borrow();
                if st.generation == generation && st.loading && p.store.n_items() == 0 {
                    drop(st);
                    let text = tr!("net-stalled", host = target.host.as_str(), seconds = dm_core::net::seconds(NET_STALL));
                    let cb = p.on_offline.borrow().clone();
                    if let Some(cb) = cb {
                        cb(&text);
                    }
                }
            });
        });
    }

    fn net_failed(self: &Rc<Self>, target: &dm_core::net::Target, why: &str) {
        self.state.borrow_mut().net = Some((target.scheme.clone(), false));
        self.fail(&tr!("net-state", host = target.host.as_str(), why = why), true);
    }

    /// Laden gescheitert: Zustand, Statuszeile, Hinweis (bei Netzorten mit „Erneut versuchen“).
    fn fail(self: &Rc<Self>, text: &str, retry: bool) {
        {
            let mut st = self.state.borrow_mut();
            st.loading = false;
            st.error = Some(text.to_string());
        }
        let cb = self.on_offline.borrow().clone();
        match cb {
            Some(cb) if retry => cb(text),
            _ => (self.notify)(text),
        }
        self.emit_changed();
    }

    /// Netzort nicht erreichbar: das Fenster zeigt den Hinweis mit „Erneut versuchen“.
    pub fn connect_offline(&self, f: impl Fn(&str) + 'static) {
        self.on_offline.replace(Some(Rc::new(f)));
    }

    /// „smb · 4 ms“ bzw. (Schema, false) für nicht erreichbar; `None` bei lokalen Orten.
    pub fn net_status(&self) -> Option<(String, bool)> {
        self.state.borrow().net.clone()
    }

    /// Ordner lesen (Hintergrund) und überwachen.
    fn list(self: &Rc<Self>, location: gio::File, generation: u64, cancel: Cancel) {
        // Überwachung vor dem Lesen starten, damit keine Änderung dazwischen verloren geht
        self.watch(&location, generation);

        let source = source_of(&location);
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
                        {
                            let mut index = pane.index.borrow_mut();
                            index.reserve(items.len());
                            for item in &items {
                                index.insert(item.entry().name.clone(), item.clone());
                            }
                        }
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
                        pane.schedule_live(generation);
                    }
                    Event::Failed(msg) => {
                        let text = tr!("list-open-failed", place = loc.parse_name().as_str(), error = msg);
                        // Netzort: mit „Erneut versuchen“ (Verbindung kann abgerissen sein)
                        let net = dm_core::net::target_of(&loc.uri()).is_some();
                        pane.fail(&text, net);
                    }
                }
            }
        });

        self.update_free(location, generation);
    }

    /// Freier Speicher, ohne zu warten.
    fn update_free(self: &Rc<Self>, location: gio::File, generation: u64) {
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

    // ─── Live-Aktualisierung ──────────────────────────────────────────────────

    /// Ordner überwachen: lokal (inotify), Papierkorb und „Zuletzt verwendet“. Netzorte (SMB, SFTP) melden
    /// über GVfs keine Änderungen; dort hilft F5 (Netz in Phase 3).
    fn watch(self: &Rc<Self>, location: &gio::File, generation: u64) {
        let old = std::mem::take(&mut *self.live.borrow_mut());
        if let Some(m) = old.monitor {
            m.cancel();
        }
        let watchable = ["file", "trash", "recent"].iter().any(|s| location.has_uri_scheme(s));
        if !watchable {
            return;
        }
        let Ok(monitor) =
            location.monitor_directory(gio::FileMonitorFlags::WATCH_MOVES, None::<&gio::Cancellable>)
        else {
            return;
        };
        let w = Rc::downgrade(self);
        monitor.connect_changed(move |_, file, other, event| {
            with(&w, |p| p.on_monitor(generation, file, other, event));
        });
        self.live.borrow_mut().monitor = Some(monitor);
    }

    fn on_monitor(
        self: &Rc<Self>,
        generation: u64,
        file: &gio::File,
        other: Option<&gio::File>,
        event: gio::FileMonitorEvent,
    ) {
        use gio::FileMonitorEvent as E;
        let location = {
            let st = self.state.borrow();
            if st.generation != generation {
                return;
            }
            st.location.clone()
        };
        // Sofortsuche: offener Ordner hat sich geändert → Index nachziehen (auch außerhalb der Überwachung)
        if !matches!(event, E::AttributeChanged | E::ChangesDoneHint)
            && let Some(p) = location.path()
        {
            crate::search::touched(&p);
        }
        // Der angezeigte Ordner selbst wurde umbenannt, verschoben oder gelöscht
        if file.equal(&location) {
            match (event, other) {
                (E::Renamed, Some(new)) => {
                    let new = new.clone();
                    self.state.borrow_mut().location = new.clone();
                    self.reload();
                }
                (E::Deleted | E::MovedOut, _) => {
                    (self.notify)(&tr!("list-gone", place = location.parse_name().as_str()));
                    if let Some(parent) = location.parent() {
                        self.navigate(parent);
                    }
                }
                _ => {}
            }
            return;
        }
        let name = |f: &gio::File| f.basename().map(|b| b.into_os_string());
        {
            let mut live = self.live.borrow_mut();
            match event {
                E::Renamed => match (name(file), other.and_then(name)) {
                    (Some(a), Some(b)) => live.renames.push((a, b)),
                    (Some(a), None) => {
                        live.dirty.insert(a);
                    }
                    _ => {}
                },
                E::Created
                | E::Deleted
                | E::MovedIn
                | E::MovedOut
                | E::Changed
                | E::ChangesDoneHint
                | E::AttributeChanged => {
                    if let Some(n) = name(file) {
                        live.dirty.insert(n);
                    }
                }
                _ => return,
            }
        }
        self.schedule_live(generation);
    }

    /// Änderungen kurz sammeln und dann gebündelt einpflegen (nicht während des Ladens, nie zwei auf einmal).
    fn schedule_live(self: &Rc<Self>, generation: u64) {
        {
            let mut live = self.live.borrow_mut();
            if live.scheduled || (live.dirty.is_empty() && live.renames.is_empty()) {
                return;
            }
            live.scheduled = true;
        }
        let w = Rc::downgrade(self);
        glib::timeout_add_local_once(LIVE_DELAY, move || {
            with(&w, |p| {
                p.live.borrow_mut().scheduled = false;
                p.flush_live(generation);
            })
        });
    }

    fn flush_live(self: &Rc<Self>, generation: u64) {
        let (location, loading) = {
            let st = self.state.borrow();
            if st.generation != generation {
                return;
            }
            (st.location.clone(), st.loading)
        };
        if loading {
            return; // geht nach „Done“ weiter
        }
        let (dirty, renames) = {
            let mut live = self.live.borrow_mut();
            if live.busy {
                drop(live);
                self.schedule_live(generation);
                return;
            }
            live.busy = true;
            (std::mem::take(&mut live.dirty), std::mem::take(&mut live.renames))
        };
        // `.hidden` geändert oder sehr viel auf einmal: einfacher und schneller, alles neu zu laden
        if dirty.contains(std::ffi::OsStr::new(".hidden")) || dirty.len() + renames.len() > LIVE_MAX {
            self.live.borrow_mut().busy = false;
            self.reload();
            return;
        }
        let mut names: Vec<OsString> = dirty.into_iter().collect();
        names.extend(renames.iter().map(|(_, new)| new.clone()));
        names.sort();
        names.dedup();

        let count = names.len();
        let t0 = std::time::Instant::now();
        let (tx, rx) = async_channel::bounded(1);
        dm_core::listing::spawn_stat(source_of(&location), names, tx);
        let w = Rc::downgrade(self);
        glib::spawn_future_local(async move {
            let result = rx.recv().await;
            let Some(p) = w.upgrade() else { return };
            if p.state.borrow().generation != generation {
                return;
            }
            p.live.borrow_mut().busy = false;
            if let Ok(entries) = result {
                p.apply_live(renames, entries);
                if std::env::var_os("DM_ZEIT").is_some() {
                    eprintln!("live: {count} Änderungen eingepflegt in {} ms", t0.elapsed().as_millis());
                }
                p.update_free(location, generation);
            }
            p.schedule_live(generation);
        });
    }

    /// Nachgelesene Einträge einpflegen: ändern (gleiches Objekt, die Markierung bleibt), entfernen,
    /// anhängen. Positionen über das Namensverzeichnis; nur bei sehr vielen Änderungen ein Durchlauf.
    fn apply_live(&self, renames: Vec<(OsString, OsString)>, entries: Vec<(OsString, Option<dm_core::Entry>)>) {
        let mut wanted: Vec<OsString> = entries.iter().map(|(n, _)| n.clone()).collect();
        wanted.extend(renames.iter().map(|(old, _)| old.clone()));
        let mut pos = self.positions(&wanted);
        let mut fresh: HashMap<OsString, Option<dm_core::Entry>> = entries.into_iter().collect();
        let mut changed: Vec<u32> = Vec::new();
        let mut removed: Vec<(u32, OsString)> = Vec::new();
        let mut refresh: Vec<Item> = Vec::new();
        let mut index = self.index.borrow_mut();

        for (old, new) in renames {
            let Some(p) = pos.remove(&old) else { continue };
            match fresh.remove(&new) {
                Some(Some(e)) => {
                    // Ein vorhandener Eintrag mit dem neuen Namen wurde überschrieben
                    if let Some(q) = pos.remove(&new) {
                        removed.push((q, new.clone()));
                    }
                    if let Some(item) = index.remove(&old) {
                        item.set_entry(e);
                        refresh.push(item.clone());
                        index.insert(new.clone(), item);
                    }
                    changed.push(p);
                    pos.insert(new, p);
                }
                // Schon wieder weg (oder nicht lesbar): alten Eintrag entfernen
                _ => removed.push((p, old)),
            }
        }
        let mut added = Vec::new();
        for (name, e) in fresh {
            match (pos.get(&name), e) {
                (Some(&p), Some(e)) => {
                    if let Some(item) = index.get(&name) {
                        item.set_entry(e);
                        refresh.push(item.clone());
                    }
                    changed.push(p);
                }
                (Some(&p), None) => removed.push((p, name)),
                (None, Some(e)) => {
                    let item = Item::new(e);
                    index.insert(name, item.clone());
                    added.push(item);
                }
                (None, None) => {}
            }
        }
        for (_, name) in &removed {
            // Nur entfernen, wenn der Name nicht schon wieder einem geänderten Eintrag gehört
            if !pos.get(name).is_some_and(|p| changed.contains(p)) {
                index.remove(name);
            }
        }
        drop(index);

        // Ohne schrittweises Sortieren: bei 100 000 Einträgen kostet eine Änderung sonst 150 ms statt 2 ms.
        // Beim Laden und Umsortieren bleibt es an, damit die Oberfläche dort nicht anhält.
        self.sorted.set_incremental(false);
        // Erst ändern (Positionen bleiben), dann von hinten entfernen, zuletzt anhängen
        let removed_pos: HashSet<u32> = removed.iter().map(|(p, _)| *p).collect();
        changed.sort_unstable();
        changed.dedup();
        for p in changed {
            if !removed_pos.contains(&p) {
                self.store.items_changed(p, 1, 1);
            }
        }
        let mut removed_pos: Vec<u32> = removed_pos.into_iter().collect();
        removed_pos.sort_unstable_by(|a, b| b.cmp(a));
        for p in removed_pos {
            self.store.remove(p);
        }
        if !added.is_empty() {
            self.store.extend_from_slice(&added);
        }
        self.sorted.set_incremental(true);
        // Zellen, die an ihrer Stelle bleiben, füllt GTK nicht neu (11.1)
        for item in refresh {
            item.refresh();
        }
        self.apply_pending_select();
    }

    // ─── Für Dateioperationen (Phase 2) ───────────────────────────────────────

    /// Alle markierten Einträge samt Datei, in Listenreihenfolge.
    pub fn selected(&self) -> Vec<(gio::File, dm_core::Entry)> {
        let bits = self.selection.selection();
        (0..bits.size())
            .filter_map(|i| self.selection.item(bits.nth(i as u32)))
            .map(|o| {
                let e = entry_of(&o).clone();
                (self.file_of(&e), e)
            })
            .collect()
    }

    /// Auswahl im Papierkorb als Orte darin (`trash:///…`): so wird wiederhergestellt und endgültig gelöscht.
    pub fn selected_trash(&self) -> Vec<(gio::File, dm_core::Entry)> {
        let loc = self.location();
        self.selected().into_iter().map(|(_, e)| (loc.child(&e.name), e)).collect()
    }

    /// Der `i`-te markierte Eintrag: Datei, Eintrag, Stelle in der Liste (für die Schnellansicht).
    pub fn selected_at(&self, i: u32) -> Option<(gio::File, dm_core::Entry, u32)> {
        let bits = self.selection.selection();
        if u64::from(i) >= bits.size() {
            return None;
        }
        let pos = bits.nth(i);
        let obj = self.selection.item(pos)?;
        let e = entry_of(&obj).clone();
        Some((self.file_of(&e), e, pos))
    }

    /// Statt des markierten Eintrags den nächsten (+1) oder vorigen (−1) markieren; am Ende bleibt es dabei.
    pub fn select_neighbour(&self, by: i32) {
        let bits = self.selection.selection();
        let n = self.selection.n_items();
        if bits.size() == 0 || n == 0 {
            return;
        }
        let old = bits.nth(0);
        let pos = old.saturating_add_signed(by).min(n - 1);
        if pos != old {
            self.selection.select_item(pos, true);
            self.scroll_to(pos, gtk::ListScrollFlags::NONE);
        }
    }

    /// Fokus auf den ersten markierten Eintrag (nach der Schnellansicht), sonst auf die Liste.
    pub fn focus_selected(&self) {
        let bits = self.selection.selection();
        if bits.size() > 0 {
            self.scroll_to(bits.nth(0), gtk::ListScrollFlags::FOCUS);
        }
        self.focus_list();
    }

    pub fn selected_count(&self) -> u64 {
        self.selection.selection().size()
    }

    pub fn has_name(&self, name: &str) -> bool {
        self.index.borrow().contains_key(std::ffi::OsStr::new(name))
    }

    /// Die Zelle des einzigen markierten Eintrags (zum Anheften des Umbenennen-Felds).
    pub fn widget_of_selected(&self) -> Option<gtk::Widget> {
        let bits = self.selection.selection();
        if bits.size() != 1 {
            return None;
        }
        self.selection.item(bits.nth(0)).and_downcast::<Item>()?.widget().filter(|w| w.is_mapped())
    }

    /// Orte, an denen nichts angelegt, umbenannt oder in den Papierkorb gelegt wird.
    pub fn is_virtual(&self) -> bool {
        let loc = self.location();
        loc.has_uri_scheme("recent") || loc.has_uri_scheme("trash")
    }

    pub fn is_trash(&self) -> bool {
        self.location().has_uri_scheme("trash")
    }

    /// Der Papierkorb selbst, nicht ein Ordner darin (nur hier haben Einträge einen Ursprungsort).
    pub fn is_trash_root(&self) -> bool {
        self.trash_mode.get()
    }

    /// Diese Namen markieren, sobald sie in der Liste stehen (sofort, wenn schon da).
    pub fn select_names(&self, names: Vec<OsString>) {
        *self.select_pending.borrow_mut() = names;
        self.apply_pending_select();
    }

    /// Vor dem Entfernen der Auswahl: Stelle merken, damit danach der Nachbar markiert wird.
    pub fn prepare_removal(&self) {
        let bits = self.selection.selection();
        self.removal_pos.set((bits.size() > 0).then(|| bits.nth(0)));
    }

    /// Nach einer Operation: Orte ohne Überwachung (Netz) neu laden, sonst kommt es über die Live-Aktualisierung.
    pub fn after_change(self: &Rc<Self>) {
        self.touched.set(self.touched.get().wrapping_add(1));
        if self.compare.borrow().is_some() {
            self.emit_changed();
        }
        let loc = self.location();
        let watched = ["file", "trash", "recent"].iter().any(|s| loc.has_uri_scheme(s));
        if !watched {
            let pending = self.select_pending.borrow().first().cloned();
            self.reload();
            if let Some(name) = pending {
                self.mark_after_load(name);
            }
        }
    }

    fn apply_pending_select(&self) {
        let n = self.sorted.n_items();
        let pending = self.select_pending.borrow().clone();
        if !pending.is_empty() {
            let mut found = Vec::new();
            for pos in 0..n {
                if let Some(obj) = self.sorted.item(pos)
                    && pending.contains(&entry_of(&obj).name)
                {
                    found.push(pos);
                }
            }
            if found.len() == pending.len() {
                self.select_pending.borrow_mut().clear();
                for (i, pos) in found.iter().enumerate() {
                    self.selection.select_item(*pos, i == 0);
                }
                self.scroll_to(found[0], gtk::ListScrollFlags::FOCUS);
            }
        }
        if let Some(pos) = self.removal_pos.get()
            && self.selection.selection().size() == 0
        {
            self.removal_pos.set(None);
            if n > 0 {
                self.scroll_to(pos.min(n - 1), gtk::ListScrollFlags::FOCUS | gtk::ListScrollFlags::SELECT);
            }
        }
    }

    /// Positionen im Modell zu den Namen (fehlende Namen fehlen in der Antwort).
    fn positions(&self, names: &[OsString]) -> HashMap<OsString, u32> {
        let mut pos = HashMap::new();
        if names.len() <= 64 {
            let index = self.index.borrow();
            for name in names {
                if let Some(p) = index.get(name).and_then(|item| self.store.find(item)) {
                    pos.insert(name.clone(), p);
                }
            }
        } else {
            let wanted: HashSet<&OsString> = names.iter().collect();
            for i in 0..self.store.n_items() {
                if let Some(obj) = self.store.item(i) {
                    let e = entry_of(&obj);
                    if wanted.contains(&e.name) {
                        pos.insert(e.name.clone(), i);
                    }
                }
            }
        }
        pos
    }

    /// Markiert den gemerkten Eintrag bzw. setzt den Fokus auf den ersten, sobald geladen und fertig sortiert.
    /// Nicht früher: `scroll_to` während noch Stapel eingefügt und nachsortiert werden, lässt GTK 4.14 die
    /// oberen Zeilen nicht mehr zeichnen (bei 100 000 Einträgen blieb die Liste ganz leer).
    fn apply_focus(&self) {
        let ready = !self.state.borrow().loading && self.sorted.pending() == 0;
        if !ready {
            return;
        }
        // Vorgemerkte Auswahl (mehrere Namen) hat Vorrang vor dem ersten Eintrag
        if !self.select_pending.borrow().is_empty() {
            self.state.borrow_mut().focus_first.take();
            self.apply_pending_select();
            return;
        }
        let first = self.state.borrow_mut().focus_first.take();
        let Some(name) = self.state.borrow_mut().focus_name.take() else {
            if first.is_some() && self.sorted.n_items() > 0 {
                self.scroll_to(0, gtk::ListScrollFlags::FOCUS);
            }
            return;
        };
        let n = self.sorted.n_items();
        for pos in 0..n {
            if let Some(obj) = self.sorted.item(pos)
                && entry_of(&obj).name == name
            {
                self.scroll_to(pos, gtk::ListScrollFlags::FOCUS | gtk::ListScrollFlags::SELECT);
                return;
            }
        }
    }

    /// Enter oder Doppelklick. Bei „Einfachklick“ hat der erste Klick schon geöffnet.
    fn activate_from_view(self: &Rc<Self>, pos: u32) {
        if !just_clicked() {
            self.activate(pos);
        }
    }

    fn activate(self: &Rc<Self>, pos: u32) {
        let Some(item) = self.selection.item(pos).and_downcast::<Item>() else { return };
        let dir = item.entry().is_dir();
        let file = if dir { self.folder_of(&item.entry()) } else { self.file_of(&item.entry()) };
        match &self.choice {
            Some(c) if !dir => {
                let entry = item.entry().clone();
                (c.on_file)(file, entry);
            }
            _ => self.open(file, dir),
        }
    }

    /// Wohin es geht, wenn ein Ordner geöffnet wird. Im Papierkorb bleibt man im Papierkorb, statt in dessen Ablage auf
    /// der Platte zu landen (dort fehlten Ursprungsort und Wiederherstellen).
    pub fn folder_of(&self, e: &dm_core::Entry) -> gio::File {
        if self.is_trash() { self.location().child(&e.name) } else { self.file_of(e) }
    }

    /// Datei eines Eintrags; virtuelle Orte (z. B. „Zuletzt verwendet“) zeigen auf das eigentliche Ziel.
    pub fn file_of(&self, e: &dm_core::Entry) -> gio::File {
        match &e.target {
            Some(t) => gio::File::for_uri(t),
            None => self.location().child(&e.name),
        }
    }

    /// Ordner hier öffnen, Programm starten, andere Datei mit der Standardanwendung.
    pub fn open(self: &Rc<Self>, file: gio::File, dir: bool) {
        if dir {
            self.navigate(file);
        } else {
            let window = self.root.root().and_downcast::<gtk::Window>();
            crate::launch::open_file(file, window, self.notify.clone());
        }
    }

    // ─── Auswahl, Filter, Sortierung, Status ──────────────────────────────────

    /// Der markierte Eintrag samt Datei, wenn genau einer markiert ist (für die Vorschau).
    pub fn single_selected(&self) -> Option<(gio::File, dm_core::Entry)> {
        let bits = self.selection.selection();
        if bits.size() != 1 {
            return None;
        }
        let obj = self.selection.item(bits.nth(0))?;
        let entry = entry_of(&obj).clone();
        Some((self.file_of(&entry), entry))
    }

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
            st.needle_raw = text.to_string();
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

    /// Aktueller Filtertext (Suchfeld), je Tab.
    pub fn filter_text(&self) -> String {
        self.state.borrow().needle_raw.clone()
    }

    pub fn show_hidden(&self) -> bool {
        self.show_hidden.get()
    }

    pub fn set_show_hidden(self: &Rc<Self>, on: bool) {
        if self.choice.is_none() {
            crate::settings::update(|s| s.hidden = on);
        }
        if self.show_hidden.replace(on) != on {
            self.filter.changed(if on { gtk::FilterChange::LessStrict } else { gtk::FilterChange::MoreStrict });
            self.emit_changed();
        }
    }

    /// Versteckte Dateien nur hier zeigen, ohne es als Einstellung zu merken (eine davon soll markiert werden).
    pub fn reveal_hidden(self: &Rc<Self>) {
        if !self.show_hidden.replace(true) {
            self.filter.changed(gtk::FilterChange::LessStrict);
            self.emit_changed();
        }
    }

    // ─── Ordnervergleich (2.6) ────────────────────────────────────────────────

    /// Einträge für den Vergleich: alles Geladene, versteckte nur, wenn sie gezeigt werden.
    pub fn compare_entries(&self) -> Vec<dm_core::Entry> {
        let hidden = self.show_hidden.get();
        (0..self.store.n_items())
            .filter_map(|i| self.store.item(i))
            .map(|o| entry_of(&o).clone())
            .filter(|e| hidden || !e.hidden)
            .collect()
    }

    pub fn touched(&self) -> u32 {
        self.touched.get()
    }

    pub fn shows_hidden(&self) -> bool {
        self.show_hidden.get()
    }

    pub fn is_loading(&self) -> bool {
        self.state.borrow().loading
    }

    /// Zeichen setzen (oder mit `None` den Vergleich beenden): Spalte, Abzeichen, Filter.
    pub fn set_compare(&self, cmp: Option<CompareMarks>) {
        let on = cmp.is_some();
        self.compare.replace(cmp);
        if let Some(col) = self.compare_col.borrow().as_ref() {
            col.set_visible(on);
        }
        self.update_narrow(self.root.hadjustment().page_size());
        // Sichtbare Zellen neu bemalen (ein Neubinden würde die Auswahl verlieren)
        let cmp = self.compare.borrow();
        for (w, li) in self.cells.borrow().values() {
            let (Some(w), Some(li)) = (w.upgrade(), li.upgrade()) else { continue };
            let (Some(item), Some(b)) = (li.item().and_downcast::<Item>(), find_badge(&w, 2)) else { continue };
            paint_badge(&b, cmp.as_ref(), &item.entry().name);
        }
        drop(cmp);
        if self.only_diff.get() {
            self.filter.changed(gtk::FilterChange::Different);
        }
    }

    pub fn set_only_diff(&self, on: bool) {
        if self.only_diff.replace(on) != on && self.compare.borrow().is_some() {
            self.filter.changed(if on { gtk::FilterChange::MoreStrict } else { gtk::FilterChange::LessStrict });
        }
    }

    /// Im Auswahldialog wurde ein anderer Dateityp gewählt.
    pub fn refilter(self: &Rc<Self>) {
        self.filter.changed(gtk::FilterChange::Different);
        self.emit_changed();
    }

    fn is_pale(&self, e: &dm_core::Entry) -> bool {
        !e.is_dir() && self.choice.as_ref().is_some_and(|c| c.pale_files)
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

    /// Schmale Form für die geteilte Ansicht: ohne Spalte „Typ“ (wie im Entwurf).
    /// Geteilte Ansicht: „Typ“ ausblenden (Entwurf).
    pub fn set_compact(&self, on: bool) {
        self.compact_split.set(on);
        self.apply_compact();
    }

    /// Wird es für den Namen eng, weichen Spalten: 1 „Typ“ bzw. „Ursprungsort“, 2 „Größe“, 3 das Datum.
    fn update_narrow(&self, width: f64) {
        if width <= 0.0 {
            return;
        }
        let marks = self.compare_col.borrow().as_ref().filter(|c| c.is_visible()).map_or(0, |c| c.fixed_width().max(0));
        let fixed = |level: u8| -> i32 {
            let columns = self.columns.borrow();
            let shown = columns.iter().filter(|(_, k)| *k != SortColumn::Name && self.column_fits(*k) && !self.dropped(*k, level));
            shown.map(|(c, _)| c.fixed_width().max(0)).sum::<i32>() + marks
        };
        let min = if self.trash_mode.get() { NAME_MIN_TRASH } else { NAME_MIN };
        let fits = |level: u8, name: i32| width >= f64::from(fixed(level) + crate::access::scaled(name));
        let level = if fits(0, min) {
            0
        } else if fits(1, NAME_TIGHT) {
            1
        } else if fits(2, NAME_TIGHT) {
            2
        } else {
            3
        };
        if self.compact_narrow.replace(level) != level {
            self.apply_compact();
        }
    }

    fn dropped(&self, kind: SortColumn, level: u8) -> bool {
        match kind {
            SortColumn::Type => self.compact_split.get() || level >= 1,
            SortColumn::Origin => level >= 1,
            SortColumn::Size => level >= 2,
            SortColumn::Modified | SortColumn::Deleted => level >= 3,
            SortColumn::Name => false,
        }
    }

    fn apply_compact(&self) {
        for (col, kind) in self.columns.borrow().iter() {
            col.set_visible(self.column_fits(*kind) && !self.dropped(*kind, self.compact_narrow.get()));
        }
    }

    /// Gehört die Spalte an diesen Ort? Im Papierkorb „Ursprungsort“ und „Gelöscht“ statt „Geändert“ und „Typ“.
    fn column_fits(&self, kind: SortColumn) -> bool {
        match kind {
            SortColumn::Origin | SortColumn::Deleted => self.trash_mode.get(),
            SortColumn::Modified | SortColumn::Type => !self.trash_mode.get(),
            SortColumn::Name | SortColumn::Size => true,
        }
    }

    pub fn set_sort(&self, column: SortColumn, descending: bool) {
        let col = self.columns.borrow().iter().find(|(_, k)| *k == column).map(|(c, _)| c.clone());
        let order = if descending { gtk::SortType::Descending } else { gtk::SortType::Ascending };
        self.view.sort_by_column(col.as_ref(), order);
    }

    pub fn focus_list(&self) {
        self.current_view().grab_focus();
    }

    fn current_view(&self) -> gtk::Widget {
        match self.mode.get() {
            ViewMode::Details => self.view.clone().upcast(),
            ViewMode::List => self.list_grid.clone().upcast(),
            ViewMode::Icons => self.icon_grid.clone().upcast(),
        }
    }

    /// Nur die sichtbare Ansicht hängt am Modell.
    fn attach_model(&self, mode: ViewMode, on: bool) {
        let model = if on { Some(&self.selection) } else { None };
        match mode {
            ViewMode::Details => self.view.set_model(model),
            ViewMode::List => self.list_grid.set_model(model),
            ViewMode::Icons => self.icon_grid.set_model(model),
        }
    }

    fn scroll_to(&self, pos: u32, flags: gtk::ListScrollFlags) {
        match self.mode.get() {
            ViewMode::Details => {
                self.view.scroll_to(pos, None, flags, None);
                // GTK 4.14 lässt ein Ziel weiter unten um eine Zeile unter dem Rand stehen (die Zeile wird gar
                // nicht erst gezeichnet). Ein Bild später nachrechnen: alle Zeilen sind gleich hoch.
                let n = self.sorted.n_items();
                let tries = Cell::new(0);
                self.root.add_tick_callback(move |root, _| {
                    tries.set(tries.get() + 1);
                    if tries.get() < 2 {
                        return glib::ControlFlow::Continue;
                    }
                    let adj = root.vadjustment();
                    if n > 0 && adj.upper() > adj.page_size() {
                        let row = adj.upper() / f64::from(n);
                        let bottom = f64::from(pos + 1) * row;
                        if bottom > adj.value() + adj.page_size() {
                            adj.set_value(bottom - adj.page_size());
                        }
                    }
                    glib::ControlFlow::Break
                });
            }
            ViewMode::List => self.list_grid.scroll_to(pos, flags, None),
            ViewMode::Icons => self.icon_grid.scroll_to(pos, flags, None),
        }
    }

    pub fn view_mode(&self) -> ViewMode {
        self.mode.get()
    }

    /// Ansicht wechseln (Strg+1/2/3). Die Auswahl bleibt; der erste markierte Eintrag bleibt sichtbar und
    /// hat den Fokus, sonst der erste.
    pub fn set_view_mode(self: &Rc<Self>, mode: ViewMode) {
        if self.choice.is_none() {
            crate::settings::update(|s| s.view = mode);
        }
        self.switch_view(mode);
    }

    fn switch_view(self: &Rc<Self>, mode: ViewMode) {
        let old = self.mode.replace(mode);
        if old == mode {
            return;
        }
        let had_focus = self.root.focus_child().is_some();
        self.attach_model(old, false);
        self.attach_model(mode, true);
        self.root.set_child(Some(&self.current_view()));
        // Erst wenn die neue Ansicht ihre Größe kennt, sonst scrollt sie zu weit
        let w = Rc::downgrade(self);
        glib::idle_add_local_once(move || {
            with(&w, |p| {
                let bits = p.selection.selection();
                if p.sorted.n_items() > 0 {
                    let pos = if bits.size() > 0 { bits.nth(0) } else { 0 };
                    p.scroll_to(pos, gtk::ListScrollFlags::FOCUS);
                }
                if had_focus {
                    p.focus_list();
                }
            })
        });
        self.emit_changed();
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

fn set_pale(w: &gtk::Box, on: bool) {
    if on { w.add_css_class("dm-pale") } else { w.remove_css_class("dm-pale") }
}

/// Bildfläche einer Kachel (liegt unter dem Abzeichen).
fn tile_of(first: &gtk::Widget) -> Option<crate::thumbs::Tile> {
    first.downcast_ref::<gtk::Overlay>()?.child().and_downcast()
}

fn column_sorter(column: SortColumn) -> gtk::CustomSorter {
    gtk::CustomSorter::new(move |a, b| sort::compare(&entry_of(a), &entry_of(b), column).into())
}

pub(crate) fn source_of(location: &gio::File) -> Source {
    match location.path() {
        Some(p) if location.has_uri_scheme("file") => Source::Local(p),
        _ => Source::Uri(location.uri().to_string()),
    }
}

fn with(w: &Weak<Pane>, f: impl FnOnce(&Rc<Pane>)) {
    if let Some(p) = w.upgrade() {
        f(&p);
    }
}
