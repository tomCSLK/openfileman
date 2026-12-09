//! Dateimanager (Arbeitstitel): GTK4 + libadwaita. Phase 1 (`PLAN.md`).
//!
//! Aufruf: `dateimanager [ORDNER|URI …]` – je Angabe ein Fenster, ohne Angabe der Home-Ordner.

mod format;
mod item;
mod pane;

use std::rc::Rc;

use adw::prelude::*;
use gtk::{gio, glib};

use pane::Pane;

const APP_ID: &str = "io.github.tomcslk.Dateimanager";

fn main() -> glib::ExitCode {
    let app = adw::Application::builder().application_id(APP_ID).flags(gio::ApplicationFlags::HANDLES_OPEN).build();
    app.connect_activate(|app| new_window(app, gio::File::for_path(glib::home_dir())));
    app.connect_open(|app, files, _| {
        for f in files {
            new_window(app, f.clone());
        }
    });
    for (action, keys) in [
        ("win.back", &["<Alt>Left", "<Alt>KP_Left", "Back"][..]),
        ("win.forward", &["<Alt>Right", "<Alt>KP_Right", "Forward"]),
        ("win.up", &["<Alt>Up", "BackSpace"]),
        ("win.home", &["<Alt>Home"]),
        ("win.location", &["<Control>l", "F6"]),
        ("win.filter", &["<Control>f"]),
        ("win.hidden", &["<Control>h"]),
        ("win.reload", &["F5", "<Control>r"]),
        ("win.new-window", &["<Control>n"]),
        ("win.close", &["<Control>w"]),
    ] {
        app.set_accels_for_action(action, keys);
    }
    app.run()
}

fn new_window(app: &adw::Application, start: gio::File) {
    let toasts = adw::ToastOverlay::new();
    let t = toasts.clone();
    let pane = Pane::new(start, move |msg| t.add_toast(adw::Toast::new(msg)));
    toasts.set_child(Some(&pane.root));

    let header = adw::HeaderBar::new();
    header.set_title_widget(Some(&adw::WindowTitle::new("Dateimanager", "")));

    let toolbar = adw::ToolbarView::new();
    toolbar.add_top_bar(&header);
    toolbar.set_content(Some(&toasts));

    let window = adw::ApplicationWindow::builder()
        .application(app)
        .title("Dateimanager")
        .default_width(1100)
        .default_height(720)
        .content(&toolbar)
        .build();

    add_actions(&window, &pane);
    window.present();
    pane.focus_list();
}

fn add_actions(window: &adw::ApplicationWindow, pane: &Rc<Pane>) {
    let add = |name: &str, f: fn(&Rc<Pane>)| {
        let action = gio::SimpleAction::new(name, None);
        let weak = Rc::downgrade(pane);
        action.connect_activate(move |_, _| {
            if let Some(p) = weak.upgrade() {
                f(&p);
            }
        });
        window.add_action(&action);
    };
    add("back", |p| p.go_back());
    add("forward", |p| p.go_forward());
    add("up", |p| p.go_up());
    add("home", |p| p.go_home());
    add("location", |p| p.focus_path());
    add("filter", |p| p.focus_filter());
    add("hidden", |p| p.toggle_hidden());
    add("reload", |p| p.reload());

    let new_win = gio::SimpleAction::new("new-window", None);
    let weak = Rc::downgrade(pane);
    let app_weak = window.application().map(|a| a.downgrade());
    new_win.connect_activate(move |_, _| {
        if let (Some(p), Some(app)) = (weak.upgrade(), app_weak.as_ref().and_then(|a| a.upgrade())) {
            new_window(app.downcast_ref::<adw::Application>().expect("adw::Application"), p.location());
        }
    });
    window.add_action(&new_win);

    let close = gio::SimpleAction::new("close", None);
    let w = window.downgrade();
    close.connect_activate(move |_, _| {
        if let Some(w) = w.upgrade() {
            w.close();
        }
    });
    window.add_action(&close);

    // Das Fenster hält den Bereich am Leben
    let keep = pane.clone();
    window.connect_destroy(move |_| {
        let _ = &keep;
    });
}
