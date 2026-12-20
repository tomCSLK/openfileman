//! „Im Ordner anzeigen“ (Schritt 6.1): der D-Bus-Dienst `org.freedesktop.FileManager1`, den Browser, Desktop-Symbole
//! und andere Programme rufen, und dazu der Betrieb im Hintergrund ab der Anmeldung.
//!
//! Den Namen kann nur ein Programm halten, und Zorins Desktop startet „Dateien“ kurz nach der Anmeldung von selbst.
//! Deshalb meldet sich openfileman schon an, bevor GTK geladen ist. Fällt es weg, rückt „Dateien“ nach.
//! Beides gilt nur mit der Einstellung `hintergrund`; der Schalter dafür steht in den Einstellungen (6.4) und wirkt
//! sofort.
//!
//! Dort steht auch der Standard-Dateimanager (6.4): die Standardanwendung für Ordner (`inode/directory`) in
//! `~/.config/mimeapps.list`. Danach richten sich Super+E, USB-Sticks, Papierkorb und andere Programme.

use std::cell::{Cell, RefCell};
use std::path::PathBuf;

use adw::prelude::*;
use dm_i18n::tr;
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
/// So lange nach einem Wechsel der Programmdatei warten: die Paketverwaltung ist dann meist noch nicht fertig
const UPDATE_DELAY: u32 = 10;
/// Symbol in Autostart-Einträgen bis 0.2.4
const OLD_ICON: &str = "Icon=system-file-manager\n";

thread_local! {
    static ANNOUNCED: RefCell<Option<Announced>> = const { RefCell::new(None) };
    static HOLD: RefCell<Option<gio::ApplicationHoldGuard>> = const { RefCell::new(None) };
    /// Beobachtet die eigene Programmdatei
    static WATCH: RefCell<Option<gio::FileMonitor>> = const { RefCell::new(None) };
    static PENDING: Cell<bool> = const { Cell::new(false) };
}

/// Angemeldeter Dienst, zum Abmelden
struct Announced {
    bus: gio::DBusConnection,
    object: gio::RegistrationId,
    name: crate::bus::Owned,
}

/// Läuft openfileman weiter, wenn kein Fenster mehr offen ist?
pub fn background() -> bool {
    HOLD.with(|h| h.borrow().is_some())
}

/// Mit `--gapplication-service` gestartet (Autostart)?
pub fn is_service_start() -> bool {
    std::env::args_os().nth(1).is_some_and(|a| a == SERVICE_ARG)
}

/// Große Blöcke (ab 1 MB) einzeln vom System holen und beim Freigeben sofort zurückgeben. glibc hebt diese Grenze von selbst
/// auf bis zu 32 MB an und behält die Blöcke dann; weil jedes Nachziehen des Suchindex ihn neu schreibt (rund 90 MB), wuchs
/// der Speicher so um 100 bis 150 MB. Beim Start aufrufen, bevor etwas Großes angelegt wird.
pub fn limit_memory() {
    #[cfg(target_env = "gnu")]
    {
        const M_MMAP_THRESHOLD: i32 = -3;
        unsafe extern "C" {
            fn mallopt(param: i32, value: i32) -> i32;
        }
        // Sicher: stellt nur die Speicherverwaltung ein, gültige Werte, noch kein zweiter Faden
        unsafe { mallopt(M_MMAP_THRESHOLD, 1 << 20) };
    }
}

/// Nach dem Schließen eines Fensters: freien Speicher ans System zurückgeben. Von selbst behält ihn glibc, und der
/// Hintergrundbetrieb läuft den ganzen Tag.
pub fn release_memory() {
    #[cfg(target_env = "gnu")]
    {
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
    if ANNOUNCED.with(|a| a.borrow().is_some()) {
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
    let object = match done {
        Ok(id) => id,
        Err(e) => return eprintln!("„Im Ordner anzeigen“ nicht verfügbar: {e}"),
    };
    let log = |what: &'static str| {
        move || {
            if std::env::var_os("DM_ZEIT").is_some() {
                eprintln!("{NAME}: {what}");
            }
        }
    };
    let name = crate::bus::own(&bus, NAME, gio::BusNameOwnerFlags::REPLACE, log("übernommen"), log("hält ein anderes Programm"));
    ANNOUNCED.with(|a| a.replace(Some(Announced { bus, object, name })));
}

/// Dienst abmelden; „Dateien“ rückt nach.
fn withdraw() {
    if let Some(a) = ANNOUNCED.with(|a| a.take()) {
        a.name.release();
        let _ = a.bus.unregister_object(a.object);
    }
}

/// Schalter „Im Hintergrund bereit“: gilt sofort und für die nächste Anmeldung.
pub fn set_background(app: &adw::Application, on: bool) -> Result<(), String> {
    // Anstelle von „Dateien“ kann nur antworten, was läuft (10.3)
    if !on && crate::desktop::is_on() {
        crate::desktop::set(app, false)?;
    }
    if own_autostart() {
        write_autostart(on)?;
    }
    crate::settings::update(|s| s.background = on);
    if on {
        announce(app);
        if !background() {
            HOLD.with(|h| h.replace(Some(app.hold())));
        }
    } else {
        withdraw();
        // Ohne Fenster endet das Programm damit
        HOLD.with(|h| h.take());
    }
    Ok(())
}

/// Gehört der Autostart zu dieser Sitzung? Nicht beim Prüfen mit eigener Einstellungsdatei: das wäre der echte.
fn own_autostart() -> bool {
    crate::settings::enabled() && std::env::var_os("DM_EINSTELLUNGEN").is_none()
}

/// Beim Start (GTK ist bereit): im Hintergrund bleiben, wenn es so eingestellt ist.
pub fn start(app: &adw::Application) {
    let on = crate::settings::get().background;
    if own_autostart() {
        sync_autostart(on);
    }
    if on {
        announce(app);
        HOLD.with(|h| h.replace(Some(app.hold())));
    }
    watch_program(app);
    if is_service_start() {
        glib::timeout_add_seconds_local_once(INDEX_DELAY, || crate::search::start(true));
    } else {
        crate::search::start(true);
    }
}

// ─── Aktualisieren und Entfernen im laufenden Betrieb ───

/// Im Hintergrund liefe sonst nach einer Aktualisierung bis zur Abmeldung die alte Fassung weiter, auch in neuen
/// Fenstern.
fn watch_program(app: &adw::Application) {
    let Some(exe) = exe() else { return };
    let Ok(monitor) = gio::File::for_path(exe).monitor_file(gio::FileMonitorFlags::WATCH_MOVES, gio::Cancellable::NONE) else { return };
    let app = app.clone();
    monitor.connect_changed(move |_, _, _, _| {
        if !PENDING.with(|p| p.replace(true)) {
            let app = app.clone();
            glib::timeout_add_seconds_local(UPDATE_DELAY, move || after_change(&app));
        }
    });
    WATCH.with(|w| w.replace(Some(monitor)));
}

/// Sobald kein Fenster offen ist und nichts übertragen wird: neue Fassung starten, nach dem Entfernen enden.
fn after_change(app: &adw::Application) -> glib::ControlFlow {
    use std::os::unix::{fs::MetadataExt, process::CommandExt};
    let id = |p: &str| std::fs::metadata(p).ok().map(|m| (m.dev(), m.ino()));
    let Some(exe) = exe() else { return glib::ControlFlow::Break };
    let file = id(&exe);
    if !background() || file == id("/proc/self/exe") {
        PENDING.with(|p| p.set(false));
        return glib::ControlFlow::Break;
    }
    if !app.windows().is_empty() || crate::fileops::busy() {
        return glib::ControlFlow::Continue;
    }
    crate::settings::flush();
    if file.is_some() {
        // Kehrt nur bei einem Fehler zurück; dann läuft die alte Fassung eben weiter
        let mut cmd = std::process::Command::new(&exe);
        crate::language::restore(&mut cmd);
        let e = cmd.arg(SERVICE_ARG).exec();
        eprintln!("Neue Fassung ließ sich nicht starten: {e}");
    } else {
        // Entfernt: „Dateien“ wieder selbst antworten lassen
        if crate::desktop::is_on()
            && let Err(e) = crate::desktop::set(app, false)
        {
            eprintln!("{e}");
        }
        // Und die Suche im Startmenü wieder ihm überlassen, GNOME täte das nicht von selbst
        if crate::shellsearch::registered() {
            let _ = crate::shellsearch::set(false);
            crate::settings::flush();
        }
        withdraw();
        HOLD.with(|h| h.take());
    }
    glib::ControlFlow::Break
}

/// Neu starten (nach der Wahl einer Sprache) mit denselben Ordnern. Kehrt nur bei einem Fehler zurück.
pub fn restart() -> String {
    use std::os::unix::process::CommandExt;
    let Some(exe) = exe() else { return tr!("settings-autostart-no-path") };
    let places = crate::window::open_places();
    crate::settings::flush();
    crate::fileops::shutdown();
    let mut cmd = std::process::Command::new(exe);
    crate::language::restore(&mut cmd);
    cmd.args(places).exec().to_string()
}

pub(crate) fn show_folders(app: &adw::Application, files: Vec<gio::File>, id: &str) {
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
pub(crate) fn show_items(app: &adw::Application, files: Vec<gio::File>, id: &str) {
    let (app, id) = (app.clone(), id.to_string());
    // Ohne Fenster endete das Programm, bevor die Aufgabe drankommt
    let hold = app.hold();
    glib::spawn_future_local(async move {
        let _hold = hold;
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
        "[Desktop Entry]\nType=Application\nName=openfileman\nComment=Keep the file manager ready in the background\n\
Comment[de]=Dateimanager im Hintergrund bereithalten\n\
Exec=\"{exe}\" {SERVICE_ARG}\nTryExec={exe}\nIcon={}\nTerminal=false\n\
X-GNOME-Autostart-enabled=true\n",
        crate::APP_ID
    )
}

/// Eigenes Programm; nach einer Aktualisierung während des Betriebs hängt Linux „ (deleted)“ an.
fn exe() -> Option<String> {
    let p = std::env::current_exe().ok()?.into_os_string().into_string().ok()?;
    Some(p.strip_suffix(" (deleted)").map(str::to_string).unwrap_or(p))
}

/// Eintrag für den Start bei der Anmeldung anlegen bzw. entfernen.
fn write_autostart(on: bool) -> Result<(), String> {
    let file = autostart_file();
    let result = if on {
        let exe = exe().ok_or_else(|| tr!("settings-autostart-no-path"))?;
        file.parent().map_or(Ok(()), std::fs::create_dir_all).and_then(|()| std::fs::write(&file, autostart_text(&exe)))
    } else if std::fs::read_to_string(&file).is_ok_and(|t| t.contains(SERVICE_ARG)) {
        std::fs::remove_file(&file)
    } else {
        // Keiner da oder nicht von hier
        Ok(())
    };
    result.map_err(|e| tr!("settings-autostart-failed", file = file.display().to_string(), error = e.to_string()))
}

/// Beim Start: Eintrag und Einstellung abgleichen. Einen vorhandenen Eintrag lässt es in Ruhe, vielleicht hat ihn der
/// Nutzer in den Startprogrammen abgeschaltet. Nur das frühere Symbol tauscht es aus.
fn sync_autostart(on: bool) {
    let file = autostart_file();
    if let Ok(text) = std::fs::read_to_string(&file)
        && text.contains(SERVICE_ARG)
        && text.contains(OLD_ICON)
    {
        let _ = std::fs::write(&file, text.replace(OLD_ICON, &format!("Icon={}\n", crate::APP_ID)));
    }
    if on != autostart_file().exists()
        && let Err(e) = write_autostart(on)
    {
        eprintln!("{e}");
    }
}

// ─── Standard-Dateimanager (6.4) ───

const FOLDER: &str = "inode/directory";

fn own_id() -> String {
    format!("{}.desktop", crate::APP_ID)
}

pub(crate) fn app_by_id(id: &str) -> Option<gio::AppInfo> {
    gio::AppInfo::all().into_iter().find(|a| a.id().is_some_and(|i| i == id))
}

/// Ist openfileman der Standard? Und wie heißt der andere: der jetzige bzw. der, zu dem es zurückginge.
pub struct Manager {
    pub own: bool,
    pub other: String,
    /// Der Menüeintrag des Pakets ist da, sonst lässt sich nichts eintragen
    pub installed: bool,
}

/// Name eines Dateimanagers. Nemo nennt sich im Menü nur „Dateien“ (wie der von GNOME), hier soll klar sein, wer gemeint ist.
fn name_of(app: &gio::AppInfo) -> String {
    if app.id().is_some_and(|i| i == crate::desktop::NEMO.id) { "Nemo".into() } else { app.display_name().to_string() }
}

/// Name eines Dateimanagers, den openfileman ganz ersetzen kann
pub fn name_of_rival(rival: &crate::desktop::Rival) -> String {
    app_by_id(rival.id).map_or_else(|| tr!("settings-manager-files"), |a| name_of(&a))
}

pub fn manager() -> Manager {
    let current = gio::AppInfo::default_for_type(FOLDER, false);
    let own = current.as_ref().and_then(|a| a.id()).is_some_and(|i| i == own_id().as_str());
    let other = if own { previous() } else { current };
    let other = other.map_or_else(|| tr!("settings-manager-files"), |a| name_of(&a));
    Manager { own, other, installed: own || app_by_id(&own_id()).is_some() }
}

/// Wohin „Zurück“ führt: der gemerkte Dateimanager, sonst der dieser Oberfläche, sonst irgendeiner für Ordner.
fn previous() -> Option<gio::AppInfo> {
    let kept = crate::settings::get().previous_manager;
    let others = || gio::AppInfo::all_for_type(FOLDER).into_iter().find(|a| a.id().is_none_or(|i| i != own_id().as_str()));
    Some(kept).filter(|k| !k.is_empty()).and_then(|k| app_by_id(&k)).or_else(|| app_by_id(crate::desktop::rival()?.id)).or_else(others)
}

/// openfileman als Standard eintragen bzw. den vorigen wieder; der Hintergrundbetrieb geht mit.
pub fn set_manager(app: &adw::Application, own: bool) -> Result<(), String> {
    let fail = |e: glib::Error| tr!("settings-manager-failed", error = e.message());
    if own {
        let us = app_by_id(&own_id()).ok_or_else(|| tr!("settings-manager-not-installed"))?;
        let before = gio::AppInfo::default_for_type(FOLDER, false).and_then(|a| a.id());
        us.set_as_default_for_type(FOLDER).map_err(fail)?;
        if let Some(id) = before.filter(|i| *i != own_id().as_str()) {
            crate::settings::update(|s| s.previous_manager = id.to_string());
        }
    } else {
        previous().ok_or_else(|| tr!("settings-manager-none"))?.set_as_default_for_type(FOLDER).map_err(fail)?;
    }
    // Ohne openfileman als Standard antwortet wieder „Dateien“ selbst. Beim Einschalten bleibt das ein eigener Schritt (10.3)
    if !own && crate::desktop::is_on() {
        crate::desktop::set(app, false)?;
    }
    // Der Auswahldialog für andere Programme gehört dazu (10.1), lässt sich danach aber einzeln umstellen
    if crate::portal::installed() && crate::portal::is_on() != own {
        crate::portal::set(own)?;
    }
    // Ebenso die Dateisuche im Startmenü (10.2); ausschalten auch dort, wo sie nichts bewirkt (bis 0.6.2 ging sie unter Cinnamon mit an)
    if (crate::shellsearch::installed() || !own) && crate::shellsearch::is_on() != own {
        crate::shellsearch::set(own)?;
    }
    set_background(app, own)
}

#[cfg(test)]
mod tests {
    const DESKTOP: &str = include_str!("../../../packaging/linux/io.github.tomcslk.openfileman.desktop");
    const METAINFO: &str = include_str!("../../../packaging/linux/io.github.tomcslk.openfileman.metainfo.xml");

    #[test]
    fn packaging_matches_program() {
        assert!(DESKTOP.contains(&format!("Icon={}\n", crate::APP_ID)));
        assert!(METAINFO.contains(&format!("<id>{}</id>", crate::APP_ID)));
        // Der oberste Eintrag nennt die aktuelle Version
        let newest = METAINFO.split("<release version=\"").nth(1).and_then(|r| r.split('"').next());
        assert_eq!(newest, Some(env!("CARGO_PKG_VERSION")), "Eintrag unter releases in der metainfo.xml fehlt");
        let debian = include_str!("../../../packaging/linux/changelog");
        assert!(debian.starts_with(&format!("openfileman ({}-1) ", env!("CARGO_PKG_VERSION"))), "Eintrag in packaging/linux/changelog fehlt");
    }

    #[test]
    fn autostart_entry() {
        let text = super::autostart_text("/usr/bin/openfileman");
        assert!(text.contains("\nTryExec=/usr/bin/openfileman\n"));
        assert!(text.contains(&format!("\nIcon={}\nTerminal=false\nX-GNOME", crate::APP_ID)));
    }
}
