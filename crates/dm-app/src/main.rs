//! Dateimanager (Arbeitstitel): GTK4 + libadwaita. Phase 1 (`PLAN.md`), Oberfläche nach dem Entwurf
//! (`PLAN.md` Abschnitt 5).
//!
//! Aufruf: `dateimanager [ORDNER|URI …]` – je Angabe ein Fenster, ohne Angabe der Home-Ordner.

mod format;
mod icons;
mod item;
mod pane;
mod pathbar;
mod sidebar;
mod window;

use adw::prelude::*;
use gtk::{gdk, gio, glib};

const APP_ID: &str = "io.github.tomcslk.Dateimanager";

fn main() -> glib::ExitCode {
    let mut flags = gio::ApplicationFlags::HANDLES_OPEN;
    // Prüf-Schnappschuss läuft getrennt von einem offenen Dateimanager
    if std::env::var_os("DM_SCHNAPPSCHUSS").is_some() {
        flags |= gio::ApplicationFlags::NON_UNIQUE;
    }
    let app = adw::Application::builder().application_id(APP_ID).flags(flags).build();
    app.connect_startup(|_| load_css());
    app.connect_activate(|app| window::open(app, gio::File::for_path(glib::home_dir())));
    app.connect_open(|app, files, _| {
        for f in files {
            window::open(app, f.clone());
        }
    });
    for (action, keys) in [
        ("win.back", &["<Alt>Left", "<Alt>KP_Left", "Back"][..]),
        ("win.forward", &["<Alt>Right", "<Alt>KP_Right", "Forward"]),
        ("win.up", &["<Alt>Up"]),
        ("win.home", &["<Alt>Home"]),
        ("win.location", &["<Control>l", "F6"]),
        ("win.filter", &["<Control>f"]),
        ("win.hidden", &["<Control>h"]),
        ("win.reload", &["F5", "<Control>r"]),
        ("win.new-window", &["<Control>n"]),
        ("win.close", &["<Control>w"]),
        ("win.sidebar", &["F9"]),
    ] {
        app.set_accels_for_action(action, keys);
    }
    app.run()
}

fn load_css() {
    let provider = gtk::CssProvider::new();
    provider.load_from_string(include_str!("style.css"));
    if let Some(display) = gdk::Display::default() {
        gtk::style_context_add_provider_for_display(&display, &provider, gtk::STYLE_PROVIDER_PRIORITY_APPLICATION);
    }
}
