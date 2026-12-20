//! Dateisuche im Startmenü und in der GNOME-Übersicht (10.2): Suchanbieter für die GNOME Shell
//! (`org.gnome.Shell.SearchProvider2`). Das Menü von Zorin fragt dieselben Anbieter wie die Übersicht.
//!
//! Das Paket bringt die Beschreibung (`….search-provider.ini`) mit, dort ist der Anbieter ab Werk aus. Der Schalter in den
//! Einstellungen trägt ihn bei GNOME ein und nimmt „Dateien“ heraus, sonst stünde alles doppelt da. Läuft openfileman
//! nicht, startet D-Bus es ohne Fenster.

use std::cell::RefCell;
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::time::Duration;

use adw::prelude::*;
use dm_core::{Category, Entry, Kind};
use dm_i18n::tr;
use gtk::{gdk, gio, glib};

use crate::search::{self, NameHits, Place};

const NAME: &str = "io.github.tomcslk.openfileman.SearchProvider";
const PATH: &str = "/io/github/tomcslk/openfileman/SearchProvider";
const INTERFACE: &str = "org.gnome.Shell.SearchProvider2";
/// Wo das Paket die Beschreibung für die GNOME Shell ablegt; nur dort sucht sie
const INI_FILE: &str = "/usr/share/gnome-shell/search-providers/io.github.tomcslk.openfileman.search-provider.ini";

const XML: &str = "<node><interface name='org.gnome.Shell.SearchProvider2'>\
<method name='GetInitialResultSet'><arg type='as' direction='in'/><arg type='as' direction='out'/></method>\
<method name='GetSubsearchResultSet'><arg type='as' direction='in'/><arg type='as' direction='in'/><arg type='as' direction='out'/></method>\
<method name='GetResultMetas'><arg type='as' direction='in'/><arg type='aa{sv}' direction='out'/></method>\
<method name='ActivateResult'><arg type='s' direction='in'/><arg type='as' direction='in'/><arg type='u' direction='in'/></method>\
<method name='LaunchSearch'><arg type='as' direction='in'/><arg type='u' direction='in'/></method>\
<method name='XUbuntuCancel'/>\
</interface></node>";

/// So lange auf den Suchindex warten, wenn openfileman gerade erst dafür gestartet wurde
const WAIT: Duration = Duration::from_secs(5);
/// So viele der ersten Treffer auf Vorhandensein prüfen; gezeigt wird eine Handvoll
const CHECK: usize = 20;
/// Symbole in dieser Größe liefern; die Übersicht zeigt 64 px, auf scharfen Bildschirmen das Doppelte
const ICON: u32 = 128;
/// Ordner des Systems: im Startmenü nur im Weg, „Weitere Treffer“ zeigt sie
const SYSTEM: [&str; 17] =
    ["bin", "boot", "cdrom", "dev", "etc", "lib", "lib32", "lib64", "opt", "proc", "root", "sbin", "snap", "sys", "tmp", "usr", "var"];

/// Was die Shell zu einem Treffer gleich noch wissen will
#[derive(Clone)]
struct Known {
    entry: Entry,
    place: String,
}

thread_local! {
    static KNOWN: RefCell<HashMap<String, Known>> = RefCell::new(HashMap::new());
    static ICONS: RefCell<HashMap<(Category, bool), glib::Variant>> = RefCell::new(HashMap::new());
}

/// Beim Start (GTK ist bereit). Gefragt wird der Dienst nur, wenn er eingeschaltet ist.
pub fn start(app: &adw::Application) {
    if std::env::var_os("DM_SCHNAPPSCHUSS").is_some() {
        return;
    }
    if let Err(e) = register(app) {
        eprintln!("Suche im Startmenü nicht verfügbar: {e}");
    }
}

fn register(app: &adw::Application) -> Result<(), glib::Error> {
    let bus = gio::bus_get_sync(gio::BusType::Session, gio::Cancellable::NONE)?;
    serve_at(&bus, app, PATH)?;
    crate::bus::own(&bus, NAME, gio::BusNameOwnerFlags::NONE, || (), || ());
    Ok(())
}

/// Auch unter der Adresse von „Dateien“, solange openfileman es ersetzt (10.3).
pub(crate) fn serve_at(bus: &gio::DBusConnection, app: &adw::Application, path: &str) -> Result<gio::RegistrationId, glib::Error> {
    let info = gio::DBusNodeInfo::for_xml(XML).expect("Beschreibung gültig");
    let app = app.clone();
    bus.register_object(path, &info.lookup_interface(INTERFACE).expect("Schnittstelle vorhanden"))
        .method_call(move |_, _, _, _, method, args, reply| {
            let (app, method) = (app.clone(), method.to_string());
            glib::spawn_future_local(async move {
                // Ohne Fenster endet das Programm sonst womöglich vor der Antwort
                let _hold = app.hold();
                reply.return_value(answer(&app, &method, &args).await.as_ref());
            });
        })
        .build()
}

async fn answer(app: &adw::Application, method: &str, args: &glib::Variant) -> Option<glib::Variant> {
    let words = |i: usize| args.child_value(i).get::<Vec<String>>().unwrap_or_default();
    match method {
        "GetInitialResultSet" => Some((find(&words(0)).await,).to_variant()),
        // Die vorigen Treffer sind begrenzt, deshalb neu suchen
        "GetSubsearchResultSet" => Some((find(&words(1)).await,).to_variant()),
        "GetResultMetas" => {
            let mut list = Vec::new();
            for uri in words(0) {
                list.push(meta(&uri).await);
            }
            // Nicht als Tupel mit `to_variant`: das ergäbe für eine leere Liste den falschen Typ
            let list = glib::Variant::array_from_iter_with_type(glib::VariantTy::VARDICT, list);
            Some(glib::Variant::tuple_from_iter([list]))
        }
        "ActivateResult" => {
            let uri = args.child_value(0).get::<String>().unwrap_or_default();
            open(app, gio::File::for_uri(&uri)).await;
            None
        }
        "LaunchSearch" => {
            crate::window::search(app, &words(0).join(" "));
            None
        }
        _ => None,
    }
}

// ─── Suchen ────────────────────────────────────────────────────────────────────────────────────────

async fn find(words: &[String]) -> Vec<String> {
    let text = words.join(" ");
    // Ein einzelner Buchstabe passt auf fast alles
    if text.trim().chars().count() < 2 {
        return Vec::new();
    }
    // Eigenes zuerst, dann andere Laufwerke; gleich gute Treffer aus dem Persönlichen Ordner verdrängten sie sonst
    let mut hits = hits(&text, Place::Home).await;
    let own: HashSet<PathBuf> = hits.iter().map(|h| h.path.clone()).collect();
    hits.extend(self::hits(&text, Place::Computer).await.into_iter().filter(|h| !own.contains(&h.path) && !in_system(&h.path)));
    let first: Vec<PathBuf> = hits.iter().take(CHECK).map(|h| h.path.clone()).collect();
    let gone = gio::spawn_blocking(move || {
        // Netzlaufwerke nicht fragen, sie könnten hängen
        let missing = |p: &PathBuf| !dm_core::index::on_network(p) && p.symlink_metadata().is_err();
        first.into_iter().filter(missing).collect::<HashSet<PathBuf>>()
    })
    .await
    .unwrap_or_default();
    KNOWN.with_borrow_mut(|known| {
        if known.len() > 5000 {
            known.clear();
        }
        let hits = hits.into_iter().filter(|h| !gone.contains(&h.path));
        hits.map(|h| {
            let uri = gio::File::for_path(&h.path).uri().to_string();
            known.insert(uri.clone(), Known { entry: h.entry, place: h.place });
            uri
        })
        .collect()
    })
}

async fn hits(text: &str, place: Place) -> Vec<search::NameHit> {
    let (tx, rx) = async_channel::unbounded::<()>();
    let changed: Rc<dyn Fn()> = Rc::new(move || _ = tx.try_send(()));
    search::subscribe(&changed);
    let start = std::time::Instant::now();
    loop {
        match search::by_name(text, place.clone(), false, |_| true).await {
            NameHits::Found(list) => return list,
            NameHits::Off | NameHits::Unknown => return Vec::new(),
            NameHits::Loading => {
                let Some(left) = WAIT.checked_sub(start.elapsed()) else { return Vec::new() };
                if glib::future_with_timeout(left, rx.recv()).await.is_err() {
                    return Vec::new();
                }
            }
        }
    }
}

fn in_system(path: &Path) -> bool {
    path.components().nth(1).is_some_and(|c| SYSTEM.iter().any(|s| c.as_os_str() == *s))
}

// ─── Anzeigen ──────────────────────────────────────────────────────────────────────────────────────

/// Name, Ordner und Symbol eines Treffers. Die Shell verwirft alles, wenn zu einem davon die Antwort fehlt.
async fn meta(uri: &str) -> glib::Variant {
    let path = gio::File::for_uri(uri).path();
    let known = KNOWN.with_borrow(|k| k.get(uri).cloned()).unwrap_or_else(|| {
        // Nach einem Neustart zwischen Suche und Anzeige
        let name = path.as_ref().and_then(|p| p.file_name()).map_or_else(|| uri.into(), |n| n.to_os_string());
        let place = path.as_ref().and_then(|p| p.parent()).map(|p| p.display().to_string());
        Known { entry: Entry::new(name, Kind::File, false, 0, 0, false, None), place: place.unwrap_or_default() }
    });
    let picture = match path {
        // PDF-Seiten sind so klein nicht zu erkennen, da ist das Symbol besser
        Some(p) if matches!(Category::of(&known.entry), Category::Image | Category::Video) => {
            let mtime = known.entry.mtime;
            gio::spawn_blocking(move || crate::thumbs::stored(&p, mtime, ICON)).await.ok().flatten()
        }
        _ => None,
    };
    let icon = match picture {
        Some(png) => gio::FileIcon::new(&gio::File::for_path(png)).serialize(),
        None => symbol(Category::of(&known.entry)),
    };
    let d = glib::VariantDict::new(None);
    d.insert("id", uri);
    d.insert("name", known.entry.display.as_str());
    d.insert("description", known.place.as_str());
    if let Some(i) = icon {
        d.insert_value("icon", &i);
    }
    d.end()
}

/// Unser Symbol der Dateiart als Bild: die Shell kennt es nicht.
fn symbol(category: Category) -> Option<glib::Variant> {
    let key = (category, adw::StyleManager::default().is_dark());
    if let Some(v) = ICONS.with_borrow(|i| i.get(&key).cloned()) {
        return Some(v);
    }
    let texture = crate::icons::file_sized(category, key.1, ICON)?;
    let v = gio::BytesIcon::new(&texture.save_to_png_bytes()).serialize()?;
    ICONS.with_borrow_mut(|i| i.insert(key, v.clone()));
    Some(v)
}

// ─── Öffnen ────────────────────────────────────────────────────────────────────────────────────────

/// Ordner hier, Dateien mit ihrer Anwendung. Programme startet das nicht, sondern zeigt sie im Ordner: die Suche im
/// Startmenü trifft alles mit passendem Namen, und ein versehentliches Enter soll nichts ausführen.
async fn open(app: &adw::Application, file: gio::File) {
    let Ok(kind) = crate::openwith::content_type(&file).await else {
        // Inzwischen weg: der Ordner darüber
        return crate::service::show_items(app, vec![file], "");
    };
    if kind == "inode/directory" {
        return crate::window::show_places(app, vec![(file, Vec::new(), false)], "");
    }
    let program = crate::launch::detect(&file).await == Some(crate::launch::Program::Binary);
    if let Some(a) = gio::AppInfo::default_for_type(&kind, false).filter(|_| !program) {
        let ctx = gdk::Display::default().map(|d| crate::language::launch_context(&d));
        match a.launch(std::slice::from_ref(&file), ctx.as_ref()) {
            Ok(()) => return,
            Err(e) => eprintln!("{}: {}", a.display_name(), e.message()),
        }
    }
    crate::service::show_items(app, vec![file], "");
}

// ─── Ein- und ausschalten ──────────────────────────────────────────────────────────────────────────

const SCHEMA: &str = "org.gnome.desktop.search-providers";
const NAUTILUS: &str = "org.gnome.Nautilus.desktop";

fn own_id() -> String {
    format!("{}.desktop", crate::APP_ID)
}

/// Einstellungen von GNOME; auf anderen Oberflächen gibt es sie nicht, und ohne diese Prüfung bräche das Programm ab.
fn gnome() -> Option<gio::Settings> {
    gio::SettingsSchemaSource::default()?.lookup(SCHEMA, true)?;
    Some(gio::Settings::new(SCHEMA))
}

fn list(s: &gio::Settings, key: &str) -> Vec<String> {
    s.strv(key).iter().map(|v| v.to_string()).collect()
}

/// Fragt diese Oberfläche Suchanbieter? Die Einstellungen von GNOME gibt es auch unter Cinnamon, sie bewirken dort nur nichts.
pub fn supported() -> bool {
    asks_providers(&std::env::var("XDG_CURRENT_DESKTOP").unwrap_or_default()) && gnome().is_some()
}

fn asks_providers(desktop: &str) -> bool {
    desktop.is_empty() || desktop.split(':').any(|d| d.eq_ignore_ascii_case("GNOME"))
}

/// Ist das Paket da, und gibt es die Suche von GNOME?
pub fn installed() -> bool {
    Path::new(INI_FILE).is_file() && supported()
}

pub fn is_on() -> bool {
    Path::new(INI_FILE).is_file() && registered()
}

/// Bei GNOME eingetragen, ob es das Paket noch gibt oder nicht
pub fn registered() -> bool {
    gnome().is_some_and(|s| list(&s, "enabled").contains(&own_id()))
}

/// Ein- oder ausschalten; die Shell übernimmt es sofort.
pub fn set(on: bool) -> Result<(), String> {
    let s = gnome().ok_or_else(|| tr!("settings-shell-none"))?;
    let before = Lists { enabled: list(&s, "enabled"), disabled: list(&s, "disabled"), order: list(&s, "sort-order") };
    let kept = crate::settings::get().files_search_off;
    let (after, kept) = if on { before.clone().with_us(&own_id(), kept) } else { before.clone().without_us(&own_id(), kept) };
    for (key, old, new) in [
        ("enabled", &before.enabled, &after.enabled),
        ("disabled", &before.disabled, &after.disabled),
        ("sort-order", &before.order, &after.order),
    ] {
        if old == new {
            continue;
        }
        if s.default_value(key).is_some_and(|d| d == new.to_variant()) {
            // Dann gilt wieder die Vorgabe, auch wenn GNOME sie später ändert
            s.reset(key);
        } else {
            s.set_strv(key, new.as_slice()).map_err(|e| tr!("settings-shell-failed", error = e.message.to_string()))?;
        }
    }
    crate::settings::update(|s| s.files_search_off = kept);
    Ok(())
}

#[derive(Clone, Debug, PartialEq)]
struct Lists {
    enabled: Vec<String>,
    disabled: Vec<String>,
    order: Vec<String>,
}

impl Lists {
    /// Eintragen, an der Stelle von „Dateien“. Zweiter Wert: „Dateien“ hatte der Nutzer schon selbst abgeschaltet.
    fn with_us(mut self, us: &str, kept: bool) -> (Self, bool) {
        let was_on = self.enabled.iter().any(|i| i == us);
        if !was_on {
            self.enabled.push(us.into());
        }
        let off = self.disabled.iter().any(|i| i == NAUTILUS);
        if !off {
            self.disabled.push(NAUTILUS.into());
        }
        if !self.order.iter().any(|i| i == us)
            && let Some(at) = self.order.iter().position(|i| i == NAUTILUS)
        {
            self.order.insert(at, us.into());
        }
        (self, if was_on { kept } else { off })
    }

    fn without_us(mut self, us: &str, kept: bool) -> (Self, bool) {
        self.enabled.retain(|i| i != us);
        self.order.retain(|i| i != us);
        if !kept {
            self.disabled.retain(|i| i != NAUTILUS);
        }
        (self, false)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn oberflaechen() {
        assert!(asks_providers("zorin:GNOME") && asks_providers("ubuntu:GNOME") && asks_providers(""));
        assert!(!asks_providers("X-Cinnamon") && !asks_providers("XFCE"));
    }

    fn v(l: &[&str]) -> Vec<String> {
        l.iter().map(|s| s.to_string()).collect()
    }

    #[test]
    fn umschalten() {
        let before = Lists { enabled: vec![], disabled: v(&["a"]), order: v(&["b", NAUTILUS, "c"]) };
        let (on, kept) = before.clone().with_us("wir", false);
        assert_eq!(on, Lists { enabled: v(&["wir"]), disabled: v(&["a", NAUTILUS]), order: v(&["b", "wir", NAUTILUS, "c"]) });
        // Noch einmal ändert nichts
        assert_eq!(on.clone().with_us("wir", kept), (on.clone(), false));
        assert_eq!(on.without_us("wir", kept), (before, false));
        // Schon vorher abgeschaltet: bleibt es auch danach
        let before = Lists { enabled: vec![], disabled: v(&[NAUTILUS]), order: vec![] };
        let (on, kept) = before.clone().with_us("wir", false);
        assert!(kept && on.order.is_empty());
        let (on, kept) = on.with_us("wir", kept);
        assert_eq!(on.without_us("wir", kept), (before, false));
    }

    #[test]
    fn system() {
        assert!(in_system(Path::new("/usr/share/doc/a")) && in_system(Path::new("/etc/hosts")));
        assert!(!in_system(Path::new("/home/alex/usr/a")) && !in_system(Path::new("/media/alex/Stick/a")) && !in_system(Path::new("/daten/a")));
    }

    #[test]
    fn paketdateien() {
        let ini = include_str!("../../../packaging/linux/io.github.tomcslk.openfileman.search-provider.ini");
        for line in [format!("DesktopId={}", own_id()), format!("BusName={NAME}"), format!("ObjectPath={PATH}"), "DefaultDisabled=true".into()] {
            assert!(ini.lines().any(|l| l == line), "{line}");
        }
        let service = include_str!("../../../packaging/linux/io.github.tomcslk.openfileman.SearchProvider.service");
        assert!(service.contains(&format!("Name={NAME}\n")));
        assert!(gio::DBusNodeInfo::for_xml(XML).unwrap().lookup_interface(INTERFACE).is_some());
    }
}
