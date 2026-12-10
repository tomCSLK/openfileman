//! Übertragungen (Schritt 2.2) nach Entwurf „Kontextmenü, Übertragungen“: Knopf „Übertragungen: 2 aktiv ·
//! 1 Frage“ in der Statuszeile, darüber die Karte mit Fortschritt, Pause und Abbruch je Auftrag, wartenden
//! Aufträgen, der Konfliktfrage (Ersetzen, Beide behalten, Überspringen, für alle) und erledigten Aufträgen
//! mit „Rückgängig“.
//!
//! Der Zustand gilt für das ganze Programm (eine Warteschlange); jedes Fenster hat seinen Knopf und seine
//! Karte und zeichnet sie aus diesem Zustand. Kurze Aufträge erscheinen gar nicht erst (dafür gibt es am Ende
//! einen Hinweis), lange nach einer halben Sekunde.

use std::cell::{Cell, RefCell};
use std::collections::{HashMap, VecDeque};
use std::rc::{Rc, Weak};
use std::sync::mpsc;
use std::time::{Duration, Instant};

use adw::prelude::*;
use dm_core::ops::{Conflict, ConflictAction, JobId, Progress, Resolution, Update};
use gtk::glib;

/// Ab dieser Laufzeit erscheint ein Auftrag im Knopf.
const SHOW_AFTER: Duration = Duration::from_millis(500);
/// So lange bleibt „Übertragungen: fertig“ stehen.
const DONE_FOR: Duration = Duration::from_secs(10);
/// So viele erledigte Aufträge zeigt die Karte.
const KEEP_DONE: usize = 3;

#[derive(Clone)]
enum Phase {
    Waiting,
    Running,
    Question(Conflict, mpsc::Sender<Resolution>),
    Done { ok: bool, text: String },
}

struct Transfer {
    id: JobId,
    /// „Kopieren“, „Verschieben“
    verb: &'static str,
    /// „3 Elemente → Fotos“
    what: String,
    phase: Phase,
    progress: Progress,
    paused: bool,
    /// Im Knopf und in der Karte (lange Aufträge, Fragen, Wartende)
    visible: bool,
    started: Option<Instant>,
    finished: Option<Instant>,
    /// (Zeit, Bytes) der letzten Sekunden für die Geschwindigkeit
    samples: VecDeque<(Instant, u64)>,
}

thread_local! {
    static MODEL: RefCell<Vec<Transfer>> = const { RefCell::new(Vec::new()) };
    static PANELS: RefCell<Vec<Weak<Panel>>> = const { RefCell::new(Vec::new()) };
}

fn notify(question: bool) {
    let panels: Vec<Rc<Panel>> = PANELS.with(|p| p.borrow().iter().filter_map(Weak::upgrade).collect());
    for p in panels {
        p.sync();
        if question {
            p.ask();
        }
    }
}

/// Einen Auftrag anmelden, bevor er in die Schlange geht.
pub fn register(id: JobId, verb: &'static str, what: String) {
    MODEL.with(|m| {
        let mut m = m.borrow_mut();
        // Läuft schon einer, wartet dieser sichtbar
        let busy = m.iter().any(|t| !matches!(t.phase, Phase::Done { .. }));
        m.push(Transfer {
            id,
            verb,
            what,
            phase: Phase::Waiting,
            progress: Progress { id, ..Progress::default() },
            paused: false,
            visible: busy,
            started: None,
            finished: None,
            samples: VecDeque::new(),
        });
    });
    notify(false);
}

fn with_transfer<R>(id: JobId, f: impl FnOnce(&mut Transfer) -> R) -> Option<R> {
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
                notify(false);
            }
        }
        Update::Progress(p) => {
            let known = with_transfer(p.id, |t| {
                t.progress = p.clone();
                let now = Instant::now();
                t.samples.push_back((now, p.bytes_done));
                while t.samples.front().is_some_and(|(at, _)| now.duration_since(*at) > Duration::from_secs(3)) {
                    t.samples.pop_front();
                }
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
                notify(true);
                test_conflict(*id);
            }
        }
        Update::Finished { .. } => {}
    }
}

/// Ende eines Auftrags; `text` steht danach in der Karte. Gibt zurück, ob der Auftrag sichtbar war (sonst
/// zeigt `fileops` einen Hinweis).
pub fn finish(id: JobId, ok: bool, text: String) -> bool {
    let visible = with_transfer(id, |t| {
        t.phase = Phase::Done { ok, text };
        t.finished = Some(Instant::now());
        t.visible
    })
    .unwrap_or(false);
    // Unsichtbare gleich vergessen, von den sichtbaren nur die letzten behalten
    MODEL.with(|m| {
        let mut m = m.borrow_mut();
        m.retain(|t| t.visible || !matches!(t.phase, Phase::Done { .. }));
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
    visible
}

fn answer(id: JobId, action: ConflictAction, all: bool) {
    let reply = with_transfer(id, |t| {
        let Phase::Question(_, reply) = &t.phase else { return None };
        let reply = reply.clone();
        t.phase = Phase::Running;
        Some(reply)
    })
    .flatten();
    if let Some(r) = reply {
        let _ = r.send(Resolution { action, all });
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

fn set_paused(id: JobId, on: bool) {
    with_transfer(id, |t| t.paused = on);
    crate::fileops::with_queue(|q| q.pause(id, on));
    notify(false);
}

fn cancel(id: JobId) {
    crate::fileops::with_queue(|q| q.cancel(id));
    // Wartet er auf eine Antwort, ist das Abbrechen die Antwort
    with_transfer(id, |t| {
        if matches!(t.phase, Phase::Question(..)) {
            t.phase = Phase::Running;
        }
    });
    notify(false);
}

/// Zahlen für den Knopf: (aktiv, Fragen, kürzlich fertig, Anteil 0…1 über alle laufenden).
fn summary() -> (usize, usize, bool, Option<f64>) {
    MODEL.with(|m| {
        let m = m.borrow();
        let vis = m.iter().filter(|t| t.visible);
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
        return "wird gezählt …".into();
    }
    if p.bytes_total == 0 {
        return format!("{} von {} Elementen", p.items_done, p.items_total);
    }
    let amount = format!("{} von {}", glib::format_size(p.bytes_done), glib::format_size(p.bytes_total));
    if t.paused {
        return format!("angehalten · {amount}");
    }
    let speed = match (t.samples.front(), t.samples.back()) {
        (Some((a, ba)), Some((b, bb))) if b.duration_since(*a) > Duration::from_millis(400) => {
            (bb.saturating_sub(*ba)) as f64 / b.duration_since(*a).as_secs_f64()
        }
        _ => 0.0,
    };
    if speed < 1.0 {
        return amount;
    }
    let left = (p.bytes_total.saturating_sub(p.bytes_done)) as f64 / speed;
    let eta = if left < 60.0 {
        format!("noch etwa {} Sek.", left.ceil().max(1.0) as u64)
    } else if left < 3600.0 {
        format!("noch etwa {} Min.", (left / 60.0).round().max(1.0) as u64)
    } else {
        format!("noch etwa {} Std.", (left / 3600.0).round().max(1.0) as u64)
    };
    format!("{amount} · {}/s · {eta}", glib::format_size(speed as u64))
}

fn fraction(p: &Progress) -> f64 {
    if p.bytes_total > 0 {
        p.bytes_done as f64 / p.bytes_total as f64
    } else if p.items_total > 0 {
        p.items_done as f64 / p.items_total as f64
    } else {
        0.0
    }
}

fn stat_text(s: &dm_core::ops::Stat) -> String {
    let what = if s.dir { "Ordner".to_string() } else { glib::format_size(s.size).to_string() };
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
        let title = gtk::Label::builder().label("Übertragungen").xalign(0.0).hexpand(true).build();
        title.add_css_class("heading");
        let pause_all = gtk::Button::with_label("Alle pausieren");
        pause_all.add_css_class("dm-small");
        head.append(&title);
        head.append(&pause_all);
        content.append(&head);
        let list = gtk::Box::new(gtk::Orientation::Vertical, 0);
        content.append(&list);
        let empty = gtk::Label::builder().label("Keine Übertragungen").build();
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
            empty,
            rows: RefCell::new(HashMap::new()),
            window: window.upcast_ref::<gtk::Window>().downgrade(),
            open: Cell::new(false),
        });
        pause_all.connect_clicked(|_| {
            let on = !crate::fileops::with_queue(|q| q.all_paused());
            crate::fileops::with_queue(|q| q.pause_all(on));
            notify(false);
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
        let mut text = if active > 0 { format!("Übertragungen: {active} aktiv") } else { "Übertragungen: fertig".into() };
        if questions > 0 {
            text.push_str(&format!(" · {questions} {}", if questions == 1 { "Frage" } else { "Fragen" }));
        } else if let Some(f) = frac {
            text.push_str(&format!(" · {} %", (f * 100.0).floor() as u32));
        }
        self.label.set_text(&text);
        self.button.set_visible(active > 0 || recent || self.open.get());
        if questions > 0 {
            self.button.add_css_class("question");
        } else {
            self.button.remove_css_class("question");
        }
        let all_paused = crate::fileops::with_queue(|q| q.all_paused());
        self.pause_all.set_label(if all_paused { "Alle fortsetzen" } else { "Alle pausieren" });
        self.pause_all.set_sensitive(active > 0);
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
            for t in m.borrow().iter().filter(|t| t.visible) {
                seen.push(t.id);
                let key = match &t.phase {
                    Phase::Waiting => "wartet".to_string(),
                    Phase::Running => format!("läuft {}", t.paused),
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
        .label(format!("<b>{}</b> · {}", t.verb, glib::markup_escape_text(&t.what)))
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
                let b = gtk::Button::with_label("Rückgängig (Strg+Z)");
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
            let l = gtk::Label::builder().label("wartet, startet nach der Übertragung darüber").xalign(0.0).build();
            l.add_css_class("dim-label");
            l.add_css_class("caption");
            v.append(&l);
            head.append(&v);
            let c = icon_button("window-close-symbolic", "Abbrechen");
            c.connect_clicked(move |_| cancel(id));
            head.append(&c);
            root.append(&head);
        }
        Phase::Running | Phase::Question(..) => {
            head.append(&title);
            let paused = t.paused;
            let p = icon_button(
                if paused { "media-playback-start-symbolic" } else { "media-playback-pause-symbolic" },
                if paused { "Fortsetzen" } else { "Pausieren" },
            );
            p.connect_clicked(move |_| set_paused(id, !paused));
            head.append(&p);
            let c = icon_button("window-close-symbolic", "Abbrechen");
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

fn conflict_card(id: JobId, c: &Conflict) -> gtk::Box {
    let card = gtk::Box::new(gtk::Orientation::Vertical, 8);
    card.add_css_class("dm-conflict");
    let head = gtk::Box::new(gtk::Orientation::Horizontal, 8);
    head.append(&gtk::Image::from_icon_name("dialog-warning-symbolic"));
    let text = match (c.source.dir, c.target.dir) {
        (false, true) => format!("Im Ziel gibt es schon einen Ordner „{}“", c.name),
        (true, false) => format!("Im Ziel gibt es schon eine Datei „{}“", c.name),
        _ => format!("„{}“ gibt es im Ziel schon", c.name),
    };
    let l = gtk::Label::builder().label(text).xalign(0.0).wrap(true).hexpand(true).build();
    head.append(&l);
    head.add_css_class("dm-conflict-title");
    card.append(&head);
    let grid = gtk::Box::new(gtk::Orientation::Horizontal, 8);
    grid.set_homogeneous(true);
    for (k, s) in [("Neu:", &c.source), ("Im Ziel:", &c.target)] {
        let l = gtk::Label::builder()
            .use_markup(true)
            .label(format!("<span alpha=\"65%\">{k}</span> {}", glib::markup_escape_text(&stat_text(s))))
            .xalign(0.0)
            .build();
        l.add_css_class("caption");
        grid.append(&l);
    }
    card.append(&grid);
    let all = gtk::CheckButton::with_label(&format!("Für alle {} Konflikte dieser Übertragung", c.count));
    all.add_css_class("caption");
    all.set_visible(c.count > 1);
    let buttons = gtk::Box::new(gtk::Orientation::Horizontal, 6);
    for (label, action, suggested) in [
        ("Ersetzen", ConflictAction::Replace, true),
        ("Beide behalten", ConflictAction::KeepBoth, false),
        ("Überspringen", ConflictAction::Skip, false),
    ] {
        let b = gtk::Button::with_label(label);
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
