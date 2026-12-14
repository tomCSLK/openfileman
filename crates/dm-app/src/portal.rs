//! Auswahldialog im ganzen System (10.1): Gegenstelle für xdg-desktop-portal. Browser und andere Programme fragen das
//! Portal nach Dateien, das Portal fragt hier nach (`org.freedesktop.impl.portal.FileChooser`), `chooser.rs` zeigt das
//! Fenster.
//!
//! Angemeldet ist der Dienst immer, gefragt wird er nur, wenn es so in der `portals.conf` steht (Schalter in den
//! Einstellungen). Läuft openfileman nicht, startet D-Bus es ohne Fenster.

use std::cell::{Cell, RefCell};
use std::path::PathBuf;
use std::rc::Rc;

use adw::prelude::*;
use dm_core::choose::{self, Filter};
use dm_core::portals::Conf;
use dm_i18n::tr;
use gtk::{gio, glib};

use crate::chooser::{self, Ask, Extra, Handle, Kind};

const NAME: &str = "org.freedesktop.impl.portal.desktop.openfileman";
const PATH: &str = "/org/freedesktop/portal/desktop";
const CHOOSER: &str = "org.freedesktop.impl.portal.FileChooser";
const REQUEST: &str = "org.freedesktop.impl.portal.Request";
/// Wo das Paket die Beschreibung für das Portal ablegt; ohne sie wählt das Portal uns nie
const PORTAL_FILE: &str = "/usr/share/xdg-desktop-portal/portals/openfileman.portal";
/// Von D-Bus nur für einen Dialog gestartet: so lange nach dem letzten noch bereit bleiben
const IDLE_MS: u32 = 60_000;

const XML: &str = "<node><interface name='org.freedesktop.impl.portal.FileChooser'>\
<method name='OpenFile'><arg type='o' direction='in'/><arg type='s' direction='in'/><arg type='s' direction='in'/>\
<arg type='s' direction='in'/><arg type='a{sv}' direction='in'/><arg type='u' direction='out'/><arg type='a{sv}' direction='out'/></method>\
<method name='SaveFile'><arg type='o' direction='in'/><arg type='s' direction='in'/><arg type='s' direction='in'/>\
<arg type='s' direction='in'/><arg type='a{sv}' direction='in'/><arg type='u' direction='out'/><arg type='a{sv}' direction='out'/></method>\
<method name='SaveFiles'><arg type='o' direction='in'/><arg type='s' direction='in'/><arg type='s' direction='in'/>\
<arg type='s' direction='in'/><arg type='a{sv}' direction='in'/><arg type='u' direction='out'/><arg type='a{sv}' direction='out'/></method>\
</interface>\
<interface name='org.freedesktop.impl.portal.Request'><method name='Close'/></interface></node>";

/// Antworten des Portals
const OK: u32 = 0;
const CANCELLED: u32 = 1;
const FAILED: u32 = 2;

/// Dienst anmelden, noch bevor GTK geladen ist. Beim Prüfen (Schnappschuss) nicht: der liefe in der echten Sitzung.
///
/// Das Portal startet uns bei der Anmeldung und wartet, bis der Name da ist und das Objekt antwortet. GTK fragt beim Laden
/// seinerseits das Portal. Auf einem gemeinsamen Faden warteten beide aufeinander, deshalb hat der Dienst einen eigenen;
/// nur die Dialoge selbst laufen auf dem Hauptfaden.
pub fn announce() {
    if std::env::var_os("DM_SCHNAPPSCHUSS").is_some() {
        return;
    }
    let run = || {
        let context = glib::MainContext::new();
        let _ = context.with_thread_default(|| {
            if let Err(e) = register() {
                return eprintln!("Auswahldialog nicht verfügbar: {e}");
            }
            glib::MainLoop::new(Some(&context), false).run();
        });
    };
    if let Err(e) = std::thread::Builder::new().name("portal".into()).spawn(run) {
        eprintln!("Auswahldialog nicht verfügbar: {e}");
    }
}

/// Beim Start (GTK ist bereit).
pub fn start(app: &adw::Application) {
    if crate::service::is_service_start() {
        app.set_inactivity_timeout(IDLE_MS);
    }
}

fn interface(name: &str) -> gio::DBusInterfaceInfo {
    gio::DBusNodeInfo::for_xml(XML).expect("Beschreibung gültig").lookup_interface(name).expect("Schnittstelle vorhanden")
}

/// Ein Aufruf auf dem Weg zum Hauptfaden
struct Waiting {
    bus: gio::DBusConnection,
    sender: String,
    method: String,
    args: glib::Variant,
    reply: gio::DBusMethodInvocation,
}

// Sicher: GDBus legt seine Aufrufe threadsicher an (Zähler atomar, Antwort von jedem Faden aus), und hier hat ihn immer nur
// einer der beiden Fäden
unsafe impl Send for Waiting {}

fn register() -> Result<(), glib::Error> {
    let bus = gio::bus_get_sync(gio::BusType::Session, gio::Cancellable::NONE)?;
    bus.register_object(PATH, &interface(CHOOSER))
        .method_call(|bus, sender, _, _, method, args, reply| {
            let w = Waiting { bus, sender: sender.unwrap_or_default().into(), method: method.into(), args, reply };
            glib::MainContext::default().invoke(move || receive(w));
        })
        .build()?;
    gio::bus_own_name_on_connection(&bus, NAME, gio::BusNameOwnerFlags::NONE, |_, _| (), |_, _| ());
    Ok(())
}

/// Auf dem Hauptfaden: auslesen und fragen.
fn receive(w: Waiting) {
    let app = gio::Application::default().and_downcast::<adw::Application>().filter(|a| a.is_registered());
    let Some(app) = app else {
        // Noch im Start
        glib::timeout_add_local_once(std::time::Duration::from_millis(50), move || receive(w));
        return;
    };
    match Call::read(&w.method, &w.args) {
        Some(call) => serve(&app, &w.bus, &w.sender, &interface(REQUEST), call, w.reply),
        None => w.reply.return_value(Some(&response(FAILED, glib::VariantDict::new(None)))),
    }
}

/// `(ua{sv})`. Nicht als Tupel: das verpackte die Angaben noch einmal (`(uv)`), und das Portal verwürfe die Antwort.
fn response(code: u32, results: glib::VariantDict) -> glib::Variant {
    glib::Variant::tuple_from_iter([code.to_variant(), results.end()])
}

/// Ein Aufruf des Portals, ausgelesen
struct Call {
    handle: String,
    ask: Ask,
    /// Dateitypen, wie sie kamen: so gehen sie auch zurück
    filters: Vec<glib::Variant>,
}

impl Call {
    fn read(method: &str, args: &glib::Variant) -> Option<Self> {
        if args.n_children() != 5 {
            return None;
        }
        let text = |i: usize| args.child_value(i).str().unwrap_or_default().to_string();
        let o = glib::VariantDict::new(Some(&args.child_value(4)));
        let flag = |k: &str| o.lookup::<bool>(k).ok().flatten();
        let string = |k: &str| o.lookup::<String>(k).ok().flatten().unwrap_or_default();
        let path = |k: &str| o.lookup::<Vec<u8>>(k).ok().flatten().and_then(|b| choose::path_from_bytes(&b));

        let multiple = flag("multiple").unwrap_or(false);
        let kind = match method {
            "OpenFile" if flag("directory").unwrap_or(false) => Kind::Folder { multiple },
            "OpenFile" => Kind::Open { multiple },
            "SaveFile" => Kind::Save,
            "SaveFiles" => {
                let names = o.lookup::<Vec<Vec<u8>>>("files").ok().flatten().unwrap_or_default();
                let names = names.iter().filter_map(|n| choose::path_from_bytes(n));
                Kind::SaveFiles(names.map(|n| n.to_string_lossy().into_owned()).collect())
            }
            _ => return None,
        };
        if kind == Kind::SaveFiles(Vec::new()) {
            return None;
        }

        let current = o.lookup_value("current_filter", None).filter(|f| read_filter(f).is_some());
        // Mit Typ: etwas anderes als eine Liste ließe sich nicht durchgehen
        let filter_list = glib::VariantTy::new("a(sa(us))").ok();
        let mut filters: Vec<glib::Variant> =
            o.lookup_value("filters", filter_list).map(|l| l.iter().filter(|f| read_filter(f).is_some()).collect()).unwrap_or_default();
        if filters.is_empty() {
            // Ohne Liste gilt der eine fest
            filters.extend(current.clone());
        }
        // Beim Wählen eines Ordners gibt es keine Dateitypen
        if matches!(kind, Kind::Folder { .. } | Kind::SaveFiles(_)) {
            filters.clear();
        }
        let filter = current.and_then(|c| filters.iter().position(|f| *f == c)).unwrap_or(0);

        // Eine vorhandene Datei neu speichern: ihr Ordner, ihr Name
        let file = path("current_file");
        let name = Some(string("current_name")).filter(|n| !n.is_empty());
        let name = name.or_else(|| Some(file.as_ref()?.file_name()?.to_string_lossy().into_owned())).unwrap_or_default();
        let folder = file.as_ref().and_then(|f| f.parent()).map(PathBuf::from).or_else(|| path("current_folder"));

        let app = text(1);
        let label = choose::without_mnemonic(&string("accept_label"));
        let own = |t: String, otherwise: String| if t.trim().is_empty() { otherwise } else { t };
        // Chrome schickt beim Speichern „Alle Dateien“ als Titel, also den Namen eines Dateityps
        let given = Some(text(3)).filter(|t| !filters.iter().any(|f| f.child_value(0).str() == Some(t.as_str()))).unwrap_or_default();
        let (title, accept) = match kind {
            Kind::Open { multiple: false } => (tr!("choose-title-open"), tr!("action-open")),
            Kind::Open { .. } => (tr!("choose-title-open-many"), tr!("action-open")),
            Kind::Folder { .. } => (tr!("choose-title-folder"), tr!("choose-select")),
            _ => (tr!("choose-title-save"), tr!("choose-save")),
        };
        let extras = o.lookup::<Vec<(String, String, Vec<(String, String)>, String)>>("choices").ok().flatten().unwrap_or_default();
        Some(Self {
            handle: text(0),
            ask: Ask {
                title: own(given, title),
                app: app_name(&app),
                accept: own(label, accept),
                filters: filters.iter().filter_map(read_filter).collect(),
                filter,
                folder,
                name: choose::suggested(&name),
                extras: extras.into_iter().map(|(id, label, options, initial)| Extra { id, label, options, initial }).collect(),
                parent: text(2),
                modal: flag("modal").unwrap_or(true),
                token: string("activation_token"),
                kind,
            },
            filters,
        })
    }
}

fn read_filter(v: &glib::Variant) -> Option<Filter> {
    let (name, rules) = v.get::<(String, Vec<(u32, String)>)>()?;
    Some(Filter::from_wire(&name, &rules))
}

/// „brave-browser“ → „Brave Web Browser“; leer, wenn das Portal das Programm nicht kennt.
fn app_name(id: &str) -> Option<String> {
    if id.is_empty() {
        return None;
    }
    crate::service::app_by_id(&format!("{id}.desktop")).map(|i| i.name().to_string())
}

/// Dialog zeigen und antworten. Solange er offen ist, kann das Portal ihn schließen.
fn serve(app: &adw::Application, bus: &gio::DBusConnection, sender: &str, request: &gio::DBusInterfaceInfo, call: Call, reply: gio::DBusMethodInvocation) {
    let shown: Rc<RefCell<Option<Handle>>> = Rc::default();
    let over = Rc::new(Cell::new(false));
    let cancel: Rc<dyn Fn()> = {
        let shown = shown.clone();
        Rc::new(move || {
            // Erst loslassen: das Schließen räumt hier auf
            let h = shown.borrow_mut().take();
            if let Some(h) = h {
                h.cancel();
            }
        })
    };
    let c = cancel.clone();
    let object = bus
        .register_object(&call.handle, request)
        .method_call(move |_, _, _, _, _, _, done| {
            done.return_value(None);
            c();
        })
        .build()
        .ok();
    // Das Portal ist weg: dann wartet niemand mehr auf die Antwort
    let watch = gio::bus_watch_name_on_connection(bus, sender, gio::BusNameWatcherFlags::NONE, |_, _, _| (), move |_, _| cancel());
    let cleanup = {
        let bus = bus.clone();
        let state = RefCell::new(Some((object, watch)));
        move || {
            if let Some((object, watch)) = state.take() {
                if let Some(o) = object {
                    let _ = bus.unregister_object(o);
                }
                gio::bus_unwatch_name(watch);
            }
        }
    };
    let filters = call.filters;
    // Ohne Fenster endete das Programm, bevor die Antwort draußen ist
    let hold = app.hold();
    let done = over.clone();
    let handle = chooser::show(app, call.ask, move |answer| {
        done.set(true);
        let out = glib::VariantDict::new(None);
        let code = match answer {
            Some(a) => {
                out.insert("uris", a.uris);
                out.insert("writable", true);
                if !a.extras.is_empty() {
                    out.insert("choices", a.extras);
                }
                if let Some(f) = filters.get(a.filter) {
                    out.insert_value("current_filter", f);
                }
                OK
            }
            None => CANCELLED,
        };
        reply.return_value(Some(&response(code, out)));
        // Nicht mitten in einem Aufruf an genau diesem Objekt
        glib::idle_add_local_once(move || {
            cleanup();
            drop(hold);
        });
    });
    if !over.get() {
        shown.replace(Some(handle));
    }
}

// ─── Schalter in den Einstellungen ─────────────────────────────────────────────────────────────────

/// Geht nur mit dem Paket: das Portal sucht seine Beschreibungen allein unter `/usr/share`.
pub fn installed() -> bool {
    std::path::Path::new(PORTAL_FILE).is_file()
}

pub fn is_on() -> bool {
    Conf::of_session().is_on()
}

/// Ein- oder ausschalten; gilt sofort für neue Dialoge.
pub fn set(on: bool) -> Result<(), String> {
    Conf::of_session().set(on).map_err(|e| tr!("settings-choose-failed", error = e.to_string()))?;
    restart_portal();
    Ok(())
}

/// Das Portal liest seine Einstellungen nur beim Start. Scheitert das, gilt der Wechsel ab der nächsten Anmeldung.
fn restart_portal() {
    if std::env::var_os("DM_SCHNAPPSCHUSS").is_some() {
        return;
    }
    glib::spawn_future_local(async {
        let Ok(bus) = gio::bus_get_future(gio::BusType::Session).await else { return };
        let args = ("xdg-desktop-portal.service", "replace").to_variant();
        let done = bus
            .call_future(
                Some("org.freedesktop.systemd1"),
                "/org/freedesktop/systemd1",
                "org.freedesktop.systemd1.Manager",
                "TryRestartUnit",
                Some(&args),
                None,
                gio::DBusCallFlags::NO_AUTO_START,
                5000,
            )
            .await;
        if let Err(e) = done {
            eprintln!("Portal ließ sich nicht neu starten: {e}");
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    fn bytes(s: &str) -> Vec<u8> {
        let mut b = s.as_bytes().to_vec();
        b.push(0);
        b
    }

    fn args(o: glib::VariantDict) -> glib::Variant {
        let path = glib::variant::ObjectPath::try_from("/org/freedesktop/portal/desktop/request/1_2/t").unwrap();
        glib::Variant::tuple_from_iter([path.to_variant(), "gibt-es-nicht".to_variant(), "wayland:abc".to_variant(), "".to_variant(), o.end()])
    }

    #[test]
    fn oeffnen() {
        let o = glib::VariantDict::new(None);
        let filters = vec![("Bilder".to_string(), vec![(0u32, "*.png".to_string())]), ("Alle".to_string(), vec![(0, "*".to_string())])];
        o.insert("multiple", true);
        o.insert("accept_label", "_Hochladen");
        o.insert("filters", filters.clone());
        o.insert("current_filter", filters[1].clone());
        o.insert("current_folder", bytes("/tmp"));
        o.insert("choices", vec![("kodierung", "Kodierung", vec![("utf8", "Unicode")], "utf8")]);
        let c = Call::read("OpenFile", &args(o)).unwrap();
        assert!(c.ask.kind == Kind::Open { multiple: true });
        assert_eq!((c.ask.accept.as_str(), c.ask.filter, c.ask.parent.as_str()), ("Hochladen", 1, "wayland:abc"));
        assert_eq!(c.ask.folder, Some("/tmp".into()));
        assert_eq!((c.ask.app, c.filters.len(), c.ask.extras.len()), (None, 2, 1));
        assert_eq!(c.filters[1].type_().as_str(), "(sa(us))");
        assert!(!c.ask.title.is_empty() && c.ask.modal);
    }

    #[test]
    fn speichern() {
        let o = glib::VariantDict::new(None);
        o.insert("current_file", bytes("/tmp/a/Brief.pdf"));
        let c = Call::read("SaveFile", &args(o)).unwrap();
        assert!(c.ask.kind == Kind::Save);
        assert_eq!((c.ask.name.as_str(), c.ask.folder), ("Brief.pdf", Some("/tmp/a".into())));
        // Vorgeschlagene Namen dürfen nicht aus dem Ordner führen
        let o = glib::VariantDict::new(None);
        o.insert("current_name", "../../.bashrc");
        assert!(!Call::read("SaveFile", &args(o)).unwrap().ask.name.contains('/'));
    }

    #[test]
    fn titel_ist_dateityp() {
        let with = |title: &str| {
            let o = glib::VariantDict::new(None);
            o.insert("filters", vec![("Alle Dateien".to_string(), vec![(0u32, "*".to_string())])]);
            let a = args(o);
            let a = glib::Variant::tuple_from_iter([a.child_value(0), a.child_value(1), a.child_value(2), title.to_variant(), a.child_value(4)]);
            Call::read("SaveFile", &a).unwrap().ask.title
        };
        assert_eq!(with("Alle Dateien"), with(""));
        assert_eq!(with("Rechnung exportieren"), "Rechnung exportieren");
    }

    #[test]
    fn antwort() {
        let o = glib::VariantDict::new(None);
        o.insert("uris", vec!["file:///tmp/a".to_string()]);
        assert_eq!(response(OK, o).type_().as_str(), "(ua{sv})");
    }

    #[test]
    fn unbrauchbares() {
        assert!(Call::read("SaveFiles", &args(glib::VariantDict::new(None))).is_none());
        assert!(Call::read("Anders", &args(glib::VariantDict::new(None))).is_none());
        assert!(Call::read("OpenFile", &("x",).to_variant()).is_none());
        // Falsche Typen in den Angaben: als wären sie nicht da
        let o = glib::VariantDict::new(None);
        o.insert("filters", "x");
        o.insert("multiple", 3u32);
        let c = Call::read("OpenFile", &args(o)).unwrap();
        assert!(c.ask.kind == Kind::Open { multiple: false } && c.filters.is_empty());
    }

    /// Was das Paket mitbringt, muss zu den Namen hier passen.
    #[test]
    fn paketdateien() {
        let portal = include_str!("../../../packaging/linux/openfileman.portal");
        assert!(portal.contains(&format!("DBusName={NAME}\n")) && portal.contains(&format!("Interfaces={CHOOSER}")));
        let service = include_str!("../../../packaging/linux/org.freedesktop.impl.portal.desktop.openfileman.service");
        assert!(service.contains(&format!("Name={NAME}\n")) && service.contains("Exec=/usr/bin/openfileman --gapplication-service"));
        let cargo = include_str!("../Cargo.toml");
        assert!(cargo.contains("usr/share/xdg-desktop-portal/portals/") && cargo.contains("usr/share/dbus-1/services/"));
    }
}
