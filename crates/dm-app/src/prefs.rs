//! Dialog „Einstellungen“ (Schritte 6.3 und 6.4) nach Entwurf „Einstellungen“: drei Seiten (Allgemein, Ansicht,
//! Suche), alles gilt sofort. Aufruf über die Seitenleiste unten oder Strg+Komma.
//!
//! Gespeichert wird in `settings.rs`; den Standard-Dateimanager und den Hintergrundbetrieb regelt `service.rs`, den
//! Suchindex `search.rs`.

use std::cell::{Cell, OnceCell};
use std::rc::Rc;

use adw::prelude::*;
use dm_i18n::tr;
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
    let dialog = adw::Dialog::builder().title(tr!("settings-title")).content_width(crate::access::scaled(640)).content_height(560).build();
    dialog.add_css_class("dm-prefs");

    let pages = gtk::Stack::new();
    pages.set_vexpand(true);
    let tabs = gtk::Box::new(gtk::Orientation::Horizontal, 4);
    tabs.set_valign(gtk::Align::Center);
    let mut first: Option<gtk::ToggleButton> = None;
    let want = test_env("DM_EINSTELLUNGSSEITE");
    for (id, name, icon, page) in [
        ("allgemein", tr!("settings-tab-general"), draw::SLIDERS, general(&dialog, window, &notify)),
        ("ansicht", tr!("settings-tab-view"), draw::DETAILS, view(window)),
        ("suche", tr!("settings-tab-search"), draw::SEARCH, index(&dialog)),
    ] {
        let scroller = gtk::ScrolledWindow::builder().hscrollbar_policy(gtk::PolicyType::Never).child(&page).build();
        pages.add_named(&scroller, Some(id));
        let content = gtk::Box::new(gtk::Orientation::Horizontal, 8);
        content.append(&icons::widget(icon, 16, 1.8));
        content.append(&gtk::Label::new(Some(&name)));
        let tab = gtk::ToggleButton::builder().child(&content).build();
        crate::access::name(&tab, &name);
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

    let title = gtk::Label::builder().label(tr!("settings-title")).xalign(0.0).build();
    title.add_css_class("dm-prefs-title");
    let close = gtk::Button::builder()
        .child(&icons::widget(draw::CLOSE, 11, 3.0))
        .tooltip_text(tr!("action-close"))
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

fn group(title: String, rows: &[&adw::ActionRow]) -> gtk::Box {
    let head = gtk::Label::builder().label(&title).xalign(0.0).accessible_role(gtk::AccessibleRole::Heading).build();
    head.add_css_class("dm-prefs-heading");
    let list = gtk::ListBox::builder().selection_mode(gtk::SelectionMode::None).build();
    list.add_css_class("boxed-list");
    crate::access::name(&list, &title);
    for r in rows {
        list.append(*r);
    }
    let b = gtk::Box::new(gtk::Orientation::Vertical, 8);
    b.append(&head);
    b.append(&list);
    b
}

fn row(title: String, sub: String) -> adw::ActionRow {
    adw::ActionRow::builder().title(title).subtitle(sub).subtitle_lines(0).use_markup(false).build()
}

/// Zeile mit Schalter; ein Klick irgendwo in die Zeile schaltet um.
fn switch(title: String, sub: String, on: bool) -> (adw::ActionRow, gtk::Switch) {
    let r = row(title, sub);
    let s = gtk::Switch::builder().active(on).valign(gtk::Align::Center).build();
    r.add_suffix(&s);
    r.set_activatable_widget(Some(&s));
    (r, s)
}

/// Zeile mit Auswahlmenü. `options` liefert (Kennung, Text) und wird vor jedem Aufklappen gefragt, `value` den Text
/// auf dem Knopf.
fn select(
    title: String,
    sub: String,
    options: impl Fn() -> Vec<(String, String)> + 'static,
    current: impl Fn() -> String + 'static,
    pick: impl Fn(&str, Rc<dyn Fn()>) + 'static,
) -> adw::ActionRow {
    let r = row(title.clone(), sub);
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

/// Sprache der Oberfläche (8.4), Entwurf „EinstellungenSprache“. Sie gilt erst nach einem Neustart; im Hintergrundbetrieb hieße das
/// sonst nach der nächsten Anmeldung, deshalb der Knopf.
fn language(dialog: &adw::Dialog, window: &adw::ApplicationWindow, notify: &Notify) -> adw::ActionRow {
    use dm_i18n::Lang;
    // Nach jeder Auswahl: braucht es einen Neustart?
    let check: Rc<OnceCell<Box<dyn Fn()>>> = Rc::default();
    let chosen = check.clone();
    let restart = gtk::Button::builder().label(tr!("settings-language-restart")).valign(gtk::Align::Center).build();
    restart.add_css_class("suggested-action");
    let r = select(
        tr!("settings-language"),
        tr!("settings-language-sub"),
        || {
            let system = match crate::language::system() {
                Lang::De => tr!("settings-language-german"),
                Lang::En => tr!("settings-language-english"),
            };
            let mut list = vec![(String::new(), tr!("settings-language-system", name = system))];
            list.extend(Lang::ALL.map(|l| (l.id().to_string(), l.own_name().to_string())));
            list
        },
        // Ein Wert aus einer neueren Fassung, die mehr Sprachen kann, gilt hier wie „Wie das System“
        || Lang::from_tag(&settings::get().language).map_or_else(String::new, |l| l.id().to_string()),
        move |id, _| {
            settings::update(|s| s.language = id.to_string());
            if let Some(f) = chosen.get() {
                f();
            }
        },
    );
    // Links neben der Auswahl
    if let Some(choice) = r.activatable_widget()
        && let Some(parent) = choice.parent()
    {
        restart.insert_before(&parent, Some(&choice));
        let (row, button) = (r.downgrade(), restart.downgrade());
        let show = move || {
            let (Some(row), Some(button)) = (row.upgrade(), button.upgrade()) else { return };
            let due = crate::language::wanted() != dm_i18n::lang();
            button.set_visible(due);
            row.set_subtitle(&if due { tr!("settings-language-restart-sub") } else { tr!("settings-language-sub") });
        };
        show();
        let _ = check.set(Box::new(show));
    }
    let (win, dialog, notify) = (window.downgrade(), dialog.downgrade(), notify.clone());
    restart.connect_clicked(move |_| {
        let Some(win) = win.upgrade() else { return };
        let (dialog, notify) = (dialog.clone(), notify.clone());
        crate::fileops::confirm_quit(&win, move || {
            let e = service::restart();
            if let Some(d) = dialog.upgrade() {
                d.close();
            }
            notify(&tr!("settings-language-restart-failed", error = e));
        });
    });
    r
}

fn general(dialog: &adw::Dialog, window: &adw::ApplicationWindow, notify: &Notify) -> gtk::Box {
    let win = window.downgrade();
    let start = select(
        tr!("settings-start"),
        tr!("settings-start-sub"),
        || {
            let own = settings::get().start_folder;
            let mut list = vec![
                (Start::Home.id().to_string(), tr!("settings-start-home")),
                (Start::Last.id().to_string(), tr!("settings-start-last")),
            ];
            if !own.is_empty() {
                list.push((Start::Own.id().to_string(), crate::window::folder_name(&gio::File::for_uri(&own))));
            }
            list.push(("waehlen".to_string(), if own.is_empty() { tr!("settings-start-own") } else { tr!("settings-start-other") }));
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
            let o = crate::folderpick::Options { title: tr!("settings-start"), accept: tr!("settings-start-choose"), write: false };
            crate::folderpick::show(&win, o, &from, move |f| {
                settings::update(|s| {
                    s.start = Start::Own;
                    s.start_folder = f.uri().to_string();
                });
                refresh();
            });
        },
    );

    let click = row(tr!("settings-click"), tr!("settings-click-sub"));
    let segment = gtk::Box::new(gtk::Orientation::Horizontal, 2);
    segment.add_css_class("dm-scopes");
    segment.set_valign(gtk::Align::Center);
    let double = gtk::ToggleButton::with_label(&tr!("settings-click-double"));
    let single = gtk::ToggleButton::with_label(&tr!("settings-click-single"));
    single.set_group(Some(&double));
    for b in [&double, &single] {
        b.add_css_class("flat");
        segment.append(b);
    }
    if settings::get().single_click { &single } else { &double }.set_active(true);
    single.connect_toggled(|b| settings::update(|s| s.single_click = b.is_active()));
    click.add_suffix(&segment);

    let (progress, progress_on) = switch(
        tr!("settings-progress"),
        tr!("settings-progress-sub"),
        settings::get().progress,
    );
    progress_on.connect_active_notify(|s| settings::update(|set| set.progress = s.is_active()));

    // Standard-Dateimanager und Hintergrundbetrieb gehören zusammen: der Knopf stellt beides um
    let manager = row(String::new(), String::new());
    let button = gtk::Button::builder().valign(gtk::Align::Center).build();
    manager.add_suffix(&button);
    let (background, toggle) = switch(
        tr!("settings-background"),
        tr!("settings-background-sub"),
        settings::get().background,
    );
    // Auswahldialog für Browser und andere Programme (10.1)
    let (choose, choose_on) = switch(tr!("settings-choose"), tr!("settings-choose-sub"), crate::portal::is_on());
    if !crate::portal::installed() {
        choose.set_subtitle(&tr!("settings-manager-no-package"));
        choose_on.set_sensitive(false);
    }
    // Dateisuche im Startmenü und in der Übersicht (10.2)
    let (shell, shell_on) = switch(tr!("settings-shell"), tr!("settings-shell-sub"), crate::shellsearch::is_on());
    if !crate::shellsearch::installed() {
        shell.set_subtitle(&if crate::portal::installed() { tr!("settings-shell-none") } else { tr!("settings-manager-no-package") });
        shell_on.set_sensitive(false);
    }
    // Diese Oberfläche fragt niemanden: dann gibt es hier nichts einzustellen (12.4)
    shell.set_visible(crate::shellsearch::supported());
    // Auch Startknopf, Leiste und Schreibtisch (10.3) bzw. unter Cinnamon Menü und Leiste (12.3)
    let rival = crate::desktop::rival();
    let rival_name = rival.map(service::name_of_rival).unwrap_or_default();
    let (replace, replace_on) = switch(tr!("settings-replace", name = rival_name.as_str()), String::new(), crate::desktop::is_on());
    replace.set_visible(rival.is_some());
    let replace_sub = if rival == Some(&crate::desktop::NEMO) {
        tr!("settings-replace-sub-nemo", name = rival_name)
    } else {
        tr!("settings-replace-sub", name = rival_name)
    };
    let own = Rc::new(Cell::new(false));
    let refresh: Rc<dyn Fn()> = {
        let (manager, button, toggle, own) = (manager.downgrade(), button.downgrade(), toggle.downgrade(), own.clone());
        let (choose_on, shell_on) = (choose_on.downgrade(), shell_on.downgrade());
        let (replace, replace_on) = (replace.downgrade(), replace_on.downgrade());
        Rc::new(move || {
            if let Some(c) = choose_on.upgrade() {
                c.set_active(crate::portal::is_on());
            }
            if let Some(s) = shell_on.upgrade() {
                s.set_active(crate::shellsearch::is_on());
            }
            let (Some(manager), Some(button), Some(toggle)) = (manager.upgrade(), button.upgrade(), toggle.upgrade()) else {
                return;
            };
            let m = service::manager();
            own.set(m.own);
            if let (Some(r), Some(s)) = (replace.upgrade(), replace_on.upgrade()) {
                let on = crate::desktop::is_on();
                s.set_active(on);
                s.set_sensitive(on || m.own && crate::desktop::available());
                r.set_subtitle(&match () {
                    () if on || m.own && crate::desktop::available() => replace_sub.clone(),
                    () if !crate::portal::installed() => tr!("settings-manager-no-package"),
                    () => tr!("settings-replace-first"),
                });
            }
            if m.own {
                manager.set_title(&tr!("settings-manager-own"));
                manager.set_subtitle(&tr!("settings-manager-own-sub"));
                button.set_label(&tr!("settings-manager-back", name = m.other));
                button.remove_css_class("suggested-action");
            } else {
                manager.set_title(&tr!("settings-manager-other", name = m.other.as_str()));
                manager.set_subtitle(&if m.installed {
                    tr!("settings-manager-other-sub", name = m.other)
                } else {
                    tr!("settings-manager-no-package")
                });
                button.set_label(&tr!("settings-manager-use"));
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
    let (f, r) = (failed.clone(), refresh.clone());
    choose_on.connect_active_notify(move |t| {
        if t.is_active() != crate::portal::is_on() {
            f(crate::portal::set(t.is_active()));
            r();
        }
    });
    let (f, r) = (failed.clone(), refresh.clone());
    shell_on.connect_active_notify(move |t| {
        if t.is_active() != crate::shellsearch::is_on() {
            f(crate::shellsearch::set(t.is_active()));
            r();
        }
    });
    let (a, f, r) = (app.clone(), failed.clone(), refresh.clone());
    replace_on.connect_active_notify(move |t| {
        if let Some(a) = &a
            && t.is_active() != crate::desktop::is_on()
        {
            f(crate::desktop::set(a, t.is_active()));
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
        group(tr!("settings-language"), &[&language(dialog, window, notify)]),
        group(tr!("settings-group-start"), &[&start]),
        group(tr!("settings-group-open"), &[&click]),
        group(tr!("settings-group-transfers"), &[&progress]),
        group(tr!("settings-group-manager"), &[&manager, &replace, &choose, &shell, &background]),
    ])
}

// ─── Ansicht ───────────────────────────────────────────────────────────────────────────────────────

fn view(window: &adw::ApplicationWindow) -> gtk::Box {
    const LAST: &str = "zuletzt";
    let mode = select(
        tr!("settings-view"),
        tr!("settings-view-sub"),
        || {
            let fixed = [
                (ViewMode::Details, tr!("settings-view-details")),
                (ViewMode::List, tr!("settings-view-list")),
                (ViewMode::Icons, tr!("settings-view-icons")),
            ];
            let mut list = vec![(LAST.to_string(), tr!("settings-view-last"))];
            list.extend(fixed.map(|(m, name)| (m.id().to_string(), name)));
            list
        },
        || settings::get().fixed_view.map_or(LAST, |m| m.id()).to_string(),
        |id, _| settings::update(|s| s.fixed_view = (id != LAST).then(|| ViewMode::from_id(id))),
    );
    let (hidden, toggle) = switch(tr!("settings-hidden"), tr!("settings-hidden-sub"), settings::get().hidden);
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
        tr!("settings-thumbnails"),
        tr!("settings-thumbnails-sub"),
        || {
            [
                (Thumbs::Local, tr!("settings-thumbnails-local")),
                (Thumbs::Everywhere, tr!("settings-thumbnails-everywhere")),
                (Thumbs::Never, tr!("settings-thumbnails-never")),
            ]
            .map(|(m, name)| (m.id().to_string(), name))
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
            r.set_subtitle(&tr!("settings-thumbnails-blocked", reason = dm_core::sandbox::blocked_text()));
        }
    });
    page(&[group(tr!("settings-group-new"), &[&mode, &hidden]), group(tr!("settings-group-thumbnails"), &[&thumbs])])
}

// ─── Suche ─────────────────────────────────────────────────────────────────────────────────────────

fn index(dialog: &adw::Dialog) -> gtk::Box {
    let now = settings::get();
    let (all, on) = switch(
        tr!("settings-index"),
        tr!("settings-index-sub"),
        now.index,
    );
    let (net, net_on) = switch(tr!("settings-network"), tr!("settings-network-sub"), now.search_net);
    let state = row(String::new(), String::new());
    let button = gtk::Button::builder().label(tr!("settings-index-rebuild")).valign(gtk::Align::Center).build();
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

    page(&[group(tr!("settings-group-search"), &[&all, &net]), group(tr!("settings-group-index"), &[&state])])
}
