//! Vorschaubilder in der Oberfläche (Schritt 5.1): Wer ein Bild zeigen will (Kachel, Vorschaubereich), meldet sich
//! mit [`request`] an und bekommt es nachgereicht; [`cancel`] meldet ab. Nachsehen, Erzeugen und Verkleinern laufen
//! im Hintergrund, Sichtbares zuerst. Ablage und Sandbox: [`dm_core::thumbs`].
//!
//! Von Netzlaufwerken wird nichts erzeugt (dafür müsste jede Datei übertragen werden), vorhandene Bilder werden
//! gezeigt.

use std::cell::{Cell, RefCell};
use std::collections::{HashMap, HashSet, VecDeque};
use std::os::unix::fs::{DirBuilderExt, MetadataExt, PermissionsExt};
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::Arc;
use std::time::{Duration, SystemTime};

use adw::prelude::*;
use dm_core::thumbs::{self as store, MakeError, Registry};
use dm_core::{Entry, Kind};
use gtk::{gdk, gdk_pixbuf, gio, glib};

use crate::settings::Thumbs;

/// Gleichzeitig in der Ablage nachsehen bzw. neue Bilder erzeugen
const LOOKUPS: usize = 4;
const MAKERS: usize = 4;
/// So viele Bilder bleiben im Speicher (je höchstens einige 100 KB)
const KEEP: usize = 600;
/// Größere Bilddateien bleiben beim Symbol (wie im Vorschaubereich)
pub const IMAGE_MAX_BYTES: u64 = 128 * 1024 * 1024;
/// Eine Datei, die gerade erst geschrieben wurde, kommt später dran (Download, Kopie)
const SETTLE: Duration = Duration::from_secs(2);

/// Pixel aus dem Hintergrund, schon verkleinert.
pub struct Pixels {
    pub bytes: glib::Bytes,
    pub width: i32,
    pub height: i32,
    pub stride: usize,
    pub alpha: bool,
}

impl Pixels {
    pub fn new(pb: &gdk_pixbuf::Pixbuf) -> Self {
        Self {
            bytes: pb.read_pixel_bytes(),
            width: pb.width(),
            height: pb.height(),
            stride: pb.rowstride() as usize,
            alpha: pb.has_alpha(),
        }
    }

    pub fn texture(&self) -> gdk::Texture {
        let format = if self.alpha { gdk::MemoryFormat::R8g8b8a8 } else { gdk::MemoryFormat::R8g8b8 };
        gdk::MemoryTexture::new(self.width, self.height, format, &self.bytes, self.stride).upcast()
    }
}

#[derive(Clone, PartialEq, Eq, Hash)]
struct Key {
    uri: String,
    mtime: i64,
    size: u64,
    /// Platz in Gerätepixeln
    space: (i32, i32),
    /// Weißer Grund (Schriftproben sind schwarz auf durchsichtig, im dunklen Modus sonst unsichtbar)
    paper: bool,
}

type Done = Rc<dyn Fn(&gdk::Texture)>;

struct Waiter {
    owner: usize,
    widget: glib::WeakRef<gtk::Widget>,
    done: Done,
}

struct Job {
    path: Option<PathBuf>,
    content_type: String,
    waiters: Vec<Waiter>,
}

#[derive(Default)]
struct Service {
    jobs: HashMap<Key, Job>,
    owners: HashMap<usize, Key>,
    lookup: VecDeque<Key>,
    make: VecDeque<Key>,
    looking: usize,
    making: usize,
    /// Fertige Bilder, zuletzt benutzte hinten
    ready: HashMap<Key, (gdk::Texture, u64)>,
    clock: u64,
    /// Daraus wird kein Bild (in dieser Sitzung nicht noch einmal nachsehen)
    failed: HashSet<Key>,
    pumping: bool,
}

thread_local! {
    static SERVICE: RefCell<Service> = RefCell::default();
    static REGISTRY: RefCell<Option<Arc<Registry>>> = const { RefCell::new(None) };
}

/// Eingetragene Programme; abgeschaltete Dateitypen nach der GNOME-Einstellung „thumbnailers“.
fn registry() -> Arc<Registry> {
    REGISTRY.with_borrow_mut(|r| {
        r.get_or_insert_with(|| {
            let mut dirs = vec![glib::user_data_dir()];
            dirs.extend(glib::system_data_dirs());
            let schema = "org.gnome.desktop.thumbnailers";
            let known = gio::SettingsSchemaSource::default().and_then(|s| s.lookup(schema, true)).is_some();
            let settings = known.then(|| gio::Settings::new(schema));
            if settings.as_ref().is_some_and(|s| s.boolean("disable-all")) {
                return Arc::default();
            }
            let disabled: Vec<String> =
                settings.map(|s| s.strv("disable").iter().map(|t| t.to_string()).collect()).unwrap_or_default();
            Arc::new(Registry::load(&dirs, &disabled))
        })
        .clone()
    })
}

fn owner_id(w: &gtk::Widget) -> usize {
    w.as_ptr() as usize
}

/// Vorschaubild für `entry` in höchstens `space` Pixeln (logisch) bestellen. `done` läuft sofort, wenn es im
/// Speicher liegt, sonst später oder (kein Bild möglich) nie. Je Widget gilt nur die letzte Bestellung.
pub fn request(owner: &impl IsA<gtk::Widget>, file: &gio::File, entry: &Entry, space: (i32, i32), done: impl Fn(&gdk::Texture) + 'static) {
    let owner = owner.upcast_ref::<gtk::Widget>();
    cancel(owner);
    let image = entry.content_type.starts_with("image/");
    let mode = crate::settings::get().thumbs;
    if mode == Thumbs::Never
        || entry.kind != Kind::File
        || entry.size == 0
        || image && entry.size > IMAGE_MAX_BYTES
        || registry().command(&entry.content_type).is_none()
    {
        return;
    }
    let scale = owner.scale_factor().max(1);
    let key = Key {
        uri: file.uri().into(),
        mtime: entry.mtime,
        size: entry.size,
        space: (space.0 * scale, space.1 * scale),
        paper: entry.content_type.contains("font"),
    };
    if let Some(t) = SERVICE.with_borrow_mut(|s| s.recall(&key)) {
        done(&t);
        return;
    }
    let queued = SERVICE.with_borrow_mut(|s| {
        if s.failed.contains(&key) {
            return false;
        }
        let waiter = Waiter { owner: owner_id(owner), widget: owner.downgrade(), done: Rc::new(done) };
        s.owners.insert(waiter.owner, key.clone());
        match s.jobs.get_mut(&key) {
            Some(j) => j.waiters.push(waiter),
            None => {
                // Netzorte (smb://…) zeigt gvfs auch als Dateien; erzeugt wird dort nur auf Wunsch
                let path = file.path().filter(|_| mode == Thumbs::Everywhere || file.has_uri_scheme("file"));
                s.jobs.insert(key.clone(), Job { path, content_type: entry.content_type.clone(), waiters: vec![waiter] });
                s.lookup.push_back(key);
            }
        }
        true
    });
    if queued {
        pump();
    }
}

/// Bestellung eines Widgets zurücknehmen; was noch nicht begonnen hat, entfällt.
pub fn cancel(owner: &impl IsA<gtk::Widget>) {
    let id = owner_id(owner.upcast_ref());
    SERVICE.with_borrow_mut(|s| {
        if let Some(key) = s.owners.remove(&id)
            && let Some(job) = s.jobs.get_mut(&key)
        {
            job.waiters.retain(|w| w.owner != id);
        }
    });
}

/// Andere Einstellung „Vorschaubilder erzeugen“: was bisher keins bekam, darf es neu versuchen.
pub fn mode_changed() {
    SERVICE.with_borrow_mut(|s| s.failed.clear());
}

impl Service {
    fn recall(&mut self, key: &Key) -> Option<gdk::Texture> {
        self.clock += 1;
        let (t, used) = self.ready.get_mut(key)?;
        *used = self.clock;
        Some(t.clone())
    }

    fn keep(&mut self, key: Key, texture: gdk::Texture) {
        if self.ready.len() >= KEEP {
            let mut ages: Vec<u64> = self.ready.values().map(|(_, used)| *used).collect();
            ages.sort_unstable();
            let limit = ages[KEEP / 4];
            self.ready.retain(|_, (_, used)| *used > limit);
        }
        self.clock += 1;
        self.ready.insert(key, (texture, self.clock));
    }

    /// Nächster Auftrag, Sichtbares zuerst. Erzeugt wird sonst nur noch eine Seite voraus: GTK bereitet Hunderte
    /// Zellen außerhalb vor, die warten bis zum Scrollen. Aufträge, auf die niemand mehr wartet, entfallen dabei.
    fn next(&mut self, make: bool) -> Option<(Key, Option<PathBuf>, String)> {
        let Self { jobs, lookup, make: makes, .. } = self;
        let queue = if make { makes } else { lookup };
        queue.retain(|k| match jobs.get(k) {
            Some(j) if j.waiters.is_empty() => {
                jobs.remove(k);
                false
            }
            j => j.is_some(),
        });
        let near = |k: &Key, pages: f32| jobs[k].waiters.iter().any(|w| w.widget.upgrade().is_some_and(|w| in_view(&w, pages)));
        let pos = queue.iter().position(|k| near(k, 0.0)).or_else(|| {
            if make { queue.iter().position(|k| near(k, 1.0)) } else { Some(0) }
        })?;
        let key = queue.remove(pos)?;
        let job = &jobs[&key];
        Some((key, job.path.clone(), job.content_type.clone()))
    }
}

/// Zu sehen oder höchstens `pages` Seiten davon entfernt?
fn in_view(w: &gtk::Widget, pages: f32) -> bool {
    if !w.is_mapped() {
        return false;
    }
    let Some(outer) = w.ancestor(gtk::ScrolledWindow::static_type()) else { return true };
    let (ow, oh) = (outer.width() as f32, outer.height() as f32);
    w.compute_bounds(&outer).is_some_and(|b| {
        b.y() < oh * (1.0 + pages) && b.y() + b.height() > -oh * pages && b.x() < ow && b.x() + b.width() > 0.0
    })
}

/// Aufträge starten, sobald die Ansicht ihre Zellen angeordnet hat (vorher ist „sichtbar“ nicht bekannt).
///
/// Auch aufrufen, wenn anderes sichtbar wird (Scrollen, Größe, Tabwechsel).
pub fn pump() {
    let idle = SERVICE.with_borrow(|s| s.lookup.is_empty() && s.make.is_empty());
    if idle || SERVICE.with_borrow_mut(|s| std::mem::replace(&mut s.pumping, true)) {
        return;
    }
    glib::idle_add_local_once(|| {
        SERVICE.with_borrow_mut(|s| s.pumping = false);
        while let Some((key, path, _)) =
            SERVICE.with_borrow_mut(|s| if s.looking < LOOKUPS { s.next(false).inspect(|_| s.looking += 1) } else { None })
        {
            glib::spawn_future_local(async move {
                let k = key.clone();
                let p = path.clone();
                let found = gio::spawn_blocking(move || look_up(&k, p.as_deref())).await.unwrap_or(Found::Never);
                SERVICE.with_borrow_mut(|s| s.looking -= 1);
                match found {
                    Found::Ready(p) => finish(&key, Some(p)),
                    Found::Missing if path.is_some() => SERVICE.with_borrow_mut(|s| s.make.push_back(key)),
                    _ => finish(&key, None),
                }
                pump();
            });
        }
        while let Some((key, path, content_type)) =
            SERVICE.with_borrow_mut(|s| if s.making < MAKERS { s.next(true).inspect(|_| s.making += 1) } else { None })
        {
            let (Some(path), reg) = (path, registry()) else { continue };
            glib::spawn_future_local(async move {
                let age = SystemTime::UNIX_EPOCH + Duration::from_secs(key.mtime.max(0) as u64);
                if age.elapsed().is_ok_and(|a| a < SETTLE) {
                    SERVICE.with_borrow_mut(|s| s.making -= 1);
                    glib::timeout_future(SETTLE).await;
                    SERVICE.with_borrow_mut(|s| s.make.push_back(key));
                    pump();
                    return;
                }
                let k = key.clone();
                let everywhere = crate::settings::get().thumbs == Thumbs::Everywhere;
                let made = gio::spawn_blocking(move || {
                    reg.command(&content_type).and_then(|exec| make(exec, &k, &path, everywhere))
                })
                .await;
                SERVICE.with_borrow_mut(|s| s.making -= 1);
                finish(&key, made.ok().flatten());
                pump();
            });
        }
    });
}

/// Ergebnis an alle, die noch darauf warten; `None`: kein Bild möglich.
fn finish(key: &Key, pixels: Option<Pixels>) {
    let texture = pixels.map(|p| p.texture());
    let waiters = SERVICE.with_borrow_mut(|s| {
        match &texture {
            Some(t) => s.keep(key.clone(), t.clone()),
            None => {
                s.failed.insert(key.clone());
            }
        }
        let waiters = s.jobs.remove(key).map(|j| j.waiters).unwrap_or_default();
        for w in &waiters {
            s.owners.remove(&w.owner);
        }
        waiters
    });
    if let Some(t) = texture {
        for w in waiters.iter().filter(|w| w.widget.upgrade().is_some()) {
            (w.done)(&t);
        }
    }
}

// ─── Im Hintergrund ────────────────────────────────────────────────────────────────────────────────

enum Found {
    Ready(Pixels),
    Missing,
    Never,
}

fn root() -> PathBuf {
    glib::user_cache_dir().join("thumbnails")
}

/// Schon vorhandenes Vorschaubild einer Datei als PNG, ohne eines zu erzeugen. Im Hintergrund aufrufen.
pub fn stored(path: &Path, mtime: i64, px: u32) -> Option<PathBuf> {
    let uri = gio::File::for_path(path).uri().to_string();
    let key = Key { uri, mtime, size: 0, space: (px as i32, px as i32), paper: false };
    store::candidates(&root(), &key.uri, px).into_iter().find(|c| read_valid(c, &key).is_some())
}

fn look_up(key: &Key, path: Option<&Path>) -> Found {
    let root = root();
    // Im Ordner der Vorschaubilder selbst: nicht davon wieder Vorschaubilder anlegen
    if let Some(p) = path.filter(|p| p.starts_with(&root)) {
        return gdk_pixbuf::Pixbuf::from_file(p).map_or(Found::Never, |pb| Found::Ready(fit(pb, key)));
    }
    for c in store::candidates(&root, &key.uri, key.space.0.max(key.space.1) as u32) {
        if let Some(pb) = read_valid(&c, key) {
            return Found::Ready(fit(pb, key));
        }
    }
    if read_valid(&store::fail_marker(&root, &key.uri), key).is_some() { Found::Never } else { Found::Missing }
}

/// Bild aus der Ablage, wenn es zu diesem Stand der Datei gehört.
fn read_valid(png: &Path, key: &Key) -> Option<gdk_pixbuf::Pixbuf> {
    if !png.exists() {
        return None;
    }
    let pb = gdk_pixbuf::Pixbuf::from_file(png).ok()?;
    let mtime = pb.option("tEXt::Thumb::MTime")?;
    let same = mtime.parse::<i64>().is_ok_and(|m| m == key.mtime);
    (same && pb.option("tEXt::Thumb::URI").is_none_or(|u| u == key.uri)).then_some(pb)
}

/// Auf den Platz verkleinern, nie vergrößern.
fn fit(pb: gdk_pixbuf::Pixbuf, key: &Key) -> Pixels {
    let space = key.space;
    let pb = if key.paper && pb.has_alpha() {
        let (w, h) = (pb.width(), pb.height());
        pb.composite_color_simple(w, h, gdk_pixbuf::InterpType::Nearest, 255, 8, 0xffffff, 0xffffff).unwrap_or(pb)
    } else {
        pb
    };
    let (w, h) = (pb.width() as f64, pb.height() as f64);
    let s = (space.0 as f64 / w).min(space.1 as f64 / h);
    if s >= 1.0 {
        return Pixels::new(&pb);
    }
    let size = |v: f64| ((v * s).round() as i32).max(1);
    Pixels::new(&pb.scale_simple(size(w), size(h), gdk_pixbuf::InterpType::Bilinear).unwrap_or(pb))
}

fn make(exec: &str, key: &Key, path: &Path, everywhere: bool) -> Option<Pixels> {
    // Erst nach dem Ort fragen, dann die Datei: ein Netzlaufwerk könnte hängen
    if !everywhere && dm_core::index::on_network(path) {
        return None;
    }
    // Inzwischen geändert: dafür kommt eine eigene Bestellung mit dem neuen Stand
    if std::fs::metadata(path).ok()?.mtime() != key.mtime {
        return None;
    }
    let start = std::time::Instant::now();
    let root = root();
    let size = store::size_for(key.space.0.max(key.space.1) as u32);
    let made = store::make(exec, path, size);
    if std::env::var_os("DM_ZEIT").is_some() {
        let state = match &made {
            Ok(_) => "neu".to_string(),
            Err(MakeError::Unusable) => "kein Bild".into(),
            Err(MakeError::Setup(e)) => e.clone(),
        };
        eprintln!("Vorschaubild {}: {state}, {} ms", path.display(), start.elapsed().as_millis());
    }
    let picture = made.and_then(|m| gdk_pixbuf::Pixbuf::from_file(m.png()).map_err(|_| MakeError::Unusable));
    match picture {
        Ok(pb) => {
            // Manche Programme halten sich nicht an die Größe
            let limit = size as i32;
            let pb = if pb.width().max(pb.height()) > limit {
                let s = limit as f64 / pb.width().max(pb.height()) as f64;
                let side = |v: i32| ((v as f64 * s).round() as i32).max(1);
                pb.scale_simple(side(pb.width()), side(pb.height()), gdk_pixbuf::InterpType::Bilinear)?
            } else {
                pb
            };
            save(&pb, &store::target(&root, &key.uri, size), key);
            Some(fit(pb, key))
        }
        Err(MakeError::Unusable) => {
            if let Some(pb) = gdk_pixbuf::Pixbuf::new(gdk_pixbuf::Colorspace::Rgb, true, 8, 1, 1) {
                pb.fill(0);
                save(&pb, &store::fail_marker(&root, &key.uri), key);
            }
            None
        }
        Err(MakeError::Setup(_)) => None,
    }
}

/// Ablegen wie im Standard verlangt: Rechte 0700/0600, erst daneben schreiben, dann umbenennen. Klappt es nicht,
/// entsteht das Bild beim nächsten Mal neu.
fn save(pb: &gdk_pixbuf::Pixbuf, to: &Path, key: &Key) {
    let Some(dir) = to.parent() else { return };
    if std::fs::DirBuilder::new().recursive(true).mode(0o700).create(dir).is_err() {
        return;
    }
    let tmp = to.with_extension(format!("{}-neu", std::process::id()));
    let mtime = key.mtime.to_string();
    let texts = [("tEXt::Thumb::URI", key.uri.as_str()), ("tEXt::Thumb::MTime", mtime.as_str()), ("tEXt::Software", "openfileman")];
    let written = pb.savev(&tmp, "png", &texts).is_ok()
        && std::fs::set_permissions(&tmp, std::fs::Permissions::from_mode(0o600)).is_ok()
        && std::fs::rename(&tmp, to).is_ok();
    if !written {
        let _ = std::fs::remove_file(&tmp);
    }
}

// ─── Kachel ────────────────────────────────────────────────────────────────────────────────────────

/// Platz für das Bild in der Symbolansicht (Entwurf: 120 × 84, Ecken 6 px) und Größe des Symbols darin
pub const TILE: (i32, i32) = (120, 84);
const TILE_ICON: f32 = 64.0;
const TILE_RADIUS: f32 = 6.0;

mod imp {
    use gtk::subclass::prelude::*;
    use gtk::{graphene, gsk};

    use super::*;

    /// Zeichnet Symbol oder Vorschaubild in fester Größe: kommt ein Bild nach, muss nichts neu angeordnet werden.
    #[derive(Default)]
    pub struct Tile {
        pub texture: RefCell<Option<gdk::Texture>>,
        pub thumb: Cell<bool>,
        pub plain: Cell<bool>,
    }

    #[glib::object_subclass]
    impl ObjectSubclass for Tile {
        const NAME: &'static str = "DmTile";
        type Type = super::Tile;
        type ParentType = gtk::Widget;
    }

    impl ObjectImpl for Tile {}

    impl WidgetImpl for Tile {
        fn measure(&self, orientation: gtk::Orientation, _for_size: i32) -> (i32, i32, i32, i32) {
            let n = if orientation == gtk::Orientation::Horizontal { TILE.0 } else { TILE.1 };
            (n, n, -1, -1)
        }

        fn snapshot(&self, snapshot: &gtk::Snapshot) {
            let texture = self.texture.borrow();
            let Some(t) = texture.as_ref() else { return };
            let w = self.obj();
            let (aw, ah) = (w.width() as f32, w.height() as f32);
            let (tw, th) = (t.width() as f32, t.height() as f32);
            let (dw, dh) = if self.thumb.get() {
                let s = (TILE.0 as f32 / tw).min(TILE.1 as f32 / th).min(1.0);
                ((tw * s).round(), (th * s).round())
            } else {
                (TILE_ICON, TILE_ICON)
            };
            let rect = graphene::Rect::new(((aw - dw) / 2.0).round(), ((ah - dh) / 2.0).round(), dw, dh);
            // Symbole und sehr kleine Bilder ohne runde Ecken und Rahmen
            if !self.thumb.get() || self.plain.get() || dw.min(dh) < 32.0 {
                snapshot.append_texture(t, &rect);
                return;
            }
            let outline = gsk::RoundedRect::from_rect(rect, TILE_RADIUS);
            snapshot.push_rounded_clip(&outline);
            snapshot.append_texture(t, &rect);
            snapshot.pop();
            // Feine Kante, damit helle Bilder (PDF-Seiten) nicht im Hintergrund verschwinden
            let mut edge = w.color();
            edge.set_alpha(0.15);
            snapshot.append_border(&outline, &[1.0; 4], &[edge; 4]);
        }
    }
}

glib::wrapper! {
    pub struct Tile(ObjectSubclass<imp::Tile>) @extends gtk::Widget, @implements gtk::Accessible, gtk::Buildable, gtk::ConstraintTarget;
}

impl Default for Tile {
    fn default() -> Self {
        glib::Object::new()
    }
}

impl Tile {
    pub fn set_icon(&self, icon: Option<gdk::Texture>) {
        self.set(icon, false);
    }

    /// `content_type`: Programme (EXE, AppImage) bringen ihr eigenes Symbol mit, das bekommt keinen Rahmen.
    pub fn set_thumb(&self, texture: &gdk::Texture, content_type: &str) {
        use gtk::subclass::prelude::ObjectSubclassIsExt;
        let program = ["appimage", "executable", "msdownload", "dosexec"].iter().any(|t| content_type.contains(t));
        self.imp().plain.set(program);
        self.set(Some(texture.clone()), true);
    }

    fn set(&self, texture: Option<gdk::Texture>, thumb: bool) {
        use gtk::subclass::prelude::ObjectSubclassIsExt;
        self.imp().texture.replace(texture);
        self.imp().thumb.set(thumb);
        self.queue_draw();
    }
}
