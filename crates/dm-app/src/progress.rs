//! Fortschrittsfenster (Schritt 7.8) nach Entwurf „Fortschritt“: ein kleines Fenster für alle Übertragungen, das nichts
//! sperrt. Es geht bei Kopieren, Verschieben, Entpacken und Komprimieren nach einer Sekunde auf und am Ende von selbst zu;
//! nur mit Fehlern bleibt es stehen und nennt sie. „Im Hintergrund“, × und Esc schließen nur das Fenster.
//!
//! Der Zustand liegt in `transfers.rs`, dieses Fenster zeichnet ihn nur. Solange es offen ist, kommen Konfliktfragen hierher
//! statt in die Karte.

use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::time::{Duration, Instant};

use adw::prelude::*;
use dm_core::ops::{JobId, Progress};
use dm_core::tempo::{self, Point};
use dm_i18n::tr;
use gtk::{cairo, gdk, gio, glib, pango};

use crate::icons::{self, draw};
use crate::settings;
use crate::transfers::{self, About, Phase, Transfer, Verb};

const OPEN_AFTER: Duration = Duration::from_secs(1);
/// So oft werden Zahlen und Diagramm nachgeführt.
const TICK: Duration = Duration::from_millis(250);
/// So lange bleibt es mindestens, damit es nicht nur aufblitzt.
const MIN_OPEN: Duration = Duration::from_secs(1);
const WIDTH: i32 = 440;
const CHART_HEIGHT: i32 = 112;
/// So viele Fehler werden einzeln genannt.
const MAX_ERRORS: usize = 100;

const CHEVRON_UP: &str = "M6 15l6-6 6 6";
const PAUSE: &str = "M8 5v14M16 5v14";
const RESUME: &str = "M8 5l11 7-11 7z";

thread_local! {
    static WINDOW: RefCell<Option<Rc<Window>>> = const { RefCell::new(None) };
}

/// Ein beendeter Auftrag, bei dem etwas nicht ging.
struct Failed {
    verb: Verb,
    what: String,
    to: Option<String>,
    progress: Progress,
    errors: Vec<String>,
}

pub fn is_open() -> bool {
    WINDOW.with(|w| w.borrow().is_some())
}

/// Nach einer Sekunde öffnen, wenn der Auftrag dann noch läuft.
pub fn offer_later(id: JobId) {
    glib::timeout_add_local_once(OPEN_AFTER, move || offer(id));
}

fn offer(id: JobId) {
    if is_open() || !settings::get().progress {
        return;
    }
    let parent = transfers::view(|m| {
        let t = m.iter().find(|t| t.id == id)?;
        // Eine offene Frage steht schon in der Karte; nach der Antwort kommt das nächste Angebot
        let runs = matches!(t.phase, Phase::Running) && !t.background;
        t.route.as_ref().filter(|_| runs).map(|r| (r.window.clone(), t.alone))
    });
    let Some((parent, alone)) = parent else { return };
    if alone {
        return open(None);
    }
    let Some(parent) = parent.filter(|p| p.is_visible()).or_else(other_window) else { return };
    // Ein neues Fenster schlösse ein offenes Menü: warten, bis es zu ist
    if crate::window::find_popover(parent.upcast_ref()).is_some() {
        glib::timeout_add_local_once(TICK, move || offer(id));
        return;
    }
    open(Some(&parent));
}

/// Ein Auftrag ohne Fenster (10.3) fragt etwas oder meldet Fehler: dann muss es sofort aufgehen, auch „im Hintergrund“ oder
/// abgeschaltet.
pub fn need(id: JobId) {
    if !is_open() && transfers::view(|m| m.iter().any(|t| t.id == id && t.alone)) {
        open(None);
    }
}

/// Auf Wunsch wieder zeigen (Karte „Übertragungen“), was „Im Hintergrund“ weitergelaufen ist.
pub fn show(parent: &adw::ApplicationWindow) {
    let active = transfers::view(|m| m.iter().filter(|t| !matches!(t.phase, Phase::Done { .. })).map(|t| t.id).collect::<Vec<_>>());
    if is_open() || active.is_empty() {
        return;
    }
    for id in active {
        transfers::with_transfer(id, |t| t.background = false);
    }
    open(Some(parent));
}

/// Irgendein Dateifenster (wenn das eigene inzwischen zu ist).
fn other_window() -> Option<adw::ApplicationWindow> {
    let app = gio::Application::default().and_downcast::<gtk::Application>()?;
    app.windows().into_iter().filter_map(|w| w.downcast::<adw::ApplicationWindow>().ok()).find(|w| w.is_visible() && !crate::chooser::is_chooser(w))
}

fn open(parent: Option<&adw::ApplicationWindow>) {
    let w = Window::new(parent);
    WINDOW.with(|c| c.replace(Some(w.clone())));
    w.sync();
    // Ohne Hauptfenster darunter soll es nach vorn kommen
    if parent.is_some() { w.window.set_visible(true) } else { w.window.present() }
    // Ohne vorbelegten Knopf: Enter beim Aufgehen löst nichts aus
    w.status.grab_focus();
    let weak = Rc::downgrade(&w);
    glib::timeout_add_local(TICK, move || match weak.upgrade() {
        Some(w) if !w.closed.get() => {
            w.sync();
            glib::ControlFlow::Continue
        }
        _ => glib::ControlFlow::Break,
    });
}

/// Solange das Hauptfenster etwas fragt (Beenden), nicht darüber liegen.
pub fn step_aside(aside: bool) {
    let w = WINDOW.with(|w| w.borrow().clone());
    if let Some(w) = w {
        w.window.set_visible(!aside);
    }
}

/// Nach einer Änderung an den Aufträgen (nicht bei jeder Fortschrittsmeldung nötig, das macht der Takt).
pub fn sync() {
    let w = WINDOW.with(|w| w.borrow().clone());
    if let Some(w) = w {
        w.refresh();
    }
}

/// Ein Auftrag ist zu Ende: Fehler übernehmen. `false`, wenn das Fenster zu ist und sie anders zu zeigen sind.
pub fn failed(t: &Transfer, errors: &[String]) -> bool {
    let w = WINDOW.with(|w| w.borrow().clone());
    let Some(w) = w.filter(|_| !errors.is_empty()) else { return false };
    if crate::fileops::test_env("DM_ZEIT").is_some() {
        errors.iter().for_each(|e| eprintln!("Fortschrittsfenster: {e}"));
    }
    w.failed.borrow_mut().push(Failed {
        verb: t.verb,
        what: subject(t),
        to: t.route.as_ref().map(|r| r.to.clone()),
        progress: t.progress.clone(),
        errors: errors.to_vec(),
    });
    w.new_errors.set(true);
    true
}

fn elements(n: u64) -> String {
    tr!("count-items", n = n)
}

/// Womit der Auftrag zu tun hat: „3.412 Elemente“; ein einzelnes und Archive mit Namen.
fn subject(t: &Transfer) -> String {
    match &t.route {
        Some(r) if t.progress.items_total <= 1 || t.verb == Verb::Extract => r.what.clone(),
        Some(_) => elements(t.progress.items_total),
        None => t.what.clone(),
    }
}

/// „6,0 von 14,3 GB“, bei verschiedenen Einheiten beide.
fn amount(done: u64, total: u64) -> String {
    let (a, b) = (glib::format_size(done).to_string(), glib::format_size(total).to_string());
    let unit = |s: &str| s.rfind(char::is_whitespace).map(|i| s[i..].to_string());
    match unit(&a) {
        Some(u) if Some(&u) == unit(&b).as_ref() => {
            tr!("part-of", part = a.strip_suffix(u.as_str()).unwrap_or(&a), total = b.as_str())
        }
        _ => tr!("part-of", part = a, total = b),
    }
}

/// „8,3 GB von 14,3 GB“ noch zu tun, mit Anzahl
fn remaining(p: &Progress) -> String {
    let items = elements(p.items_total.saturating_sub(p.items_done));
    let bytes = tr!(
        "part-of",
        part = glib::format_size(p.bytes_total.saturating_sub(p.bytes_done)).as_str(),
        total = glib::format_size(p.bytes_total).as_str()
    );
    match (p.items_total, p.bytes_total) {
        (0, 0) => "–".into(),
        (_, 0) => items,
        (0 | 1, _) => bytes,
        _ => format!("{items} ({bytes})"),
    }
}

fn failed_text(verb: Verb, n: usize) -> String {
    match verb {
        Verb::Copy => tr!("progress-failed-copy", n = n),
        Verb::Move => tr!("progress-failed-move", n = n),
        Verb::Extract => tr!("progress-failed-extract", n = n),
        Verb::Compress => tr!("progress-failed-compress"),
        Verb::Restore => tr!("progress-failed-restore", n = n),
        Verb::Empty => tr!("progress-failed-empty", n = n),
        Verb::Undo | Verb::Redo => tr!("progress-failed-other", n = n),
    }
}

/// Was gerade im Fenster steht. `None`: nichts mehr zu zeigen.
#[derive(Default)]
struct View {
    title: String,
    what: String,
    to: Option<String>,
    status: String,
    /// Angehalten, Frage oder Fehler: andere Farbe
    warn: bool,
    /// Laufender Auftrag, `None` nach dem Ende
    id: Option<JobId>,
    paused: bool,
    share: f64,
    short: String,
    /// Es gibt Bytes zu messen (oder es wird noch gezählt)
    measurable: bool,
    from: String,
    current: String,
    left: String,
    remaining: String,
    rate: Option<f64>,
    history: Vec<Point>,
    question: Option<String>,
    waiting: Vec<(JobId, Verb, String)>,
}

fn running_view(jobs: &[Transfer]) -> Option<View> {
    let open: Vec<&Transfer> = jobs.iter().filter(|t| !t.dropped && !matches!(t.phase, Phase::Done { .. })).collect();
    let (t, rest) = open.split_first()?;
    let p = &t.progress;
    let now = Instant::now();
    let share = transfers::fraction(p);
    let percent = transfers::percent(share);
    let counting = p.items_total == 0 && p.bytes_total == 0;
    let (paused, question) = (t.is_paused(), matches!(t.phase, Phase::Question(..)));
    let mut title = match () {
        () if question => tr!("progress-title-question", verb = t.verb.label()),
        () if counting => t.verb.label(),
        () if paused => tr!("progress-title-paused", percent = percent.as_str(), verb = t.verb.label()),
        () => tr!("progress-title", percent = percent.as_str(), verb = t.verb.label()),
    };
    if !rest.is_empty() {
        title = tr!("progress-title-waiting", title = title, n = rest.len());
    }
    let status = match () {
        () if question => format!("{percent} · {}", tr!("progress-question")),
        () if paused && counting => tr!("transfer-paused"),
        () if paused => format!("{percent} · {}", tr!("transfer-paused")),
        () if counting => tr!("transfer-counting"),
        () => tr!("progress-done", percent = percent),
    };
    let still = paused || question;
    let mut short = match (p.items_total, p.bytes_total) {
        (0, 0) => String::new(),
        (n, 0) => tr!("items-of", part = p.items_done, total = n),
        (_, total) => amount(p.bytes_done.min(total), total),
    };
    if !still && let Some(s) = transfers::speed(t) {
        short = format!("{short} · {s}");
    }
    let left = t.tempo.left(now, p.bytes_total.saturating_sub(p.bytes_done)).filter(|_| !still);
    Some(View {
        title,
        what: subject(t),
        to: t.route.as_ref().map(|r| r.to.clone()),
        status,
        warn: still,
        id: Some(t.id),
        paused,
        share,
        short,
        measurable: counting || p.bytes_total > 0,
        from: t.route.as_ref().map_or_else(|| "–".into(), |r| r.from.clone()),
        current: if p.current.is_empty() { "–".into() } else { p.current.clone() },
        left: left.map_or_else(
            || "–".into(),
            |s| match transfers::about(s) {
                About::Seconds(n) => tr!("progress-left-seconds", n = n),
                About::Minutes(n) => tr!("progress-left-minutes", n = n),
                About::Hours(n) => tr!("progress-left-hours", n = n),
            },
        ),
        remaining: remaining(p),
        rate: if still { None } else { t.tempo.rate(now) },
        history: t.tempo.history().to_vec(),
        question: match &t.phase {
            Phase::Question(c, _) => Some(format!("{} {} {}", t.id, c.name, c.count)),
            _ => None,
        },
        waiting: rest.iter().map(|t| (t.id, t.verb, t.what.clone())).collect(),
    })
}

fn failed_view(failed: &[Failed]) -> Option<View> {
    let (first, more) = failed.split_first()?;
    let n: usize = failed.iter().map(|f| f.errors.len()).sum();
    if !more.is_empty() {
        return Some(View {
            title: tr!("progress-title-notes"),
            what: tr!("progress-transfers", n = failed.len()),
            status: tr!("progress-failed-several", n = n),
            warn: true,
            ..View::default()
        });
    }
    let p = &first.progress;
    let what = if p.items_total > 1 && p.items_done < p.items_total && first.verb != Verb::Extract {
        tr!("items-of", part = p.items_done, total = p.items_total)
    } else {
        first.what.clone()
    };
    Some(View {
        title: tr!("progress-title-notes-verb", verb = first.verb.label()),
        what,
        to: first.to.clone(),
        status: failed_text(first.verb, n),
        warn: true,
        ..View::default()
    })
}

struct Window {
    window: adw::Window,
    /// Ohne Hauptfenster darunter (Auftrag vom Schreibtisch)
    alone: bool,
    title: gtk::Label,
    /// Was, wohin und Stand; hat anfangs den Fokus
    status: gtk::Box,
    what: gtk::Label,
    to_word: gtk::Label,
    to: gtk::Label,
    stand: gtk::Label,
    pause: gtk::Button,
    pause_icon: icons::LineIcon,
    bar: gtk::ProgressBar,
    short: gtk::Label,
    chart: Chart,
    details: gtk::Box,
    rows: [gtk::Label; 4],
    question: gtk::Box,
    errors: gtk::Box,
    error_scroller: gtk::ScrolledWindow,
    waiting: gtk::Box,
    waiting_scroller: gtk::ScrolledWindow,
    more: gtk::Button,
    more_icon: icons::LineIcon,
    more_text: gtk::Label,
    hide: gtk::Button,
    stop: gtk::Button,
    /// Auftrag, um den es gerade geht (für die Knöpfe)
    id: Cell<Option<JobId>>,
    paused: Cell<bool>,
    question_key: RefCell<Option<String>>,
    /// Während einer Frage ist es kompakt, außer man klappt es selbst auf
    open_in_question: Cell<bool>,
    waiting_key: RefCell<Vec<JobId>>,
    failed: RefCell<Vec<Failed>>,
    new_errors: Cell<bool>,
    opened: Instant,
    closed: Cell<bool>,
    /// Phase und Auftrag beim letzten Zeichnen: nur Änderungen daran zeichnen sofort neu
    drawn: RefCell<String>,
}

fn dim(text: &str) -> gtk::Label {
    let l = gtk::Label::builder().label(text).xalign(0.0).build();
    l.add_css_class("dim-label");
    l
}

fn text_button(text: &str) -> gtk::Button {
    let b = gtk::Button::with_label(text);
    b.add_css_class("dm-progress-btn");
    b
}

impl Window {
    fn new(parent: Option<&adw::ApplicationWindow>) -> Rc<Self> {
        // Kopf wie im Entwurf: Titel in der Mitte, rundes × rechts
        let title = gtk::Label::builder().ellipsize(pango::EllipsizeMode::End).build();
        title.add_css_class("dm-progress-title");
        let close = gtk::Button::builder().child(&icons::widget(draw::CLOSE, 10, 3.0)).valign(gtk::Align::Center).build();
        close.add_css_class("circular");
        close.add_css_class("dm-progress-close");
        let header = gtk::CenterBox::builder().center_widget(&title).end_widget(&close).build();
        header.add_css_class("dm-progress-head");
        let handle = gtk::WindowHandle::builder().child(&header).build();

        let what = gtk::Label::builder().ellipsize(pango::EllipsizeMode::Middle).build();
        let to_word = dim(&tr!("progress-to"));
        let to = gtk::Label::builder().ellipsize(pango::EllipsizeMode::Start).xalign(0.0).build();
        to.add_css_class("dm-progress-to");
        let line = gtk::Box::new(gtk::Orientation::Horizontal, 4);
        line.append(&what);
        line.append(&to_word);
        line.append(&to);
        let stand = gtk::Label::builder().xalign(0.0).ellipsize(pango::EllipsizeMode::End).build();
        stand.add_css_class("dm-progress-stand");
        let status = gtk::Box::builder()
            .orientation(gtk::Orientation::Vertical)
            .spacing(4)
            .hexpand(true)
            .focusable(true)
            .accessible_role(gtk::AccessibleRole::Group)
            .build();
        status.add_css_class("dm-progress-status");
        status.append(&line);
        status.append(&stand);
        let pause_icon = icons::widget(PAUSE, 15, 2.4);
        let pause = gtk::Button::builder().child(&pause_icon).valign(gtk::Align::Center).build();
        pause.add_css_class("dm-progress-pause");
        let top = gtk::Box::new(gtk::Orientation::Horizontal, 8);
        top.append(&status);
        top.append(&pause);

        let bar = gtk::ProgressBar::new();
        bar.add_css_class("dm-progress-bar");
        crate::access::name(&bar, &tr!("progress-name"));
        let short = dim("");
        short.set_ellipsize(pango::EllipsizeMode::End);
        short.add_css_class("numeric");

        let chart = Chart::new();
        let details = gtk::Box::new(gtk::Orientation::Vertical, 4);
        let rows = [
            (tr!("progress-from"), pango::EllipsizeMode::Start),
            (tr!("progress-file"), pango::EllipsizeMode::Middle),
            (tr!("progress-left"), pango::EllipsizeMode::Middle),
            (tr!("progress-remaining"), pango::EllipsizeMode::Middle),
        ];
        let rows = rows.map(|(key, ellipsize)| {
            let row = gtk::Box::new(gtk::Orientation::Horizontal, 8);
            let k = dim(&key);
            crate::access::on_text_scale(&k, |k| k.set_width_request(crate::access::scaled(84)));
            let v = gtk::Label::builder().xalign(0.0).hexpand(true).ellipsize(ellipsize).build();
            v.add_css_class("numeric");
            row.append(&k);
            row.append(&v);
            details.append(&row);
            v
        });

        let errors = gtk::Box::new(gtk::Orientation::Vertical, 6);
        errors.add_css_class("dm-progress-errors");
        let error_scroller = gtk::ScrolledWindow::builder()
            .hscrollbar_policy(gtk::PolicyType::Never)
            .propagate_natural_height(true)
            .max_content_height(260)
            .child(&errors)
            .visible(false)
            .build();

        let body = gtk::Box::new(gtk::Orientation::Vertical, 10);
        body.add_css_class("dm-progress-body");
        body.append(&top);
        body.append(&bar);
        body.append(&short);
        body.append(&chart);
        body.append(&details);
        body.append(&error_scroller);

        let question = gtk::Box::new(gtk::Orientation::Vertical, 0);
        let waiting = gtk::Box::new(gtk::Orientation::Vertical, 0);
        let waiting_scroller = gtk::ScrolledWindow::builder()
            .hscrollbar_policy(gtk::PolicyType::Never)
            .propagate_natural_height(true)
            .max_content_height(216)
            .child(&waiting)
            .visible(false)
            .build();

        let more_icon = icons::widget(CHEVRON_UP, 14, 2.2);
        let more_text = gtk::Label::new(None);
        let content = gtk::Box::new(gtk::Orientation::Horizontal, 6);
        content.append(&more_icon);
        content.append(&more_text);
        let more = gtk::Button::builder().child(&content).build();
        more.add_css_class("flat");
        more.add_css_class("dm-progress-btn");
        let space = gtk::Box::builder().hexpand(true).build();
        let hide = text_button(&tr!("progress-hide"));
        let stop = text_button(&tr!("action-cancel"));
        let foot = gtk::Box::new(gtk::Orientation::Horizontal, 8);
        foot.add_css_class("dm-progress-foot");
        foot.append(&more);
        foot.append(&space);
        foot.append(&hide);
        foot.append(&stop);

        let root = gtk::Box::new(gtk::Orientation::Vertical, 0);
        root.append(&handle);
        root.append(&body);
        root.append(&question);
        root.append(&waiting_scroller);
        root.append(&foot);
        crate::access::on_text_scale(&root, |r| r.set_width_request(crate::access::scaled(WIDTH)));
        let window = adw::Window::builder().content(&root).resizable(false).build();
        window.set_transient_for(parent);
        window.add_css_class("dm-progress");

        let this = Rc::new(Self {
            window,
            alone: parent.is_none(),
            title,
            status,
            what,
            to_word,
            to,
            stand,
            pause,
            pause_icon,
            bar,
            short,
            chart,
            details,
            rows,
            question,
            errors,
            error_scroller,
            waiting,
            waiting_scroller,
            more,
            more_icon,
            more_text,
            hide,
            stop,
            id: Cell::new(None),
            paused: Cell::new(false),
            question_key: RefCell::new(None),
            open_in_question: Cell::new(false),
            waiting_key: RefCell::new(Vec::new()),
            failed: RefCell::new(Vec::new()),
            new_errors: Cell::new(false),
            opened: Instant::now(),
            closed: Cell::new(false),
            drawn: RefCell::new(String::new()),
        });
        this.connect(&close);
        this
    }

    fn connect(self: &Rc<Self>, close: &gtk::Button) {
        let on = |b: &gtk::Button, f: fn(&Rc<Self>)| {
            let w = Rc::downgrade(self);
            b.connect_clicked(move |_| {
                if let Some(w) = w.upgrade() {
                    f(&w);
                }
            });
        };
        on(close, Self::to_background);
        on(&self.hide, Self::to_background);
        on(&self.pause, |w| {
            if let Some(id) = w.id.get() {
                transfers::set_paused(id, !w.paused.get());
            }
        });
        on(&self.stop, |w| {
            if let Some(id) = w.id.get() {
                transfers::cancel(id);
            }
        });
        on(&self.more, |w| {
            if w.question_key.borrow().is_some() {
                w.open_in_question.set(!w.open_in_question.get());
            } else {
                settings::update(|s| s.progress_details = !s.progress_details);
            }
            w.sync();
        });
        let w = Rc::downgrade(self);
        self.window.connect_close_request(move |_| {
            if let Some(w) = w.upgrade() {
                w.to_background();
            }
            glib::Propagation::Stop
        });
        let keys = gtk::EventControllerKey::new();
        let w = Rc::downgrade(self);
        keys.connect_key_pressed(move |_, key, _, state| {
            let Some(w) = w.upgrade() else { return glib::Propagation::Proceed };
            let ctrl = state.contains(gdk::ModifierType::CONTROL_MASK);
            match key {
                gdk::Key::Escape => w.to_background(),
                gdk::Key::w | gdk::Key::W if ctrl => w.to_background(),
                // Wie im Hauptfenster: beenden, mit Rückfrage
                gdk::Key::q if ctrl => {
                    if let Some(app) = gio::Application::default() {
                        app.activate_action("quit", None);
                    }
                }
                _ => return glib::Propagation::Proceed,
            }
            glib::Propagation::Stop
        });
        self.window.add_controller(keys);
    }

    /// Fenster zu, die Übertragungen laufen weiter.
    fn to_background(self: &Rc<Self>) {
        // Vom Schreibtisch aus gäbe es sonst keine Stelle mehr, an der sich die Frage beantworten ließe
        let unanswered = transfers::view(|m| {
            m.iter().filter(|t| t.alone && matches!(t.phase, Phase::Question(..))).map(|t| t.id).collect::<Vec<_>>()
        });
        unanswered.into_iter().for_each(transfers::cancel);
        let asked = transfers::view(|m| {
            m.iter().filter(|t| !matches!(t.phase, Phase::Done { .. })).map(|t| t.id).collect::<Vec<_>>()
        });
        for id in asked {
            transfers::with_transfer(id, |t| t.background = true);
        }
        self.close();
        // Eine offene Frage steht ab jetzt in der Karte. Erst muss das Hauptfenster den Fokus wiederhaben
        if transfers::view(|m| m.iter().any(|t| matches!(t.phase, Phase::Question(..)))) {
            glib::timeout_add_local_once(Duration::from_millis(300), || transfers::notify(true));
        }
    }

    fn close(&self) {
        if !self.closed.replace(true) {
            WINDOW.with(|w| w.replace(None));
            self.window.destroy();
        }
    }

    /// Nur bei einer neuen Phase sofort zeichnen; Zahlen kommen im Takt, sonst flackerten sie.
    fn refresh(self: &Rc<Self>) {
        let now = transfers::view(|m| {
            let mut s = String::new();
            for t in m.iter().filter(|t| !t.dropped) {
                let phase = match &t.phase {
                    Phase::Waiting => 'w',
                    Phase::Running => 'l',
                    Phase::Question(..) => 'f',
                    Phase::Done { .. } => continue,
                };
                s.push_str(&format!("{}{phase}{} ", t.id, t.is_paused()));
            }
            s
        });
        if *self.drawn.borrow() != now {
            self.drawn.replace(now);
            self.sync();
        }
    }

    fn sync(self: &Rc<Self>) {
        if self.closed.get() {
            return;
        }
        // Das Fenster darunter ist zu: an ein anderes hängen, ohne eines bleibt auch dieses nicht
        if !self.alone && self.window.transient_for().is_none_or(|p| !p.is_visible()) {
            match other_window() {
                Some(p) => self.window.set_transient_for(Some(&p)),
                // Was vom Schreibtisch kommt, braucht keines
                None if transfers::view(|m| m.iter().any(|t| t.alone && !matches!(t.phase, Phase::Done { .. }))) => {
                    self.window.set_transient_for(None::<&gtk::Window>);
                }
                None => return self.close(),
            }
        }
        let view = transfers::view(running_view).or_else(|| failed_view(&self.failed.borrow()));
        let Some(v) = view else {
            let rest = MIN_OPEN.saturating_sub(self.opened.elapsed());
            if rest.is_zero() {
                self.close();
            }
            // Sonst schließt es der Takt
            return;
        };
        self.show(&v);
    }

    fn show(self: &Rc<Self>, v: &View) {
        let runs = v.id.is_some();
        self.id.set(v.id);
        self.paused.set(v.paused);
        self.title.set_text(&v.title);
        self.window.set_title(Some(&v.title));
        self.what.set_text(&v.what);
        self.to.set_text(v.to.as_deref().unwrap_or(""));
        self.to.set_visible(v.to.is_some());
        self.to_word.set_visible(v.to.is_some());
        self.stand.set_text(&v.status);
        set_class(&self.window, "warn", v.warn);
        set_class(&self.window, "dark", adw::StyleManager::default().is_dark());
        let whole = match &v.to {
            Some(to) => {
                tr!("progress-say-state", what = v.what.as_str(), to = to.as_str(), state = v.status.as_str())
            }
            None => format!("{}, {}", v.what, v.status),
        };
        self.status.update_property(&[gtk::accessible::Property::Label(&whole)]);

        self.pause.set_visible(runs);
        self.pause_icon.set_path(if v.paused { RESUME } else { PAUSE });
        let name = if v.paused { tr!("transfer-resume") } else { tr!("transfer-pause") };
        self.pause.set_tooltip_text(Some(&name));
        crate::access::name(&self.pause, &name);

        let open = if v.question.is_some() { self.open_in_question.get() } else { settings::get().progress_details };
        let chart = runs && open && v.measurable;
        self.bar.set_visible(runs && !chart);
        self.short.set_visible(runs && !open);
        self.bar.set_fraction(v.share);
        self.short.set_text(&v.short);
        self.chart.set_visible(chart);
        if chart {
            self.chart.set(v);
        }
        self.details.set_visible(runs && open);
        for (l, text) in self.rows.iter().zip([&v.from, &v.current, &v.left, &v.remaining]) {
            l.set_text(text);
        }

        self.more.set_visible(runs);
        self.more_icon.set_path(if open { CHEVRON_UP } else { draw::DOWN });
        self.more_text.set_text(&if open { tr!("progress-less") } else { tr!("progress-more") });
        self.more.update_state(&[gtk::accessible::State::Expanded(Some(open))]);
        self.hide.set_visible(!(self.alone && v.question.is_some()));
        self.hide.set_label(&if runs { tr!("progress-hide") } else { tr!("action-dismiss") });
        self.stop.set_visible(runs);

        self.show_question(v);
        self.show_waiting(v);
        self.show_errors(runs);
        // Wird der Inhalt niedriger, folgt das Fenster sonst nicht
        self.window.set_default_size(-1, -1);
        // Ist der Knopf mit dem Fokus verschwunden, soll Enter nicht auf dem nächsten landen
        if gtk::prelude::GtkWindowExt::focus(&self.window).is_none_or(|f| !f.is_mapped()) && self.window.is_visible() {
            self.status.grab_focus();
        }
    }

    fn show_question(&self, v: &View) {
        if *self.question_key.borrow() == v.question {
            return;
        }
        clear(&self.question);
        if let Some(id) = v.id.filter(|_| v.question.is_some()) {
            if self.question_key.borrow().is_none() {
                self.open_in_question.set(false);
            }
            let card = transfers::view(|m| {
                m.iter().find(|t| t.id == id).and_then(|t| match &t.phase {
                    Phase::Question(c, _) => Some((transfers::conflict_card(id, c), c.name.clone())),
                    _ => None,
                })
            });
            if let Some((card, name)) = card {
                self.question.append(&card);
                crate::access::say(&self.window, &tr!("conflict-say", name = name));
            }
        }
        self.question_key.replace(v.question.clone());
    }

    fn show_waiting(&self, v: &View) {
        let ids: Vec<JobId> = v.waiting.iter().map(|w| w.0).collect();
        if *self.waiting_key.borrow() == ids {
            return;
        }
        clear(&self.waiting);
        for (i, (id, verb, what)) in v.waiting.iter().enumerate() {
            let title = gtk::Label::builder()
                .use_markup(true)
                .label(format!("<b>{}</b> · {}", glib::markup_escape_text(&verb.label()), glib::markup_escape_text(what)))
                .xalign(0.0)
                .ellipsize(pango::EllipsizeMode::Middle)
                .build();
            let state = dim(&if i == 0 { tr!("transfer-waiting-next") } else { tr!("transfer-waiting") });
            state.add_css_class("dm-progress-small");
            let text = gtk::Box::new(gtk::Orientation::Vertical, 2);
            text.set_hexpand(true);
            text.append(&title);
            text.append(&state);
            let stop = gtk::Button::builder().child(&icons::widget(draw::CLOSE, 12, 2.6)).valign(gtk::Align::Center).build();
            stop.add_css_class("flat");
            stop.add_css_class("dm-progress-drop");
            stop.set_tooltip_text(Some(&tr!("action-cancel")));
            crate::access::name(&stop, &tr!("progress-say-cancel", verb = verb.label(), what = what.as_str()));
            let id = *id;
            stop.connect_clicked(move |_| transfers::cancel(id));
            let row = gtk::Box::new(gtk::Orientation::Horizontal, 8);
            row.add_css_class("dm-progress-wait");
            row.append(&text);
            row.append(&stop);
            self.waiting.append(&row);
        }
        self.waiting_scroller.set_visible(!ids.is_empty());
        self.waiting_key.replace(ids);
    }

    fn show_errors(&self, runs: bool) {
        if !self.new_errors.take() {
            return;
        }
        clear(&self.errors);
        let failed = self.failed.borrow();
        let all = failed.iter().flat_map(|f| f.errors.iter().map(move |e| (f.verb, e)));
        let total = failed.iter().map(|f| f.errors.len()).sum::<usize>();
        for (verb, e) in all.take(MAX_ERRORS) {
            let (name, reason) = e.split_once(": ").unwrap_or(("", e));
            let item = gtk::Box::new(gtk::Orientation::Vertical, 2);
            let wrapped = |text: &str| {
                // Mit Höchstbreite, sonst misst die Bildlaufleiste die Höhe ohne Umbruch und schneidet die zweite Zeile ab
                let l = gtk::Label::builder().label(text).xalign(0.0).wrap(true).wrap_mode(pango::WrapMode::WordChar).build();
                l.set_max_width_chars(48);
                l
            };
            let head = wrapped(&if name.is_empty() { verb.label() } else { name.to_string() });
            head.add_css_class("dm-progress-strong");
            let reason = wrapped(reason);
            reason.add_css_class("dim-label");
            item.append(&head);
            item.append(&reason);
            self.errors.append(&item);
        }
        if total > MAX_ERRORS {
            self.errors.append(&dim(&tr!("and-more", n = total - MAX_ERRORS)));
        }
        self.error_scroller.set_visible(total > 0);
        let text = tr!("progress-say-failed", n = total);
        crate::access::say(&self.window, &if runs { text } else { tr!("progress-say-finished", text = text) });
    }
}

fn clear(b: &gtk::Box) {
    while let Some(c) = b.first_child() {
        b.remove(&c);
    }
}

fn set_class(w: &impl IsA<gtk::Widget>, class: &str, on: bool) {
    if on { w.add_css_class(class) } else { w.remove_css_class(class) }
}

// ─── Diagramm ───────────────────────────────────────────────────────────────

#[derive(Default)]
struct State {
    history: Vec<Point>,
    share: f64,
    rate: Option<f64>,
    text: String,
}

mod imp {
    use super::*;
    use gtk::subclass::prelude::*;

    #[derive(Default)]
    pub struct Chart {
        pub(super) state: RefCell<State>,
    }

    #[glib::object_subclass]
    impl ObjectSubclass for Chart {
        const NAME: &'static str = "DmProgressChart";
        type Type = super::Chart;
        type ParentType = gtk::Widget;
    }

    impl ObjectImpl for Chart {}

    impl WidgetImpl for Chart {
        fn measure(&self, orientation: gtk::Orientation, _for_size: i32) -> (i32, i32, i32, i32) {
            let n = if orientation == gtk::Orientation::Vertical { CHART_HEIGHT } else { 0 };
            (n, n, -1, -1)
        }

        fn snapshot(&self, snapshot: &gtk::Snapshot) {
            let w = self.obj();
            let _ = draw_chart(&w, snapshot, f64::from(w.width()), f64::from(w.height()), &self.state.borrow());
        }
    }
}

glib::wrapper! {
    /// Verlauf: waagerecht der Anteil der Übertragung, senkrecht die Geschwindigkeit, dazu die Linie für das aktuelle Tempo.
    pub struct Chart(ObjectSubclass<imp::Chart>) @extends gtk::Widget, @implements gtk::Accessible, gtk::Buildable, gtk::ConstraintTarget;
}

impl Chart {
    fn new() -> Self {
        let chart: Self = glib::Object::builder().property("accessible-role", gtk::AccessibleRole::Img).build();
        chart.set_hexpand(true);
        chart.set_overflow(gtk::Overflow::Hidden);
        chart.add_css_class("dm-progress-chart");
        chart
    }

    fn set(&self, v: &View) {
        use gtk::subclass::prelude::ObjectSubclassIsExt;
        let text = match v.rate {
            _ if v.warn && v.paused => tr!("transfer-paused"),
            Some(r) => tr!("progress-rate", rate = transfers::rate_text(r)),
            None => String::new(),
        };
        let mut name = tr!("progress-say-chart", state = v.status.as_str());
        if v.rate.is_some() {
            name = format!("{name}, {text}");
        }
        self.update_property(&[gtk::accessible::Property::Label(&name)]);
        self.imp().state.replace(State { history: v.history.clone(), share: v.share, rate: v.rate, text });
        self.queue_draw();
    }
}

fn source(cr: &cairo::Context, c: &gdk::RGBA, alpha: f64) {
    cr.set_source_rgba(c.red().into(), c.green().into(), c.blue().into(), f64::from(c.alpha()) * alpha);
}

fn draw_chart(area: &Chart, snapshot: &gtk::Snapshot, w: f64, h: f64, s: &State) -> Result<(), cairo::Error> {
    let cr = &snapshot.append_cairo(&gtk::graphene::Rect::new(0.0, 0.0, w as f32, h as f32));
    // Die Farbe des Verlaufs kommt aus der Stilregel, die der Schrift vom Fenster
    let color = area.color();
    let fg = area.parent().map_or(color, |p| p.color());
    let manager = adw::StyleManager::default();
    let (dark, strong) = (manager.is_dark(), manager.is_high_contrast());

    source(cr, &fg, if strong { 0.3 } else { 0.08 });
    cr.set_line_width(1.0);
    for i in 1..4 {
        let y = (h * f64::from(i) / 4.0).round() + 0.5;
        cr.move_to(0.0, y);
        cr.line_to(w, y);
    }
    for i in 1..10 {
        let x = (w * f64::from(i) / 10.0).round() + 0.5;
        cr.move_to(x, 0.0);
        cr.line_to(x, h);
    }
    cr.stroke()?;

    let end = w * s.share;
    source(cr, &color, if dark { 0.16 } else { 0.12 });
    cr.rectangle(0.0, 0.0, end, h);
    cr.fill()?;

    // Bis zur Stelle, an der die Übertragung gerade ist, auch wenn der letzte Punkt etwas zurückliegt
    let now = s.rate.or(s.history.last().map(|p| p.rate));
    let peak = s.history.iter().map(|p| p.rate).chain(now).fold(0.0, f64::max);
    let top = tempo::scale(peak);
    let height = |rate: f64| h - rate / top * h;
    if let Some(now) = now.filter(|_| end >= 1.0) {
        let first = s.history.first().map_or(now, |p| p.rate);
        cr.move_to(0.0, height(first));
        for p in &s.history {
            cr.line_to(w * p.share, height(p.rate));
        }
        cr.line_to(end, height(now));
        let line = cr.copy_path()?;
        cr.line_to(end, h);
        cr.line_to(0.0, h);
        cr.close_path();
        source(cr, &color, if dark { 0.5 } else { 0.38 });
        cr.fill()?;
        cr.append_path(&line);
        source(cr, &color, 1.0);
        cr.set_line_width(2.0);
        cr.set_line_join(cairo::LineJoin::Round);
        cr.stroke()?;
    }

    let mut label = None;
    if !s.text.is_empty() {
        let y = s.rate.map_or(h - 1.0, height).clamp(1.0, h - 1.0).round() - 0.5;
        source(cr, &fg, 1.0);
        cr.set_line_width(1.0);
        cr.move_to(0.0, y);
        cr.line_to(w, y);
        cr.stroke()?;
        let layout = area.create_pango_layout(Some(&s.text));
        let (tw, th) = layout.pixel_size();
        let (tw, th) = (f64::from(tw), f64::from(th));
        // Über der Linie, oben am Rand darunter
        let at = if y - th - 3.0 >= 2.0 { y - th - 3.0 } else { y + 3.0 };
        label = Some((layout, w - tw - 8.0, at));
    }

    // Rand
    let (r, pi) = (8.0, std::f64::consts::PI);
    cr.new_sub_path();
    cr.arc(w - r, r, r - 0.5, -pi / 2.0, 0.0);
    cr.arc(w - r, h - r, r - 0.5, 0.0, pi / 2.0);
    cr.arc(r, h - r, r - 0.5, pi / 2.0, pi);
    cr.arc(r, r, r - 0.5, pi, 1.5 * pi);
    cr.close_path();
    source(cr, &fg, if strong { 0.6 } else { 0.15 });
    cr.set_line_width(1.0);
    cr.stroke()?;
    if let Some((layout, x, y)) = label {
        snapshot.save();
        snapshot.translate(&gtk::graphene::Point::new(x as f32, y as f32));
        snapshot.append_layout(&layout, &fg);
        snapshot.restore();
    }
    Ok(())
}

// ─── Prüfmodus ──────────────────────────────────────────────────────────────

/// Nur im Prüfmodus: `DM_FORTSCHRITT=laeuft|kompakt|pause|frage|mehrere|fehler` zeigt die Zustände des Entwurfs mit
/// erfundenen Aufträgen, dazu `zaehlt` (noch beim Zählen) und `umbenennen` (Verschieben ohne Bytes).
pub fn sample(window: &adw::ApplicationWindow) {
    use dm_core::ops::{Conflict, Stat};
    const GB: f64 = 1e9;
    let Some(state) = crate::fileops::test_env("DM_FORTSCHRITT") else { return };
    let window = window.clone();
    glib::timeout_add_local_once(Duration::from_millis(500), move || {
        let route = |what: &str| transfers::Route {
            what: what.into(),
            from: "Bilder › Sommerfest 2026".into(),
            to: "NAS › Fotos".into(),
            window: Some(window.clone()),
        };
        let id = 1_000_000;
        transfers::register(id, Verb::Copy, "3.412 Elemente → Fotos".into(), Some(route("3 Elemente")));
        if state == "mehrere" {
            transfers::register(id + 1, Verb::Move, "„Belege 2026“ → USB-Stick".into(), Some(route("„Belege 2026“")));
            transfers::register(id + 2, Verb::Extract, "„verein-backup.tar.gz“ → Dokumente".into(), None);
        }
        settings::update(|s| s.progress_details = state != "kompakt");
        let percent: u32 = match state.as_str() {
            "mehrere" => 71,
            "fehler" => 100,
            _ => 42,
        };
        // Verlauf wie im Entwurf
        let values = [
            22, 64, 92, 108, 112, 109, 115, 121, 118, 104, 71, 46, 52, 83, 110, 119, 123, 117, 120, 116, 118, 118, 112, 96, 88, 101,
            115, 122, 124, 119, 117, 121, 118, 114, 118, 118, 118,
        ];
        let n = percent / 2 + 1;
        let history: Vec<Point> = (0..n)
            .map(|i| Point {
                share: f64::from(percent) / 100.0 * f64::from(i) / f64::from(n - 1),
                rate: f64::from(values[i as usize % values.len()]) * 1e6,
            })
            .collect();
        let (reply, _) = std::sync::mpsc::channel();
        let set = move |t: &mut Transfer| {
            t.visible = true;
            t.phase = Phase::Running;
            if state == "zaehlt" {
                return;
            }
            let items = if state == "fehler" { 3410 } else { 3412 * u64::from(percent) / 100 };
            t.progress.items_total = 3412;
            t.progress.items_done = items;
            t.progress.current = "IMG_4812.jpg".into();
            if state == "umbenennen" {
                return;
            }
            let done = (14.3 * GB * f64::from(percent) / 100.0) as u64;
            (t.progress.bytes_total, t.progress.bytes_done) = ((14.3 * GB) as u64, done);
            // Der Takt misst gegen die Uhr: das letzte Stück liegt „jetzt“, für die Dauer des Bildes
            t.tempo = dm_core::tempo::Tempo::with_history(history, Instant::now() + Duration::from_secs(30), done);
            t.paused = state == "pause";
            if state == "frage" {
                let stat = |mb: f64, ago: i64| Stat {
                    size: (mb * 1e6) as u64,
                    mtime: glib::DateTime::now_local().map_or(0, |d| d.to_unix()) - ago,
                    dir: false,
                };
                let c = Conflict { name: "IMG_4812.jpg".into(), source: stat(4.2, 600), target: stat(4.1, 8_000_000), count: 4 };
                t.phase = Phase::Question(c, reply);
            }
        };
        let fails = percent == 100;
        transfers::with_transfer(id, set);
        open(Some(&window));
        if fails {
            let errors = [
                "Belege/Kasse.ods: Keine Berechtigung".to_string(),
                "Video/Einmarsch.mp4: Datei wurde während des Kopierens geändert".to_string(),
            ];
            transfers::finish(id, false, "3 Elemente kopiert".into(), &errors);
        }
        sync();
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn menge_mit_einer_einheit() {
        let plain = |s: String| s.replace('\u{a0}', " ").replace(',', ".");
        assert_eq!(plain(amount(6_000_000_000, 14_300_000_000)), "6.0 von 14.3 GB");
        assert_eq!(plain(amount(600_000_000, 14_300_000_000)), "600.0 MB von 14.3 GB");
    }

    #[test]
    fn verbleibendes() {
        let p = |items_done, items_total, bytes_done, bytes_total| {
            remaining(&Progress { items_done, items_total, bytes_done, bytes_total, ..Progress::default() })
                .replace('\u{a0}', " ")
                .replace(',', ".")
        };
        assert_eq!(p(1434, 3412, 6_000_000_000, 14_300_000_000), "1.978 Elemente (8.3 GB von 14.3 GB)");
        assert_eq!(p(0, 1, 1_000_000, 3_000_000), "2.0 MB von 3.0 MB");
        assert_eq!(p(2, 3, 0, 0), "1 Element");
        assert_eq!(p(0, 0, 0, 0), "–");
    }

    #[test]
    fn fehlertexte() {
        assert_eq!(failed_text(Verb::Copy, 2), "2 Elemente nicht kopiert");
        assert_eq!(failed_text(Verb::Move, 1), "1 Element nicht verschoben");
    }
}
