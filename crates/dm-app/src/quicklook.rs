//! Schnellansicht (Schritt 5.2, Entwurf „Schnellansicht“): Leertaste in der Liste legt die markierte Datei groß
//! über das abgedunkelte Fenster. Bilder mit Zoom und Drehen (nur in der Ansicht, die Datei bleibt unverändert),
//! Text, Code, Markdown und Office als Blatt ([`TextPage`]), PDF zum Blättern ([`PdfPage`]), Archive als Inhaltsliste
//! ([`ArchivePage`]), alles andere mit Symbol bzw. Vorschaubild und Eigenschaften, Video und Musik dort mit
//! Abspielknopf.
//!
//! Das Widget kennt die Liste nicht: Blättern, Öffnen und Schließen meldet es als [`Event`] ans Fenster, das
//! danach mit [`QuickLook::show`] die nächste Datei zeigt. Lesen läuft im Hintergrund und wird beim Weiterblättern
//! abgebrochen. Zuerst kommt das Bild in Fenstergröße, in voller Auflösung erst, wenn der Zoom sie braucht.

use std::cell::{Cell, RefCell};
use std::rc::{Rc, Weak};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use adw::prelude::*;
use dm_core::extract::{self, Source};
use dm_core::{Category, Entry, contents, pdf};
use dm_i18n::tr;
use gtk::{gdk, gio, glib};

use crate::archivepage::ArchivePage;
use crate::icons::{self, draw};
use crate::pdfpage::{Fit, PdfPage};
use crate::preview::{self, Facts};
use crate::textpage::{self, TextPage};
use crate::thumbs::{self, IMAGE_MAX_BYTES};
use crate::{format, launch};

/// Rand um das eingepasste Bild: seitlich Platz für die Pfeile, oben und unten wie im Entwurf
const PAD: (f64, f64) = (80.0, 23.0);
/// Größe des Symbols bzw. höchste Größe des Vorschaubilds neben den Eigenschaften
const ICON: i32 = 220;
const THUMB: (i32, i32) = (420, 480);
/// Erst nach dieser Zeit „lädt“ zeigen, sonst flackert es beim Blättern
const SPINNER_DELAY: Duration = Duration::from_millis(250);
/// Wartezeit vor dem Lesen beim schnellen Blättern
const READ_DELAY: Duration = Duration::from_millis(30);
/// Mehr Bildpunkte je Seite werden nicht geladen (sehr große Scans und Panoramen; braucht sonst mehrere GB)
const MAX_SIDE: i32 = 12_000;
const ZOOM_STEP: f64 = 1.25;
const ZOOM_MAX: f64 = 8.0;

/// Was das Fenster tun soll.
pub enum Event {
    /// Vorige (−1) oder nächste (+1) Datei
    Step(i32),
    Open,
    Close,
}

/// Was gezeigt wird.
pub struct Subject {
    pub file: gio::File,
    pub entry: Entry,
    /// „11 von 14“ und „ in „Verein““
    pub position: (String, String),
}

type Handler = Rc<dyn Fn(Event)>;

pub struct QuickLook {
    /// Liegt über dem Fensterinhalt, unsichtbar, solange zu
    pub root: gtk::Overlay,
    scrim: gtk::Box,
    card: gtk::Box,
    /// Tastenhinweise im Fuß
    hints: gtk::Box,
    head_icon: gtk::Image,
    title: gtk::Label,
    sub: gtk::Label,
    open: gtk::Button,
    open_with: gtk::MenuButton,
    stage: gtk::Stack,
    canvas: Canvas,
    text: Rc<TextPage>,
    pdf: Rc<PdfPage>,
    archive: Rc<ArchivePage>,
    spinner: gtk::Spinner,
    art: gtk::Image,
    art_picture: gtk::Picture,
    big_title: gtk::Label,
    big_sub: gtk::Label,
    grid: gtk::Grid,
    position: gtk::Label,
    place: gtk::Label,
    tools: gtk::Box,
    percent: gtk::Label,
    fit: gtk::Button,
    full_size: gtk::Button,
    text_tools: gtk::Box,
    text_percent: gtk::Button,
    wrap: gtk::Button,
    /// „Formatiert“ und „Quelltext“, nur bei Markdown
    modes: gtk::Box,
    formatted: gtk::Button,
    source: gtk::Button,
    pdf_tools: gtk::Box,
    pdf_percent: gtk::Button,
    pdf_width: gtk::Button,
    pdf_whole: gtk::Button,
    pdf_position: gtk::Label,
    archive_tools: gtk::Box,
    /// Video oder Musik: erst ab dem Druck auf „Abspielen“ geladen, nicht schon beim Blättern
    media: RefCell<Option<gtk::MediaFile>>,
    play: gtk::Button,
    video: gtk::Picture,
    controls: gtk::MediaControls,
    toasts: adw::ToastOverlay,
    facts: RefCell<Facts>,
    current: RefCell<Option<(gio::File, Entry)>>,
    generation: Cell<u64>,
    cancel: RefCell<Option<gio::Cancellable>>,
    /// Volle Auflösung schon bestellt
    full_requested: Cell<bool>,
    /// Vollbild haben wir selbst eingeschaltet (beim Schließen zurück)
    fullscreen: Cell<bool>,
    alone: Cell<bool>,
    handler: RefCell<Option<Handler>>,
}

impl QuickLook {
    pub fn new() -> Rc<Self> {
        let canvas = Canvas::default();

        // ─── Kopf ───
        let head_icon = gtk::Image::builder().pixel_size(24).build();
        let title = gtk::Label::builder().xalign(0.0).ellipsize(gtk::pango::EllipsizeMode::Middle).build();
        title.add_css_class("dm-quick-title");
        let sub = gtk::Label::builder().xalign(0.0).ellipsize(gtk::pango::EllipsizeMode::End).build();
        sub.add_css_class("dm-quick-sub");
        sub.add_css_class("dm-pv-dim");
        let names = gtk::Box::new(gtk::Orientation::Vertical, 1);
        names.set_hexpand(true);
        names.set_valign(gtk::Align::Center);
        names.append(&title);
        names.append(&sub);
        let open = gtk::Button::with_label(&tr!("action-open"));
        open.add_css_class("suggested-action");
        open.add_css_class("dm-quick-btn");
        let open_with = gtk::MenuButton::builder().label(tr!("action-open-with")).always_show_arrow(true).build();
        open_with.add_css_class("dm-quick-btn");
        let full = tool(draw::FULLSCREEN, 16, 2.0, &tr!("quick-full"));
        full.add_css_class("flat");
        full.add_css_class("dm-quick-tool");
        let close = tool(draw::CLOSE, 11, 3.0, &tr!("quick-close"));
        close.add_css_class("dm-quick-close");
        let head = gtk::Box::new(gtk::Orientation::Horizontal, 12);
        head.add_css_class("dm-quick-head");
        head.append(&head_icon);
        head.append(&names);
        for w in [open.upcast_ref::<gtk::Widget>(), open_with.upcast_ref(), full.upcast_ref(), close.upcast_ref()] {
            w.set_valign(gtk::Align::Center);
            head.append(w);
        }

        // ─── Bühne: Bild oder Symbol mit Eigenschaften, darüber die Pfeile ───
        let art = gtk::Image::builder().pixel_size(ICON).build();
        let art_picture = gtk::Picture::builder().content_fit(gtk::ContentFit::Fill).can_shrink(true).visible(false).build();
        art_picture.set_valign(gtk::Align::Center);
        let big_title = gtk::Label::builder()
            .xalign(0.0)
            .wrap(true)
            .wrap_mode(gtk::pango::WrapMode::WordChar)
            .lines(3)
            .ellipsize(gtk::pango::EllipsizeMode::End)
            .build();
        big_title.add_css_class("dm-quick-big");
        let big_sub = gtk::Label::builder().xalign(0.0).wrap(true).margin_top(4).margin_bottom(22).build();
        big_sub.add_css_class("dm-quick-facts");
        big_sub.add_css_class("dm-pv-dim");
        let grid = gtk::Grid::builder().row_spacing(10).column_spacing(12).build();
        grid.add_css_class("dm-quick-facts");
        let texts = gtk::Box::new(gtk::Orientation::Vertical, 0);
        texts.set_valign(gtk::Align::Center);
        texts.set_width_request(400);
        texts.append(&big_title);
        texts.append(&big_sub);
        texts.append(&grid);
        let about = gtk::Box::new(gtk::Orientation::Horizontal, 56);
        about.set_halign(gtk::Align::Center);
        // Abspielknopf über Symbol bzw. Standbild
        let art_box = gtk::Box::new(gtk::Orientation::Horizontal, 0);
        art_box.append(&art);
        art_box.append(&art_picture);
        let play = tool(draw::PLAY, 30, 2.0, &tr!("quick-play"));
        play.add_css_class("dm-quick-play");
        play.set_halign(gtk::Align::Center);
        play.set_valign(gtk::Align::Center);
        play.set_visible(false);
        let art_area = gtk::Overlay::builder().child(&art_box).valign(gtk::Align::Center).build();
        art_area.add_overlay(&play);
        about.append(&art_area);
        about.append(&texts);
        // Schmales Fenster: lieber scrollen, als das Fenster breiter zu erzwingen
        let about = gtk::ScrolledWindow::builder().child(&about).margin_start(PAD.0 as i32).margin_end(PAD.0 as i32).build();

        let stage = gtk::Stack::new();
        stage.add_named(&canvas, Some("picture"));
        stage.add_named(&about, Some("about"));
        let text = TextPage::new();
        let archive = ArchivePage::new();
        for (sheet, name) in [(&text.root, "text"), (&archive.root, "archive")] {
            sheet.set_margin_start(PAD.0 as i32);
            sheet.set_margin_end(PAD.0 as i32);
            sheet.set_margin_top(PAD.1 as i32);
            sheet.set_margin_bottom(PAD.1 as i32);
            stage.add_named(sheet, Some(name));
        }
        let pdf = PdfPage::new();
        stage.add_named(&pdf.root, Some("pdf"));
        let video = gtk::Picture::builder().content_fit(gtk::ContentFit::Contain).can_shrink(true).build();
        video.set_margin_start(PAD.0 as i32);
        video.set_margin_end(PAD.0 as i32);
        video.set_margin_top(PAD.1 as i32);
        video.set_margin_bottom(PAD.1 as i32);
        stage.add_named(&video, Some("video"));
        let controls = gtk::MediaControls::builder().visible(false).build();
        controls.add_css_class("dm-quick-media");
        let spinner = gtk::Spinner::builder().halign(gtk::Align::Center).valign(gtk::Align::Center).build();
        spinner.set_size_request(32, 32);
        let area = gtk::Overlay::new();
        area.add_css_class("dm-quick-stage");
        area.set_child(Some(&stage));
        area.add_overlay(&spinner);
        spinner.set_can_target(false);
        let before = tool(draw::BACK, 18, 2.0, &tr!("quick-before"));
        before.set_halign(gtk::Align::Start);
        let after = tool(draw::FORWARD, 18, 2.0, &tr!("quick-after"));
        after.set_halign(gtk::Align::End);
        for b in [&before, &after] {
            b.add_css_class("dm-quick-nav");
            b.set_valign(gtk::Align::Center);
            area.add_overlay(b);
        }
        let toasts = adw::ToastOverlay::new();
        toasts.set_vexpand(true);
        toasts.set_child(Some(&area));
        let hidden_tools = || {
            let b = gtk::Box::new(gtk::Orientation::Horizontal, 4);
            b.set_valign(gtk::Align::Center);
            b.set_visible(false);
            b
        };

        // ─── Fuß ───
        let position = gtk::Label::new(None);
        position.add_css_class("dm-quick-pos");
        let place = gtk::Label::builder().ellipsize(gtk::pango::EllipsizeMode::End).build();
        place.add_css_class("dm-pv-dim");
        let left = gtk::Box::new(gtk::Orientation::Horizontal, 4);
        left.append(&position);
        left.append(&place);
        let hundred = tr!("percent", n = 100);
        let out = tool(draw::MINUS, 16, 2.0, &tr!("quick-zoom-out"));
        let into = tool(draw::PLUS, 16, 2.0, &tr!("quick-zoom-in"));
        let percent = gtk::Label::builder().width_chars(6).build();
        percent.add_css_class("dm-quick-percent");
        percent.add_css_class("numeric");
        let fit = text_button(&tr!("quick-fit"), &tr!("quick-fit-tip"));
        let full_size = text_button(&hundred, &tr!("quick-full-size"));
        let turn_left = tool(draw::TURN_LEFT, 16, 2.0, &tr!("quick-turn-left"));
        let turn_right = tool(draw::TURN_RIGHT, 16, 2.0, &tr!("quick-turn-right"));
        let tools = gtk::Box::new(gtk::Orientation::Horizontal, 4);
        tools.set_valign(gtk::Align::Center);
        let line = gtk::Separator::new(gtk::Orientation::Vertical);
        for w in [
            out.upcast_ref::<gtk::Widget>(),
            percent.upcast_ref(),
            into.upcast_ref(),
            fit.upcast_ref(),
            full_size.upcast_ref(),
            line.upcast_ref(),
            turn_left.upcast_ref(),
            turn_right.upcast_ref(),
        ] {
            w.add_css_class("flat");
            tools.append(w);
        }
        // Für Text: Schriftgröße, Umbruch und bei Markdown die Darstellung
        let smaller = tool(draw::MINUS, 16, 2.0, &tr!("quick-smaller"));
        let larger = tool(draw::PLUS, 16, 2.0, &tr!("quick-larger"));
        let text_percent = text_button(&hundred, &tr!("quick-normal"));
        let wrap = text_button(&tr!("quick-wrap"), &tr!("quick-wrap-tip"));
        let formatted = text_button(&tr!("quick-formatted"), &tr!("quick-formatted-tip"));
        let source = text_button(&tr!("quick-source"), &tr!("quick-source-tip"));
        let modes = gtk::Box::new(gtk::Orientation::Horizontal, 4);
        modes.append(&formatted);
        modes.append(&source);
        modes.append(&gtk::Separator::new(gtk::Orientation::Vertical));
        let text_tools = hidden_tools();
        text_tools.append(&modes);
        for b in [&smaller, &text_percent, &larger, &wrap] {
            text_tools.append(b);
        }
        for b in [&formatted, &source, &smaller, &text_percent, &larger, &wrap] {
            b.add_css_class("flat");
        }
        // Für PDF: Seite und Zoom
        let pdf_out = tool(draw::MINUS, 16, 2.0, &tr!("quick-zoom-out"));
        let pdf_into = tool(draw::PLUS, 16, 2.0, &tr!("quick-zoom-in"));
        let pdf_percent = text_button(&hundred, &tr!("quick-full-size"));
        let pdf_width = text_button(&tr!("quick-width"), &tr!("quick-width-tip"));
        let pdf_whole = text_button(&tr!("quick-whole"), &tr!("quick-whole-tip"));
        let pdf_position = gtk::Label::new(None);
        pdf_position.add_css_class("numeric");
        pdf_position.set_margin_end(6);
        let pdf_tools = hidden_tools();
        pdf_tools.append(&pdf_position);
        for b in [&pdf_out, &pdf_percent, &pdf_into, &pdf_width, &pdf_whole] {
            b.add_css_class("flat");
            pdf_tools.append(b);
        }
        // Für Archive
        let expand = text_button(&tr!("quick-expand"), &tr!("quick-expand-tip"));
        let collapse = text_button(&tr!("quick-collapse"), &tr!("quick-collapse-tip"));
        let archive_tools = hidden_tools();
        for b in [&expand, &collapse] {
            b.add_css_class("flat");
            archive_tools.append(b);
        }
        let both = gtk::Box::new(gtk::Orientation::Horizontal, 0);
        for t in [&tools, &text_tools, &pdf_tools, &archive_tools] {
            both.append(t);
        }
        let hints = gtk::Box::new(gtk::Orientation::Horizontal, 14);
        for (key, text) in [
            ("← →".to_string(), tr!("quick-hint-browse")),
            ("Enter".to_string(), tr!("quick-hint-open")),
            (tr!("key-space"), tr!("quick-hint-close")),
        ] {
            let b = gtk::Box::new(gtk::Orientation::Horizontal, 6);
            let k = gtk::Label::new(Some(&key));
            k.add_css_class("dm-kbd");
            k.set_valign(gtk::Align::Center);
            let t = gtk::Label::new(Some(&text));
            t.add_css_class("dm-pv-dim");
            b.append(&k);
            b.append(&t);
            hints.append(&b);
        }
        let foot = gtk::CenterBox::new();
        foot.add_css_class("dm-quick-foot");
        foot.set_start_widget(Some(&left));
        foot.set_center_widget(Some(&both));
        foot.set_end_widget(Some(&hints));

        // ─── Karte ───
        let card = gtk::Box::new(gtk::Orientation::Vertical, 0);
        card.add_css_class("dm-quick-card");
        card.set_overflow(gtk::Overflow::Hidden);
        // Am Kopf lässt sich das Fenster weiter verschieben
        card.append(&gtk::WindowHandle::builder().child(&head).build());
        card.append(&toasts);
        card.append(&controls);
        card.append(&foot);
        let scrim = gtk::Box::new(gtk::Orientation::Vertical, 0);
        scrim.add_css_class("dm-quick-scrim");
        let root = gtk::Overlay::new();
        root.set_child(Some(&scrim));
        root.add_overlay(&card);
        root.set_focusable(true);
        root.set_visible(false);
        root.update_property(&[gtk::accessible::Property::Label(&tr!("action-quick-look"))]);

        let this = Rc::new(Self {
            root,
            scrim: scrim.clone(),
            card,
            hints,
            head_icon,
            title,
            sub,
            open: open.clone(),
            open_with: open_with.clone(),
            stage,
            canvas: canvas.clone(),
            text: text.clone(),
            pdf: pdf.clone(),
            archive,
            spinner,
            art,
            art_picture,
            big_title,
            big_sub,
            grid,
            position,
            place,
            tools,
            percent,
            fit: fit.clone(),
            full_size: full_size.clone(),
            text_tools,
            text_percent: text_percent.clone(),
            wrap: wrap.clone(),
            modes,
            formatted: formatted.clone(),
            source: source.clone(),
            pdf_tools,
            pdf_percent: pdf_percent.clone(),
            pdf_width: pdf_width.clone(),
            pdf_whole: pdf_whole.clone(),
            pdf_position,
            archive_tools,
            media: RefCell::new(None),
            play: play.clone(),
            video,
            controls,
            toasts,
            facts: RefCell::default(),
            current: RefCell::new(None),
            generation: Cell::new(0),
            cancel: RefCell::new(None),
            full_requested: Cell::new(false),
            fullscreen: Cell::new(false),
            alone: Cell::new(false),
            handler: RefCell::new(None),
        });

        let click = |b: &gtk::Button, f: fn(&Rc<Self>)| {
            let w = Rc::downgrade(&this);
            b.connect_clicked(move |_| with(&w, f));
        };
        click(&open, |s| s.emit(Event::Open));
        click(&full, |s| s.toggle_fullscreen());
        click(&close, |s| s.emit(Event::Close));
        click(&before, |s| s.emit(Event::Step(-1)));
        click(&after, |s| s.emit(Event::Step(1)));
        click(&out, |s| s.canvas.zoom_by(1.0 / ZOOM_STEP, None));
        click(&into, |s| s.canvas.zoom_by(ZOOM_STEP, None));
        click(&fit, |s| s.canvas.set_fit());
        click(&full_size, |s| s.canvas.zoom_to(1.0, None));
        click(&turn_left, |s| s.canvas.turn(-1));
        click(&turn_right, |s| s.canvas.turn(1));
        click(&smaller, |s| s.text.zoom_by(-1));
        click(&larger, |s| s.text.zoom_by(1));
        click(&text_percent, |s| s.text.zoom_reset());
        click(&wrap, |s| s.text.toggle_wrap());
        click(&formatted, |s| s.text.set_formatted(true));
        click(&source, |s| s.text.set_formatted(false));
        click(&pdf_out, |s| s.pdf.zoom_by(-1));
        click(&pdf_into, |s| s.pdf.zoom_by(1));
        click(&pdf_percent, |s| s.pdf.set_scale(1.0));
        click(&pdf_width, |s| s.pdf.set_fit(Fit::Width));
        click(&pdf_whole, |s| s.pdf.set_fit(Fit::Page));
        click(&expand, |s| s.archive.expand(true));
        click(&collapse, |s| s.archive.expand(false));
        click(&play, |s| s.play_pause());
        let w = Rc::downgrade(&this);
        text.connect_changed(move || with(&w, |s| s.text_changed()));
        let w = Rc::downgrade(&this);
        pdf.connect_changed(move || with(&w, |s| s.pdf_changed()));

        let w = Rc::downgrade(&this);
        open_with.set_create_popup_func(move |mb| {
            with(&w, |s| {
                let target = s.current.borrow().clone().map(|(f, e)| (f, e.content_type));
                let toasts = s.toasts.clone();
                let notify: Rc<dyn Fn(&str)> = Rc::new(move |t: &str| crate::access::toast(&toasts, adw::Toast::new(t)));
                mb.set_popover(Some(&preview::apps_popover(target, &s.root, &notify)));
            });
        });
        // Klick neben die Karte schließt
        let outside = gtk::GestureClick::new();
        let w = Rc::downgrade(&this);
        outside.connect_released(move |_, _, _, _| with(&w, |s| s.emit(Event::Close)));
        scrim.add_controller(outside);

        let keys = gtk::EventControllerKey::new();
        keys.set_propagation_phase(gtk::PropagationPhase::Capture);
        let w = Rc::downgrade(&this);
        keys.connect_key_pressed(move |_, key, _, mods| match w.upgrade() {
            Some(s) if s.key(key, mods) => glib::Propagation::Stop,
            _ => glib::Propagation::Proceed,
        });
        this.root.add_controller(keys);

        let w = Rc::downgrade(&this);
        canvas.connect_view_changed(move || with(&w, |s| s.view_changed()));
        let w = Rc::downgrade(&this);
        adw::StyleManager::default().connect_dark_notify(move |_| with(&w, |s| s.set_colors()));
        this.set_colors();
        this
    }

    pub fn connect(&self, f: impl Fn(Event) + 'static) {
        self.handler.replace(Some(Rc::new(f)));
    }

    fn emit(&self, e: Event) {
        let h = self.handler.borrow().clone();
        if let Some(h) = h {
            h(e);
        }
    }

    /// Auswahldialog (10.1): Dateien nur ansehen bzw. mit „Öffnen“ auswählen, nicht in anderen Programmen öffnen.
    pub fn set_choosing(&self, files: bool) {
        self.open.set_visible(files);
        self.open_with.set_visible(false);
    }

    /// Eigenes Fenster ohne Dateiliste darunter (10.3): die Karte füllt es ganz.
    pub fn set_alone(&self) {
        self.alone.set(true);
        self.card.add_css_class("alone");
    }

    /// Hinweis am unteren Rand
    pub fn say(&self, text: &str) {
        crate::access::toast(&self.toasts, adw::Toast::new(text));
    }

    pub fn is_open(&self) -> bool {
        self.root.is_visible()
    }

    /// Datei zeigen (öffnet die Ansicht, wenn sie zu ist). Dieselbe Datei im selben Stand: nur die Position.
    pub fn show(self: &Rc<Self>, subject: Subject) {
        let Subject { file, entry, position } = subject;
        self.position.set_text(&position.0);
        self.place.set_text(&position.1);
        let opening = !self.is_open();
        if opening {
            // In einem kleinen Fenster nicht auch noch 40 px Rand ringsum
            let small = self.root.root().is_some_and(|w| w.width() < 900 || w.height() < 620);
            set_class(&self.card, "tight", small);
            // Die Tastenhinweise stehen neben den Knöpfen für Seiten und Größe und wachsen mit der Schrift
            let room = self.root.root().is_none_or(|w| w.width() >= crate::access::scaled(960));
            // Dort steht die Größe beim Öffnen noch nicht fest
            let room = room || self.alone.get() && crate::access::scaled(960) <= crate::quickwindow::WIDTH;
            self.hints.set_visible((!small || self.alone.get()) && room);
            self.root.set_visible(true);
            self.root.grab_focus();
        }
        let same = self
            .current
            .borrow()
            .as_ref()
            .is_some_and(|(f, e)| f.equal(&file) && e.mtime == entry.mtime && e.size == entry.size);
        if same && !opening {
            return;
        }
        self.stop();
        let generation = self.generation.get();
        let cancel = gio::Cancellable::new();
        self.cancel.replace(Some(cancel.clone()));
        self.current.replace(Some((file.clone(), entry.clone())));
        self.full_requested.set(false);

        self.title.set_text(&entry.display);
        self.big_title.set_text(&entry.display);
        self.open.set_label(&tr!("action-open"));
        self.set_sub(&if entry.is_dir() {
            format::kind(&entry)
        } else {
            format!("{} · {}", format::kind(&entry), glib::format_size(entry.size))
        });
        self.set_colors();
        self.art.set_visible(true);
        self.art_picture.set_visible(false);
        self.art_picture.set_paintable(None::<&gdk::Paintable>);
        self.facts.replace(Facts::of(&file, &entry));
        self.render_facts();

        let pass = (file.clone(), entry.clone(), generation, cancel.clone());
        match Content::of(&entry) {
            Content::Picture => {
                // Das vorige Bild bleibt stehen, bis das neue da ist (sonst blitzt beim Blättern die leere Fläche)
                if self.stage.visible_child_name().as_deref() != Some("picture") {
                    self.canvas.clear();
                }
                self.page("picture", None);
                self.load_picture(pass.0, pass.1, pass.2, pass.3);
            }
            Content::Text => self.load_text(pass, None),
            Content::Office(source) => self.load_text(pass, Some(source)),
            Content::Pdf => self.load_pdf(pass),
            Content::Archive => self.load_archive(pass),
            Content::About => self.about(&file, &entry, generation),
        }
        self.load_facts(file, entry, generation, cancel);
    }

    pub fn close(&self) {
        self.stop();
        self.current.replace(None);
        self.canvas.clear();
        self.page("picture", None);
        self.art_picture.set_paintable(None::<&gdk::Paintable>);
        if self.fullscreen.replace(false)
            && let Some(w) = self.window()
        {
            w.unfullscreen();
        }
        self.card.remove_css_class("full");
        self.root.set_visible(false);
    }

    fn stop(&self) {
        self.generation.set(self.generation.get() + 1);
        if let Some(c) = self.cancel.take() {
            c.cancel();
        }
        thumbs::cancel(&self.stage);
        self.spinner.stop();
        self.stop_media();
        // Fokus nicht in einem Text lassen, der gleich verschwindet
        if self.on_stage() {
            self.root.grab_focus();
        }
    }

    fn is_current(&self, generation: u64) -> bool {
        self.generation.get() == generation
    }

    fn window(&self) -> Option<gtk::Window> {
        self.root.root().and_downcast()
    }

    fn set_sub(&self, text: &str) {
        self.sub.set_text(text);
        self.big_sub.set_text(text);
    }

    /// Symbole in den Farben des Farbschemas.
    fn set_colors(&self) {
        let dark = adw::StyleManager::default().is_dark();
        set_class(&self.scrim, "dark", dark);
        set_class(&self.card, "dark", dark);
        self.text.set_colors();
        if let Some((_, e)) = self.current.borrow().as_ref() {
            let c = Category::of(e);
            self.head_icon.set_paintable(icons::file_sized(c, dark, 48).as_ref());
            self.art.set_paintable(icons::file_sized(c, dark, 2 * ICON as u32).as_ref());
        }
    }

    /// Seite der Bühne wechseln; was die übrigen halten, wird frei. `tools`: Knöpfe im Fuß.
    fn page(&self, name: &str, tools: Option<&gtk::Box>) {
        if name != "picture" {
            self.canvas.clear();
        }
        if name != "text" {
            self.text.clear();
        }
        if name != "pdf" {
            self.pdf.clear();
        }
        if name != "archive" {
            self.archive.clear();
        }
        for t in [&self.tools, &self.text_tools, &self.pdf_tools, &self.archive_tools] {
            t.set_visible(tools == Some(t));
        }
        self.stage.set_visible_child_name(name);
    }

    /// Symbol bzw. Vorschaubild und Eigenschaften.
    fn about(self: &Rc<Self>, file: &gio::File, entry: &Entry, generation: u64) {
        self.page("about", None);
        self.play.set_visible(matches!(Category::of(entry), Category::Video | Category::Audio) && entry.size > 0);
        if !entry.is_dir() {
            self.load_thumb(file, entry, generation);
        }
    }

    fn render_facts(&self) {
        while let Some(c) = self.grid.first_child() {
            self.grid.remove(&c);
        }
        let facts = self.facts.borrow();
        // Typ steht schon unter dem Namen; „Erstellt“ zeigt der Entwurf hier nicht
        for (i, (k, v)) in facts.rows(false).into_iter().enumerate() {
            let key = gtk::Label::builder().label(k).xalign(0.0).yalign(0.0).width_request(crate::access::scaled(110)).build();
            key.add_css_class("dm-pv-dim");
            let value = gtk::Label::builder().label(v).xalign(0.0).wrap(true).wrap_mode(gtk::pango::WrapMode::WordChar).hexpand(true).build();
            self.grid.attach(&key, 0, i as i32, 1, 1);
            self.grid.attach(&value, 1, i as i32, 1, 1);
        }
    }

    /// Rechte, Inhalt eines Ordners, Programm oder nicht: kommt nach.
    fn load_facts(self: &Rc<Self>, file: gio::File, entry: Entry, generation: u64, cancel: gio::Cancellable) {
        let (w, f) = (Rc::downgrade(self), file.clone());
        glib::spawn_future_local(async move {
            if let Some(info) = preview::query_info(&f, &cancel).await
                && let Some(s) = w.upgrade().filter(|s| s.is_current(generation))
            {
                s.facts.borrow_mut().add_info(&info);
                s.render_facts();
            }
        });
        let w = Rc::downgrade(self);
        glib::spawn_future_local(async move {
            if entry.is_dir() {
                let Some(c) = preview::count_children(&file).await else { return };
                let Some(s) = w.upgrade().filter(|s| s.is_current(generation)) else { return };
                s.set_sub(&tr!("preview-folder", items = preview::elements(c.files + c.dirs)));
                s.facts.borrow_mut().content = contents(c);
                s.render_facts();
            } else if launch::detect(&file).await == Some(launch::Program::Binary)
                && let Some(s) = w.upgrade().filter(|s| s.is_current(generation))
            {
                s.open.set_label(&tr!("action-run"));
                s.set_sub(&tr!("preview-program", size = glib::format_size(entry.size).as_str()));
            }
        });
    }

    /// Bild in Fenstergröße lesen; ist es so nicht lesbar (z. B. Kamera-Rohdaten), Vorschaubild und Eigenschaften.
    fn load_picture(self: &Rc<Self>, file: gio::File, entry: Entry, generation: u64, cancel: gio::Cancellable) {
        let w = Rc::downgrade(self);
        glib::timeout_add_local_once(SPINNER_DELAY, move || {
            with(&w, |s| {
                if s.is_current(generation) && !s.canvas.shows(generation) && s.stage.visible_child_name().as_deref() == Some("picture") {
                    s.canvas.clear();
                    s.spinner.start();
                }
            });
        });
        let w = Rc::downgrade(self);
        glib::timeout_add_local_once(READ_DELAY, move || {
            glib::spawn_future_local(async move {
                let Some(space) = w.upgrade().filter(|s| s.is_current(generation)).map(|s| s.device_size()) else { return };
                let start = Instant::now();
                let uri = file.uri().to_string();
                let read = gio::spawn_blocking(move || preview::decode(&uri, space, &cancel)).await;
                let Some(s) = w.upgrade().filter(|s| s.is_current(generation)) else { return };
                s.spinner.stop();
                match read {
                    Ok(Ok(d)) => {
                        let (ow, oh) = d.original;
                        if std::env::var_os("DM_ZEIT").is_some() {
                            eprintln!("Schnellansicht {}: {ow} × {oh}, {} ms", entry.display, start.elapsed().as_millis());
                        }
                        s.sub.set_text(&format!(
                    "{} · {} · {}",
                    format::kind(&entry),
                    glib::format_size(entry.size),
                    tr!("preview-pixels", width = ow.to_string(), height = oh.to_string())
                ));
                        s.page("picture", Some(&s.tools));
                        s.canvas.set_picture(d.pixels.texture(), (ow, oh), generation);
                    }
                    _ => s.about(&file, &entry, generation),
                }
            });
        });
    }

    /// Liegt der Fokus im gezeigten Inhalt (Text angeklickt)? Dann gelten die Tasten der Schnellansicht trotzdem.
    fn on_stage(&self) -> bool {
        let focus = self.window().and_then(|w| gtk::prelude::GtkWindowExt::focus(&w));
        let inside = |w: &gtk::Widget| focus.as_ref().is_some_and(|f| f == w || f.is_ancestor(w));
        [self.text.root.upcast_ref(), self.pdf.root.upcast_ref(), self.archive.root.upcast_ref()].into_iter().any(inside)
    }

    /// Im Hintergrund lesen und auf `page` zeigen. Eine schon sichtbare Seite derselben Art bleibt stehen, bis das
    /// Neue da ist; sonst ist die Bühne solange leer, nach einer Weile mit „lädt“.
    fn load<T: Send + 'static>(
        self: &Rc<Self>,
        page: &str,
        generation: u64,
        work: impl FnOnce() -> T + Send + 'static,
        done: impl FnOnce(&Rc<Self>, T) + 'static,
    ) {
        if self.stage.visible_child_name().as_deref() != Some(page) {
            self.canvas.clear();
            self.page("picture", None);
        }
        let loaded = Rc::new(Cell::new(false));
        let (w, l) = (Rc::downgrade(self), loaded.clone());
        glib::timeout_add_local_once(SPINNER_DELAY, move || {
            with(&w, |s| {
                if s.is_current(generation) && !l.get() {
                    s.canvas.clear();
                    s.page("picture", None);
                    s.spinner.start();
                }
            });
        });
        let w = Rc::downgrade(self);
        glib::timeout_add_local_once(READ_DELAY, move || {
            glib::spawn_future_local(async move {
                if !w.upgrade().is_some_and(|s| s.is_current(generation)) {
                    return;
                }
                let read = gio::spawn_blocking(work).await;
                let Some(s) = w.upgrade().filter(|s| s.is_current(generation)) else { return };
                loaded.set(true);
                s.spinner.stop();
                let Ok(read) = read else { return s.page("about", None) };
                done(&s, read);
            });
        });
    }

    /// Text, Code und Markdown, mit `office` der Text aus einem Office-Dokument.
    fn load_text(self: &Rc<Self>, (file, entry, generation, cancel): Pass, office: Option<Source>) {
        let start = Instant::now();
        let f = file.clone();
        let work = move || match office {
            Some(source) => textpage::read_office(&f.path()?, source),
            None => textpage::read(&f, &cancel),
        };
        self.load("text", generation, work, move |s, read| {
            let Some(read) = read else { return s.about(&file, &entry, generation) };
            let (lines, cut) = (read.start.lines, read.start.cut);
            let ms = start.elapsed().as_millis();
            s.text.show(&entry.name.to_string_lossy(), entry.size, read);
            s.page("text", Some(&s.text_tools));
            timing(&entry, &format!("{lines} Zeilen, gelesen {ms} ms, gesamt {} ms", start.elapsed().as_millis()));
            let count = match (lines, office) {
                (_, Some(_)) => tr!("quick-only-text"),
                (n, _) if cut => tr!("quick-lines-over", n = n),
                (n, _) => tr!("quick-lines", n = n),
            };
            s.add_sub(&entry, &count);
        });
    }

    fn load_pdf(self: &Rc<Self>, (file, entry, generation, cancel): Pass) {
        let start = Instant::now();
        let (path, flag) = (file.path(), flag(&cancel));
        let p = path.clone();
        let work = move || p.ok_or(pdf::Problem::Unreadable).and_then(|p| pdf::info(&p, &flag));
        self.load("pdf", generation, work, move |s, info| match (info, path) {
            (Ok(info), Some(path)) => {
                let pages = info.total;
                s.page("pdf", Some(&s.pdf_tools));
                s.pdf.show(path, info);
                timing(&entry, &format!("{pages} Seiten, {} ms", start.elapsed().as_millis()));
                let mut text = tr!("quick-pages", n = pages);
                if let Some(n) = s.pdf.cut() {
                    text = tr!("quick-pages-first", pages = text, n = n);
                }
                s.add_sub(&entry, &text);
            }
            (problem, _) => {
                s.about(&file, &entry, generation);
                match problem {
                    Err(pdf::Problem::Locked) => s.add_sub(&entry, &tr!("quick-locked")),
                    Err(pdf::Problem::Blocked) => s.blocked(&entry),
                    _ => {}
                }
            }
        });
    }

    fn load_archive(self: &Rc<Self>, (file, entry, generation, cancel): Pass) {
        let start = Instant::now();
        let (path, flag) = (file.path(), flag(&cancel));
        let work = move || path.ok_or(contents::Problem::Unreadable).and_then(|p| contents::list(&p, &flag));
        self.load("archive", generation, work, move |s, read| match read {
            Ok(c) => {
                let sum = s.archive.show(c);
                s.page("archive", s.archive.has_dirs().then_some(&s.archive_tools));
                timing(&entry, &format!("{} Dateien, {} Ordner, {} ms", sum.files, sum.dirs, start.elapsed().as_millis()));
                let mut text = contents(preview::Children { files: sum.files as u32, dirs: sum.dirs as u32, hidden: 0 });
                if sum.size > 0 {
                    text = tr!("quick-unpacked", items = text, size = glib::format_size(sum.size).as_str());
                }
                s.add_sub(&entry, &if sum.cut { tr!("quick-over", items = text) } else { text });
            }
            Err(problem) => {
                s.about(&file, &entry, generation);
                match problem {
                    contents::Problem::Locked => s.add_sub(&entry, &tr!("quick-locked")),
                    contents::Problem::Need7z => s.add_sub(&entry, &tr!("quick-need-7z")),
                    contents::Problem::Blocked => s.blocked(&entry),
                    contents::Problem::Unreadable => {}
                }
            }
        });
    }

    /// „PDF-Dokument · 1,2 MB · 12 Seiten“
    fn add_sub(&self, entry: &Entry, text: &str) {
        self.set_sub(&format!("{} · {} · {text}", format::kind(entry), glib::format_size(entry.size)));
    }

    fn blocked(&self, entry: &Entry) {
        let text = tr!("quick-blocked");
        self.add_sub(entry, &text);
        timing(entry, &text);
    }

    // ─── Video und Musik ───

    fn play_pause(self: &Rc<Self>) {
        if let Some(m) = self.media.borrow().as_ref() {
            m.set_playing(!m.is_playing());
            return;
        }
        let Some((file, _)) = self.current.borrow().clone().filter(|_| self.play.is_visible()) else { return };
        let media = gtk::MediaFile::for_file(&file);
        let (w, generation) = (Rc::downgrade(self), self.generation.get());
        media.connect_prepared_notify(move |m| {
            with(&w, |s| {
                if s.is_current(generation) && m.is_prepared() && m.has_video() {
                    s.video.set_paintable(Some(m));
                    s.page("video", None);
                }
            });
        });
        let w = Rc::downgrade(self);
        media.connect_error_notify(move |m| {
            let Some(e) = m.error() else { return };
            eprintln!("Abspielen: {e}");
            // Nicht aus der Meldung des Streams heraus abbauen
            let w = w.clone();
            glib::idle_add_local_once(move || {
                with(&w, |s| {
                    if s.is_current(generation) {
                        s.stop_media();
                        s.page("about", None);
                        s.play.set_visible(true);
                        crate::access::toast(&s.toasts, adw::Toast::new(&tr!("quick-play-failed")));
                    }
                });
            });
        });
        self.play.set_visible(false);
        self.controls.set_media_stream(Some(&media));
        self.controls.set_visible(true);
        media.play();
        self.media.replace(Some(media));
    }

    fn stop_media(&self) {
        self.play.set_visible(false);
        let Some(m) = self.media.take() else { return };
        m.pause();
        self.controls.set_media_stream(None::<&gtk::MediaStream>);
        self.controls.set_visible(false);
        self.video.set_paintable(None::<&gdk::Paintable>);
        m.clear();
    }

    /// Um so viele Sekunden springen.
    fn seek(&self, by: i64) {
        if let Some(m) = self.media.borrow().as_ref().filter(|m| m.is_seekable()) {
            m.seek((m.timestamp() + by * 1_000_000).clamp(0, m.duration().max(0)));
        }
    }

    /// Seite oder Zoom der PDF-Ansicht geändert: Anzeige im Fuß.
    fn pdf_changed(&self) {
        self.pdf_position.set_text(&self.pdf.position());
        self.pdf_percent.set_label(&tr!("percent", n = self.pdf.percent()));
        set_class(&self.pdf_width, "on", self.pdf.fit() == Fit::Width);
        set_class(&self.pdf_whole, "on", self.pdf.fit() == Fit::Page);
    }

    /// Schriftgröße, Umbruch oder Darstellung geändert: Knöpfe im Fuß.
    fn text_changed(&self) {
        let t = &self.text;
        self.text_percent.set_label(&tr!("percent", n = t.percent()));
        self.modes.set_visible(t.has_markdown());
        set_class(&self.formatted, "on", t.formatted());
        set_class(&self.source, "on", !t.formatted());
        set_class(&self.wrap, "on", t.wraps());
        // Formatierter Text bricht immer um
        self.wrap.set_visible(!t.formatted());
    }

    /// Bühne in Gerätepixeln (so groß wird das Bild zuerst gelesen).
    fn device_size(&self) -> (i32, i32) {
        let scale = self.canvas.device_scale();
        // Beim Öffnen ist die Bühne noch nicht angeordnet: dann nach dem Fenster
        let (w, h) = if self.canvas.width() > 0 {
            (self.canvas.width(), self.canvas.height())
        } else {
            self.window().map_or((1600, 1000), |w| (w.width(), w.height()))
        };
        (((w as f64 * scale) as i32).max(200), ((h as f64 * scale) as i32).max(200))
    }

    /// Zoom, Drehung oder Größe geändert: Anzeige im Fuß und, wenn nötig, die volle Auflösung holen.
    fn view_changed(self: &Rc<Self>) {
        let Some(v) = self.canvas.view() else { return };
        self.percent.set_text(&tr!("percent", n = (v.zoom * 100.0).round().max(1.0) as u32));
        set_class(&self.fit, "on", v.fitted);
        set_class(&self.full_size, "on", !v.fitted && (v.zoom - 1.0).abs() < 0.001);
        if v.needs_more && !self.full_requested.replace(true) {
            let (Some((file, _)), Some(cancel)) = (self.current.borrow().clone(), self.cancel.borrow().clone()) else { return };
            let (w, generation) = (Rc::downgrade(self), self.generation.get());
            let uri = file.uri().to_string();
            glib::spawn_future_local(async move {
                let read = gio::spawn_blocking(move || preview::decode(&uri, (MAX_SIDE, MAX_SIDE), &cancel)).await;
                if let (Some(s), Ok(Ok(d))) = (w.upgrade().filter(|s| s.is_current(generation)), read) {
                    s.canvas.refine(d.pixels.texture());
                }
            });
        }
    }

    /// Vorschaubild des Systems anstelle des Symbols, wenn es eins gibt (PDF, Video, Schrift …).
    fn load_thumb(self: &Rc<Self>, file: &gio::File, entry: &Entry, generation: u64) {
        let w = Rc::downgrade(self);
        let scale = self.canvas.device_scale();
        // Besteller ist die Bühne: erzeugt wird nur für Sichtbares, und das Bildfeld erscheint erst mit dem Bild
        thumbs::request(&self.stage, file, entry, THUMB, move |t| {
            with(&w, |s| {
                if !s.is_current(generation) {
                    return;
                }
                let (tw, th) = (t.width() as f64 / scale, t.height() as f64 / scale);
                let k = (THUMB.0 as f64 / tw).min(THUMB.1 as f64 / th).min(1.0);
                s.art_picture.set_size_request((tw * k) as i32, (th * k) as i32);
                s.art_picture.set_paintable(Some(t));
                s.art_picture.set_visible(true);
                s.art.set_visible(false);
            });
        });
    }

    fn toggle_fullscreen(&self) {
        let Some(w) = self.window() else { return };
        if self.fullscreen.get() {
            w.unfullscreen();
        } else if !w.is_fullscreen() {
            w.fullscreen();
        }
        let on = !self.fullscreen.get();
        self.fullscreen.set(on);
        set_class(&self.card, "full", on);
    }

    /// Taste verarbeiten; `false`: nicht für uns.
    pub fn key(self: &Rc<Self>, key: gdk::Key, mods: gdk::ModifierType) -> bool {
        use gdk::{Key as K, ModifierType as M};
        let focus = self.window().and_then(|w| gtk::prelude::GtkWindowExt::focus(&w));
        // Offenes Menü „Öffnen mit“: Tasten gehören ihm
        if focus.as_ref().is_some_and(|f| f.ancestor(gtk::Popover::static_type()).is_some()) {
            return false;
        }
        if mods.intersects(M::ALT_MASK | M::SUPER_MASK) {
            return false;
        }
        // Mit Tab auf einen Knopf gegangen: Enter und Leertaste lösen ihn aus
        let on_button = focus.is_some_and(|f| f != *self.root.upcast_ref::<gtk::Widget>()) && !self.on_stage();
        let picture = self.canvas.view().is_some();
        let text = self.text.has_text();
        if mods.contains(M::CONTROL_MASK) && text {
            match key {
                K::c | K::C if self.text.copy() => return true,
                K::a | K::A => {
                    self.text.select_all();
                    return true;
                }
                _ => {}
            }
        }
        let (pdf, archive) = (self.pdf.is_shown(), self.archive.is_shown());
        // Hier blättern die Pfeile nach oben und unten im Inhalt statt durch die Dateien
        if text && self.text.scroll_key(key) || pdf && self.pdf.scroll_key(key) || archive && self.archive.scroll_key(key) {
            return true;
        }
        if self.media.borrow().is_some() && mods.contains(M::SHIFT_MASK) && matches!(key, K::Left | K::Right) {
            self.seek(if key == K::Left { -10 } else { 10 });
            return true;
        }
        match key {
            K::Escape => self.emit(Event::Close),
            K::space | K::KP_Space if !on_button => self.emit(Event::Close),
            K::Return | K::KP_Enter | K::ISO_Enter if !on_button => self.emit(Event::Open),
            K::Left | K::Up | K::KP_Left | K::KP_Up | K::Page_Up => self.emit(Event::Step(-1)),
            K::Right | K::Down | K::KP_Right | K::KP_Down | K::Page_Down => self.emit(Event::Step(1)),
            K::F11 => self.toggle_fullscreen(),
            K::plus | K::KP_Add | K::equal if picture => self.canvas.zoom_by(ZOOM_STEP, None),
            K::minus | K::KP_Subtract if picture => self.canvas.zoom_by(1.0 / ZOOM_STEP, None),
            K::_0 | K::KP_0 if picture => self.canvas.set_fit(),
            K::_1 | K::KP_1 if picture => self.canvas.zoom_to(1.0, None),
            K::plus | K::KP_Add | K::equal if text => self.text.zoom_by(1),
            K::minus | K::KP_Subtract if text => self.text.zoom_by(-1),
            K::_0 | K::KP_0 if text => self.text.zoom_reset(),
            K::w if text && !self.text.formatted() => self.text.toggle_wrap(),
            K::m if text => self.text.set_formatted(!self.text.formatted()),
            K::plus | K::KP_Add | K::equal if pdf => self.pdf.zoom_by(1),
            K::minus | K::KP_Subtract if pdf => self.pdf.zoom_by(-1),
            K::_0 | K::KP_0 if pdf => self.pdf.set_fit(Fit::Width),
            K::_1 | K::KP_1 if pdf => self.pdf.set_scale(1.0),
            K::g if pdf => self.pdf.set_fit(Fit::Page),
            K::plus | K::KP_Add | K::equal if archive => self.archive.expand(true),
            K::minus | K::KP_Subtract if archive => self.archive.expand(false),
            K::p => self.play_pause(),
            K::r if picture && mods.is_empty() => self.canvas.turn(1),
            K::R if picture => self.canvas.turn(if mods.contains(M::SHIFT_MASK) { -1 } else { 1 }),
            _ => return false,
        }
        true
    }
}

/// Was die Lader brauchen: Datei, Eintrag, Generation und Abbruch
type Pass = (gio::File, Entry, u64, gio::Cancellable);

/// Wie eine Datei gezeigt wird, nach Name und Typ; ob es stimmt, zeigt sich beim Lesen.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Content {
    Picture,
    Text,
    Office(Source),
    Pdf,
    Archive,
    About,
}

impl Content {
    fn of(e: &Entry) -> Self {
        if e.is_dir() || e.size == 0 {
            return Self::About;
        }
        let name = e.name.to_string_lossy();
        let mime = e.content_type.as_str();
        if mime.starts_with("image/") {
            return if e.size <= IMAGE_MAX_BYTES { Self::Picture } else { Self::About };
        }
        if mime == "application/pdf" {
            return Self::Pdf;
        }
        match Source::of_name(&name) {
            Some(Source::Pdf) => return Self::Pdf,
            Some(s) if s != Source::Text => return if e.size <= extract::MAX_DOC { Self::Office(s) } else { Self::About },
            _ => {}
        }
        let disc = name.rsplit_once('.').is_some_and(|(_, e)| ["iso", "jar", "apk"].contains(&e.to_ascii_lowercase().as_str()));
        if Category::of(e) == Category::Archive || disc {
            return Self::Archive;
        }
        let other = ["video/", "audio/", "font/"].iter().any(|p| mime.starts_with(p));
        if Source::of_name(&name) == Some(Source::Text) && !other { Self::Text } else { Self::About }
    }
}

/// Abbruch für den Kern, der kein GIO-Objekt kennt.
fn flag(cancel: &gio::Cancellable) -> Arc<AtomicBool> {
    let flag = Arc::new(AtomicBool::new(false));
    let f = flag.clone();
    cancel.connect_cancelled(move |_| f.store(true, Ordering::Relaxed));
    flag
}

fn timing(entry: &Entry, text: &str) {
    if std::env::var_os("DM_ZEIT").is_some() {
        eprintln!("Schnellansicht {}: {text}", entry.display);
    }
}

/// „18 Dateien, 5 Ordner“
fn contents(c: preview::Children) -> String {
    let files = tr!("count-files", n = c.files);
    let t = match (c.files, c.dirs) {
        (0, 0) => tr!("quick-empty"),
        (_, 0) => files,
        (0, d) => tr!("count-folders", n = d),
        (_, d) => format!("{files}, {}", tr!("count-folders", n = d)),
    };
    if c.hidden > 0 { tr!("preview-hidden-too", items = t, n = c.hidden) } else { t }
}

fn tool(path: &str, size: i32, width: f32, tip: &str) -> gtk::Button {
    let b = gtk::Button::builder().child(&icons::widget(path, size, width)).tooltip_text(tip).focus_on_click(false).build();
    crate::access::name(&b, tip);
    b
}

fn text_button(text: &str, tip: &str) -> gtk::Button {
    let b = gtk::Button::builder().label(text).tooltip_text(tip).focus_on_click(false).build();
    b.add_css_class("dm-quick-text");
    b
}

fn set_class(w: &impl IsA<gtk::Widget>, class: &str, on: bool) {
    if on {
        w.add_css_class(class);
    } else {
        w.remove_css_class(class);
    }
}

fn with(w: &Weak<QuickLook>, f: impl FnOnce(&Rc<QuickLook>)) {
    if let Some(s) = w.upgrade() {
        f(&s);
    }
}

// ─── Bildfläche ────────────────────────────────────────────────────────────────────────────────────

/// Lage des Bildes, ohne GTK. Längen in Gerätepixeln; der Zoom ist das Verhältnis zum Original.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Layout {
    /// Original, vor der Drehung
    original: (f64, f64),
    /// Vierteldrehungen im Uhrzeigersinn, 0 bis 3
    turns: i32,
    /// `None`: ins Fenster eingepasst
    zoom: Option<f64>,
    /// Verschiebung der Bildmitte gegen die Flächenmitte
    offset: (f64, f64),
    /// Fläche und freier Rand beim Einpassen
    area: (f64, f64),
    pad: (f64, f64),
}

impl Layout {
    fn turned(&self) -> (f64, f64) {
        let (w, h) = self.original;
        if self.turns % 2 == 0 { (w, h) } else { (h, w) }
    }

    /// Eingepasst wird nur verkleinert, nie vergrößert.
    fn fit_zoom(&self) -> f64 {
        let (w, h) = self.turned();
        let space = |a: f64, p: f64| (a - 2.0 * p).max(a * 0.5).max(1.0);
        (space(self.area.0, self.pad.0) / w).min(space(self.area.1, self.pad.1) / h).min(1.0)
    }

    fn scale(&self) -> f64 {
        self.zoom.unwrap_or_else(|| self.fit_zoom())
    }

    /// Zoomen um einen festgehaltenen Punkt (gegen die Flächenmitte gemessen).
    fn zoom_to(&mut self, zoom: f64, at: (f64, f64)) {
        let old = self.scale();
        // Bis zur kleinsten sinnvollen Größe: eingepasst oder 5 %, was kleiner ist
        let new = zoom.clamp(self.fit_zoom().min(0.05), ZOOM_MAX);
        let k = new / old;
        self.offset = (at.0 - (at.0 - self.offset.0) * k, at.1 - (at.1 - self.offset.1) * k);
        self.zoom = Some(new);
        self.clamp();
    }

    /// Das Bild bleibt in der Fläche: passt es hinein, mittig, sonst ohne leeren Rand.
    fn clamp(&mut self) {
        if self.zoom.is_none() {
            self.offset = (0.0, 0.0);
            return;
        }
        let (w, h) = self.turned();
        let z = self.scale();
        let limit = |len: f64, area: f64| ((len * z - area) / 2.0).max(0.0);
        let (lx, ly) = (limit(w, self.area.0), limit(h, self.area.1));
        self.offset = (self.offset.0.clamp(-lx, lx), self.offset.1.clamp(-ly, ly));
    }

    fn turn(&mut self, by: i32) {
        self.turns = (self.turns + by).rem_euclid(4);
        // Der Ausschnitt dreht sich mit
        let (x, y) = self.offset;
        self.offset = if by > 0 { (-y, x) } else { (y, -x) };
        self.clamp();
    }
}

/// Stand für die Anzeige im Fuß.
struct View {
    zoom: f64,
    fitted: bool,
    /// Das Bild ist größer zu sehen, als es bisher gelesen ist
    needs_more: bool,
}

mod imp {
    use gtk::graphene::{Point, Rect};
    use gtk::subclass::prelude::*;
    use gtk::gsk;

    use super::*;

    #[derive(Default)]
    pub struct Canvas {
        pub texture: RefCell<Option<gdk::Texture>>,
        pub layout: Cell<Option<Layout>>,
        pub generation: Cell<u64>,
        pub changed: RefCell<Option<Rc<dyn Fn()>>>,
        pub pointer: Cell<Option<(f64, f64)>>,
        pub drag_from: Cell<(f64, f64)>,
    }

    #[glib::object_subclass]
    impl ObjectSubclass for Canvas {
        const NAME: &'static str = "DmQuickCanvas";
        type Type = super::Canvas;
        type ParentType = gtk::Widget;
    }

    impl ObjectImpl for Canvas {
        fn constructed(&self) {
            self.parent_constructed();
            let obj = self.obj();
            obj.set_overflow(gtk::Overflow::Hidden);
            obj.set_hexpand(true);
            obj.set_vexpand(true);
            obj.add_gestures();
        }
    }

    impl WidgetImpl for Canvas {
        fn size_allocate(&self, width: i32, height: i32, baseline: i32) {
            self.parent_size_allocate(width, height, baseline);
            let obj = self.obj();
            if let Some(mut l) = self.layout.get() {
                obj.measure_area(&mut l);
                l.clamp();
                self.layout.set(Some(l));
                // Nicht mitten im Anordnen die Beschriftung ändern
                let w = obj.downgrade();
                glib::idle_add_local_once(move || {
                    if let Some(c) = w.upgrade() {
                        c.tell();
                    }
                });
            }
        }

        fn snapshot(&self, snapshot: &gtk::Snapshot) {
            let (texture, Some(l)) = (self.texture.borrow(), self.layout.get()) else { return };
            let Some(t) = texture.as_ref() else { return };
            let obj = self.obj();
            let scale = obj.device_scale();
            let z = l.scale();
            let (w, h) = ((l.original.0 * z).round(), (l.original.1 * z).round());
            // Mitte so legen, dass die Kanten auf ganzen Gerätepixeln liegen (bei 100 % sonst unscharf)
            let (tw, th) = if l.turns % 2 == 0 { (w, h) } else { (h, w) };
            let center = |area: f64, len: f64, off: f64| ((area - len) / 2.0 + off).round() + len / 2.0;
            let (cx, cy) = (center(l.area.0, tw, l.offset.0), center(l.area.1, th, l.offset.1));
            snapshot.save();
            snapshot.scale(1.0 / scale as f32, 1.0 / scale as f32);
            snapshot.translate(&Point::new(cx as f32, cy as f32));
            snapshot.rotate(90.0 * l.turns as f32);
            let rect = Rect::new((-w / 2.0) as f32, (-h / 2.0) as f32, w as f32, h as f32);
            let filter = if w >= 2.0 * l.original.0 {
                // Ab doppelter Größe die einzelnen Bildpunkte zeigen
                gsk::ScalingFilter::Nearest
            } else if w < t.width() as f64 {
                gsk::ScalingFilter::Trilinear
            } else {
                gsk::ScalingFilter::Linear
            };
            snapshot.append_scaled_texture(t, filter, &rect);
            snapshot.restore();
        }
    }
}

glib::wrapper! {
    /// Zeichnet ein Bild eingepasst oder in einer Zoomstufe, gedreht und verschoben.
    pub struct Canvas(ObjectSubclass<imp::Canvas>) @extends gtk::Widget, @implements gtk::Accessible, gtk::Buildable, gtk::ConstraintTarget;
}

impl Default for Canvas {
    fn default() -> Self {
        glib::Object::builder().property("accessible-role", gtk::AccessibleRole::Img).build()
    }
}

impl Canvas {
    fn inner(&self) -> &imp::Canvas {
        gtk::subclass::prelude::ObjectSubclassIsExt::imp(self)
    }

    /// Gerätepixel je Längeneinheit (auch gebrochen, z. B. 1,25).
    fn device_scale(&self) -> f64 {
        self.native().and_then(|n| n.surface()).map_or_else(|| self.scale_factor() as f64, |s| s.scale()).max(0.5)
    }

    fn measure_area(&self, l: &mut Layout) {
        let s = self.device_scale();
        l.area = (self.width() as f64 * s, self.height() as f64 * s);
        l.pad = (PAD.0 * s, PAD.1 * s);
    }

    fn connect_view_changed(&self, f: impl Fn() + 'static) {
        self.inner().changed.replace(Some(Rc::new(f)));
    }

    fn tell(&self) {
        let f = self.inner().changed.borrow().clone();
        if let Some(f) = f {
            f();
        }
    }

    fn clear(&self) {
        self.inner().texture.replace(None);
        self.inner().layout.set(None);
        self.inner().generation.set(0);
        self.queue_draw();
    }

    fn shows(&self, generation: u64) -> bool {
        self.inner().generation.get() == generation
    }

    fn set_picture(&self, texture: gdk::Texture, original: (i32, i32), generation: u64) {
        let mut l = Layout {
            original: (original.0.max(1) as f64, original.1.max(1) as f64),
            turns: 0,
            zoom: None,
            offset: (0.0, 0.0),
            area: (0.0, 0.0),
            pad: (0.0, 0.0),
        };
        self.measure_area(&mut l);
        self.inner().texture.replace(Some(texture));
        self.inner().generation.set(generation);
        self.inner().layout.set(Some(l));
        self.queue_draw();
        self.tell();
    }

    /// Dasselbe Bild in voller Auflösung.
    fn refine(&self, texture: gdk::Texture) {
        self.inner().texture.replace(Some(texture));
        self.queue_draw();
    }

    /// `None`: gerade ist kein Bild zu sehen.
    fn view(&self) -> Option<View> {
        let l = self.inner().layout.get()?;
        let loaded = self.inner().texture.borrow().as_ref().map_or(0, |t| t.width()) as f64;
        let zoom = l.scale();
        Some(View { zoom, fitted: l.zoom.is_none(), needs_more: loaded + 1.0 < (l.original.0 * zoom).min(l.original.0) })
    }

    fn change(&self, f: impl FnOnce(&mut Layout)) {
        let Some(mut l) = self.inner().layout.get() else { return };
        f(&mut l);
        self.inner().layout.set(Some(l));
        self.set_cursor_from_name(movable(&l).then_some("grab"));
        self.queue_draw();
        self.tell();
    }

    fn set_fit(&self) {
        self.change(|l| {
            l.zoom = None;
            l.clamp();
        });
    }

    fn zoom_to(&self, zoom: f64, at: Option<(f64, f64)>) {
        self.change(|l| l.zoom_to(zoom, at.unwrap_or_default()));
    }

    fn zoom_by(&self, factor: f64, at: Option<(f64, f64)>) {
        self.change(|l| l.zoom_to(l.scale() * factor, at.unwrap_or_default()));
    }

    fn turn(&self, by: i32) {
        self.change(|l| l.turn(by));
    }

    /// Punkt im Widget als Abstand zur Mitte in Gerätepixeln.
    fn center_offset(&self, (x, y): (f64, f64)) -> (f64, f64) {
        let s = self.device_scale();
        ((x - self.width() as f64 / 2.0) * s, (y - self.height() as f64 / 2.0) * s)
    }

    /// Mausrad zoomt an der Stelle des Mauszeigers, Ziehen verschiebt, Doppelklick wechselt zwischen
    /// eingepasst und 100 %, auf dem Touchpad zwei Finger auseinander.
    fn add_gestures(&self) {
        let motion = gtk::EventControllerMotion::new();
        let w = self.downgrade();
        motion.connect_motion(move |_, x, y| {
            if let Some(c) = w.upgrade() {
                c.inner().pointer.set(Some((x, y)));
            }
        });
        self.add_controller(motion);

        let scroll = gtk::EventControllerScroll::new(gtk::EventControllerScrollFlags::VERTICAL);
        let w = self.downgrade();
        scroll.connect_scroll(move |_, _, dy| {
            if let Some(c) = w.upgrade() {
                let at = c.inner().pointer.get().map(|p| c.center_offset(p));
                c.zoom_by(ZOOM_STEP.powf(-dy), at);
            }
            glib::Propagation::Stop
        });
        self.add_controller(scroll);

        let drag = gtk::GestureDrag::new();
        let w = self.downgrade();
        drag.connect_drag_begin(move |_, _, _| {
            if let Some(c) = w.upgrade()
                && let Some(l) = c.inner().layout.get()
            {
                c.inner().drag_from.set(l.offset);
                if movable(&l) {
                    c.set_cursor_from_name(Some("grabbing"));
                }
            }
        });
        let w = self.downgrade();
        drag.connect_drag_update(move |_, dx, dy| {
            if let Some(c) = w.upgrade()
                && let Some(mut l) = c.inner().layout.get()
            {
                let (from, s) = (c.inner().drag_from.get(), c.device_scale());
                l.offset = (from.0 + dx * s, from.1 + dy * s);
                l.clamp();
                c.inner().layout.set(Some(l));
                c.queue_draw();
            }
        });
        let w = self.downgrade();
        drag.connect_drag_end(move |_, _, _| {
            if let Some(c) = w.upgrade() {
                c.change(|_| {});
            }
        });
        self.add_controller(drag);

        let click = gtk::GestureClick::new();
        let w = self.downgrade();
        click.connect_pressed(move |_, n, x, y| {
            if let Some(c) = w.upgrade().filter(|_| n == 2)
                && let Some(l) = c.inner().layout.get()
            {
                if l.zoom.is_some() { c.set_fit() } else { c.zoom_to(1.0, Some(c.center_offset((x, y)))) }
            }
        });
        self.add_controller(click);

        let pinch = gtk::GestureZoom::new();
        let start = Cell::new(1.0);
        let start = Rc::new(start);
        let (w, s) = (self.downgrade(), start.clone());
        pinch.connect_begin(move |_, _| {
            if let Some(l) = w.upgrade().and_then(|c| c.inner().layout.get()) {
                s.set(l.scale());
            }
        });
        let w = self.downgrade();
        pinch.connect_scale_changed(move |g, k| {
            if let Some(c) = w.upgrade() {
                c.zoom_to(start.get() * k, g.bounding_box_center().map(|p| c.center_offset(p)));
            }
        });
        self.add_controller(pinch);
    }
}

/// Ragt das Bild über die Fläche hinaus, lässt es sich verschieben.
fn movable(l: &Layout) -> bool {
    let (w, h) = l.turned();
    let z = l.scale();
    l.zoom.is_some() && (w * z > l.area.0 + 1.0 || h * z > l.area.1 + 1.0)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn layout(original: (f64, f64)) -> Layout {
        Layout { original, turns: 0, zoom: None, offset: (0.0, 0.0), area: (1360.0, 714.0), pad: (80.0, 23.0) }
    }

    #[test]
    fn fits_like_the_design() {
        // Plakat aus dem Entwurf: 668 px hoch, 38 %
        let l = layout((1240.0, 1754.0));
        assert_eq!((l.scale() * 100.0).round(), 38.0);
        assert!((l.scale() * 1754.0 - 668.0).abs() < 0.01);
        // Kleine Bilder werden nicht vergrößert
        assert_eq!(layout((32.0, 32.0)).scale(), 1.0);
    }

    #[test]
    fn turning_fits_again_and_comes_back() {
        let mut l = layout((1240.0, 1754.0));
        l.turn(1);
        assert!((l.scale() - 668.0 / 1240.0).abs() < 0.001);
        for _ in 0..3 {
            l.turn(1);
        }
        assert_eq!(l, layout((1240.0, 1754.0)));
        l.turn(-1);
        assert_eq!(l.turns, 3);
    }

    #[test]
    fn zoom_keeps_the_point_under_the_pointer() {
        let mut l = layout((4000.0, 3000.0));
        l.zoom_to(1.0, (0.0, 0.0));
        let at = (200.0, -100.0);
        let point = |l: &Layout| ((at.0 - l.offset.0) / l.scale(), (at.1 - l.offset.1) / l.scale());
        let before = point(&l);
        l.zoom_to(2.0, at);
        let after = point(&l);
        assert!((before.0 - after.0).abs() < 1e-6 && (before.1 - after.1).abs() < 1e-6);
    }

    #[test]
    fn picture_stays_in_view() {
        let mut l = layout((4000.0, 3000.0));
        l.zoom_to(1.0, (0.0, 0.0));
        l.offset = (9999.0, -9999.0);
        l.clamp();
        assert_eq!(l.offset, ((4000.0 - 1360.0) / 2.0, -(3000.0 - 714.0) / 2.0));
        // Kleiner als die Fläche: mittig
        l.zoom_to(0.1, (500.0, 300.0));
        assert_eq!(l.offset, (0.0, 0.0));
        // Grenzen
        l.zoom_to(100.0, (0.0, 0.0));
        assert_eq!(l.scale(), ZOOM_MAX);
        l.zoom_to(0.0001, (0.0, 0.0));
        assert_eq!(l.scale(), 0.05);
    }

    #[test]
    fn folder_contents() {
        let c = |files, dirs, hidden| contents(preview::Children { files, dirs, hidden });
        assert_eq!(c(18, 5, 0), "18 Dateien, 5 Ordner");
        assert_eq!(c(1, 0, 2), "1 Datei (dazu 2 versteckte)");
        assert_eq!(c(0, 0, 0), "leer");
    }
}
