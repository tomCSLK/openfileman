//! PDF in der Schnellansicht (Schritt 5.4): alle Seiten untereinander. Gezeichnet werden nur die sichtbaren und ihre
//! Nachbarn, im Hintergrund über [`dm_core::pdf`]; weit entfernte gibt die Ansicht wieder frei.

use std::cell::{Cell, RefCell};
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use adw::prelude::*;
use dm_core::pdf;
use dm_i18n::tr;
use gtk::{gdk, gio, glib};

/// Pixel je Punkt bei 100 % (96 gegen 72 je Zoll)
const FULL: f64 = 96.0 / 72.0;
/// Abstand zwischen den Seiten und ringsum
const GAP: f64 = 16.0;
/// Seitlich bleibt Platz für die Pfeile
const SIDE: f64 = 80.0;
const ZOOM_STEP: f64 = 1.2;
const ZOOM_RANGE: (f64, f64) = (0.1, 6.0);
/// „Seitenbreite“ vergrößert kleine Seiten höchstens so weit
const WIDTH_MAX: f64 = 1.5;
/// Längste Seite eines gezeichneten Bildes in Gerätepixeln
const MAX_SIDE: f64 = 6_000.0;
/// So viele Seiten vor und hinter der sichtbaren bleiben im Speicher
const KEEP: usize = 5;

#[derive(Clone, Copy, PartialEq)]
pub enum Fit {
    Width,
    Page,
    Free,
}

struct Slot {
    picture: gtk::Picture,
    /// Größe in Punkt
    size: (f64, f64),
    /// In dieser Größe gezeichnet (Gerätepixel); auch, wenn es nicht ging, damit es nicht immer neu beginnt
    drawn: Cell<(i32, i32)>,
}

pub struct PdfPage {
    pub root: gtk::ScrolledWindow,
    column: gtk::Box,
    slots: RefCell<Vec<Slot>>,
    total: Cell<usize>,
    path: RefCell<Option<PathBuf>>,
    fit: Cell<Fit>,
    /// Pixel je Punkt
    scale: Cell<f64>,
    busy: Cell<bool>,
    cancel: RefCell<Arc<AtomicBool>>,
    /// Diese Stelle (Seite, Anteil) nach dem Ändern der Größe wieder oben zeigen
    keep: Cell<Option<(usize, f64)>>,
    changed: RefCell<Option<Rc<dyn Fn()>>>,
}

impl PdfPage {
    pub fn new() -> Rc<Self> {
        let column = gtk::Box::new(gtk::Orientation::Vertical, GAP as i32);
        column.set_halign(gtk::Align::Center);
        column.set_valign(gtk::Align::Start);
        column.set_margin_top(GAP as i32);
        column.set_margin_bottom(GAP as i32);
        let root = gtk::ScrolledWindow::builder().child(&column).hexpand(true).vexpand(true).build();
        let this = Rc::new(Self {
            root,
            column,
            slots: RefCell::default(),
            total: Cell::new(0),
            path: RefCell::new(None),
            fit: Cell::new(Fit::Width),
            scale: Cell::new(FULL),
            busy: Cell::new(false),
            cancel: RefCell::default(),
            keep: Cell::new(None),
            changed: RefCell::new(None),
        });
        let (v, h) = (this.root.vadjustment(), this.root.hadjustment());
        let w = Rc::downgrade(&this);
        v.connect_value_changed(move |_| {
            if let Some(s) = w.upgrade() {
                s.pump();
                s.notify();
            }
        });
        // Neue Länge nach dem Zoomen: erst jetzt lässt sich wieder an die alte Stelle springen
        let w = Rc::downgrade(&this);
        v.connect_changed(move |_| {
            if let Some(s) = w.upgrade() {
                s.restore();
            }
        });
        for a in [&v, &h] {
            let w = Rc::downgrade(&this);
            a.connect_page_size_notify(move |_| {
                // Nicht mitten in der Größenberechnung
                let w = w.clone();
                glib::idle_add_local_once(move || {
                    if let Some(s) = w.upgrade() {
                        s.layout();
                    }
                });
            });
        }
        // Strg+Mausrad zoomt
        let wheel = gtk::EventControllerScroll::new(gtk::EventControllerScrollFlags::VERTICAL | gtk::EventControllerScrollFlags::DISCRETE);
        wheel.set_propagation_phase(gtk::PropagationPhase::Capture);
        let w = Rc::downgrade(&this);
        wheel.connect_scroll(move |c, _, dy| match w.upgrade() {
            Some(s) if c.current_event_state().contains(gdk::ModifierType::CONTROL_MASK) => {
                s.zoom_by(if dy > 0.0 { -1 } else { 1 });
                glib::Propagation::Stop
            }
            _ => glib::Propagation::Proceed,
        });
        this.root.add_controller(wheel);
        this
    }

    /// Meldet, wenn sich Seite oder Zoom geändert haben.
    pub fn connect_changed(&self, f: impl Fn() + 'static) {
        self.changed.replace(Some(Rc::new(f)));
    }

    fn notify(&self) {
        let f = self.changed.borrow().clone();
        if let Some(f) = f {
            f();
        }
    }

    pub fn show(self: &Rc<Self>, path: PathBuf, info: pdf::Info) {
        self.clear();
        self.total.set(info.total);
        let slots: Vec<Slot> = info
            .pages
            .into_iter()
            .enumerate()
            .map(|(i, size)| {
                let picture = gtk::Picture::builder()
                    .content_fit(gtk::ContentFit::Fill)
                    .can_shrink(true)
                    .halign(gtk::Align::Center)
                    .alternative_text(tr!("quick-page", n = i + 1))
                    .build();
                picture.add_css_class("dm-pdf-page");
                self.column.append(&picture);
                Slot { picture, size, drawn: Cell::new((0, 0)) }
            })
            .collect();
        self.slots.replace(slots);
        self.path.replace(Some(path));
        self.fit.set(Fit::Width);
        self.root.vadjustment().set_value(0.0);
        self.layout();
        self.notify();
    }

    pub fn clear(&self) {
        self.cancel.replace(Arc::default()).store(true, Ordering::Relaxed);
        self.path.replace(None);
        self.keep.set(None);
        for s in self.slots.take() {
            self.column.remove(&s.picture);
        }
    }

    pub fn is_shown(&self) -> bool {
        self.path.borrow().is_some()
    }

    // ─── Größe ───

    pub fn percent(&self) -> u32 {
        (self.scale.get() / FULL * 100.0).round() as u32
    }

    pub fn fit(&self) -> Fit {
        self.fit.get()
    }

    pub fn set_fit(self: &Rc<Self>, fit: Fit) {
        self.fit.set(fit);
        self.layout();
        self.notify();
    }

    pub fn zoom_by(self: &Rc<Self>, by: i32) {
        self.set_scale(self.scale.get() / FULL * ZOOM_STEP.powi(by));
    }

    /// 1.0: Originalgröße
    pub fn set_scale(self: &Rc<Self>, zoom: f64) {
        self.fit.set(Fit::Free);
        self.scale.set(zoom.clamp(ZOOM_RANGE.0, ZOOM_RANGE.1) * FULL);
        self.layout();
        self.notify();
    }

    fn layout(self: &Rc<Self>) {
        if !self.is_shown() {
            return;
        }
        let place = self.keep.get().unwrap_or_else(|| self.place());
        let (width, height) = (self.root.width() as f64, self.root.height() as f64);
        let slots = self.slots.borrow();
        // Vor dem ersten Anordnen ist der Platz noch unbekannt
        if width > 0.0 && self.fit.get() != Fit::Free {
            let wide = slots.iter().map(|s| s.size.0).fold(1.0, f64::max);
            let by_width = (width - 2.0 * SIDE).max(width * 0.5) / wide;
            let scale = match self.fit.get() {
                Fit::Page => {
                    let (w, h) = slots[place.0].size;
                    ((width - 2.0 * SIDE).max(width * 0.5) / w).min((height - 2.0 * GAP).max(50.0) / h)
                }
                _ => by_width.min(WIDTH_MAX * FULL),
            };
            self.scale.set(scale);
        }
        let mut moved = false;
        for s in slots.iter() {
            let (w, h) = self.pixels(s);
            if (s.picture.width_request(), s.picture.height_request()) != (w, h) {
                s.picture.set_size_request(w, h);
                moved = true;
            }
        }
        drop(slots);
        if moved {
            self.keep.set(Some(place));
            self.restore();
        }
        self.pump();
        self.notify();
    }

    fn pixels(&self, s: &Slot) -> (i32, i32) {
        let k = self.scale.get();
        (((s.size.0 * k).round() as i32).max(1), ((s.size.1 * k).round() as i32).max(1))
    }

    /// Oberkante jeder Seite und die Gesamthöhe, selbst gerechnet (GTK ordnet erst später an).
    fn tops(&self) -> (Vec<f64>, f64) {
        let mut y = GAP;
        let tops = self
            .slots
            .borrow()
            .iter()
            .map(|s| {
                let top = y;
                y += self.pixels(s).1 as f64 + GAP;
                top
            })
            .collect();
        (tops, y)
    }

    /// Seite an der Oberkante des Fensters und wie weit sie schon vorbei ist.
    fn place(&self) -> (usize, f64) {
        let y = self.root.vadjustment().value();
        let (tops, _) = self.tops();
        let i = tops.partition_point(|t| *t <= y + GAP).saturating_sub(1);
        let height = self.slots.borrow().get(i).map_or(1.0, |s| self.pixels(s).1 as f64);
        (i, tops.get(i).map_or(0.0, |t| (y - t) / height))
    }

    fn restore(&self) {
        let Some((page, part)) = self.keep.get() else { return };
        let (tops, total) = self.tops();
        let v = self.root.vadjustment();
        // Noch nicht neu angeordnet
        if (v.upper() - total.max(v.page_size())).abs() > 2.0 {
            return;
        }
        self.keep.set(None);
        let height = self.slots.borrow().get(page).map_or(0.0, |s| self.pixels(s).1 as f64);
        // Stand die Seite oben an, bleibt auch der Abstand darüber
        let y = if part <= 0.0 { tops.get(page).map_or(0.0, |t| t - GAP) } else { tops.get(page).map_or(0.0, |t| t + part * height) };
        v.set_value(y);
    }

    // ─── Blättern ───

    /// Seite, die gerade zu lesen ist (ab 0): die im oberen Drittel, am Ende die letzte.
    fn current(&self) -> usize {
        let v = self.root.vadjustment();
        let (tops, _) = self.tops();
        if v.value() > 0.0 && v.value() + v.page_size() >= v.upper() - 1.0 {
            return tops.len().saturating_sub(1);
        }
        let y = v.value() + v.page_size() / 3.0;
        tops.partition_point(|t| *t <= y).saturating_sub(1)
    }

    /// „Seite 3 von 12“
    pub fn position(&self) -> String {
        tr!("quick-page-of", n = self.current() + 1, total = self.total.get())
    }

    /// Fehlen Seiten am Ende?
    pub fn cut(&self) -> Option<usize> {
        let shown = self.slots.borrow().len();
        (shown < self.total.get()).then_some(shown)
    }

    fn go_to(&self, page: usize) {
        let (tops, _) = self.tops();
        if let Some(t) = tops.get(page) {
            self.root.vadjustment().set_value(t - GAP);
        }
    }

    /// Blättern per Taste; `false`: keine Taste dafür.
    pub fn scroll_key(&self, key: gdk::Key) -> bool {
        use gdk::Key as K;
        let a = self.root.vadjustment();
        let page = a.page_size();
        // Passt die Seite ganz ins Fenster, blättern Bild auf/ab seitenweise
        let whole = self.fit.get() == Fit::Page;
        let to = match key {
            K::Page_Up | K::KP_Page_Up if whole => {
                self.go_to(self.current().saturating_sub(1));
                return true;
            }
            K::Page_Down | K::KP_Page_Down if whole => {
                self.go_to((self.current() + 1).min(self.slots.borrow().len().saturating_sub(1)));
                return true;
            }
            K::Up | K::KP_Up => a.value() - 60.0,
            K::Down | K::KP_Down => a.value() + 60.0,
            K::Page_Up | K::KP_Page_Up => a.value() - page * 0.9,
            K::Page_Down | K::KP_Page_Down => a.value() + page * 0.9,
            K::Home | K::KP_Home => a.lower(),
            K::End | K::KP_End => a.upper(),
            _ => return false,
        };
        a.set_value(to.clamp(a.lower(), (a.upper() - page).max(a.lower())));
        true
    }

    // ─── Zeichnen ───

    /// Nächste Seite zeichnen, die gebraucht wird: sichtbare zuerst, dann die Nachbarn.
    fn pump(self: &Rc<Self>) {
        let Some(path) = self.path.borrow().clone() else { return };
        if self.root.width() == 0 {
            return;
        }
        let v = self.root.vadjustment();
        let (from, to) = (v.value(), v.value() + v.page_size().max(1.0));
        let (tops, _) = self.tops();
        let slots = self.slots.borrow();
        let first = tops.partition_point(|t| *t <= from).saturating_sub(1);
        let last = tops.partition_point(|t| *t < to).saturating_sub(1).max(first);
        for (i, s) in slots.iter().enumerate() {
            if (i + KEEP < first || i > last + KEEP) && s.drawn.get() != (0, 0) {
                s.picture.set_paintable(None::<&gdk::Paintable>);
                s.drawn.set((0, 0));
            }
        }
        if self.busy.get() {
            return;
        }
        let device = self.root.native().and_then(|n| n.surface()).map_or(1.0, |s| s.scale());
        let target = |s: &Slot| {
            let (w, h) = self.pixels(s);
            let (w, h) = (w as f64 * device, h as f64 * device);
            let k = (MAX_SIDE / w.max(h)).min(1.0);
            (((w * k).round() as i32).max(1), ((h * k).round() as i32).max(1))
        };
        let next = (first..=last).chain([last + 1, first.wrapping_sub(1)]);
        let wanted = next.into_iter().find_map(|i| slots.get(i).map(|s| (i, target(s))).filter(|(_, t)| slots[i].drawn.get() != *t));
        let Some((i, size)) = wanted else { return };
        self.busy.set(true);
        let (cancel, w) = (self.cancel.borrow().clone(), Rc::downgrade(self));
        glib::spawn_future_local(async move {
            let c = cancel.clone();
            let drawn = gio::spawn_blocking(move || pdf::page(&path, i + 1, size, &c)).await.ok().flatten();
            let Some(s) = w.upgrade() else { return };
            s.busy.set(false);
            // Inzwischen eine andere Datei: nur weitermachen
            if !cancel.load(Ordering::Relaxed)
                && let Some(slot) = s.slots.borrow().get(i)
            {
                slot.drawn.set(size);
                if let Some(p) = drawn {
                    let bytes = glib::Bytes::from_owned(p.rgb);
                    let t = gdk::MemoryTexture::new(p.width, p.height, gdk::MemoryFormat::R8g8b8, &bytes, p.width as usize * 3);
                    slot.picture.set_paintable(Some(&t));
                }
            }
            s.pump();
        });
    }
}
