//! Übertragungen (Schritt 2.2) nach Entwurf „Kontextmenü, Übertragungen“: Knopf „Übertragungen: 2 aktiv ·
//! 1 Frage“ in der Statuszeile, darüber die Karte mit Fortschritt, Pause und Abbruch je Auftrag, wartenden
//! Aufträgen, der Konfliktfrage (Ersetzen, Beide behalten, Überspringen, für alle) und erledigten Aufträgen
//! mit „Rückgängig“.
//!
//! Der Zustand gilt für das ganze Programm (eine Warteschlange); jedes Fenster hat seinen Knopf und seine
//! Karte und zeichnet sie aus diesem Zustand. Kurze Aufträge erscheinen gar nicht erst (dafür gibt es am Ende
//! einen Hinweis), lange nach einer halben Sekunde. Denselben Zustand zeigt das Fortschrittsfenster (`progress.rs`).

use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::rc::{Rc, Weak};
use std::sync::mpsc;
use std::time::{Duration, Instant};

use adw::prelude::*;
use dm_core::ops::{Conflict, ConflictAction, JobId, Progress, Resolution, Update};
use dm_core::tempo::Tempo;
use dm_i18n::tr;
use gtk::glib;

/// Ab dieser Laufzeit erscheint ein Auftrag im Knopf.
const SHOW_AFTER: Duration = Duration::from_millis(500);
/// So lange bleibt „Übertragungen: fertig“ stehen.
const DONE_FOR: Duration = Duration::from_secs(10);
/// So viele erledigte Aufträge zeigt die Karte.
const KEEP_DONE: usize = 3;

#[derive(Clone)]
pub(crate) enum Phase {
    Waiting,
    Running,
    Question(Conflict, mpsc::Sender<Resolution>),
    Done { ok: bool, text: String },
}

/// Was das Fortschrittsfenster zusätzlich zeigt. Nur Aufträge mit dieser Angabe öffnen es.
#[derive(Clone)]
pub struct Route {
    /// „„Film.mkv““, „3 Elemente“
    pub what: String,
    /// „Bilder › Sommerfest 2026“
    pub from: String,
    pub to: String,
    /// Fenster, aus dem der Auftrag kommt; keines bei Aufträgen vom Schreibtisch (10.3)
    pub window: Option<adw::ApplicationWindow>,
}

/// Vorgang, wie er in der Karte und im Fortschrittsfenster steht.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Verb {
    Copy,
    Move,
    Compress,
    Extract,
    Restore,
    /// Papierkorb leeren
    Empty,
    Undo,
    Redo,
}

impl Verb {
    pub fn label(self) -> String {
        match self {
            Self::Copy => tr!("verb-copy"),
            Self::Move => tr!("verb-move"),
            Self::Compress => tr!("verb-compress"),
            Self::Extract => tr!("verb-extract"),
            Self::Restore => tr!("verb-restore"),
            Self::Empty => tr!("verb-empty"),
            Self::Undo => tr!("verb-undo"),
            Self::Redo => tr!("verb-redo"),
        }
    }
}

pub(crate) struct Transfer {
    pub id: JobId,
    pub verb: Verb,
    /// „3 Elemente → Fotos“
    pub what: String,
    pub route: Option<Route>,
    pub phase: Phase,
    pub progress: Progress,
    pub paused: bool,
    /// Wartend abgebrochen: zählt nicht mehr, auch wenn die Schlange erst später bei ihm ankommt
    pub dropped: bool,
    /// „Im Hintergrund“: öffnet das Fortschrittsfenster nicht (mehr)
    pub background: bool,
    /// Vom Schreibtisch (10.3): vielleicht ist gar kein Fenster offen. Fragen und Fehler kommen immer ins
    /// Fortschrittsfenster
    pub alone: bool,
    /// Im Knopf und in der Karte (lange Aufträge, Fragen, Wartende)
    pub visible: bool,
    started: Option<Instant>,
    finished: Option<Instant>,
    pub tempo: Tempo,
}

impl Transfer {
    /// Angehalten, einzeln oder mit „Alle pausieren“.
    pub fn is_paused(&self) -> bool {
        self.paused || crate::fileops::with_queue(|q| q.all_paused())
    }
}

thread_local! {
    static MODEL: RefCell<Vec<Transfer>> = const { RefCell::new(Vec::new()) };
    static PANELS: RefCell<Vec<Weak<Panel>>> = const { RefCell::new(Vec::new()) };
}

/// Alle Aufträge in der Reihenfolge der Schlange ansehen.
pub(crate) fn view<R>(f: impl FnOnce(&[Transfer]) -> R) -> R {
    MODEL.with(|m| f(&m.borrow()))
}

pub(crate) fn notify(question: bool) {
    crate::progress::sync();
    // Fragen kommen in das Fortschrittsfenster, wenn es offen ist
    let question = question && !crate::progress::is_open();
    let panels: Vec<Rc<Panel>> = PANELS.with(|p| p.borrow().iter().filter_map(Weak::upgrade).collect());
    for p in panels {
        p.sync();
        if question {
            p.ask();
        }
    }
}

/// Einen Auftrag anmelden, bevor er in die Schlange geht.
pub fn register(id: JobId, verb: Verb, what: String, route: Option<Route>) {
    MODEL.with(|m| {
        let mut m = m.borrow_mut();
        // Läuft schon einer, wartet dieser sichtbar
        let busy = m.iter().any(|t| !matches!(t.phase, Phase::Done { .. }));
        m.push(Transfer {
            id,
            verb,
            what,
            route,
            phase: Phase::Waiting,
            progress: Progress { id, ..Progress::default() },
            paused: false,
            dropped: false,
            background: false,
            alone: false,
            visible: busy,
            started: None,
            finished: None,
            tempo: Tempo::default(),
        });
    });
    notify(false);
}

/// Wie [`register`], für einen Auftrag ohne Fenster.
pub fn register_alone(id: JobId, verb: Verb, what: String, route: Option<Route>) {
    register(id, verb, what, route);
    with_transfer(id, |t| t.alone = true);
}

pub(crate) fn with_transfer<R>(id: JobId, f: impl FnOnce(&mut Transfer) -> R) -> Option<R> {
    MODEL.with(|m| m.borrow_mut().iter_mut().find(|t| t.id == id).map(f))
}

/// Rückmeldungen der Warteschlange (aus `fileops`).
pub fn on_update(update: &Update) {
    match update {
        Update::Started { id, .. } => {
            let known = with_transfer(*id, |t| {
                t.phase = Phase::Running;
                t.started = Some(Instant::now());
            });
            if known.is_some() {
                let id = *id;
                glib::timeout_add_local_once(SHOW_AFTER, move || {
                    let changed = with_transfer(id, |t| {
                        let show = !t.visible && !matches!(t.phase, Phase::Done { .. });
                        t.visible |= show;
                        show
                    });
                    if changed == Some(true) {
                        notify(false);
                    }
                });
                crate::progress::offer_later(id);
                notify(false);
            }
        }
        Update::Progress(p) => {
            let known = with_transfer(p.id, |t| {
                t.progress = p.clone();
                t.tempo.add(Instant::now(), p.bytes_done, p.bytes_total);
            });
            if known.is_some() {
                notify(false);
            }
        }
        Update::Conflict { id, conflict, reply } => {
            let known = with_transfer(*id, |t| {
                t.phase = Phase::Question(conflict.clone(), reply.clone());
                t.visible = true;
            });
            if known.is_some() {
                crate::progress::need(*id);
                notify(true);
                test_conflict(*id);
            }
        }
        Update::Finished { .. } => {}
    }
}

/// Wo das Ende eines Auftrags schon zu sehen ist.
#[derive(Clone, Copy)]
pub struct Shown {
    /// Der Auftrag stand in der Karte (sonst zeigt `fileops` einen Hinweis)
    pub card: bool,
    /// Die Fehler stehen im Fortschrittsfenster (sonst zeigt `fileops` sie)
    pub errors: bool,
}

/// Ende eines Auftrags; `text` steht danach in der Karte.
pub fn finish(id: JobId, ok: bool, text: String, errors: &[String]) -> Shown {
    if !errors.is_empty() {
        crate::progress::need(id);
    }
    let errors = view(|m| m.iter().find(|t| t.id == id).is_some_and(|t| crate::progress::failed(t, errors)));
    let visible = with_transfer(id, |t| {
        t.phase = Phase::Done { ok, text };
        t.finished = Some(Instant::now());
        t.visible
    })
    .unwrap_or(false);
    // Unsichtbare gleich vergessen, von den sichtbaren nur die letzten behalten
    MODEL.with(|m| {
        let mut m = m.borrow_mut();
        m.retain(|t| t.visible && !t.dropped || !matches!(t.phase, Phase::Done { .. }));
        let done: Vec<JobId> = m.iter().filter(|t| matches!(t.phase, Phase::Done { .. })).map(|t| t.id).collect();
        if done.len() > KEEP_DONE {
            let drop: Vec<JobId> = done[..done.len() - KEEP_DONE].to_vec();
            m.retain(|t| !drop.contains(&t.id));
        }
    });
    if visible {
        glib::timeout_add_local_once(DONE_FOR + Duration::from_millis(100), || notify(false));
    }
    notify(false);
    Shown { card: visible, errors }
}

fn answer(id: JobId, action: ConflictAction, all: bool) {
    let reply = with_transfer(id, |t| {
        let Phase::Question(_, reply) = &t.phase else { return None };
        let reply = reply.clone();
        t.phase = Phase::Running;
        t.tempo.rest();
        Some(reply)
    })
    .flatten();
    if let Some(r) = reply {
        let _ = r.send(Resolution { action, all });
        crate::progress::offer_later(id);
    }
    notify(false);
}

/// Nur im Prüfmodus: `DM_KONFLIKT=ersetzen|beide|ueberspringen[,alle]` beantwortet Konfliktfragen.
fn test_conflict(id: JobId) {
    let Some(v) = crate::fileops::test_env("DM_KONFLIKT") else { return };
    let action = if v.starts_with("ersetzen") {
        ConflictAction::Replace
    } else if v.starts_with("beide") {
        ConflictAction::KeepBoth
    } else {
        ConflictAction::Skip
    };
    let all = v.ends_with(",alle");
    glib::timeout_add_local_once(Duration::from_millis(700), move || answer(id, action, all));
}

pub(crate) fn set_paused(id: JobId, on: bool) {
    with_transfer(id, |t| {
        t.paused = on;
        t.tempo.rest();
    });
    crate::fileops::with_queue(|q| {
        q.pause(id, on);
        // „Fortsetzen“ gilt auch nach „Alle pausieren“, sonst bliebe der Knopf ohne Wirkung
        if !on {
            q.pause_all(false);
        }
    });
    notify(false);
}

pub(crate) fn cancel(id: JobId) {
    crate::fileops::with_queue(|q| q.cancel(id));
    // Wartet er auf eine Antwort, ist das Abbrechen die Antwort
    with_transfer(id, |t| {
        if matches!(t.phase, Phase::Question(..)) {
            t.phase = Phase::Running;
        }
        t.dropped = matches!(t.phase, Phase::Waiting);
    });
    notify(false);
}

/// Zahlen für den Knopf: (aktiv, Fragen, kürzlich fertig, Anteil 0…1 über alle laufenden).
fn summary() -> (usize, usize, bool, Option<f64>) {
    MODEL.with(|m| {
        let m = m.borrow();
        let vis = m.iter().filter(|t| t.visible && !t.dropped);
        let mut active = 0;
        let mut questions = 0;
        let mut recent = false;
        let (mut done, mut total) = (0u64, 0u64);
        for t in vis {
            match &t.phase {
                Phase::Done { .. } => recent |= t.finished.is_some_and(|f| f.elapsed() < DONE_FOR),
                Phase::Question(..) => {
                    active += 1;
                    questions += 1;
                }
                _ => active += 1,
            }
            if !matches!(t.phase, Phase::Done { .. }) && t.progress.bytes_total > 0 {
                done += t.progress.bytes_done;
                total += t.progress.bytes_total;
            }
        }
        let frac = (total > 0).then(|| done as f64 / total as f64);
        (active, questions, recent, frac)
    })
}

/// „6,1 MB von 14,5 MB · 18 MB/s · noch etwa 1 Min.“
fn detail(t: &Transfer) -> String {
    let p = &t.progress;
    if p.items_total == 0 && p.bytes_total == 0 {
        return tr!("transfer-counting");
    }
    if p.bytes_total == 0 {
        return tr!("items-of", part = p.items_done, total = p.items_total);
    }
    let amount = tr!("part-of", part = glib::format_size(p.bytes_done).as_str(), total = glib::format_size(p.bytes_total).as_str());
    if t.is_paused() {
        return format!("{} · {amount}", tr!("transfer-paused"));
    }
    match speed(t) {
        Some(s) if !matches!(t.phase, Phase::Question(..)) => format!("{amount} · {s}"),
        _ => amount,
    }
}

/// „18 MB/s · noch etwa 1 Min.“
pub(crate) fn speed(t: &Transfer) -> Option<String> {
    let now = Instant::now();
    let p = &t.progress;
    let left = t.tempo.left(now, p.bytes_total.saturating_sub(p.bytes_done))?;
    let left = match about(left) {
        About::Seconds(n) => tr!("transfer-left-seconds", n = n),
        About::Minutes(n) => tr!("transfer-left-minutes", n = n),
        About::Hours(n) => tr!("transfer-left-hours", n = n),
    };
    Some(format!("{} · {left}", rate_text(t.tempo.rate(now)?)))
}

/// „118 MB/s“, unter 10 mit einer Nachkommastelle („4,2 MB/s“)
pub(crate) fn rate_text(rate: f64) -> String {
    let s = glib::format_size(rate as u64).to_string();
    // glib schreibt immer eine Nachkommastelle, beim Tempo flackert sie nur
    let short = s.find([',', '.']).filter(|i| *i >= 2).and_then(|i| {
        let digits = s[i + 1..].chars().take_while(char::is_ascii_digit).count();
        let number: f64 = s[..i + 1 + digits].replace(',', ".").parse().ok()?;
        Some(format!("{number:.0}{}", &s[i + 1 + digits..]))
    });
    format!("{}/s", short.unwrap_or(s))
}

/// Ungefähre Zeit
pub(crate) enum About {
    Seconds(u64),
    Minutes(u64),
    Hours(u64),
}

pub(crate) fn about(secs: f64) -> About {
    if secs < 59.5 {
        About::Seconds(secs.ceil().max(1.0) as u64)
    } else if secs < 3570.0 {
        About::Minutes((secs / 60.0).round().max(1.0) as u64)
    } else {
        About::Hours((secs / 3600.0).round().max(1.0) as u64)
    }
}

/// „42 %“
pub(crate) fn percent(share: f64) -> String {
    tr!("percent", n = (share * 100.0).floor() as u32)
}

pub(crate) fn fraction(p: &Progress) -> f64 {
    let share = if p.bytes_total > 0 {
        p.bytes_done as f64 / p.bytes_total as f64
    } else if p.items_total > 0 {
        p.items_done as f64 / p.items_total as f64
    } else {
        0.0
    };
    share.min(1.0)
}

fn stat_text(s: &dm_core::ops::Stat) -> String {
    let what = if s.dir { tr!("conflict-folder") } else { glib::format_size(s.size).to_string() };
    format!("{what} · {}", crate::format::modified(s.mtime))
}

/// Eine Zeile der Karte. Gebaut wird neu, wenn sich die Art ändert (wartet, läuft, Frage, fertig); sonst
/// werden nur Balken und Text nachgeführt, damit Knöpfe unter dem Mauszeiger bleiben.
struct Row {
    root: gtk::Box,
    key: String,
    bar: Option<gtk::ProgressBar>,
    detail: Option<gtk::Label>,
}

pub struct Panel {
    pub button: gtk::MenuButton,
    label: gtk::Label,
    popover: gtk::Popover,
    list: gtk::Box,
    pause_all: gtk::Button,
    to_window: gtk::Button,
    empty: gtk::Label,
    rows: RefCell<HashMap<JobId, Row>>,
    window: glib::WeakRef<gtk::Window>,
    open: Cell<bool>,
}

impl Panel {
    pub fn new(window: &impl IsA<gtk::Window>) -> Rc<Self> {
        let label = gtk::Label::new(None);
        let button = gtk::MenuButton::builder().child(&label).direction(gtk::ArrowType::Up).visible(false).build();
        button.add_css_class("dm-transfers-button");
        let popover = gtk::Popover::new();
        popover.add_css_class("dm-transfers");
        let content = gtk::Box::new(gtk::Orientation::Vertical, 0);
        content.set_width_request(440);
        let head = gtk::Box::new(gtk::Orientation::Horizontal, 8);
        head.add_css_class("dm-transfers-head");
        let title = gtk::Label::builder().label(tr!("transfers-title")).xalign(0.0).hexpand(true).build();
        title.add_css_class("heading");
        let pause_all = gtk::Button::with_label(&tr!("transfers-pause-all"));
        pause_all.add_css_class("dm-small");
        // Nicht im Entwurf der Karte: holt das Fortschrittsfenster nach „Im Hintergrund“ zurück (Notiz zu 7.8)
        let to_window = gtk::Button::with_label(&tr!("transfers-show-window"));
        to_window.set_tooltip_text(Some(&tr!("transfers-show-window-tip")));
        to_window.add_css_class("dm-small");
        head.append(&title);
        head.append(&to_window);
        head.append(&pause_all);
        content.append(&head);
        let list = gtk::Box::new(gtk::Orientation::Vertical, 0);
        content.append(&list);
        let empty = gtk::Label::builder().label(tr!("transfers-none")).build();
        empty.add_css_class("dim-label");
        empty.add_css_class("dm-transfers-empty");
        content.append(&empty);
        popover.set_child(Some(&content));
        button.set_popover(Some(&popover));

        let panel = Rc::new(Self {
            button,
            label,
            popover: popover.clone(),
            list,
            pause_all: pause_all.clone(),
            to_window: to_window.clone(),
            empty,
            rows: RefCell::new(HashMap::new()),
            window: window.upcast_ref::<gtk::Window>().downgrade(),
            open: Cell::new(false),
        });
        pause_all.connect_clicked(|_| {
            let on = !crate::fileops::with_queue(|q| q.all_paused());
            crate::fileops::with_queue(|q| q.pause_all(on));
            MODEL.with(|m| m.borrow_mut().iter_mut().for_each(|t| t.tempo.rest()));
            notify(false);
        });
        let w = Rc::downgrade(&panel);
        to_window.connect_clicked(move |_| {
            let Some(p) = w.upgrade() else { return };
            p.popover.popdown();
            if let Some(window) = p.window.upgrade().and_downcast::<adw::ApplicationWindow>() {
                crate::progress::show(&window);
            }
        });
        let w = Rc::downgrade(&panel);
        popover.connect_visible_notify(move |p| {
            if let Some(panel) = w.upgrade() {
                panel.open.set(p.is_visible());
                panel.sync();
            }
        });
        PANELS.with(|p| p.borrow_mut().push(Rc::downgrade(&panel)));
        panel.sync();
        panel
    }

    /// Neue Frage: im aktiven Fenster die Karte öffnen.
    fn ask(&self) {
        if self.window.upgrade().is_some_and(|w| w.is_active()) && !self.popover.is_visible() {
            self.button.popup();
        }
    }

    fn sync(&self) {
        let (active, questions, recent, frac) = summary();
        let mut text = if active > 0 { tr!("transfers-active", n = active) } else { tr!("transfers-done") };
        if questions > 0 {
            text.push_str(&format!(" · {}", tr!("transfers-questions", n = questions)));
        } else if let Some(f) = frac {
            text.push_str(&format!(" · {}", percent(f)));
        }
        self.label.set_text(&text);
        self.button.set_visible(active > 0 || recent || self.open.get());
        if questions > 0 {
            self.button.add_css_class("question");
        } else {
            self.button.remove_css_class("question");
        }
        let all_paused = crate::fileops::with_queue(|q| q.all_paused());
        self.pause_all.set_label(&if all_paused { tr!("transfers-resume-all") } else { tr!("transfers-pause-all") });
        self.pause_all.set_sensitive(active > 0);
        self.to_window.set_visible(active > 0 && !crate::progress::is_open());
        if !self.open.get() {
            return;
        }
        self.sync_rows();
    }

    fn sync_rows(&self) {
        let mut rows = self.rows.borrow_mut();
        let undo_top = crate::fileops::undo_top();
        let mut seen = Vec::new();
        MODEL.with(|m| {
            for t in m.borrow().iter().filter(|t| t.visible && !t.dropped) {
                seen.push(t.id);
                let key = match &t.phase {
                    Phase::Waiting => "wartet".to_string(),
                    Phase::Running => format!("läuft {}", t.is_paused()),
                    Phase::Question(c, _) => format!("frage {} {}", c.name, c.count),
                    Phase::Done { text, .. } => format!("fertig {text} {}", undo_top == Some(t.id)),
                };
                let rebuild = rows.get(&t.id).is_none_or(|r| r.key != key);
                if rebuild {
                    let row = build_row(t, key, undo_top == Some(t.id));
                    match rows.remove(&t.id) {
                        Some(old) => {
                            self.list.insert_child_after(&row.root, Some(&old.root));
                            self.list.remove(&old.root);
                        }
                        None => self.list.append(&row.root),
                    }
                    rows.insert(t.id, row);
                }
                if let Some(r) = rows.get(&t.id) {
                    if let Some(bar) = &r.bar {
                        bar.set_fraction(fraction(&t.progress));
                    }
                    if let Some(d) = &r.detail {
                        d.set_text(&detail(t));
                    }
                }
            }
        });
        rows.retain(|id, r| {
            let keep = seen.contains(id);
            if !keep {
                self.list.remove(&r.root);
            }
            keep
        });
        // Reihenfolge wie in der Schlange (ein Auftrag wird mitunter erst später sichtbar als der nächste)
        let mut prev: Option<gtk::Widget> = None;
        for id in &seen {
            if let Some(r) = rows.get(id) {
                self.list.reorder_child_after(&r.root, prev.as_ref());
                prev = Some(r.root.clone().upcast());
            }
        }
        self.empty.set_visible(rows.is_empty());
    }
}

fn icon_button(icon: &str, tip: &str) -> gtk::Button {
    let b = gtk::Button::from_icon_name(icon);
    b.set_tooltip_text(Some(tip));
    b.add_css_class("flat");
    b.add_css_class("dm-small");
    b.set_valign(gtk::Align::Center);
    b
}

fn build_row(t: &Transfer, key: String, undo: bool) -> Row {
    let root = gtk::Box::new(gtk::Orientation::Vertical, 6);
    root.add_css_class("dm-transfer");
    let id = t.id;
    let title = gtk::Label::builder()
        .use_markup(true)
        .label(format!("<b>{}</b> · {}", glib::markup_escape_text(&t.verb.label()), glib::markup_escape_text(&t.what)))
        .xalign(0.0)
        .hexpand(true)
        .ellipsize(gtk::pango::EllipsizeMode::Middle)
        .build();
    let head = gtk::Box::new(gtk::Orientation::Horizontal, 4);
    let mut bar = None;
    let mut detail = None;
    match &t.phase {
        Phase::Done { ok, text } => {
            root.set_orientation(gtk::Orientation::Horizontal);
            root.add_css_class("done");
            let icon = gtk::Image::from_icon_name(if *ok { "object-select-symbolic" } else { "dialog-warning-symbolic" });
            icon.add_css_class(if *ok { "success" } else { "warning" });
            root.append(&icon);
            let l = gtk::Label::builder().label(text.as_str()).xalign(0.0).hexpand(true).wrap(true).build();
            l.add_css_class("dim-label");
            root.append(&l);
            if undo {
                let b = gtk::Button::with_label(&tr!("undo-keys"));
                b.add_css_class("flat");
                b.add_css_class("dm-link");
                b.set_action_name(Some("win.undo"));
                root.append(&b);
            }
            return Row { root, key, bar, detail };
        }
        Phase::Waiting => {
            let v = gtk::Box::new(gtk::Orientation::Vertical, 2);
            v.set_hexpand(true);
            v.append(&title);
            let l = gtk::Label::builder().label(tr!("transfer-waiting-next")).xalign(0.0).build();
            l.add_css_class("dim-label");
            l.add_css_class("caption");
            v.append(&l);
            head.append(&v);
            let c = icon_button("window-close-symbolic", &tr!("action-cancel"));
            c.connect_clicked(move |_| cancel(id));
            head.append(&c);
            root.append(&head);
        }
        Phase::Running | Phase::Question(..) => {
            head.append(&title);
            let paused = t.is_paused();
            let p = icon_button(
                if paused { "media-playback-start-symbolic" } else { "media-playback-pause-symbolic" },
                &if paused { tr!("transfer-resume") } else { tr!("transfer-pause") },
            );
            p.connect_clicked(move |_| set_paused(id, !paused));
            head.append(&p);
            let c = icon_button("window-close-symbolic", &tr!("action-cancel"));
            c.connect_clicked(move |_| cancel(id));
            head.append(&c);
            root.append(&head);
            let b = gtk::ProgressBar::new();
            b.add_css_class("dm-transfer-bar");
            root.append(&b);
            let d = gtk::Label::builder().xalign(0.0).ellipsize(gtk::pango::EllipsizeMode::End).build();
            d.add_css_class("dim-label");
            d.add_css_class("caption");
            root.append(&d);
            bar = Some(b);
            detail = Some(d);
        }
    }
    if let Phase::Question(c, _) = &t.phase {
        root.append(&conflict_card(id, c));
    }
    Row { root, key, bar, detail }
}

pub(crate) fn conflict_card(id: JobId, c: &Conflict) -> gtk::Box {
    let card = gtk::Box::new(gtk::Orientation::Vertical, 8);
    card.add_css_class("dm-conflict");
    let head = gtk::Box::new(gtk::Orientation::Horizontal, 8);
    head.append(&gtk::Image::from_icon_name("dialog-warning-symbolic"));
    let text = match (c.source.dir, c.target.dir) {
        (false, true) => tr!("conflict-title-folder", name = c.name.as_str()),
        (true, false) => tr!("conflict-title-file", name = c.name.as_str()),
        _ => tr!("conflict-title", name = c.name.as_str()),
    };
    let l = gtk::Label::builder().label(text).xalign(0.0).wrap(true).hexpand(true).build();
    head.append(&l);
    head.add_css_class("dm-conflict-title");
    card.append(&head);
    let grid = gtk::Box::new(gtk::Orientation::Horizontal, 8);
    grid.set_homogeneous(true);
    for (k, s) in [(tr!("conflict-new"), &c.source), (tr!("conflict-there"), &c.target)] {
        let l = gtk::Label::builder()
            .use_markup(true)
            .label(format!("<span alpha=\"65%\">{k}</span> {}", glib::markup_escape_text(&stat_text(s))))
            .xalign(0.0)
            .build();
        l.add_css_class("caption");
        grid.append(&l);
    }
    card.append(&grid);
    let all = gtk::CheckButton::with_label(&tr!("conflict-all", n = c.count));
    all.add_css_class("caption");
    all.set_visible(c.count > 1);
    let buttons = gtk::Box::new(gtk::Orientation::Horizontal, 6);
    for (label, action, suggested) in [
        (tr!("conflict-replace"), ConflictAction::Replace, true),
        (tr!("conflict-both"), ConflictAction::KeepBoth, false),
        (tr!("conflict-skip"), ConflictAction::Skip, false),
    ] {
        let b = gtk::Button::with_label(&label);
        if suggested {
            b.add_css_class("suggested-action");
        }
        let all = all.clone();
        b.connect_clicked(move |_| answer(id, action, all.is_active()));
        buttons.append(&b);
    }
    card.append(&buttons);
    card.append(&all);
    card
}

#[cfg(test)]
mod tests {
    use super::rate_text;

    #[test]
    fn tempo_ohne_flackernde_stelle() {
        let plain = |r| rate_text(r).replace('\u{a0}', " ").replace(',', ".");
        assert_eq!(plain(118_400_000.0), "118 MB/s");
        assert_eq!(plain(17_800_000.0), "18 MB/s");
        assert_eq!(plain(4_200_000.0), "4.2 MB/s");
    }
}
