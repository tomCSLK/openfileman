//! Vorschaubereich rechts (Schritt 1.7, Entwurf „Hauptfenster“): Bild bzw. großes Symbol, Name, Typ und
//! Größe, „Öffnen“, „Öffnen mit ▾“ und Eigenschaften der Auswahl im aktiven Tab. Ohne Auswahl zeigt er den
//! Ordner selbst, bei mehreren markierten Einträgen Anzahl und Größe. Was Platte oder Netz braucht (Bild,
//! Eigenschaften, Inhalt eines Ordners), läuft im Hintergrund; eine andere Auswahl bricht es ab.

use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::time::Duration;

use adw::prelude::*;
use dm_core::{Category, Entry};
use dm_i18n::tr;
use gtk::{gdk, gdk_pixbuf, gio, glib};

use crate::thumbs::{IMAGE_MAX_BYTES, Pixels};
use crate::{format, icons, thumbs};

/// Breite wie im Entwurf
pub const WIDTH: i32 = 300;
/// Platz für das Bild (Breite ohne Innenabstand) und seine größte Höhe
const ART_W: i32 = WIDTH - 32;
const ART_H: i32 = 300;
/// Wartezeit vor dem Lesen eines Bildes (beim schnellen Blättern mit den Pfeiltasten)
const IMAGE_DELAY: Duration = Duration::from_millis(80);
const INFO_ATTRS: &str = "standard::is-symlink,standard::symlink-target,time::modified,time::created,unix::mode,owner::user";

/// Was der Bereich zeigen soll.
pub enum Selection {
    /// Nichts markiert: der Ordner selbst, mit der Anzahl der angezeigten Einträge
    Folder { file: gio::File, name: String, count: u32 },
    One { file: gio::File, entry: Entry },
    Many { count: u32, bytes: u64 },
}

type OpenFn = Rc<dyn Fn(gio::File, bool)>;

/// Zeilen unter „Eigenschaften“, nach und nach gefüllt (manches kommt aus dem Hintergrund).
#[derive(Default)]
pub(crate) struct Facts {
    pub kind: String,
    pub size: String,
    pub content: String,
    pub dims: String,
    pub modified: String,
    pub created: String,
    pub place: String,
    pub target: String,
    pub rights: String,
    /// Papierkorb: Ursprungsort und Löschdatum
    pub origin: String,
    pub deleted: String,
}

impl Facts {
    /// Zeilen mit Inhalt; `kind_and_created`: auch Typ und Erstellt (die Schnellansicht lässt sie weg).
    pub fn rows(&self, kind_and_created: bool) -> Vec<(String, &str)> {
        let (kind, created) = if kind_and_created { (self.kind.as_str(), self.created.as_str()) } else { ("", "") };
        [
            (tr!("field-origin"), self.origin.as_str()),
            (tr!("field-deleted"), self.deleted.as_str()),
            (tr!("field-type"), kind),
            (tr!("field-size"), self.size.as_str()),
            (tr!("field-content"), self.content.as_str()),
            (tr!("field-dimensions"), self.dims.as_str()),
            (tr!("field-modified"), self.modified.as_str()),
            (tr!("field-created"), created),
            (tr!("field-place"), self.place.as_str()),
            (tr!("field-target"), self.target.as_str()),
            (tr!("field-rights"), self.rights.as_str()),
        ]
        .into_iter()
        .filter(|(_, v)| !v.is_empty())
        .collect()
    }
}

impl Facts {
    /// Was schon ohne Zugriff auf die Datei bekannt ist.
    pub fn of(file: &gio::File, entry: &Entry) -> Self {
        let dir = entry.is_dir();
        Self {
            kind: format!("{} ({})", format::kind(entry), entry.content_type),
            size: match entry.size {
                _ if dir => String::new(),
                n if n < 1000 => glib::format_size(n).to_string(),
                n => tr!("preview-size", size = glib::format_size(n).as_str(), bytes = grouped(n)),
            },
            modified: format::modified(entry.mtime),
            // Die Ablage des Papierkorbs auf der Platte sagt niemandem etwas
            place: if entry.trashed.is_some() { String::new() } else { file.parent().map(|p| place_of(&p)).unwrap_or_default() },
            origin: format::origin(entry),
            deleted: format::deleted(entry),
            ..Self::default()
        }
    }

    /// Erstellt, Rechte, Verknüpfungsziel (und wenn noch leer: Geändert) aus [`query_info`].
    pub fn add_info(&mut self, info: &gio::FileInfo) {
        if self.modified.is_empty()
            && let Some(t) = info.modification_date_time()
        {
            self.modified = format::modified(t.to_unix());
        }
        if let Some(t) = info.creation_date_time() {
            self.created = format::modified(t.to_unix());
        }
        if info.has_attribute("standard::is-symlink") && info.is_symlink() {
            self.target = info.symlink_target().map(|p| p.display().to_string()).unwrap_or_default();
        }
        if info.has_attribute("unix::mode") {
            let mode = info.attribute_uint32("unix::mode");
            let user = info.attribute_string("owner::user").map(|u| u.to_string()).unwrap_or_default();
            self.rights = if user.is_empty() { rights(mode) } else { format!("{} · {user}", rights(mode)) };
        }
    }
}

/// Eigenschaften im Hintergrund lesen. Einem Link folgen (Rechte und Zeiten des Ziels, wie Größe und Typ in der
/// Liste); dass es ein Link ist und wohin er zeigt, meldet GIO trotzdem.
pub(crate) async fn query_info(file: &gio::File, cancel: &gio::Cancellable) -> Option<gio::FileInfo> {
    let fut = file.query_info_future(INFO_ATTRS, gio::FileQueryInfoFlags::NONE, glib::Priority::DEFAULT);
    gio::CancellableFuture::new(fut, cancel.clone()).await.ok()?.ok()
}

/// Inhalt eines Ordners (ohne Unterordner).
#[derive(Clone, Copy, Default)]
pub(crate) struct Children {
    pub files: u32,
    pub dirs: u32,
    pub hidden: u32,
}

/// Inhalt zählen, nur lokal (im Netz wäre das zu teuer).
pub(crate) async fn count_children(file: &gio::File) -> Option<Children> {
    let path = file.path().filter(|_| file.has_uri_scheme("file"))?;
    gio::spawn_blocking(move || {
        let mut c = Children::default();
        for de in std::fs::read_dir(path).ok()?.flatten() {
            let n = de.file_name();
            let n = n.to_string_lossy();
            if n.starts_with('.') || n.ends_with('~') {
                c.hidden += 1;
            } else if de.file_type().is_ok_and(|t| t.is_dir() || t.is_symlink() && de.path().is_dir()) {
                c.dirs += 1;
            } else {
                c.files += 1;
            }
        }
        Some(c)
    })
    .await
    .ok()?
}

/// Bild aus dem Hintergrund: Pixel (schon verkleinert) und die Abmessungen des Originals.
pub(crate) struct Decoded {
    pub pixels: Pixels,
    /// Original in Anzeigelage (nach EXIF-Drehung)
    pub original: (i32, i32),
}

pub struct Preview {
    pub root: gtk::ScrolledWindow,
    art: gtk::Box,
    picture: gtk::Picture,
    icon: gtk::Image,
    name: gtk::Label,
    sub: gtk::Label,
    buttons: gtk::Box,
    /// Papierkorb: „Wiederherstellen“ statt „Öffnen“
    restore: gtk::Button,
    open: gtk::Button,
    open_with: gtk::MenuButton,
    caption: gtk::Label,
    props: gtk::Grid,
    facts: RefCell<Facts>,
    /// Was gerade gezeigt wird (Ort, Stand), damit gleiche Auswahl nichts neu lädt
    shown: RefCell<Option<String>>,
    generation: Cell<u64>,
    cancel: RefCell<Option<gio::Cancellable>>,
    /// Ziel von „Öffnen“ und „Öffnen mit“: Datei, Ordner?, MIME-Typ
    current: RefCell<Option<(gio::File, bool, String)>>,
    category: Cell<Option<Category>>,
    on_open: RefCell<Option<OpenFn>>,
    /// Auswahldialog (10.1): nur ansehen
    plain: Cell<bool>,
    /// Dort statt der Tabelle: Maße bzw. Inhalt, darunter das Datum
    note: gtk::Label,
    /// Breite für das Bild
    art_w: Cell<i32>,
    notify: Rc<dyn Fn(&str)>,
}

impl Preview {
    pub fn new(notify: impl Fn(&str) + 'static) -> Rc<Self> {
        // Das Bild bekommt genau seine Anzeigegröße; die waagerechte Hülle hält es dabei mittig und
        // verhindert, dass GTK kleine Bilder auf die volle Breite aufzieht.
        let picture = gtk::Picture::builder().content_fit(gtk::ContentFit::Fill).can_shrink(true).build();
        picture.set_overflow(gtk::Overflow::Hidden);
        let frame = gtk::Box::builder().halign(gtk::Align::Center).build();
        frame.append(&picture);
        let icon = gtk::Image::builder().pixel_size(96).halign(gtk::Align::Center).valign(gtk::Align::Center).vexpand(true).build();
        let art = gtk::Box::new(gtk::Orientation::Vertical, 0);
        art.add_css_class("dm-preview-art");
        // Nicht nach oben weitergeben: sonst füllt die Fläche die ganze Höhe des Bereichs
        art.set_vexpand(false);
        art.append(&frame);
        art.append(&icon);

        let name = gtk::Label::builder().xalign(0.0).wrap(true).wrap_mode(gtk::pango::WrapMode::WordChar).build();
        name.add_css_class("dm-pv-name");
        let sub = gtk::Label::builder().xalign(0.0).wrap(true).build();
        sub.add_css_class("dm-pv-dim");
        let head = gtk::Box::new(gtk::Orientation::Vertical, 2);
        head.append(&name);
        head.append(&sub);
        let note = gtk::Label::builder().xalign(0.0).wrap(true).visible(false).build();
        note.add_css_class("dm-pv-dim");
        head.append(&note);

        let open = gtk::Button::with_label(&tr!("action-open"));
        open.add_css_class("suggested-action");
        open.add_css_class("dm-pv-btn");
        open.set_hexpand(true);
        let open_with = gtk::MenuButton::builder().label(tr!("action-open-with")).always_show_arrow(true).hexpand(true).build();
        open_with.add_css_class("dm-pv-btn");
        let buttons = gtk::Box::new(gtk::Orientation::Horizontal, 8);
        buttons.set_homogeneous(true);
        buttons.append(&open);
        buttons.append(&open_with);

        let inner = gtk::Box::builder().spacing(8).halign(gtk::Align::Center).build();
        inner.append(&icons::widget(icons::draw::RESTORE, 16, 1.8));
        inner.append(&gtk::Label::new(Some(&tr!("action-restore"))));
        let restore = gtk::Button::builder().child(&inner).action_name("win.restore").visible(false).build();
        restore.add_css_class("suggested-action");
        restore.add_css_class("dm-pv-btn");

        let caption = gtk::Label::builder().label(tr!("action-properties")).xalign(0.0).build();
        caption.add_css_class("dm-pv-caption");
        let props = gtk::Grid::builder().row_spacing(8).column_spacing(10).build();

        let content = gtk::Box::new(gtk::Orientation::Vertical, 12);
        content.add_css_class("dm-preview-content");
        for w in [art.upcast_ref::<gtk::Widget>(), head.upcast_ref(), buttons.upcast_ref(), restore.upcast_ref(), caption.upcast_ref(), props.upcast_ref()] {
            content.append(w);
        }
        let root = gtk::ScrolledWindow::builder()
            .child(&content)
            .hscrollbar_policy(gtk::PolicyType::Never)
            .width_request(WIDTH)
            .hexpand(false)
            .build();
        root.add_css_class("dm-preview");

        let this = Rc::new(Self {
            root,
            art,
            picture,
            icon,
            name,
            sub,
            buttons,
            restore,
            open: open.clone(),
            open_with,
            caption,
            props,
            facts: RefCell::default(),
            shown: RefCell::new(None),
            generation: Cell::new(0),
            cancel: RefCell::new(None),
            current: RefCell::new(None),
            category: Cell::new(None),
            on_open: RefCell::new(None),
            plain: Cell::new(false),
            note,
            art_w: Cell::new(ART_W),
            notify: Rc::new(notify),
        });

        let w = Rc::downgrade(&this);
        open.connect_clicked(move |_| {
            let Some(s) = w.upgrade() else { return };
            let Some((file, dir, _)) = s.current.borrow().clone() else { return };
            let cb = s.on_open.borrow().clone();
            if let Some(cb) = cb {
                cb(file, dir);
            }
        });
        let w = Rc::downgrade(&this);
        this.open_with.set_create_popup_func(move |mb| {
            if let Some(s) = w.upgrade() {
                let target = s.current.borrow().clone().map(|(f, _, mime)| (f, mime));
                mb.set_popover(Some(&apps_popover(target, &s.root, &s.notify)));
            }
        });
        let w = Rc::downgrade(&this);
        adw::StyleManager::default().connect_dark_notify(move |_| {
            if let Some(s) = w.upgrade()
                && let Some(c) = s.category.get()
            {
                s.set_icon(c);
            }
        });
        this
    }

    /// „Öffnen“: Ordner im Tab öffnen bzw. Datei mit der Standardanwendung (setzt das Fenster).
    pub fn connect_open(&self, f: impl Fn(gio::File, bool) + 'static) {
        *self.on_open.borrow_mut() = Some(Rc::new(f));
    }

    /// Schmale Form für den Auswahldialog, ohne „Öffnen“ und „Öffnen mit“.
    pub fn set_plain(&self, width: i32) {
        self.plain.set(true);
        self.props.set_visible(false);
        // Innenabstand wie in `.dm-preview.plain`, dazu die Trennlinie
        self.art_w.set(width - 29);
        self.root.set_width_request(width);
        self.root.add_css_class("plain");
    }

    /// Ein- oder ausgeblendet; ausgeblendet lädt er nichts.
    pub fn set_active(&self, on: bool) {
        self.root.set_visible(on);
        if !on {
            self.stop();
            self.shown.replace(None);
        }
    }

    pub fn is_active(&self) -> bool {
        self.root.is_visible()
    }

    /// Beim nächsten `show` neu lesen, auch wenn die Auswahl gleich ist (z. B. nach geänderten Rechten).
    pub fn invalidate(&self) {
        self.shown.replace(None);
    }

    fn stop(&self) {
        self.generation.set(self.generation.get() + 1);
        if let Some(c) = self.cancel.take() {
            c.cancel();
        }
        thumbs::cancel(&self.root);
    }

    /// Auswahl zeigen. Gleiche Auswahl in gleichem Stand: nichts zu tun.
    pub fn show(self: &Rc<Self>, sel: Selection) {
        if !self.is_active() {
            return;
        }
        let key = match &sel {
            Selection::Folder { file, .. } => format!("d {}", file.uri()),
            Selection::One { file, entry } => format!("1 {} {} {}", file.uri(), entry.mtime, entry.size),
            Selection::Many { count, bytes } => format!("n {count} {bytes}"),
        };
        if let Selection::Folder { count, .. } = &sel {
            // Die Anzahl wächst beim Laden; dafür nicht alles neu
            self.sub.set_text(&tr!("preview-folder", items = elements(*count)));
        }
        if self.shown.borrow().as_deref() == Some(key.as_str()) {
            return;
        }
        self.shown.replace(Some(key));
        self.stop();
        let cancel = gio::Cancellable::new();
        self.cancel.replace(Some(cancel.clone()));
        let generation = self.generation.get();
        self.picture.set_paintable(None::<&gdk::Paintable>);
        self.picture.set_visible(false);
        self.facts.replace(Facts::default());
        self.restore.set_visible(matches!(&sel, Selection::One { entry, .. } if entry.trashed.is_some()));

        match sel {
            Selection::Many { count, bytes } => {
                self.current.replace(None);
                self.set_icon(Category::Other);
                self.name.set_text(&tr!("preview-selected", n = count));
                self.sub.set_text(&if bytes > 0 { tr!("preview-total", size = glib::format_size(bytes).as_str()) } else { String::new() });
                self.sub.set_visible(bytes > 0);
                self.buttons.set_visible(false);
            }
            Selection::Folder { file, name, count } => {
                self.current.replace(None);
                self.set_icon(Category::Folder);
                self.name.set_text(&name);
                self.sub.set_text(&tr!("preview-folder", items = elements(count)));
                self.sub.set_visible(true);
                self.buttons.set_visible(false);
                if !file.has_uri_scheme("trash") {
                    self.facts.borrow_mut().place = place_of(&file);
                }
                self.query_info(&file, generation, &cancel);
            }
            Selection::One { file, entry } => {
                let dir = entry.is_dir();
                let category = Category::of(&entry);
                self.current.replace(Some((file.clone(), dir, entry.content_type.clone())));
                self.set_icon(category);
                self.name.set_text(&entry.display);
                let kind = format::kind(&entry);
                self.sub.set_text(&if dir { kind.clone() } else { format!("{kind} · {}", glib::format_size(entry.size)) });
                self.sub.set_visible(true);
                self.buttons.set_visible(entry.trashed.is_none() && !self.plain.get());
                self.open.set_label(&tr!("action-open"));
                if !dir {
                    self.find_program(&file, entry.size, generation);
                }
                self.facts.replace(Facts::of(&file, &entry));
                self.query_info(&file, generation, &cancel);
                if dir {
                    self.count_children(&file, generation);
                } else if entry.content_type.starts_with("image/") && entry.size <= IMAGE_MAX_BYTES {
                    self.load_image(&file, entry, generation, &cancel);
                } else {
                    self.load_thumb(&file, entry, generation);
                }
            }
        }
        self.render_facts();
    }

    fn set_icon(&self, category: Category) {
        self.category.set(Some(category));
        self.icon.set_paintable(icons::file_sized(category, adw::StyleManager::default().is_dark(), 192).as_ref());
        self.icon.set_visible(true);
        self.art.add_css_class("icon");
    }

    fn render_facts(&self) {
        while let Some(c) = self.props.first_child() {
            self.props.remove(&c);
        }
        let facts = self.facts.borrow();
        if self.plain.get() {
            let parts: Vec<&str> =
                [&facts.dims, &facts.content, &facts.modified].into_iter().map(String::as_str).filter(|t| !t.is_empty()).collect();
            self.note.set_text(&parts.join("\n"));
            self.note.set_visible(!parts.is_empty());
            self.caption.set_visible(false);
            return;
        }
        let rows = facts.rows(true);
        self.caption.set_visible(!rows.is_empty());
        for (i, (k, v)) in rows.into_iter().enumerate() {
            let key = gtk::Label::builder().label(k).xalign(0.0).yalign(0.0).width_request(crate::access::scaled(92)).build();
            key.add_css_class("dm-pv-dim");
            let value = gtk::Label::builder()
                .label(v)
                .xalign(0.0)
                .wrap(true)
                .wrap_mode(gtk::pango::WrapMode::WordChar)
                .hexpand(true)
                .build();
            self.props.attach(&key, 0, i as i32, 1, 1);
            self.props.attach(&value, 1, i as i32, 1, 1);
        }
    }

    /// Eigenschaften nachreichen, die erst gelesen werden müssen.
    fn query_info(self: &Rc<Self>, file: &gio::File, generation: u64, cancel: &gio::Cancellable) {
        let w = Rc::downgrade(self);
        let (file, cancel) = (file.clone(), cancel.clone());
        glib::spawn_future_local(async move {
            let info = query_info(&file, &cancel).await;
            let (Some(s), Some(info)) = (w.upgrade().filter(|s| s.generation.get() == generation), info) else { return };
            s.facts.borrow_mut().add_info(&info);
            s.render_facts();
        });
    }

    /// Ausführbares Programm: „Ausführen“ statt „Öffnen“, und der Typ heißt „Programm“ (aus dem Namen allein ist
    /// er nicht zu erkennen).
    fn find_program(self: &Rc<Self>, file: &gio::File, size: u64, generation: u64) {
        let w = Rc::downgrade(self);
        let file = file.clone();
        glib::spawn_future_local(async move {
            let found = crate::launch::detect(&file).await;
            let Some(s) = w.upgrade() else { return };
            if s.generation.get() != generation || found != Some(crate::launch::Program::Binary) {
                return;
            }
            s.open.set_label(&tr!("action-run"));
            s.sub.set_text(&tr!("preview-program", size = glib::format_size(size).as_str()));
            s.facts.borrow_mut().kind = tr!("preview-program-kind");
            s.render_facts();
        });
    }

    /// Inhalt eines markierten Ordners.
    fn count_children(self: &Rc<Self>, file: &gio::File, generation: u64) {
        let (w, file) = (Rc::downgrade(self), file.clone());
        glib::spawn_future_local(async move {
            let counted = count_children(&file).await;
            let (Some(s), Some(c)) = (w.upgrade().filter(|s| s.generation.get() == generation), counted) else { return };
            let shown = elements(c.files + c.dirs);
            s.facts.borrow_mut().content =
                if c.hidden == 0 { shown } else { tr!("preview-hidden-too", items = shown, n = c.hidden) };
            s.render_facts();
        });
    }

    /// Bild im Hintergrund lesen, schon beim Dekodieren verkleinert (doppelte Auflösung für scharfe
    /// Darstellung), EXIF-Drehung beachtet. Fehler: es bleibt beim Symbol.
    fn load_image(self: &Rc<Self>, file: &gio::File, entry: Entry, generation: u64, cancel: &gio::Cancellable) {
        let w = Rc::downgrade(self);
        let file = file.clone();
        let uri = file.uri().to_string();
        let cancel = cancel.clone();
        glib::timeout_add_local_once(IMAGE_DELAY, move || {
            let Some(s) = w.upgrade() else { return };
            if s.generation.get() != generation {
                return;
            }
            let w = Rc::downgrade(&s);
            let width = s.art_w.get();
            glib::spawn_future_local(async move {
                let decoded = gio::spawn_blocking(move || decode(&uri, (2 * width, 2 * ART_H), &cancel)).await;
                let Some(s) = w.upgrade().filter(|s| s.generation.get() == generation) else { return };
                match decoded {
                    Ok(Ok(d)) => s.set_image(d),
                    // Format, das hier nicht lesbar ist (z. B. Kamera-Rohdaten)
                    _ => s.load_thumb(&file, entry, generation),
                }
            });
        });
    }

    /// Alles außer Bildern (PDF, Video, Schrift …): Vorschaubild des Systems, wenn es eins gibt.
    fn load_thumb(self: &Rc<Self>, file: &gio::File, entry: Entry, generation: u64) {
        let (w, file) = (Rc::downgrade(self), file.clone());
        glib::timeout_add_local_once(IMAGE_DELAY, move || {
            let Some(s) = w.upgrade().filter(|s| s.generation.get() == generation) else { return };
            let w = w.clone();
            thumbs::request(&s.root, &file, &entry, (s.art_w.get(), ART_H), move |t| {
                if let Some(s) = w.upgrade().filter(|s| s.generation.get() == generation) {
                    let scale = s.root.scale_factor().max(1);
                    s.show_picture(t, (t.width() / scale, t.height() / scale));
                }
            });
        });
    }

    fn set_image(&self, d: Decoded) {
        let (ow, oh) = d.original;
        self.show_picture(&d.pixels.texture(), (ow, oh));
        self.facts.borrow_mut().dims = tr!("preview-pixels", width = ow.to_string(), height = oh.to_string());
        self.render_facts();
    }

    /// Bild statt Symbol; `original` bestimmt die größte Anzeigegröße (nie vergrößert).
    fn show_picture(&self, texture: &gdk::Texture, (ow, oh): (i32, i32)) {
        let scale = (f64::from(self.art_w.get()) / ow as f64).min(ART_H as f64 / oh as f64).min(1.0);
        let (dw, dh) = ((ow as f64 * scale).round().max(1.0) as i32, (oh as f64 * scale).round().max(1.0) as i32);
        self.picture.set_size_request(dw, dh);
        // Runde Ecken nur bei Bildern, die groß genug sind (ein kleines Symbol würde sonst zum Kreis)
        if dw.min(dh) >= 64 {
            self.picture.add_css_class("dm-round");
        } else {
            self.picture.remove_css_class("dm-round");
        }
        self.picture.set_paintable(Some(texture));
        self.picture.set_visible(true);
        self.icon.set_visible(false);
        self.art.remove_css_class("icon");
    }
}

/// Anwendungen für „Öffnen mit“: empfohlene, darunter die übrigen, die den Typ können.
pub(crate) fn apps_popover(
    target: Option<(gio::File, String)>,
    root: &impl IsA<gtk::Widget>,
    notify: &Rc<dyn Fn(&str)>,
) -> gtk::Popover {
    let popover = gtk::Popover::new();
    popover.add_css_class("menu");
    let list = gtk::Box::new(gtk::Orientation::Vertical, 0);
    list.set_margin_top(4);
    list.set_margin_bottom(4);
    popover.set_child(Some(&list));
    let Some((file, mime)) = target else { return popover };
    // Manche Programme haben mehrere Startdateien mit gleichem Namen (z. B. Browser): nur einmal zeigen
    let mut seen = std::collections::HashSet::new();
    let mut once = |apps: Vec<gio::AppInfo>| -> Vec<gio::AppInfo> {
        apps.into_iter().filter(|a| seen.insert(a.display_name().to_string())).collect()
    };
    let recommended = once(gio::AppInfo::recommended_for_type(&mime));
    let others = once(gio::AppInfo::all_for_type(&mime));
    if recommended.is_empty() && others.is_empty() {
        let l = gtk::Label::new(Some(&tr!("preview-no-app")));
        l.add_css_class("dm-pv-dim");
        l.set_margin_start(12);
        l.set_margin_end(12);
        l.set_margin_top(6);
        l.set_margin_bottom(6);
        list.append(&l);
    }
    for (i, group) in [recommended, others].into_iter().enumerate() {
        if i == 1 && !group.is_empty() && list.first_child().is_some() {
            list.append(&gtk::Separator::new(gtk::Orientation::Horizontal));
        }
        for app in group {
            let row = gtk::Box::new(gtk::Orientation::Horizontal, 10);
            if let Some(icon) = app.icon() {
                let img = gtk::Image::from_gicon(&icon);
                img.set_pixel_size(16);
                row.append(&img);
            }
            row.append(&gtk::Label::new(Some(&app.display_name())));
            let button = gtk::Button::builder().child(&row).build();
            button.add_css_class("flat");
            let (file, pop, notify) = (file.clone(), popover.downgrade(), notify.clone());
            button.connect_clicked(move |b| {
                if let Some(p) = pop.upgrade() {
                    p.popdown();
                }
                if let Err(e) = crate::launch::launch(&app, std::slice::from_ref(&file), b) {
                    notify(&e);
                }
            });
            list.append(&button);
        }
    }
    // Alle Anwendungen, und eine davon als Standard festlegen
    list.append(&gtk::Separator::new(gtk::Orientation::Horizontal));
    let button = gtk::Button::builder()
        .child(&gtk::Label::builder().label(tr!("action-other-app")).xalign(0.0).build())
        .build();
    button.add_css_class("flat");
    let (pop, notify, root) = (popover.downgrade(), notify.clone(), root.upcast_ref::<gtk::Widget>().clone());
    button.connect_clicked(move |_| {
        if let Some(p) = pop.upgrade() {
            p.popdown();
        }
        crate::openwith::choose(&root, vec![file.clone()], notify.clone());
    });
    list.append(&button);
    popover
}

/// Bild lesen, gleich beim Dekodieren auf höchstens `space` Pixel verkleinert, EXIF-Drehung beachtet.
pub(crate) fn decode(uri: &str, space: (i32, i32), cancel: &gio::Cancellable) -> Result<Decoded, String> {
    let err = |e: glib::Error| e.message().to_string();
    let stream = gio::File::for_uri(uri).read(Some(cancel)).map_err(err)?;
    let loader = gdk_pixbuf::PixbufLoader::new();
    let original = Rc::new(Cell::new((0, 0)));
    let o = original.clone();
    loader.connect_size_prepared(move |l, w, h| {
        o.set((w, h));
        let s = (space.0 as f64 / w as f64).min(space.1 as f64 / h as f64);
        if s < 1.0 {
            l.set_size(((w as f64 * s).round() as i32).max(1), ((h as f64 * s).round() as i32).max(1));
        }
    });
    loop {
        let chunk = stream.read_bytes(256 * 1024, Some(cancel)).map_err(err)?;
        if chunk.is_empty() {
            break;
        }
        loader.write_bytes(&chunk).map_err(err)?;
    }
    loader.close().map_err(err)?;
    let pb = loader.pixbuf().ok_or_else(|| "kein Bild".to_string())?;
    let turned = pb.option("orientation").is_some_and(|o| matches!(o.as_str(), "5" | "6" | "7" | "8"));
    let pb = pb.apply_embedded_orientation().unwrap_or(pb);
    let (w, h) = original.get();
    Ok(Decoded {
        pixels: Pixels::new(&pb),
        original: if turned { (h, w) } else { (w, h) },
    })
}

pub(crate) fn elements(n: u32) -> String {
    tr!("count-items", n = n)
}

/// 2516482 → „2 516 482“ (schmale Leerzeichen wie im Entwurf)
pub(crate) fn grouped(n: u64) -> String {
    let s = n.to_string();
    let mut out = String::new();
    for (i, c) in s.chars().enumerate() {
        if i > 0 && (s.len() - i).is_multiple_of(3) {
            out.push('\u{202F}');
        }
        out.push(c);
    }
    out
}

/// `rwxr-xr-x` aus dem Unix-Modus
pub(crate) fn rights(mode: u32) -> String {
    let mut s = String::with_capacity(9);
    for shift in [6, 3, 0] {
        let b = (mode >> shift) & 7;
        s.push(if b & 4 != 0 { 'r' } else { '-' });
        s.push(if b & 2 != 0 { 'w' } else { '-' });
        s.push(if b & 1 != 0 { 'x' } else { '-' });
    }
    s
}

/// Ort für die Anzeige: lokal mit `~` für den Persönlichen Ordner, sonst wie in der Pfadleiste.
pub(crate) fn place_of(dir: &gio::File) -> String {
    if let Some(p) = dir.path().filter(|_| dir.has_uri_scheme("file")) {
        let home = glib::home_dir();
        if let Ok(rest) = p.strip_prefix(&home) {
            return if rest.as_os_str().is_empty() { "~".into() } else { format!("~/{}", rest.display()) };
        }
        return p.display().to_string();
    }
    dir.parse_name().to_string()
}
