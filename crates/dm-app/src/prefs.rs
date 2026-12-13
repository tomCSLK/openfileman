//! Dialog „Einstellungen“ (Schritte 6.3 und 6.4) nach Entwurf „Einstellungen“: drei Seiten (Allgemein, Ansicht,
//! Suche), alles gilt sofort. Aufruf über die Seitenleiste unten oder Strg+Komma.
//!
//! Gespeichert wird in `settings.rs`; den Standard-Dateimanager und den Hintergrundbetrieb regelt `service.rs`, den
//! Suchindex `search.rs`.

use std::cell::Cell;
use std::rc::Rc;

use adw::prelude::*;
use gtk::{gio, glib};

use crate::fileops::test_env;
use crate::icons::{self, draw};
use crate::pane::ViewMode;
use crate::settings::{self, Start, Thumbs};
use crate::{search, service};

type Notify = Rc<dyn Fn(&str)>;

pub fn show(window: &adw::ApplicationWindow, notify: Notify) {
    // Strg+Komma bei schon offenem Dialog
    if window.visible_dialog().is_some() {
        return;
    }
    let dialog = adw::Dialog::builder().title("Einstellungen").content_width(crate::access::scaled(640)).content_height(560).build();
    dialog.add_css_class("dm-prefs");

    let pages = gtk::Stack::new();
    pages.set_vexpand(true);
    let tabs = gtk::Box::new(gtk::Orientation::Horizontal, 4);
    tabs.set_valign(gtk::Align::Center);
    let mut first: Option<gtk::ToggleButton> = None;
    let want = test_env("DM_EINSTELLUNGSSEITE");
    for (id, name, icon, page) in [
        ("allgemein", "Allgemein", draw::SLIDERS, general(&dialog, window, &notify)),
        ("ansicht", "Ansicht", draw::DETAILS, view(window)),
        ("suche", "Suche", draw::SEARCH, index(&dialog)),
    ] {
        let scroller = gtk::ScrolledWindow::builder().hscrollbar_policy(gtk::PolicyType::Never).child(&page).build();
        pages.add_named(&scroller, Some(id));
        let content = gtk::Box::new(gtk::Orientation::Horizontal, 8);
        content.append(&icons::widget(icon, 16, 1.8));
        content.append(&gtk::Label::new(Some(name)));
        let tab = gtk::ToggleButton::builder().child(&content).build();
        crate::access::name(&tab, name);
        tab.add_css_class("flat");
        tab.add_css_class("dm-prefs-tab");
        tab.set_group(first.as_ref());
        let p = pages.clone();
        tab.connect_toggled(move |t| {
            if t.is_active() {
                p.set_visible_child_name(id);
            }
        });
        tab.set_active(first.is_none() || want.as_deref() == Some(id));
        tabs.append(&tab);
        first.get_or_insert(tab);
    }

    let title = gtk::Label::builder().label("Einstellungen").xalign(0.0).build();
    title.add_css_class("dm-prefs-title");
    let close = gtk::Button::builder()
        .child(&icons::widget(draw::CLOSE, 11, 3.0))
        .tooltip_text("Schließen (Esc)")
        .valign(gtk::Align::Center)
        .build();
    close.add_css_class("circular");
    close.add_css_class("dm-prefs-close");
    let d = dialog.downgrade();
    close.connect_clicked(move |_| {
        if let Some(d) = d.upgrade() {
            d.close();
        }
    });
    let header = gtk::CenterBox::builder().start_widget(&title).center_widget(&tabs).end_widget(&close).build();
    header.add_css_class("dm-prefs-header");

    let root = gtk::Box::new(gtk::Orientation::Vertical, 0);
    root.append(&header);
    root.append(&pages);
    dialog.set_child(Some(&root));
    if let Some(t) = &first {
        dialog.set_focus(Some(t));
    }
    dialog.present(Some(window));
}

// ─── Bausteine ─────────────────────────────────────────────────────────────────────────────────────

fn page(groups: &[gtk::Box]) -> gtk::Box {
    let b = gtk::Box::new(gtk::Orientation::Vertical, 26);
    b.add_css_class("dm-prefs-page");
    for g in groups {
        b.append(g);
    }
    b
}

fn group(title: &str, rows: &[&adw::ActionRow]) -> gtk::Box {
    let head = gtk::Label::builder().label(title).xalign(0.0).accessible_role(gtk::AccessibleRole::Heading).build();
    head.add_css_class("dm-prefs-heading");
    let list = gtk::ListBox::builder().selection_mode(gtk::SelectionMode::None).build();
    list.add_css_class("boxed-list");
    crate::access::name(&list, title);
    for r in rows {
        list.append(*r);
    }
    let b = gtk::Box::new(gtk::Orientation::Vertical, 8);
    b.append(&head);
    b.append(&list);
    b
}

fn row(title: &str, sub: &str) -> adw::ActionRow {
    adw::ActionRow::builder().title(title).subtitle(sub).subtitle_lines(0).use_markup(false).build()
}

/// Zeile mit Schalter; ein Klick irgendwo in die Zeile schaltet um.
fn switch(title: &str, sub: &str, on: bool) -> (adw::ActionRow, gtk::Switch) {
    let r = row(title, sub);
    let s = gtk::Switch::builder().active(on).valign(gtk::Align::Center).build();
    r.add_suffix(&s);
    r.set_activatable_widget(Some(&s));
    (r, s)
}

/// Zeile mit Auswahlmenü. `options` liefert (Kennung, Text) und wird vor jedem Aufklappen gefragt, `value` den Text
/// auf dem Knopf.
fn select(
    title: &'static str,
    sub: &str,
    options: impl Fn() -> Vec<(String, String)> + 'static,
    current: impl Fn() -> String + 'static,
    pick: impl Fn(&str, Rc<dyn Fn()>) + 'static,
) -> adw::ActionRow {
    let r = row(title, sub);
    let text = gtk::Label::new(None);
    let content = gtk::Box::new(gtk::Orientation::Horizontal, 8);
    content.append(&text);
    content.append(&icons::widget(draw::DOWN, 12, 2.0));
    let button = gtk::MenuButton::builder().child(&content).valign(gtk::Align::Center).build();
    button.add_css_class("dm-prefs-select");
    r.add_suffix(&button);
    r.set_activatable_widget(Some(&button));

    let action = gio::SimpleAction::new_stateful("wahl", Some(glib::VariantTy::STRING), &current().to_variant());
    // Knopf und Menü auf den eingestellten Wert bringen
    let refresh: Rc<dyn Fn()> = {
        let (button, text, action) = (button.downgrade(), text.downgrade(), action.downgrade());
        Rc::new(move || {
            let (Some(button), Some(text), Some(action)) = (button.upgrade(), text.upgrade(), action.upgrade()) else { return };
            let (now, menu) = (current(), gio::Menu::new());
            for (id, name) in options() {
                if id == now {
                    text.set_text(&name);
                    button.update_property(&[gtk::accessible::Property::Label(&format!("{title}: {name}"))]);
                }
                let item = gio::MenuItem::new(Some(&name.replace('_', "__")), None);
                item.set_action_and_target_value(Some("auswahl.wahl"), Some(&id.to_variant()));
                menu.append_item(&item);
            }
            action.set_state(&now.to_variant());
            button.set_menu_model(Some(&menu));
        })
    };
    refresh();
    action.connect_activate(move |_, v| {
        if let Some(id) = v.and_then(|v| v.str()) {
            pick(id, refresh.clone());
            refresh();
        }
    });
    let actions = gio::SimpleActionGroup::new();
    actions.add_action(&action);
    r.insert_action_group("auswahl", Some(&actions));
    r
}

// ─── Allgemein ─────────────────────────────────────────────────────────────────────────────────────

fn general(dialog: &adw::Dialog, window: &adw::ApplicationWindow, notify: &Notify) -> gtk::Box {
    let win = window.downgrade();
    let start = select(
        "Neue Fenster öffnen mit",
        "Auch: zuletzt geöffneter Ordner oder ein eigener",
        || {
            let own = settings::get().start_folder;
            let mut list = vec![
                (Start::Home.id().to_string(), "Persönlicher Ordner".to_string()),
                (Start::Last.id().to_string(), "Zuletzt geöffneter Ordner".to_string()),
            ];
            if !own.is_empty() {
                list.push((Start::Own.id().to_string(), crate::window::folder_name(&gio::File::for_uri(&own))));
            }
            list.push(("waehlen".to_string(), if own.is_empty() { "Eigener Ordner …" } else { "Anderer Ordner …" }.to_string()));
            list
        },
        || settings::get().start.id().to_string(),
        move |id, refresh| {
            if id != "waehlen" {
                return settings::update(|s| s.start = Start::from_id(id));
            }
            let Some(win) = win.upgrade() else { return };
            let own = settings::get().start_folder;
            let from = if own.is_empty() { gio::File::for_path(glib::home_dir()) } else { gio::File::for_uri(&own) };
            let o = crate::folderpick::Options { title: "Neue Fenster öffnen mit", accept: "Auswählen", write: false };
            crate::folderpick::show(&win, o, &from, move |f| {
                settings::update(|s| {
                    s.start = Start::Own;
                    s.start_folder = f.uri().to_string();
                });
                refresh();
            });
        },
    );

    let click = row("Dateien und Ordner öffnen mit", "Bei Einfachklick markieren Strg, Umschalt oder Aufziehen");
    let segment = gtk::Box::new(gtk::Orientation::Horizontal, 2);
    segment.add_css_class("dm-scopes");
    segment.set_valign(gtk::Align::Center);
    let double = gtk::ToggleButton::with_label("Doppelklick");
    let single = gtk::ToggleButton::with_label("Einfachklick");
    single.set_group(Some(&double));
    for b in [&double, &single] {
        b.add_css_class("flat");
        segment.append(b);
    }
    if settings::get().single_click { &single } else { &double }.set_active(true);
    single.connect_toggled(|b| settings::update(|s| s.single_click = b.is_active()));
    click.add_suffix(&segment);

    let (progress, progress_on) = switch(
        "Fortschrittsfenster zeigen",
        "Geht auf, wenn Kopieren, Verschieben, Entpacken oder Komprimieren länger als eine Sekunde dauert. Der Knopf \
         „Übertragungen“ unten im Fenster bleibt in jedem Fall.",
        settings::get().progress,
    );
    progress_on.connect_active_notify(|s| settings::update(|set| set.progress = s.is_active()));

    // Standard-Dateimanager und Hintergrundbetrieb gehören zusammen: der Knopf stellt beides um
    let manager = row("", "");
    let button = gtk::Button::builder().valign(gtk::Align::Center).build();
    manager.add_suffix(&button);
    let (background, toggle) = switch(
        "Im Hintergrund bereit",
        "„Im Ordner anzeigen“ aus Browser und anderen Programmen öffnet openfileman. Startet mit der Anmeldung, braucht \
         ohne Fenster etwa 50 MB, mit Suchindex 170 MB Speicher.",
        settings::get().background,
    );
    let own = Rc::new(Cell::new(false));
    let refresh: Rc<dyn Fn()> = {
        let (manager, button, toggle, own) = (manager.downgrade(), button.downgrade(), toggle.downgrade(), own.clone());
        Rc::new(move || {
            let (Some(manager), Some(button), Some(toggle)) = (manager.upgrade(), button.upgrade(), toggle.upgrade()) else {
                return;
            };
            let m = service::manager();
            own.set(m.own);
            if m.own {
                manager.set_title("openfileman ist der Standard");
                manager.set_subtitle("Ordner, USB-Sticks, Papierkorb und Super+E öffnen openfileman");
                button.set_label(&format!("Zurück zu „{}“", m.other));
                button.remove_css_class("suggested-action");
            } else {
                manager.set_title(&format!("„{}“ ist der Standard", m.other));
                manager.set_subtitle(&if m.installed {
                    format!(
                        "Mit openfileman öffnen Ordner, USB-Sticks, Papierkorb und Super+E hier. „{}“ bleibt installiert.",
                        m.other
                    )
                } else {
                    "Umstellen geht erst, wenn openfileman als Paket installiert ist".to_string()
                });
                button.set_label("openfileman verwenden");
                button.add_css_class("suggested-action");
            }
            button.set_sensitive(m.installed);
            toggle.set_active(settings::get().background);
        })
    };
    refresh();
    let app = window.application().and_downcast::<adw::Application>();
    let failed: Rc<dyn Fn(Result<(), String>)> = {
        let (notify, dialog) = (notify.clone(), dialog.downgrade());
        Rc::new(move |r| {
            if let Err(e) = r {
                // Die Meldung steht im Fenster, der Dialog läge darüber
                if let Some(d) = dialog.upgrade() {
                    d.close();
                }
                notify(&e);
            }
        })
    };
    let (a, f, r) = (app.clone(), failed.clone(), refresh.clone());
    button.connect_clicked(move |_| {
        if let Some(a) = &a {
            f(service::set_manager(a, !own.get()));
            r();
        }
    });
    toggle.connect_active_notify(move |t| {
        if let Some(a) = &app
            && t.is_active() != settings::get().background
        {
            failed(service::set_background(a, t.is_active()));
            refresh();
        }
    });

    page(&[
        group("Start", &[&start]),
        group("Öffnen", &[&click]),
        group("Übertragungen", &[&progress]),
        group("Standard-Dateimanager", &[&manager, &background]),
    ])
}

// ─── Ansicht ───────────────────────────────────────────────────────────────────────────────────────

fn view(window: &adw::ApplicationWindow) -> gtk::Box {
    const LAST: &str = "zuletzt";
    let mode = select(
        "Ansicht",
        "Auch fest: Details, Liste oder Symbole",
        || {
            let fixed = [(ViewMode::Details, "Details"), (ViewMode::List, "Liste"), (ViewMode::Icons, "Symbole")];
            let mut list = vec![(LAST.to_string(), "Wie zuletzt".to_string())];
            list.extend(fixed.map(|(m, name)| (m.id().to_string(), name.to_string())));
            list
        },
        || settings::get().fixed_view.map_or(LAST, |m| m.id()).to_string(),
        |id, _| settings::update(|s| s.fixed_view = (id != LAST).then(|| ViewMode::from_id(id))),
    );
    let (hidden, toggle) = switch("Versteckte Dateien zeigen", "Jederzeit umschaltbar mit Strg+H", settings::get().hidden);
    // Wie Strg+H: gilt auch gleich für den offenen Ordner
    let win = window.downgrade();
    toggle.connect_active_notify(move |t| {
        let on = t.is_active();
        settings::update(|s| s.hidden = on);
        if let Some(a) = win.upgrade().and_then(|w| w.lookup_action("hidden")) {
            a.change_state(&on.to_variant());
        }
    });
    let thumbs = select(
        "Vorschaubilder erzeugen",
        "Auch: überall oder nie. Auf Netzlaufwerken muss dafür jede Datei übertragen werden.",
        || {
            [(Thumbs::Local, "Auf diesem Rechner"), (Thumbs::Everywhere, "Überall"), (Thumbs::Never, "Nie")]
                .map(|(m, name)| (m.id().to_string(), name.to_string()))
                .to_vec()
        },
        || settings::get().thumbs.id().to_string(),
        |id, _| {
            settings::update(|s| s.thumbs = Thumbs::from_id(id));
            crate::thumbs::mode_changed();
            crate::window::repaint_all();
        },
    );
    // Nur wenn es zutrifft, steht hier der Grund für fehlende Bilder
    let w = thumbs.downgrade();
    glib::spawn_future_local(async move {
        let blocked = gio::spawn_blocking(dm_core::sandbox::blocked).await.unwrap_or(false);
        if let Some(r) = w.upgrade().filter(|_| blocked) {
            r.set_subtitle(&format!("{} Neue Bilder entstehen deshalb nicht.", dm_core::sandbox::BLOCKED));
        }
    });
    page(&[group("Neue Fenster und Tabs", &[&mode, &hidden]), group("Vorschaubilder", &[&thumbs])])
}

// ─── Suche ─────────────────────────────────────────────────────────────────────────────────────────

fn index(dialog: &adw::Dialog) -> gtk::Box {
    let now = settings::get();
    let (all, on) = switch(
        "Alle Dateien im Index halten",
        "Findet Dateien auf der ganzen Platte sofort. Ohne Index geht nur die Suche im geöffneten Ordner.",
        now.index,
    );
    let (net, net_on) = switch("Netzlaufwerke mit aufnehmen", "Nur verbundene; das erste Einlesen kann dauern", now.search_net);
    let state = row("", "");
    let button = gtk::Button::builder().label("Neu aufbauen").valign(gtk::Align::Center).build();
    button.connect_clicked(|_| search::rebuild());
    state.add_suffix(&button);

    let refresh: Rc<dyn Fn()> = {
        let (state, button, on, net, net_on) =
            (state.downgrade(), button.downgrade(), on.downgrade(), net.downgrade(), net_on.downgrade());
        Rc::new(move || {
            let (Some(state), Some(button)) = (state.upgrade(), button.upgrade()) else { return };
            let (Some(on), Some(net), Some(net_on)) = (on.upgrade(), net.upgrade(), net_on.upgrade()) else { return };
            let (title, sub, ready) = search::summary();
            state.set_title(&title);
            state.set_subtitle(&sub);
            button.set_sensitive(ready);
            let s = settings::get();
            on.set_active(s.index);
            net.set_sensitive(s.index);
            net_on.set_active(s.search_net);
        })
    };
    refresh();
    on.connect_active_notify(|s| search::set_index(s.is_active()));
    net_on.connect_active_notify(|s| search::set_net(s.is_active()));
    // Fortschritt und Stand laufend, solange der Dialog offen ist
    search::subscribe(&refresh);
    let keep = Cell::new(Some(refresh));
    dialog.connect_closed(move |_| drop(keep.take()));

    page(&[group("Sofortsuche", &[&all, &net]), group("Index", &[&state])])
}
