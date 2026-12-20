//! „Dateien“ ganz ersetzen (10.3): openfileman antwortet unter dem D-Bus-Namen `org.gnome.Nautilus`.
//!
//! Daran hängt, was sich nicht nach der Standardanwendung richtet: der Befehl `nautilus` (Startknopf), das Symbol von „Dateien“
//! und das der USB-Sticks in der Leiste und die Dateiaufträge vom Schreibtisch (Umbenennen, Einfügen, Ziehen, Löschen).
//! Hält ihn schon ein Programm, meldet sich `nautilus` nur dort und endet. Dazu kommt `org.gnome.NautilusPreviewer`, das die
//! Leertaste auf dem Schreibtisch ruft.
//!
//! Eingeschaltet ist es, wenn die Startdateien im Ordner des Nutzers liegen ([`files`]): sie gehen denen des Systems vor, und
//! D-Bus startet openfileman statt „Dateien“, wenn es nicht läuft. Läuft „Dateien“ beim Umschalten noch, rückt openfileman
//! nach, sobald es endet.
//!
//! Unter Cinnamon geht es um Nemo (12.3), und da genügt weniger: Schreibtisch, USB-Sticks und Ortsliste richten sich nach der
//! Standardanwendung. Fest auf Nemo zeigen nur der Menüeintrag und das angeheftete Symbol in der Leiste, beide über
//! `nemo.desktop`. Den Schreibtisch zeichnet weiter `nemo-desktop`. Welcher Dateimanager gemeint ist, sagt [`rival`].

use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::io;
use std::path::{Path, PathBuf};

use adw::prelude::*;
use dm_i18n::tr;
use gtk::{gio, glib};

use crate::{fileops, service};

const NAME: &str = "org.gnome.Nautilus";
const PATH: &str = "/org/gnome/Nautilus";
const OPERATIONS: &str = "org.gnome.Nautilus.FileOperations2";
const OPERATIONS_PATH: &str = "/org/gnome/Nautilus/FileOperations2";
const SEARCH_PATH: &str = "/org/gnome/Nautilus/SearchProvider";
const PREVIEWER: &str = "org.gnome.NautilusPreviewer";
const PREVIEWER_PATH: &str = "/org/gnome/NautilusPreviewer";

const XML: &str = "<node><interface name='org.gnome.Nautilus.FileOperations2'>\
<method name='CopyURIs'><arg type='as' name='sources' direction='in'/><arg type='s' name='destination' direction='in'/>\
<arg type='a{sv}' name='platform_data' direction='in'/></method>\
<method name='MoveURIs'><arg type='as' name='sources' direction='in'/><arg type='s' name='destination' direction='in'/>\
<arg type='a{sv}' name='platform_data' direction='in'/></method>\
<method name='EmptyTrash'><arg type='b' name='ask_confirmation' direction='in'/><arg type='a{sv}' name='platform_data' direction='in'/></method>\
<method name='TrashURIs'><arg type='as' name='uris' direction='in'/><arg type='a{sv}' name='platform_data' direction='in'/></method>\
<method name='DeleteURIs'><arg type='as' name='uris' direction='in'/><arg type='a{sv}' name='platform_data' direction='in'/></method>\
<method name='CreateFolder'><arg type='s' name='parent_uri' direction='in'/><arg type='s' name='new_folder_name' direction='in'/>\
<arg type='a{sv}' name='platform_data' direction='in'/></method>\
<method name='RenameURI'><arg type='s' name='uri' direction='in'/><arg type='s' name='new_name' direction='in'/>\
<arg type='a{sv}' name='platform_data' direction='in'/></method>\
<method name='Undo'><arg type='a{sv}' name='platform_data' direction='in'/></method>\
<method name='Redo'><arg type='a{sv}' name='platform_data' direction='in'/></method>\
<property name='UndoStatus' type='i' access='read'/></interface>\
<interface name='org.gnome.NautilusPreviewer'><method name='ShowFile'><arg type='s' name='FileUri' direction='in'/>\
<arg type='i' name='ParentXid' direction='in'/><arg type='b' name='CloseIfShown' direction='in'/></method></interface>\
<interface name='org.gtk.Application'><method name='Activate'><arg type='a{sv}' direction='in'/></method>\
<method name='Open'><arg type='as' direction='in'/><arg type='s' direction='in'/><arg type='a{sv}' direction='in'/></method>\
<method name='CommandLine'><arg type='o' direction='in'/><arg type='aay' direction='in'/><arg type='a{sv}' direction='in'/>\
<arg type='i' direction='out'/></method><property name='Busy' type='b' access='read'/></interface>\
<interface name='org.freedesktop.Application'><method name='Activate'><arg type='a{sv}' direction='in'/></method>\
<method name='Open'><arg type='as' direction='in'/><arg type='a{sv}' direction='in'/></method>\
<method name='ActivateAction'><arg type='s' direction='in'/><arg type='av' direction='in'/><arg type='a{sv}' direction='in'/></method>\
</interface></node>";

thread_local! {
    static HELD: RefCell<Option<Held>> = const { RefCell::new(None) };
    static WATCHING: Cell<bool> = const { Cell::new(false) };
}

/// Was angemeldet ist, zum Abmelden
struct Held {
    bus: gio::DBusConnection,
    objects: Vec<gio::RegistrationId>,
    actions: Option<gio::ActionGroupExportId>,
    names: Vec<crate::bus::Owned>,
}

impl Held {
    fn release(self) {
        for n in self.names {
            n.release();
        }
        for o in self.objects {
            let _ = self.bus.unregister_object(o);
        }
        if let Some(a) = self.actions {
            self.bus.unexport_action_group(a);
        }
    }
}

/// Anmelden, wenn „Dateien“ ersetzt ist (Nemo braucht das nicht). Geht wie `service::announce` schon vor GTK; Aufrufe warten auf die Hauptschleife.
pub fn announce(app: &adw::Application) {
    if std::env::var_os("DM_SCHNAPPSCHUSS").is_some() || HELD.with(|h| h.borrow().is_some()) || !answers_for_files() {
        return;
    }
    match register(app) {
        Ok(h) => HELD.with(|o| drop(o.replace(Some(h)))),
        Err(e) => eprintln!("„Dateien“ lässt sich nicht ersetzen: {e}"),
    }
}

/// Beim Start (GTK ist bereit).
pub fn start(app: &adw::Application) {
    if std::env::var_os("DM_SCHNAPPSCHUSS").is_none()
        && let Some(r) = replaced()
    {
        // Die Startdateien kann eine ältere Fassung geschrieben haben
        match write(r, &glib::user_data_dir(), Path::new(SYSTEM)) {
            Ok(true) => reload(),
            Ok(false) => (),
            Err(e) => eprintln!("{e}"),
        }
    }
    announce(app);
}

fn interface(name: &str) -> gio::DBusInterfaceInfo {
    gio::DBusNodeInfo::for_xml(XML).expect("Beschreibung gültig").lookup_interface(name).expect("Schnittstelle vorhanden")
}

fn register(app: &adw::Application) -> Result<Held, glib::Error> {
    let bus = gio::bus_get_sync(gio::BusType::Session, gio::Cancellable::NONE)?;
    let mut held = Held { bus: bus.clone(), objects: Vec::new(), actions: None, names: Vec::new() };
    let mut fill = || -> Result<(), glib::Error> {
        held.objects.push(
            bus.register_object(OPERATIONS_PATH, &interface(OPERATIONS))
                .method_call(|_, _, _, _, method, args, reply| {
                    // Wie „Dateien“ gleich antworten; was daraus wird, zeigen eigene Fenster
                    reply.return_value(None);
                    operation(method, &args);
                })
                .property(|_, _, _, _, _| undo_status().to_variant())
                .build()?,
        );
        let a = app.clone();
        held.objects.push(
            bus.register_object(PREVIEWER_PATH, &interface(PREVIEWER))
                .method_call(move |_, _, _, _, _, args, reply| {
                    let (uri, _, toggle) = args.get::<(String, i32, bool)>().unwrap_or_default();
                    crate::quickwindow::show(&a, gio::File::for_uri(&uri), toggle);
                    reply.return_value(None);
                })
                .build()?,
        );
        for name in ["org.gtk.Application", "org.freedesktop.Application"] {
            let a = app.clone();
            held.objects.push(
                bus.register_object(PATH, &interface(name))
                    .method_call(move |_, _, _, _, method, args, reply| {
                        call(&a, method, &args);
                        reply.return_value((method == "CommandLine").then(|| (0i32,).to_variant()).as_ref());
                    })
                    .property(|_, _, _, _, _| false.to_variant())
                    .build()?,
            );
        }
        // `nautilus` fragt zuerst danach und meldete sich sonst nicht an
        held.actions = Some(bus.export_action_group(PATH, &gio::SimpleActionGroup::new())?);
        held.objects.push(crate::shellsearch::serve_at(&bus, app, SEARCH_PATH)?);
        Ok(())
    };
    if let Err(e) = fill() {
        held.release();
        return Err(e);
    }
    // Die Namen erst zum Schluss: der Schreibtisch prüft beim Start einmal, ob die Schnittstelle da ist, und nähme sonst auf Dauer
    // eine ältere an
    for name in [NAME, PREVIEWER] {
        let log = |what: &'static str| {
            move || {
                if std::env::var_os("DM_ZEIT").is_some() {
                    eprintln!("{name}: {what}");
                }
            }
        };
        held.names.push(crate::bus::own(
            &bus,
            name,
            gio::BusNameOwnerFlags::NONE,
            log("übernommen"),
            log("hält ein anderes Programm"),
        ));
    }
    if !WATCHING.replace(true) {
        fileops::connect_undo_changed(undo_changed);
    }
    Ok(held)
}

// ─── Dateiaufträge vom Schreibtisch ────────────────────────────────────────────────────────────────

fn operation(method: &str, args: &glib::Variant) {
    let list = || args.child_value(0).get::<Vec<String>>().unwrap_or_default();
    let text = |i: usize| args.child_value(i).str().unwrap_or_default().to_string();
    match method {
        "CopyURIs" | "MoveURIs" => fileops::alone_transfer(list(), &gio::File::for_uri(&text(1)), method == "MoveURIs"),
        "TrashURIs" => fileops::alone_trash(list()),
        "DeleteURIs" => fileops::alone_delete(list(), false),
        // Auch wenn der Aufrufer nicht fragen will: geleert wird nie ohne Rückfrage
        "EmptyTrash" => fileops::alone_empty_trash(),
        "RenameURI" => fileops::alone_rename(text(0), text(1)),
        "CreateFolder" => fileops::alone_folder(text(0), text(1)),
        "Undo" => fileops::alone_step(false),
        "Redo" => fileops::alone_step(true),
        _ => (),
    }
}

/// 0: nichts, 1: es lässt sich etwas zurücknehmen, 2: nur etwas wiederholen
fn undo_status() -> i32 {
    match (fileops::can_undo(), fileops::can_redo()) {
        (true, _) => 1,
        (_, true) => 2,
        _ => 0,
    }
}

fn undo_changed() {
    let Some(bus) = HELD.with(|h| h.borrow().as_ref().map(|h| h.bus.clone())) else { return };
    let changed = glib::VariantDict::new(None);
    changed.insert("UndoStatus", undo_status());
    let args = glib::Variant::tuple_from_iter([OPERATIONS.to_variant(), changed.end(), Vec::<String>::new().to_variant()]);
    let _ = bus.emit_signal(None, OPERATIONS_PATH, "org.freedesktop.DBus.Properties", "PropertiesChanged", Some(&args));
}

// ─── Aufrufe wie `nautilus …` ──────────────────────────────────────────────────────────────────────

fn call(app: &adw::Application, method: &str, args: &glib::Variant) {
    // Die Angaben der Umgebung stehen immer zuletzt
    let platform = glib::VariantDict::new(Some(&args.child_value(args.n_children().saturating_sub(1))));
    let id = ["activation-token", "desktop-startup-id"].iter().find_map(|k| platform.lookup::<String>(k).ok().flatten()).unwrap_or_default();
    match method {
        "Open" => {
            let uris = args.child_value(0).get::<Vec<String>>().unwrap_or_default();
            open(app, uris.iter().map(|u| gio::File::for_uri(u)).collect(), &id, true);
        }
        "CommandLine" => command_line(app, &args.child_value(1), &platform, &id),
        "ActivateAction" if args.child_value(0).str() != Some("new-window") => (),
        _ => crate::window::open_for(app, &[], &id),
    }
}

/// `nautilus [--new-window] [--select] [ORT …]`
fn command_line(app: &adw::Application, argv: &glib::Variant, platform: &glib::VariantDict, id: &str) {
    let options = glib::VariantDict::new(platform.lookup_value("options", Some(glib::VariantTy::VARDICT)).as_ref());
    // Nur eine Auskunft: der Schreibtisch ruft bei jeder Anmeldung `nautilus --version`
    if ["version", "quit", "check", "help"].iter().any(|o| options.contains(o)) {
        return;
    }
    let cwd = platform.lookup_value("cwd", None).map(|v| v.data().to_vec()).and_then(|b| dm_core::choose::path_from_bytes(&b));
    let files: Vec<gio::File> = places(argv, &options)
        .iter()
        .map(|a| match &cwd {
            Some(d) => gio::File::for_commandline_arg_and_cwd(a, d),
            None => gio::File::for_commandline_arg(a),
        })
        .collect();
    if files.is_empty() {
        crate::window::open_for(app, &[], id);
    } else if options.contains("select") {
        service::show_items(app, files, id);
    } else if options.contains("new-window") {
        crate::window::open_for(app, &files, id);
    } else {
        open(app, files, id, false);
    }
}

/// Orte auf der Befehlszeile. Das aufrufende Programm hat sie schon gelesen und schickt sie als Option ohne Namen; was übrig
/// blieb, steht weiter in den Argumenten.
fn places(argv: &glib::Variant, options: &glib::VariantDict) -> Vec<std::ffi::OsString> {
    use std::os::unix::ffi::OsStringExt;
    let text = |v: glib::Variant| {
        let mut b = match v.str() {
            Some(s) => s.as_bytes().to_vec(),
            None => v.get::<Vec<u8>>().unwrap_or_default(),
        };
        while b.last() == Some(&0) {
            b.pop();
        }
        std::ffi::OsString::from_vec(b)
    };
    let mut all: Vec<_> = Vec::new();
    for v in options.lookup_value("", None).iter().chain(options.lookup_value("G_OPTION_REMAINING", None).iter()) {
        if v.type_().is_array() {
            all.extend(v.iter().map(text));
        }
    }
    let rest = argv.iter().skip(1).map(text).filter(|a| !a.as_encoded_bytes().starts_with(b"-"));
    all.extend(rest);
    all.retain(|a| !a.is_empty());
    all
}

/// Ordner zeigen, Dateien in ihrem Ordner markieren. `extract`: geöffnet wie ein Dokument, Archive dann entpacken.
pub fn open(app: &adw::Application, files: Vec<gio::File>, id: &str, extract: bool) {
    if files.is_empty() {
        return crate::window::open_for(app, &[], id);
    }
    let (app, id) = (app.clone(), id.to_string());
    // Schon hier: ohne Fenster endete das Programm, bevor die Aufgabe drankommt
    let hold = app.hold();
    glib::spawn_future_local(async move {
        let _hold = hold;
        let (mut dirs, mut items, mut archives) = (Vec::new(), Vec::new(), Vec::new());
        for f in files {
            let info = f.query_info_future("standard::type,standard::content-type", gio::FileQueryInfoFlags::NONE, glib::Priority::DEFAULT).await;
            // Was sich nicht abfragen lässt, ist meist ein Netzort, der erst verbunden werden muss
            match info {
                Ok(i) if i.file_type() == gio::FileType::Regular => {
                    let archive = extract && i.content_type().is_some_and(|t| dm_core::unpack::is_archive(&t)) && f.is_native();
                    if archive { archives.push(f.uri().to_string()) } else { items.push(f) }
                }
                _ => dirs.push(f),
            }
        }
        if !archives.is_empty() {
            fileops::alone_extract(archives, None);
        }
        if !dirs.is_empty() {
            service::show_folders(&app, dirs, &id);
        }
        if !items.is_empty() {
            service::show_items(&app, items, &id);
        }
    });
}

// ─── Ein- und ausschalten ──────────────────────────────────────────────────────────────────────────

const PROGRAM: &str = "/usr/bin/openfileman";
const SYSTEM: &str = "/usr/share";
/// Erste Zeile unserer Dateien; andere fassen wir nicht an
const MARK: &str = "# Written by openfileman (Settings > General). Safe to delete.";

/// Ein Dateimanager, den openfileman ganz ersetzen kann
#[derive(Debug, PartialEq)]
pub struct Rival {
    /// Menüeintrag
    pub id: &'static str,
    /// Dienste und was startet, wenn es openfileman nicht mehr gibt
    services: &'static [(&'static str, &'static str)],
    /// Befehl im Menüeintrag, wenn es openfileman nicht mehr gibt; `None`: der Eintrag startet über D-Bus
    otherwise: Option<&'static str>,
}

/// „Dateien“ von GNOME und Zorin
pub const FILES: Rival = Rival {
    id: "org.gnome.Nautilus.desktop",
    services: &[
        (NAME, "/usr/bin/nautilus --gapplication-service"),
        ("org.freedesktop.FileManager1", "/usr/bin/nautilus --gapplication-service"),
        (PREVIEWER, "/usr/libexec/org.gnome.NautilusPreviewer"),
    ],
    otherwise: None,
};

/// Nemo von Cinnamon
pub const NEMO: Rival = Rival {
    id: "nemo.desktop",
    services: &[("org.freedesktop.FileManager1", "/usr/bin/nemo --no-default-window")],
    otherwise: Some("/usr/bin/nemo"),
};

/// Der Dateimanager dieser Oberfläche zuerst. Auf anderen Oberflächen kann trotzdem einer der beiden eingerichtet sein.
fn rivals(desktop: &str) -> [&'static Rival; 2] {
    if desktop.split(':').any(|d| d.eq_ignore_ascii_case("X-Cinnamon")) { [&NEMO, &FILES] } else { [&FILES, &NEMO] }
}

/// Wen openfileman hier ganz ersetzt oder ersetzen könnte; `None`: keinen, den es dafür gut genug kennt.
pub fn rival() -> Option<&'static Rival> {
    let desktop = std::env::var("XDG_CURRENT_DESKTOP").unwrap_or_default();
    replaced().or_else(|| rivals(&desktop).into_iter().find(|r| menu_file(Path::new(SYSTEM), r).is_file()))
}

fn service_file(data: &Path, name: &str) -> PathBuf {
    data.join("dbus-1/services").join(format!("{name}.service"))
}

fn menu_file(data: &Path, rival: &Rival) -> PathBuf {
    data.join("applications").join(rival.id)
}

fn service_text(name: &str, otherwise: &str) -> String {
    // Das Paket kann beim Entfernen nicht in die Ordner der Nutzer greifen: dann soll „Dateien“ trotzdem wieder starten
    format!(
        "{MARK}\n[D-BUS Service]\nName={name}\n\
Exec=/bin/sh -c '[ -x {PROGRAM} ] && exec {PROGRAM} --gapplication-service; exec {otherwise}'\n"
    )
}

/// Menüeintrag des anderen mit seinem Namen, aber unsichtbar und mit openfileman dahinter. Die Leiste und das Symbol für
/// USB-Sticks suchen ihn unter seiner Kennung.
fn menu_text(rival: &Rival, system: &str) -> String {
    let keep = |l: &&str| {
        let key = l.split(['=', '[']).next().unwrap_or_default().trim();
        // Ubuntu und Zorin übersetzen den Namen über einen eigenen Katalog statt mit `Name[de]`
        ["Name", "Comment", "Icon", "Categories", "MimeType"].contains(&key) || key.ends_with("Gettext-Domain")
    };
    let group = system.lines().skip_while(|l| l.trim() != "[Desktop Entry]").skip(1).take_while(|l| !l.starts_with('['));
    let names: Vec<&str> = group.filter(keep).collect();
    let names = names.join("\n");
    let start = match rival.otherwise {
        // Gestartet wird über D-Bus, also über `open`; `Exec` ist nur für Programme, die das nicht können
        None => format!("Exec={PROGRAM} %U\nDBusActivatable=true"),
        // Wie bei den Diensten: ohne openfileman startet wieder der andere
        Some(o) => format!("Exec=/bin/sh -c '[ -x {PROGRAM} ] && exec {PROGRAM} \"$@\"; exec {o} \"$@\"' sh %U"),
    };
    format!("{MARK}\n[Desktop Entry]\nType=Application\n{names}\n{start}\nStartupNotify=true\nNoDisplay=true\n")
}

fn ours(file: &Path) -> bool {
    std::fs::read_to_string(file).is_ok_and(|t| t.starts_with(MARK))
}

/// Lässt es sich hier einschalten? Nur mit dem Paket und mit einem bekannten Dateimanager, sonst gibt es nichts zu ersetzen.
pub fn available() -> bool {
    crate::portal::installed() && Path::new(PROGRAM).is_file() && rival().is_some()
}

/// Wen openfileman gerade ersetzt, erkennbar an der Startdatei bzw. (Nemo) am Menüeintrag
fn replaced() -> Option<&'static Rival> {
    let data = glib::user_data_dir();
    if answers_for_files() { Some(&FILES) } else { ours(&menu_file(&data, &NEMO)).then_some(&NEMO) }
}

pub fn is_on() -> bool {
    replaced().is_some()
}

/// Steht openfileman für „Dateien“ ein? Dann ist es auch die Anwendung für Archive, ein Doppelklick entpackt sie.
pub fn answers_for_files() -> bool {
    ours(&service_file(&glib::user_data_dir(), NAME))
}

/// Ein- oder ausschalten; gilt sofort, auch für den Schreibtisch.
pub fn set(app: &adw::Application, on: bool) -> Result<(), String> {
    let data = glib::user_data_dir();
    if on {
        let rival = rival().ok_or_else(|| tr!("settings-manager-none"))?;
        write(rival, &data, Path::new(SYSTEM))?;
        reload();
        // Antworten kann nur, was läuft
        service::set_background(app, true)?;
        announce(app);
    } else {
        remove(&data)?;
        reload();
        if let Some(h) = HELD.with(|h| h.take()) {
            h.release();
        }
    }
    Ok(())
}

/// `true`: es hat sich etwas geändert.
fn write(rival: &Rival, data: &Path, system: &Path) -> Result<bool, String> {
    let failed = |e: io::Error| tr!("settings-replace-failed", error = e.to_string());
    let mut files: HashMap<PathBuf, String> = HashMap::new();
    for (name, otherwise) in rival.services {
        let file = service_file(data, name);
        if file.exists() && !ours(&file) {
            return Err(tr!("settings-replace-foreign", file = file.display().to_string()));
        }
        files.insert(file, service_text(name, otherwise));
    }
    // Einen selbst geänderten Menüeintrag lassen wir stehen; ohne unseren bleibt der andere nur im Menü
    let menu = menu_file(data, rival);
    if !menu.exists() || ours(&menu) {
        let text = std::fs::read_to_string(menu_file(system, rival)).unwrap_or_default();
        files.insert(menu, menu_text(rival, &text));
    }
    files.retain(|f, text| std::fs::read_to_string(f).ok().as_ref() != Some(text));
    let changed = !files.is_empty();
    for (file, text) in files {
        let done = file.parent().map_or(Ok(()), std::fs::create_dir_all).and_then(|()| std::fs::write(&file, text));
        if let Err(e) = done {
            let _ = remove(data);
            return Err(failed(e));
        }
    }
    Ok(changed)
}

fn remove(data: &Path) -> Result<(), String> {
    // Der Dienst `FileManager1` steht bei beiden, deshalb kann er beim zweiten Mal schon weg sein
    let files = [&FILES, &NEMO].into_iter().flat_map(|r| r.services.iter().map(|(name, _)| service_file(data, name)).chain([menu_file(data, r)]));
    for f in files.filter(|f| ours(f)) {
        std::fs::remove_file(&f).map_err(|e| tr!("settings-replace-failed", error = e.to_string()))?;
    }
    Ok(())
}

/// D-Bus seine Startdateien neu lesen lassen. Von selbst sieht er nur in Ordner, die es bei der Anmeldung schon gab.
fn reload() {
    let Ok(bus) = gio::bus_get_sync(gio::BusType::Session, gio::Cancellable::NONE) else { return };
    let name = "org.freedesktop.DBus";
    let done = bus.call_sync(
        Some(name),
        "/org/freedesktop/DBus",
        name,
        "ReloadConfig",
        None,
        None,
        gio::DBusCallFlags::NONE,
        3000,
        gio::Cancellable::NONE,
    );
    if let Err(e) = done {
        eprintln!("D-Bus liest seine Dienste nicht neu: {e}");
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const ENTRY: &str = "[Desktop Entry]\nName=Files\nName[de]=Dateien\nExec=nautilus --new-window %U\nIcon=org.gnome.Nautilus\n\
DBusActivatable=true\nX-Ubuntu-Gettext-Domain=nautilus\nMimeType=inode/directory;\nActions=new-window;\n\n[Desktop Action new-window]\nName=New Window\nExec=nautilus\n";

    #[test]
    fn menueeintrag() {
        let t = menu_text(&FILES, ENTRY);
        assert!(t.contains("\nName[de]=Dateien\n") && t.contains("\nMimeType=inode/directory;\n") && t.contains("\nNoDisplay=true\n"), "{t}");
        assert!(t.contains("\nExec=/usr/bin/openfileman %U\n") && t.contains("\nX-Ubuntu-Gettext-Domain=nautilus\n"));
        assert!(!t.contains("nautilus ") && !t.contains("New Window") && !t.contains("Actions"));
    }

    #[test]
    fn dateien_schreiben_und_wegnehmen() {
        let dir = tempfile::tempdir().unwrap();
        let (data, system) = (dir.path().join("data"), dir.path().join("system"));
        std::fs::create_dir_all(system.join("applications")).unwrap();
        std::fs::write(menu_file(&system, &FILES), ENTRY).unwrap();
        assert!(write(&FILES, &data, &system).unwrap());
        assert!(!write(&FILES, &data, &system).unwrap());
        assert!(ours(&service_file(&data, NAME)) && ours(&menu_file(&data, &FILES)));
        let text = std::fs::read_to_string(service_file(&data, PREVIEWER)).unwrap();
        assert!(text.contains("\nName=org.gnome.NautilusPreviewer\n") && text.ends_with("exec /usr/libexec/org.gnome.NautilusPreviewer'\n"));
        remove(&data).unwrap();
        assert!(!service_file(&data, NAME).exists() && !menu_file(&data, &FILES).exists());

        // Fremdes bleibt
        std::fs::write(menu_file(&data, &FILES), "eigener Eintrag").unwrap();
        write(&FILES, &data, &system).unwrap();
        remove(&data).unwrap();
        assert_eq!(std::fs::read_to_string(menu_file(&data, &FILES)).unwrap(), "eigener Eintrag");
        std::fs::write(service_file(&data, NAME), "eigener Dienst").unwrap();
        assert!(write(&FILES, &data, &system).is_err());
        assert!(!service_file(&data, PREVIEWER).exists());
        assert_eq!(std::fs::read_to_string(service_file(&data, NAME)).unwrap(), "eigener Dienst");
    }

    #[test]
    fn nemo_ersetzen() {
        let dir = tempfile::tempdir().unwrap();
        let (data, system) = (dir.path().join("data"), dir.path().join("system"));
        std::fs::create_dir_all(system.join("applications")).unwrap();
        let entry = "[Desktop Entry]\nName=Files\nName[de]=Dateien\nExec=nemo %U\nIcon=folder\nActions=open-home;\n\n[Desktop Action open-home]\nExec=nemo %U\n";
        std::fs::write(menu_file(&system, &NEMO), entry).unwrap();
        assert!(write(&NEMO, &data, &system).unwrap());
        let text = std::fs::read_to_string(menu_file(&data, &NEMO)).unwrap();
        // Über D-Bus ließe es sich nicht starten, `nemo` ist kein gültiger Name dafür
        assert!(text.contains("\nNoDisplay=true\n") && !text.contains("DBusActivatable") && !text.contains("Actions"), "{text}");
        let exec = text.lines().find_map(|l| l.strip_prefix("Exec=")).unwrap().replace("%U", "'/tmp/a b' /tmp/c");
        let argv = glib::shell_parse_argv(&exec).unwrap();
        assert_eq!(argv[..2], ["/bin/sh", "-c"]);
        assert_eq!(argv[3..], ["sh", "/tmp/a b", "/tmp/c"]);
        assert!(service_file(&data, "org.freedesktop.FileManager1").exists() && !service_file(&data, NAME).exists());
        remove(&data).unwrap();
        assert!(!menu_file(&data, &NEMO).exists() && !service_file(&data, "org.freedesktop.FileManager1").exists());
    }

    #[test]
    fn dateimanager_der_oberflaeche() {
        assert_eq!(rivals("X-Cinnamon")[0], &NEMO);
        assert_eq!(rivals("zorin:GNOME")[0], &FILES);
        assert_eq!(rivals("")[0], &FILES);
    }

    #[test]
    fn befehlszeile() {
        let argv = [b"nautilus\0".to_vec(), b"--new-window\0".to_vec()].to_variant();
        let o = glib::VariantDict::new(None);
        assert!(places(&argv, &o).is_empty());
        o.insert("", vec!["Bilder", "file:///tmp"]);
        assert_eq!(places(&argv, &o), ["Bilder", "file:///tmp"]);
        let o = glib::VariantDict::new(None);
        o.insert("", vec![b"/tmp/a b\0".to_vec()]);
        assert_eq!(places(&argv, &o), ["/tmp/a b"]);
    }

    #[test]
    fn beschreibung() {
        for n in [OPERATIONS, PREVIEWER, "org.gtk.Application", "org.freedesktop.Application"] {
            interface(n);
        }
    }
}
