//! „Im Ordner anzeigen“ (Schritt 6.1): der D-Bus-Dienst `org.freedesktop.FileManager1`, den Browser, Desktop-Symbole
//! und andere Programme rufen, und dazu der Betrieb im Hintergrund ab der Anmeldung.
//!
//! Den Namen kann nur ein Programm halten, und Zorins Desktop startet „Dateien“ kurz nach der Anmeldung von selbst.
//! Deshalb meldet sich openfileman schon an, bevor GTK geladen ist. Fällt es weg, rückt „Dateien“ nach.
//! Beides gilt nur mit der Einstellung `hintergrund` (aus, bis sie mit 6.4 einen Schalter bekommt).

use std::cell::{Cell, RefCell};
use std::path::PathBuf;

use adw::prelude::*;
use gtk::{gio, glib};

const NAME: &str = "org.freedesktop.FileManager1";
const PATH: &str = "/org/freedesktop/FileManager1";
const XML: &str = "<node><interface name='org.freedesktop.FileManager1'>\
<method name='ShowFolders'><arg type='as' name='URIs' direction='in'/><arg type='s' name='StartupId' direction='in'/></method>\
<method name='ShowItems'><arg type='as' name='URIs' direction='in'/><arg type='s' name='StartupId' direction='in'/></method>\
<method name='ShowItemProperties'><arg type='as' name='URIs' direction='in'/><arg type='s' name='StartupId' direction='in'/></method>\
</interface></node>";

/// Damit startet GApplication ohne Fenster
const SERVICE_ARG: &str = "--gapplication-service";
/// Höchstens so viele Orte auf einmal (je ein Tab)
const MAX_FOLDERS: usize = 10;
/// Nach der Anmeldung erst einmal Ruhe, dann den Suchindex laden
const INDEX_DELAY: u32 = 30;

thread_local! {
    static ANNOUNCED: Cell<bool> = const { Cell::new(false) };
    static HOLD: RefCell<Option<gio::ApplicationHoldGuard>> = const { RefCell::new(None) };
}

/// Läuft openfileman weiter, wenn kein Fenster mehr offen ist?
pub fn background() -> bool {
    HOLD.with(|h| h.borrow().is_some())
}

/// Mit `--gapplication-service` gestartet (Autostart)?
pub fn is_service_start() -> bool {
    std::env::args_os().nth(1).is_some_and(|a| a == SERVICE_ARG)
}

/// Nach dem Schließen eines Fensters: freien Speicher ans System zurückgeben. Von selbst behält ihn glibc, und der
/// Hintergrundbetrieb läuft den ganzen Tag.
pub fn release_memory() {
    #[cfg(target_env = "gnu")]
    if background() {
        unsafe extern "C" {
            fn malloc_trim(pad: usize) -> i32;
        }
        glib::timeout_add_seconds_local_once(1, || {
            // Sicher: die Funktion gibt nur ungenutzte Seiten frei
            unsafe { malloc_trim(0) };
        });
    }
}

/// Dienst anmelden. Geht ohne GTK und kehrt sofort zurück; Aufrufe warten, bis die Hauptschleife läuft.
pub fn announce(app: &adw::Application) {
    if ANNOUNCED.replace(true) {
        return;
    }
    let bus = match gio::bus_get_sync(gio::BusType::Session, gio::Cancellable::NONE) {
        Ok(b) => b,
        Err(e) => return eprintln!("„Im Ordner anzeigen“ nicht verfügbar: {e}"),
    };
    let info = gio::DBusNodeInfo::for_xml(XML).expect("Beschreibung gültig");
    let interface = info.lookup_interface(NAME).expect("Schnittstelle vorhanden");
    let app = app.clone();
    let done = bus
        .register_object(PATH, &interface)
        .method_call(move |_, _, _, _, method, args, reply| {
            let (uris, id) = args.get::<(Vec<String>, String)>().unwrap_or_default();
            let files: Vec<gio::File> = uris.iter().map(|u| gio::File::for_uri(u)).collect();
            match method {
                "ShowFolders" => show_folders(&app, files, &id),
                "ShowItems" => show_items(&app, files, &id),
                _ => crate::properties::show_alone(files),
            }
            reply.return_value(None);
        })
        .build();
    if let Err(e) = done {
        return eprintln!("„Im Ordner anzeigen“ nicht verfügbar: {e}");
    }
    let log = |what: &'static str| {
        move |_: gio::DBusConnection, _: &str| {
            if std::env::var_os("DM_ZEIT").is_some() {
                eprintln!("{NAME}: {what}");
            }
        }
    };
    // Der Name gilt, bis das Programm endet
    let _ = gio::bus_own_name_on_connection(&bus, NAME, gio::BusNameOwnerFlags::REPLACE, log("übernommen"), log("hält ein anderes Programm"));
}

/// Beim Start (GTK ist bereit): im Hintergrund bleiben, wenn es so eingestellt ist.
pub fn start(app: &adw::Application) {
    let on = crate::settings::get().background;
    // Nicht beim Prüfen mit eigener Einstellungsdatei: das wäre der echte Autostart
    if crate::settings::enabled() && std::env::var_os("DM_EINSTELLUNGEN").is_none() {
        sync_autostart(on);
    }
    if on {
        announce(app);
        HOLD.with(|h| h.replace(Some(app.hold())));
    }
    if is_service_start() {
        glib::timeout_add_seconds_local_once(INDEX_DELAY, || crate::search::start(true));
    } else {
        crate::search::start(true);
    }
}

fn show_folders(app: &adw::Application, files: Vec<gio::File>, id: &str) {
    let mut dirs: Vec<gio::File> = Vec::new();
    for f in files {
        if !dirs.iter().any(|d| d.equal(&f)) {
            dirs.push(f);
        }
    }
    dirs.truncate(MAX_FOLDERS);
    crate::window::show_places(app, dirs.into_iter().map(|d| (d, Vec::new(), false)).collect(), id);
}

/// Ordner der Dateien öffnen und die Dateien darin markieren.
fn show_items(app: &adw::Application, files: Vec<gio::File>, id: &str) {
    let (app, id) = (app.clone(), id.to_string());
    glib::spawn_future_local(async move {
        let mut places: Vec<crate::window::Place> = Vec::new();
        for f in files {
            // Die Wurzel hat keinen Ordner über sich: dann sie selbst zeigen
            let dir = f.parent().unwrap_or_else(|| f.clone());
            let at = match places.iter().position(|p| p.0.equal(&dir)) {
                Some(i) => i,
                None if places.len() == MAX_FOLDERS => continue,
                None => {
                    places.push((dir, Vec::new(), false));
                    places.len() - 1
                }
            };
            // Was es nicht (mehr) gibt, lässt sich nicht markieren
            let attrs = "standard::name,standard::is-hidden";
            if let Ok(i) = f.query_info_future(attrs, gio::FileQueryInfoFlags::NOFOLLOW_SYMLINKS, glib::Priority::DEFAULT).await
                && f.parent().is_some()
            {
                places[at].1.push(i.name().into_os_string());
                places[at].2 |= i.boolean("standard::is-hidden");
            }
        }
        crate::window::show_places(&app, places, &id);
    });
}

// ─── Autostart ───

fn autostart_file() -> PathBuf {
    glib::user_config_dir().join("autostart").join(format!("{}.desktop", crate::APP_ID))
}

fn autostart_text(exe: &str) -> String {
    format!(
        "[Desktop Entry]\nType=Application\nName=openfileman\nComment=Dateimanager im Hintergrund bereithalten\n\
Exec=\"{exe}\" {SERVICE_ARG}\nTryExec={exe}\nIcon=system-file-manager\nTerminal=false\n\
X-GNOME-Autostart-enabled=true\n"
    )
}

/// Eintrag für den Start bei der Anmeldung anlegen bzw. entfernen. Einen vorhandenen lässt es in Ruhe, vielleicht hat
/// ihn der Nutzer in den Startprogrammen abgeschaltet.
fn sync_autostart(on: bool) {
    let file = autostart_file();
    let result = match (on, file.exists()) {
        (true, false) => {
            let Some(exe) = std::env::current_exe().ok().and_then(|p| p.into_os_string().into_string().ok()) else { return };
            file.parent().map_or(Ok(()), std::fs::create_dir_all).and_then(|()| std::fs::write(&file, autostart_text(&exe)))
        }
        // Nur den eigenen Eintrag entfernen
        (false, true) if std::fs::read_to_string(&file).is_ok_and(|t| t.contains(SERVICE_ARG)) => std::fs::remove_file(&file),
        _ => Ok(()),
    };
    if let Err(e) = result {
        eprintln!("Autostart ({}): {e}", file.display());
    }
}
