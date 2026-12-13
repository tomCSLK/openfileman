//! Text in der Schnellansicht (Schritt 5.3): Code farbig mit Zeilennummern, Markdown formatiert, sonst einfacher
//! Text, seit 5.5 auch der Text aus Office-Dokumenten, alles als helles Blatt an der Stelle, an der sonst das Bild sitzt. Nur zum Lesen und Kopieren.
//!
//! Von großen Dateien wird nur der Anfang gelesen ([`dm_core::plain`]); ein Streifen unter dem Text sagt es.

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use adw::prelude::*;
use dm_core::markdown::{self, Doc, Kind, Run};
use dm_core::extract::Source;
use dm_core::{office, plain};
use gtk::{gdk, gio, glib, pango};
use sourceview::prelude::*;

/// Breite, in der sich formatierter Text gut liest (bei 100 %)
const COLUMN: f64 = 840.0;
const MARGIN: i32 = 36;
/// Schriftgrößen in Pixeln bei 100 %
const CODE_PX: f64 = 13.0;
const TEXT_PX: f64 = 15.0;
const ZOOM: &[f64] = &[0.5, 0.67, 0.8, 0.9, 1.0, 1.1, 1.25, 1.5, 1.75, 2.0, 2.5, 3.0];
const INDENT: i32 = 26;
/// Mehr wird nicht formatiert, sonst steht das Fenster beim Aufbau spürbar still
const MAX_BLOCKS: usize = 4_000;
const MAX_TABLES: usize = 60;

/// Gelesener Text, noch ohne Widgets.
pub struct Read {
    /// Aus einem Office-Dokument: kein Quelltext, keine Sprache
    office: bool,
    pub start: plain::Start,
    /// Typ aus Name und Inhalt
    pub content_type: String,
    /// So viele Bytes wurden gelesen
    bytes: u64,
    doc: Option<Doc>,
    /// Formatiert ist nur ein Teil des gelesenen Textes
    doc_cut: bool,
}

/// Anfang der Datei lesen (Hintergrund); `None`: kein Text oder nicht lesbar.
pub fn read(file: &gio::File, cancel: &gio::Cancellable) -> Option<Read> {
    // Nur echte Dateien: eine benannte Pipe würde beim Öffnen hängen
    let info = file.query_info("standard::type,standard::name", gio::FileQueryInfoFlags::NONE, Some(cancel)).ok()?;
    if info.file_type() != gio::FileType::Regular {
        return None;
    }
    let name = info.name();
    let markdown = is_markdown(&name.to_string_lossy());
    let limit = if markdown { plain::MAX_MARKDOWN } else { plain::MAX_BYTES };
    let stream = file.read(Some(cancel)).ok()?;
    let mut data = Vec::new();
    let mut whole = false;
    // Ein Byte mehr, um zu merken, ob noch etwas kommt
    while data.len() <= limit {
        let part = stream.read_bytes(limit + 1 - data.len(), Some(cancel)).ok()?;
        if part.is_empty() {
            whole = true;
            break;
        }
        data.extend_from_slice(&part);
        // Binärdateien nicht bis zur Grenze lesen (`start` entscheidet genauer)
        if data.len() >= 8192 && data.len() - part.len() < 8192 && plain::start(data[..8192].to_vec(), false).is_none() {
            return None;
        }
    }
    data.truncate(limit);
    let bytes = data.len() as u64;
    let content_type = gio::content_type_guess(Some(&name), Some(&data[..data.len().min(4096)])).0.to_string();
    let start = plain::start(data, whole)?;
    let mut doc = markdown.then(|| markdown::parse(&start.text));
    let doc_cut = doc.as_mut().is_some_and(limit_blocks);
    Some(Read { office: false, start, content_type, bytes, doc, doc_cut })
}

/// Text aus einem Office-Dokument (Hintergrund); `None`: keiner darin oder nicht lesbar.
pub fn read_office(path: &std::path::Path, source: Source) -> Option<Read> {
    let empty = plain::Start { text: String::new(), lines: 0, cut: false, long_lines: false };
    let (start, doc, doc_cut) = match office::read(path, source)? {
        office::Preview::Text(mut doc, cut) => {
            let cut = limit_blocks(&mut doc) || cut;
            (empty, Some(doc), cut)
        }
        office::Preview::Sheets(start) => (start, None, false),
    };
    Some(Read { office: true, start, content_type: String::new(), bytes: 0, doc, doc_cut })
}

fn limit_blocks(doc: &mut Doc) -> bool {
    let tables = doc.blocks.iter().enumerate().filter(|(_, b)| matches!(b.kind, Kind::Table { .. }));
    let end = tables.map(|(i, _)| i).nth(MAX_TABLES).unwrap_or(usize::MAX).min(MAX_BLOCKS);
    let cut = doc.blocks.len() > end;
    doc.blocks.truncate(end);
    cut
}

fn is_markdown(name: &str) -> bool {
    name.rsplit_once('.').is_some_and(|(_, e)| ["md", "markdown", "mdown", "mkd"].contains(&e.to_ascii_lowercase().as_str()))
}

pub struct TextPage {
    pub root: gtk::Box,
    stack: gtk::Stack,
    code: sourceview::View,
    rich: gtk::TextView,
    clamp: adw::ClampScrollable,
    rich_scroll: gtk::ScrolledWindow,
    code_scroll: gtk::ScrolledWindow,
    note: gtk::Label,
    css: gtk::CssProvider,
    zoom: Cell<usize>,
    wrap: Cell<bool>,
    doc: RefCell<Option<Doc>>,
    /// Ziel je Verweis im formatierten Text (Anfang und Ende in Zeichen)
    links: RefCell<Vec<(i32, i32, String)>>,
    tables: RefCell<Vec<Table>>,
    has_text: Cell<bool>,
    has_source: Cell<bool>,
    changed: RefCell<Option<Rc<dyn Fn()>>>,
}

impl TextPage {
    pub fn new() -> Rc<Self> {
        sourceview::init();
        let code = sourceview::View::builder()
            .editable(false)
            .cursor_visible(false)
            .monospace(true)
            .top_margin(12)
            .bottom_margin(16)
            .left_margin(10)
            .right_margin(16)
            .build();
        let rich = gtk::TextView::builder()
            .editable(false)
            .cursor_visible(false)
            .wrap_mode(gtk::WrapMode::WordChar)
            .top_margin(26)
            .bottom_margin(32)
            .margin_start(MARGIN)
            .margin_end(MARGIN)
            .build();
        rich.add_css_class("dm-md");
        for v in [code.upcast_ref::<gtk::TextView>(), &rich] {
            v.update_property(&[gtk::accessible::Property::Label("Inhalt der Datei")]);
        }
        code.add_css_class("dm-code");
        let scroll = |child: &gtk::Widget| gtk::ScrolledWindow::builder().child(child).hexpand(true).vexpand(true).build();
        let code_scroll = scroll(code.upcast_ref());
        // Formatierter Text als Spalte in der Mitte
        let clamp = adw::ClampScrollable::builder().child(&rich).build();
        let rich_scroll = scroll(clamp.upcast_ref());
        // Bricht immer um; „External“ statt „Never“, damit der Text das Fenster nicht breiter erzwingt
        rich_scroll.set_hscrollbar_policy(gtk::PolicyType::External);
        let stack = gtk::Stack::builder().hhomogeneous(false).vhomogeneous(false).build();
        stack.add_named(&code_scroll, Some("code"));
        stack.add_named(&rich_scroll, Some("rich"));
        let note = gtk::Label::builder().xalign(0.0).wrap(true).visible(false).build();
        note.add_css_class("dm-text-note");
        let root = gtk::Box::new(gtk::Orientation::Vertical, 0);
        root.add_css_class("dm-text-sheet");
        root.set_overflow(gtk::Overflow::Hidden);
        root.append(&stack);
        root.append(&note);

        let this = Rc::new(Self {
            root,
            stack,
            code,
            rich,
            clamp,
            rich_scroll,
            code_scroll,
            note,
            css: gtk::CssProvider::new(),
            zoom: Cell::new(4),
            wrap: Cell::new(false),
            doc: RefCell::new(None),
            links: RefCell::default(),
            tables: RefCell::default(),
            has_text: Cell::new(false),
            has_source: Cell::new(false),
            changed: RefCell::new(None),
        });
        if let Some(display) = gdk::Display::default() {
            gtk::style_context_add_provider_for_display(&display, &this.css, gtk::STYLE_PROVIDER_PRIORITY_APPLICATION + 1);
        }
        this.apply_zoom();
        // Tabellen an die Breite der Spalte anpassen
        let w = Rc::downgrade(&this);
        this.rich_scroll.hadjustment().connect_page_size_notify(move |_| {
            // Nicht mitten in der Größenberechnung
            let w = w.clone();
            glib::idle_add_local_once(move || {
                if let Some(s) = w.upgrade() {
                    s.fit_tables();
                }
            });
        });
        this.connect_links();
        // Strg+Mausrad ändert die Schriftgröße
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

    /// Meldet, wenn sich Zoom, Umbruch oder Darstellung geändert haben.
    pub fn connect_changed(&self, f: impl Fn() + 'static) {
        self.changed.replace(Some(Rc::new(f)));
    }

    fn notify(&self) {
        let f = self.changed.borrow().clone();
        if let Some(f) = f {
            f();
        }
    }

    pub fn has_text(&self) -> bool {
        self.has_text.get()
    }

    pub fn has_markdown(&self) -> bool {
        self.doc.borrow().is_some() && self.has_source.get()
    }

    pub fn formatted(&self) -> bool {
        self.stack.visible_child_name().as_deref() == Some("rich")
    }

    pub fn wraps(&self) -> bool {
        self.wrap.get()
    }

    pub fn percent(&self) -> u32 {
        (ZOOM[self.zoom.get()] * 100.0).round() as u32
    }

    /// Text zeigen. Liefert den Namen der erkannten Sprache.
    pub fn show(self: &Rc<Self>, name: &str, size: u64, read: Read) -> Option<String> {
        let Read { office, start, content_type, bytes, doc, doc_cut } = read;
        let language = match office {
            true => None,
            false => sourceview::LanguageManager::default().guess_language(Some(name), Some(&content_type)),
        };
        let buffer = sourceview::Buffer::new(None);
        buffer.set_highlight_matching_brackets(false);
        buffer.set_language(language.as_ref());
        buffer.set_text(&start.text);
        buffer.place_cursor(&buffer.start_iter());
        self.code.set_buffer(Some(&buffer));
        self.code.set_show_line_numbers(language.is_some());
        // Fließtext umbrechen, Code nicht
        self.wrap.set((language.is_none() || doc.is_some()) && !office);
        self.apply_wrap();
        let mut notes = Vec::new();
        if office && (start.cut || doc_cut) {
            notes.push("Nur der Anfang. „Öffnen“ zeigt das ganze Dokument.".to_string());
        } else if start.cut {
            notes.push(format!(
                "Nur der Anfang: {} Zeilen ({} von {}). „Öffnen“ zeigt die ganze Datei.",
                crate::preview::grouped(start.lines as u64),
                glib::format_size(bytes.min(size)),
                glib::format_size(size)
            ));
        }
        if start.long_lines {
            notes.push("Sehr lange Zeilen sind gekürzt (…).".to_string());
        }
        if doc_cut && !office {
            notes.push("Formatiert ist nur der erste Teil, „Quelltext“ zeigt mehr.".to_string());
        }
        self.note.set_text(&notes.join(" "));
        self.note.set_visible(!notes.is_empty());
        let rich = doc.is_some();
        self.doc.replace(doc);
        self.has_source.set(!office);
        self.has_text.set(true);
        self.set_colors();
        self.render();
        self.stack.set_visible_child_name(if rich { "rich" } else { "code" });
        for s in [&self.code_scroll, &self.rich_scroll] {
            s.hadjustment().set_value(0.0);
            s.vadjustment().set_value(0.0);
        }
        self.notify();
        language.map(|l| l.name().to_string())
    }

    pub fn clear(&self) {
        if self.has_text.replace(false) {
            // Leere Puffer statt gar keinem: GtkSourceView stürzt ohne Puffer ab
            self.code.set_buffer(Some(&sourceview::Buffer::new(None)));
            self.rich.set_buffer(Some(&gtk::TextBuffer::new(None)));
            self.doc.replace(None);
            self.links.borrow_mut().clear();
            self.tables.borrow_mut().clear();
        }
    }

    pub fn set_colors(&self) {
        let dark = adw::StyleManager::default().is_dark();
        let scheme = sourceview::StyleSchemeManager::default().scheme(if dark { "Adwaita-dark" } else { "Adwaita" });
        if let Ok(b) = self.code.buffer().downcast::<sourceview::Buffer>() {
            b.set_style_scheme(scheme.as_ref());
        }
        if let Some(t) = self.rich.buffer().tag_table().lookup("link") {
            t.set_foreground_rgba(Some(&link_color()));
        }
    }

    // ─── Bedienung ───

    pub fn zoom_by(&self, by: i32) {
        self.zoom.set(self.zoom.get().saturating_add_signed(by as isize).min(ZOOM.len() - 1));
        self.apply_zoom();
        self.notify();
    }

    pub fn zoom_reset(&self) {
        self.zoom.set(4);
        self.zoom_by(0);
    }

    pub fn toggle_wrap(&self) {
        self.wrap.set(!self.wrap.get());
        self.apply_wrap();
        self.notify();
    }

    pub fn set_formatted(&self, on: bool) {
        if self.has_markdown() {
            self.stack.set_visible_child_name(if on { "rich" } else { "code" });
            self.notify();
        }
    }

    fn view(&self) -> (gtk::TextView, &gtk::ScrolledWindow) {
        if self.formatted() { (self.rich.clone(), &self.rich_scroll) } else { (self.code.clone().upcast(), &self.code_scroll) }
    }

    /// Markierten Text kopieren; `false`: nichts markiert.
    pub fn copy(&self) -> bool {
        let (view, _) = self.view();
        let buffer = view.buffer();
        if !buffer.has_selection() {
            return false;
        }
        buffer.copy_clipboard(&view.clipboard());
        true
    }

    pub fn select_all(&self) {
        let buffer = self.view().0.buffer();
        buffer.select_range(&buffer.start_iter(), &buffer.end_iter());
    }

    /// Blättern per Taste; `false`: keine Taste dafür.
    pub fn scroll_key(&self, key: gdk::Key) -> bool {
        scroll_key(&self.view().1.vadjustment(), key)
    }

    fn apply_wrap(&self) {
        self.code.set_wrap_mode(if self.wrap.get() { gtk::WrapMode::WordChar } else { gtk::WrapMode::None });
    }

    fn apply_zoom(&self) {
        let z = ZOOM[self.zoom.get()];
        self.clamp.set_maximum_size((COLUMN * z) as i32 + 2 * MARGIN);
        self.clamp.set_tightening_threshold((COLUMN * z) as i32 + 2 * MARGIN);
        self.css.load_from_string(&format!(
            ".dm-text-sheet textview {{ font-size: {:.2}pt; }} .dm-text-sheet textview.dm-md, .dm-text-sheet .dm-md-table label {{ font-size: {:.2}pt; }}",
            CODE_PX * z * 0.75,
            TEXT_PX * z * 0.75
        ));
        self.fit_tables();
    }

    fn fit_tables(&self) {
        let z = ZOOM[self.zoom.get()];
        // Nicht die Breite des Textes fragen: eine zu breite Tabelle hätte ihn schon gedehnt.
        // Vor dem ersten Anordnen ist sie noch unbekannt.
        let width = match self.rich_scroll.width() - 2 * MARGIN {
            w if w > 0 => (COLUMN * z).min(w as f64),
            _ => COLUMN * z,
        };
        for t in self.tables.borrow().iter() {
            t.fit(width);
        }
    }

    // ─── Markdown ───

    fn render(&self) {
        let doc = self.doc.borrow();
        let Some(doc) = doc.as_ref() else { return };
        let buffer = gtk::TextBuffer::new(Some(&tags()));
        self.rich.set_buffer(Some(&buffer));
        let mut links = Vec::new();
        let mut tables = Vec::new();
        // Abstand ober- und unterhalb von Flächen: der Abstand eines Absatzes hätte selbst ihren Hintergrund
        let gap = |size: &str| buffer.insert_with_tags_by_name(&mut buffer.end_iter(), " \n", &[size]);
        for (i, b) in doc.blocks.iter().enumerate() {
            if matches!(b.kind, Kind::Code(_) | Kind::Rule) {
                gap("gap");
            }
            let start = buffer.end_iter().offset();
            let mut tags = vec![];
            match &b.kind {
                Kind::Heading(n) => {
                    tags.push(format!("h{n}"));
                    insert_runs(&buffer, &b.runs, doc, &mut links);
                }
                Kind::Item(marker) => {
                    tags.push("item".into());
                    buffer.insert(&mut buffer.end_iter(), &format!("{marker}\t"));
                    insert_runs(&buffer, &b.runs, doc, &mut links);
                }
                Kind::Text => {
                    tags.push("text".into());
                    insert_runs(&buffer, &b.runs, doc, &mut links);
                }
                Kind::Code(_) => {
                    tags.push("block".into());
                    let text: String = b.runs.iter().map(|r| r.text.as_str()).collect();
                    let lines: Vec<&str> = text.split('\n').collect();
                    for (n, line) in lines.iter().enumerate() {
                        let at = buffer.end_iter().offset();
                        // Leere Zeilen brauchen ein Zeichen, sonst fehlt ihnen der Hintergrund
                        buffer.insert(&mut buffer.end_iter(), if line.is_empty() { " " } else { line });
                        if n + 1 < lines.len() {
                            buffer.insert(&mut buffer.end_iter(), "\n");
                        }
                        let (from, to) = (buffer.iter_at_offset(at), buffer.end_iter());
                        if n == 0 {
                            buffer.apply_tag_by_name("block-first", &from, &to);
                        }
                        if n + 1 == lines.len() {
                            buffer.apply_tag_by_name("block-last", &from, &to);
                        }
                    }
                }
                Kind::Rule => {
                    tags.push("rule".into());
                    buffer.insert(&mut buffer.end_iter(), " ");
                }
                Kind::Table { head, rows } => {
                    tags.push("text".into());
                    let anchor = buffer.create_child_anchor(&mut buffer.end_iter());
                    let t = Table::new(head, rows, doc);
                    self.rich.add_child_at_anchor(&t.grid, &anchor);
                    tables.push(t);
                }
            }
            if b.quote {
                tags.push("quote".into());
            }
            // Punkte: der Text beginnt in der Tiefe, das Zeichen hängt davor
            if b.depth > 0 {
                tags.push(format!("depth{}", b.depth.min(DEPTHS)));
            }
            if i + 1 < doc.blocks.len() {
                buffer.insert(&mut buffer.end_iter(), "\n");
            }
            let (from, to) = (buffer.iter_at_offset(start), buffer.end_iter());
            for t in tags {
                buffer.apply_tag_by_name(&t, &from, &to);
            }
            if matches!(b.kind, Kind::Code(_) | Kind::Rule) && i + 1 < doc.blocks.len() {
                gap("gap");
            }
        }
        buffer.place_cursor(&buffer.start_iter());
        self.links.replace(links);
        self.tables.replace(tables);
        self.fit_tables();
    }

    /// Verweise ins Netz öffnet ein Klick im Browser; andere (Anker, Dateien) tun nichts.
    fn connect_links(self: &Rc<Self>) {
        let click = gtk::GestureClick::new();
        let w = Rc::downgrade(self);
        click.connect_released(move |g, n, x, y| {
            let Some(s) = w.upgrade().filter(|s| n == 1 && !s.rich.buffer().has_selection()) else { return };
            if let Some(target) = s.link_at(x, y) {
                g.set_state(gtk::EventSequenceState::Claimed);
                let window = s.root.root().and_downcast::<gtk::Window>();
                gtk::UriLauncher::new(&target).launch(window.as_ref(), None::<&gio::Cancellable>, |_| {});
            }
        });
        self.rich.add_controller(click);
        let motion = gtk::EventControllerMotion::new();
        let w = Rc::downgrade(self);
        motion.connect_motion(move |_, x, y| {
            let Some(s) = w.upgrade() else { return };
            let target = s.link_at(x, y);
            s.rich.set_cursor_from_name(Some(if target.is_some() { "pointer" } else { "text" }));
            if s.rich.tooltip_text().as_deref() != target.as_deref() {
                s.rich.set_tooltip_text(target.as_deref());
            }
        });
        self.rich.add_controller(motion);
    }

    fn link_at(&self, x: f64, y: f64) -> Option<String> {
        let (bx, by) = self.rich.window_to_buffer_coords(gtk::TextWindowType::Widget, x as i32, y as i32);
        let at = self.rich.iter_at_location(bx, by)?.offset();
        let links = self.links.borrow();
        links.iter().find(|(from, to, _)| (*from..*to).contains(&at)).map(|l| l.2.clone()).filter(|t| is_web(t))
    }
}

pub(crate) fn scroll_key(a: &gtk::Adjustment, key: gdk::Key) -> bool {
    use gdk::Key as K;
    let page = a.page_size();
    let to = match key {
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

fn is_web(target: &str) -> bool {
    target.starts_with("https://") || target.starts_with("http://")
}

fn link_color() -> gdk::RGBA {
    let dark = adw::StyleManager::default().is_dark();
    gdk::RGBA::parse(if dark { "#78aeed" } else { "#1c62b9" }).expect("feste Farbe")
}

const DEPTHS: usize = 8;

/// Schrift und Abstände für formatiertes Markdown; Grautöne halb durchsichtig, damit sie hell wie dunkel passen.
fn tags() -> gtk::TextTagTable {
    let table = gtk::TextTagTable::new();
    let grey = |a: f32| gdk::RGBA::new(0.5, 0.5, 0.5, a);
    let tag = |name: &str| gtk::TextTag::builder().name(name).accumulative_margin(true);
    let add = |t: gtk::TextTag| {
        table.add(&t);
    };
    // Reihenfolge ist Vorrang: spätere gewinnen
    add(tag("text").pixels_above_lines(5).pixels_below_lines(7).pixels_inside_wrap(3).build());
    let mut tabs = pango::TabArray::new(1, true);
    tabs.set_tab(0, pango::TabAlign::Left, INDENT);
    add(tag("item").pixels_above_lines(2).pixels_below_lines(3).pixels_inside_wrap(3).indent(-INDENT).tabs(&tabs).build());
    for (i, (scale, above)) in [(1.75, 16), (1.4, 20), (1.2, 16), (1.05, 12), (1.0, 10), (0.95, 10)].into_iter().enumerate() {
        add(tag(&format!("h{}", i + 1)).scale(scale).weight(700).pixels_above_lines(above).pixels_below_lines(8).build());
    }
    add(tag("block")
        .family("monospace")
        .scale(0.87)
        // Jede Codezeile ist ein Absatz: der Einzug rückt sie von der Kante der Fläche ab
        .indent(12)
        .paragraph_background_rgba(&grey(0.14))
        .pixels_above_lines(1)
        .pixels_below_lines(1)
        .build());
    add(tag("block-first").pixels_above_lines(9).build());
    add(tag("block-last").pixels_below_lines(9).build());
    add(tag("rule").scale(0.1).paragraph_background_rgba(&grey(0.4)).build());
    add(tag("gap").scale(0.55).build());
    add(tag("quote").left_margin(22).style(pango::Style::Italic).build());
    for d in 1..=DEPTHS {
        add(tag(&format!("depth{d}")).left_margin(INDENT * d as i32).build());
    }
    add(gtk::TextTag::builder().name("bold").weight(700).build());
    add(gtk::TextTag::builder().name("italic").style(pango::Style::Italic).build());
    add(gtk::TextTag::builder().name("strike").strikethrough(true).build());
    add(gtk::TextTag::builder().name("code").family("monospace").scale(0.9).background_rgba(&grey(0.16)).build());
    add(gtk::TextTag::builder().name("image").foreground_rgba(&grey(1.0)).build());
    add(gtk::TextTag::builder().name("link").foreground_rgba(&link_color()).underline(pango::Underline::Single).build());
    table
}

fn insert_runs(buffer: &gtk::TextBuffer, runs: &[Run], doc: &Doc, links: &mut Vec<(i32, i32, String)>) {
    for r in runs {
        let s = &r.style;
        let names: Vec<&str> = [
            (s.bold, "bold"),
            (s.italic, "italic"),
            (s.strike, "strike"),
            (s.code, "code"),
            (s.image, "image"),
            (s.link.is_some(), "link"),
        ]
        .into_iter()
        .filter_map(|(on, n)| on.then_some(n))
        .collect();
        let from = buffer.end_iter().offset();
        buffer.insert_with_tags_by_name(&mut buffer.end_iter(), &r.text, &names);
        if let Some(target) = s.link.and_then(|l| doc.links.get(l)) {
            links.push((from, buffer.end_iter().offset(), target.clone()));
        }
    }
}

/// Tabelle als Gitter; die Spalten teilen sich die Breite nach ihrem Inhalt.
struct Table {
    grid: gtk::Grid,
    /// Längster Inhalt je Spalte in Zeichen
    widest: Vec<usize>,
    cells: Vec<Vec<gtk::Label>>,
}

impl Table {
    fn new(head: &[markdown::Cell], rows: &[Vec<markdown::Cell>], doc: &Doc) -> Self {
        let len = |c: &markdown::Cell| c.iter().map(|r| r.text.chars().count()).sum::<usize>();
        let all = || std::iter::once(head).chain(rows.iter().map(Vec::as_slice));
        let columns = head.len().max(1);
        let widest = (0..columns).map(|c| all().filter_map(|r| r.get(c)).map(len).max().unwrap_or(0)).collect();
        let grid = gtk::Grid::new();
        grid.add_css_class("dm-md-table");
        let mut cells = Vec::new();
        for (y, row) in all().enumerate() {
            let mut line = Vec::new();
            for x in 0..columns {
                let label = gtk::Label::builder()
                    .label(row.get(x).map(|c| markup(c, doc)).unwrap_or_default())
                    .use_markup(true)
                    .wrap_mode(pango::WrapMode::WordChar)
                    .xalign(0.0)
                    .yalign(0.0)
                    .focusable(false)
                    .build();
                for (on, class) in [(y == 0, "head"), (x + 1 == columns, "last"), (y == rows.len(), "bottom")] {
                    if on {
                        label.add_css_class(class);
                    }
                }
                // Verweise wie im übrigen Text: nur ins Netz
                label.connect_activate_link(|_, target| {
                    if is_web(target) { glib::Propagation::Proceed } else { glib::Propagation::Stop }
                });
                grid.attach(&label, x as i32, y as i32, 1, 1);
                line.push(label);
            }
            cells.push(line);
        }
        Self { grid, widest, cells }
    }

    /// Spalten auf `width` Pixel verteilen.
    fn fit(&self, width: f64) {
        let Some(label) = self.cells.first().and_then(|r| r.first()) else { return };
        // So rechnet auch das Label Zeichen in Pixel um
        let m = label.pango_context().metrics(None, None);
        let char_width = m.approximate_char_width().max(m.approximate_digit_width()).max(1) as f64 / pango::SCALE as f64;
        // 25 px je Spalte sind Innenabstand und Linie
        let space = width - 25.0 * self.widest.len() as f64 - 4.0;
        let widths = share(&self.widest, (space / char_width).max(10.0) as usize);
        for row in &self.cells {
            for (x, label) in row.iter().enumerate() {
                let chars = if self.widest[x] > widths[x] { widths[x] as i32 } else { -1 };
                label.set_wrap(chars > 0);
                label.set_width_chars(chars);
                label.set_max_width_chars(chars);
            }
        }
    }
}

/// `total` Zeichen auf Spalten verteilen: schmale bekommen, was sie brauchen, breite teilen sich den Rest.
fn share(widest: &[usize], total: usize) -> Vec<usize> {
    let mut out = vec![0; widest.len()];
    let mut open: Vec<usize> = (0..widest.len()).collect();
    let mut left = total;
    loop {
        let each = left / open.len().max(1);
        let (fits, rest): (Vec<usize>, Vec<usize>) = open.iter().partition(|i| widest[**i] <= each);
        if fits.is_empty() {
            // Rest nach Länge, aber keine Spalte unter 8 Zeichen
            let sum: usize = rest.iter().map(|i| widest[*i]).sum::<usize>();
            for i in rest {
                out[i] = (left * widest[i] / sum.max(1)).max(8);
            }
            return out;
        }
        for i in fits {
            out[i] = widest[i];
            left -= widest[i];
        }
        open = rest;
        if open.is_empty() {
            return out;
        }
    }
}

fn markup(cell: &[Run], doc: &Doc) -> String {
    let mut out = String::new();
    for r in cell {
        let mut t = glib::markup_escape_text(&r.text.replace(markdown::BREAK, "\n")).to_string();
        let s = &r.style;
        for (on, tag) in [(s.bold, "b"), (s.italic, "i"), (s.strike, "s")] {
            if on {
                t = format!("<{tag}>{t}</{tag}>");
            }
        }
        if s.code {
            t = format!("<span font_family=\"monospace\" size=\"90%\" background=\"#808080\" background_alpha=\"16%\">{t}</span>");
        }
        if let Some(target) = s.link.and_then(|l| doc.links.get(l)).filter(|t| is_web(t)) {
            t = format!("<a href=\"{}\">{t}</a>", glib::markup_escape_text(target));
        }
        out.push_str(&t);
    }
    out
}

#[cfg(test)]
mod tests {
    use dm_core::markdown::Block;

    use super::*;

    #[test]
    fn columns_share_the_width() {
        assert_eq!(share(&[5, 10], 100), [5, 10]);
        // Die schmale Spalte behält ihre Breite, die breiten teilen den Rest
        assert_eq!(share(&[10, 300, 100], 100), [10, 67, 22]);
        assert_eq!(share(&[], 100), Vec::<usize>::new());
        assert!(share(&[500, 1, 500], 90).iter().all(|w| *w >= 1));
    }

    #[test]
    fn cells_are_escaped() {
        let d = markdown::parse("| a |\n|---|\n| `<b>&` [x](https://example.org/?a&b) [y](datei.md) |\n");
        let Block { kind: Kind::Table { rows, .. }, .. } = &d.blocks[0] else { panic!() };
        let m = markup(&rows[0][0], &d);
        assert!(m.contains("&lt;b&gt;&amp;") && m.contains("href=\"https://example.org/?a&amp;b\""));
        assert!(!m.contains("datei.md"));
        assert!(pango::parse_markup(&m.replace("<a href=\"https://example.org/?a&amp;b\">", "").replace("</a>", ""), '\0').is_ok());
    }
}
