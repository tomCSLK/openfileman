//! openfileman: Dateimanager mit GTK4 + libadwaita. Phase 1 (`PLAN.md`), Oberfläche nach dem Entwurf
//! (`PLAN.md` Abschnitt 5).
//!
//! Aufruf: `openfileman [ORDNER|URI …]` – je Angabe ein Tab, ohne Angabe der eingestellte Startordner.

mod access;
mod archivepage;
mod bus;
mod chooser;
mod compare;
mod connect;
mod contextmenu;
mod desktop;
mod dnd;
mod drives;
mod fileops;
mod folderpick;
mod format;
mod formatdrive;
mod icons;
mod item;
mod language;
mod launch;
mod login;
mod masse;
mod netfind;
mod openwith;
mod pane;
mod pathbar;
mod pdfpage;
mod portal;
mod prefs;
mod preview;
mod progress;
mod properties;
mod quicklook;
mod quickwindow;
mod renamemany;
mod search;
mod service;
mod settings;
mod shellsearch;
mod shortcuts;
mod sidebar;
mod split;
mod tabs;
mod textpage;
mod thumbs;
mod transfers;
mod window;

use adw::prelude::*;
use gtk::{gio, glib};

const APP_ID: &str = "io.github.tomcslk.openfileman";

fn main() -> glib::ExitCode {
    if std::env::args_os().nth(1).is_some_and(|a| a == "--version") {
        println!("openfileman {}", env!("CARGO_PKG_VERSION"));
        return glib::ExitCode::SUCCESS;
    }
    service::limit_memory();
    // Fenster ohne Hauptfenster (Fortschritt und Fragen vom Schreibtisch, 10.3) stünden sonst ohne Symbol in der Leiste
    glib::set_prgname(Some(APP_ID));
    language::start();
    // Vor GTK, siehe dort
    portal::announce();
    let mut flags = gio::ApplicationFlags::HANDLES_OPEN;
    // Prüf-Schnappschuss läuft getrennt von einem offenen Dateimanager
    if std::env::var_os("DM_SCHNAPPSCHUSS").is_some() {
        flags |= gio::ApplicationFlags::NON_UNIQUE;
    }
    let app = adw::Application::builder().application_id(APP_ID).flags(flags).build();
    app.connect_startup(|app| {
        access::load_css();
        // Suchindex (4.2) aus dem Zwischenspeicher laden, veraltet im Hintergrund neu einlesen; „Im Ordner anzeigen“
        service::start(app);
        // Auswahldialog für andere Programme (10.1)
        portal::start(app);
        // Dateisuche im Startmenü und in der Übersicht (10.2)
        shellsearch::start(app);
        // Statt „Dateien“ am Startknopf, in der Leiste und auf dem Schreibtisch (10.3)
        desktop::start(app);
        window::watch(app);
        // Strg+Q: alle Fenster schließen
        let quit = gio::SimpleAction::new("quit", None);
        let a = app.clone();
        quit.connect_activate(move |_, _| {
            let a2 = a.clone();
            match a.active_window() {
                Some(w) => fileops::confirm_quit(&w, move || quit_app(&a2)),
                None => quit_app(&a2),
            }
        });
        app.add_action(&quit);
    });
    // Beim Start ab der Anmeldung schon vor GTK, sonst ist „Dateien“ schneller
    if service::is_service_start() && settings::get().background {
        service::announce(&app);
    }
    if service::is_service_start() {
        desktop::announce(&app);
    }
    app.connect_activate(|app| window::open(app, &[]));
    // Gesammelte Änderungen an den Einstellungen nicht verlieren
    // und keine halb kopierten Dateien liegen lassen
    app.connect_shutdown(|_| {
        settings::flush();
        fileops::shutdown();
    });
    // Mehrere Angaben: ein Fenster mit je einem Tab. Dateien statt Ordnern kommen von Programmen, die openfileman über den
    // Menüeintrag von „Dateien“ starten (10.3), und vom Schreibtisch von Cinnamon bei „Im Ordner anzeigen“ (12.3): entpackt wird
    // deshalb nur anstelle von „Dateien“
    app.connect_open(|app, files, _| {
        if files.iter().all(|f| f.is_native() && f.path().is_some_and(|p| p.is_file())) {
            desktop::open(app, files.to_vec(), "", desktop::answers_for_files());
        } else {
            window::open(app, files);
        }
    });
    for (action, keys) in [
        ("win.back", &["<Alt>Left", "<Alt>KP_Left", "Back"][..]),
        ("win.forward", &["<Alt>Right", "<Alt>KP_Right", "Forward"]),
        ("win.up", &["<Alt>Up"]),
        ("win.home", &["<Alt>Home"]),
        ("win.location", &["<Control>l", "<Alt>d", "F6"]),
        ("win.filter", &["<Control>f"]),
        ("win.hidden", &["<Control>h"]),
        ("win.reload", &["F5", "<Control>r"]),
        ("win.new-window", &["<Control>n"]),
        ("win.close-tab", &["<Control>w"]),
        ("win.close-window", &["<Control><Shift>w"]),
        ("win.new-tab", &["<Control>t"]),
        ("win.next-tab", &["<Control>Tab", "<Control>Page_Down"]),
        ("win.prev-tab", &["<Control><Shift>Tab", "<Control><Shift>ISO_Left_Tab", "<Control>Page_Up"]),
        ("win.sidebar", &["F9"]),
        ("win.preview", &["<Alt>p"]),
        ("win.split", &["F3"]),
        ("win.compare", &["<Control>F3"]),
        ("win.view::details", &["<Control>1", "<Control>KP_1"]),
        ("win.view::list", &["<Control>2", "<Control>KP_2"]),
        ("win.view::icons", &["<Control>3", "<Control>KP_3"]),
        ("win.settings", &["<Control>comma"]),
        ("win.shortcuts", &["<Control>question"]),
        ("app.quit", &["<Control>q"]),
        ("win.new-folder", &["<Control><Shift>n"]),
        ("win.rename", &["F2"]),
        ("win.trash", &["Delete", "KP_Delete"]),
        ("win.delete", &["<Shift>Delete", "<Shift>KP_Delete"]),
        ("win.undo", &["<Control>z"]),
        ("win.redo", &["<Control><Shift>z", "<Control>y"]),
        ("win.duplicate", &["<Control>d"]),
        ("win.link", &["<Control>m"]),
        ("win.copy", &["<Control>c"]),
        ("win.cut", &["<Control>x"]),
        ("win.paste", &["<Control>v"]),
        ("win.copy-to-other", &["<Shift>F5"]),
        ("win.move-to-other", &["<Shift>F6"]),
        ("win.copy-path", &["<Control><Shift>c"]),
        ("win.context-menu", &["Menu", "<Shift>F10"]),
        ("win.properties", &["<Alt>Return"]),
        ("win.search-everywhere", &["<Control><Shift>f"]),
        ("win.restore-tab", &["<Control><Shift>t"]),
        ("win.move-tab-left", &["<Control><Shift>Page_Up"]),
        ("win.move-tab-right", &["<Control><Shift>Page_Down"]),
    ] {
        app.set_accels_for_action(action, keys);
    }
    for n in 0..9 {
        app.set_accels_for_action(&format!("win.select-tab({n})"), &[&format!("<Alt>{}", n + 1)]);
    }
    app.run()
}

/// Beenden; im Hintergrundbetrieb nur alle Fenster schließen. Ein Auswahldialog gehört einem anderen Programm und
/// bleibt offen, danach endet das Programm von selbst.
fn quit_app(app: &adw::Application) {
    let choosing = app.windows().iter().any(chooser::is_chooser);
    if !service::background() && !choosing {
        return app.quit();
    }
    settings::flush();
    fileops::shutdown();
    for w in app.windows().into_iter().filter(|w| !chooser::is_chooser(w)) {
        w.destroy();
    }
}
