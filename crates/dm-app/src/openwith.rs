//! „Öffnen mit“: Anwendung wählen und auf Wunsch als Standard für den Dateityp eintragen. Der Dialog kommt, wenn
//! es für einen Typ noch keinen Standard gibt, und über „Andere Anwendung …“ im Kontextmenü und im Vorschaubereich.
//!
//! Den Standard verwaltet das System (`~/.config/mimeapps.list`), er gilt also auch in anderen Programmen.

use std::cell::RefCell;
use std::rc::Rc;

use adw::prelude::*;
use dm_i18n::tr;
use gtk::{gio, glib, pango};

use crate::fileops::test_env;

/// Typ für „unbekannt“: dafür gibt es keinen Standard, sonst ginge alles Unbekannte mit diesem Programm auf.
const UNKNOWN: &str = "application/octet-stream";

/// Dateityp aus Name und Inhalt (die Liste rät ihn nur aus dem Namen).
pub async fn content_type(file: &gio::File) -> Result<String, glib::Error> {
    let info = file
        .query_info_future("standard::content-type", gio::FileQueryInfoFlags::NONE, glib::Priority::DEFAULT)
        .await?;
    Ok(info.content_type().map_or_else(|| UNKNOWN.to_string(), |t| t.to_string()))
}

/// Datei mit ihrer Standardanwendung öffnen; ohne Standard wird gefragt.
///
/// Absichtlich nicht über `gtk::FileLauncher`: der geht über das Desktop-Portal, und das fragt trotz
/// eingetragenem Standard nach, bis man dreimal dasselbe Programm gewählt hat.
pub async fn open(file: gio::File, window: Option<gtk::Window>, notify: Rc<dyn Fn(&str)>) {
    let ct = match content_type(&file).await {
        Ok(t) => t,
        Err(e) => {
            notify(&tr!("apps-open-failed", error = e.message()));
            return;
        }
    };
    let Some(window) = window else { return };
    match gio::AppInfo::default_for_type(&ct, false) {
        Some(app) => {
            if let Err(e) = crate::launch::launch(&app, &[file], &window) {
                notify(&e);
            }
        }
        None => dialog(&window, vec![file], &ct, true, notify),
    }
}

/// Dialog für diese Dateien zeigen („Andere Anwendung …“); der Typ kommt von der ersten.
pub fn choose(parent: &impl IsA<gtk::Widget>, files: Vec<gio::File>, notify: Rc<dyn Fn(&str)>) {
    let parent = parent.clone().upcast::<gtk::Widget>();
    glib::spawn_future_local(async move {
        let Some(first) = files.first() else { return };
        match content_type(first).await {
            Ok(ct) => dialog(&parent, files, &ct, false, notify),
            Err(e) => notify(&tr!("apps-open-failed", error = e.message())),
        }
    });
}

#[derive(Clone, Copy, PartialEq)]
enum Group {
    Default,
    Fitting,
    All,
}

/// Anwendungen in drei Gruppen: Standard, passende, alle übrigen (nach Namen).
fn groups(ct: &str) -> Vec<(Group, gio::AppInfo)> {
    let (default, fitting) = crate::launch::apps_for(ct);
    let is_default = |a: &gio::AppInfo| default.as_ref().is_some_and(|d| d.equal(a));
    let mut list: Vec<(Group, gio::AppInfo)> =
        fitting.iter().map(|a| (if is_default(a) { Group::Default } else { Group::Fitting }, a.clone())).collect();
    let mut rest: Vec<gio::AppInfo> =
        gio::AppInfo::all().into_iter().filter(|a| a.should_show() && !fitting.iter().any(|b| b.equal(a))).collect();
    rest.sort_by_cached_key(|a| dm_core::sort::order(&a.display_name()));
    list.extend(rest.into_iter().map(|a| (Group::All, a)));
    list
}

fn dialog(parent: &impl IsA<gtk::Widget>, files: Vec<gio::File>, ct: &str, always: bool, notify: Rc<dyn Fn(&str)>) {
    let d = adw::Dialog::builder().title(tr!("action-open-with")).content_width(440).content_height(560).build();
    let cancel = gtk::Button::with_label(&tr!("action-cancel"));
    let go = gtk::Button::with_label(&tr!("action-open"));
    go.add_css_class("suggested-action");
    let header = adw::HeaderBar::builder().show_start_title_buttons(false).show_end_title_buttons(false).build();
    header.pack_start(&cancel);
    header.pack_end(&go);

    let kind = gio::content_type_get_description(ct).to_string();
    let name = match files.as_slice() {
        [f] => f.basename().map(|n| tr!("quoted-name", name = n.to_string_lossy())).unwrap_or_default(),
        more => tr!("count-files", n = more.len()),
    };
    let head = gtk::Label::builder()
        .label(format!("{name} · {kind}"))
        .xalign(0.0)
        .ellipsize(pango::EllipsizeMode::Middle)
        .build();
    let search = gtk::SearchEntry::builder().placeholder_text(tr!("apps-search")).build();

    let apps = Rc::new(groups(ct));
    let list = gtk::ListBox::new();
    list.set_selection_mode(gtk::SelectionMode::Browse);
    list.set_activate_on_single_click(false);
    for (_, app) in apps.iter() {
        let b = gtk::Box::new(gtk::Orientation::Horizontal, 12);
        b.add_css_class("dm-app-row");
        let icon = match app.icon() {
            Some(i) => gtk::Image::from_gicon(&i),
            None => gtk::Image::from_icon_name("application-x-executable"),
        };
        icon.set_pixel_size(24);
        b.append(&icon);
        b.append(&gtk::Label::builder().label(app.display_name()).xalign(0.0).ellipsize(pango::EllipsizeMode::End).build());
        list.append(&b);
    }
    let section = apps.clone();
    list.set_header_func(move |row, before| {
        let title = |r: &gtk::ListBoxRow| section.get(r.index() as usize).map(|(t, _)| *t);
        let now = title(row);
        if before.and_then(title) == now {
            row.set_header(None::<&gtk::Widget>);
        } else if let Some(g) = now {
            let t = match g {
                Group::Default => tr!("apps-default"),
                Group::Fitting => tr!("apps-fitting"),
                Group::All => tr!("apps-all"),
            };
            let l = gtk::Label::builder().label(t).xalign(0.0).build();
            l.add_css_class("dm-app-section");
            row.set_header(Some(&l));
        }
    });
    let needle = Rc::new(RefCell::new(String::new()));
    let (names, n) = (apps.clone(), needle.clone());
    list.set_filter_func(move |row| {
        names.get(row.index() as usize).is_some_and(|(_, a)| a.display_name().to_lowercase().contains(n.borrow().as_str()))
    });
    let scroll = gtk::ScrolledWindow::builder().child(&list).hscrollbar_policy(gtk::PolicyType::Never).vexpand(true).build();
    scroll.add_css_class("card");

    let keep = gtk::CheckButton::builder().label(tr!("apps-always", kind = kind.as_str())).active(always).build();
    if let Some(l) = keep.last_child().and_downcast::<gtk::Label>() {
        l.set_ellipsize(pango::EllipsizeMode::End);
    }
    keep.set_tooltip_text(Some(&tr!("apps-always-tip", type = ct)));
    if ct == UNKNOWN {
        keep.set_active(false);
        keep.set_visible(false);
    }

    let content = gtk::Box::new(gtk::Orientation::Vertical, 12);
    content.set_margin_top(6);
    content.set_margin_bottom(16);
    content.set_margin_start(16);
    content.set_margin_end(16);
    for w in [head.upcast_ref::<gtk::Widget>(), search.upcast_ref(), scroll.upcast_ref(), keep.upcast_ref()] {
        content.append(w);
    }
    let view = adw::ToolbarView::new();
    view.add_top_bar(&header);
    view.set_content(Some(&content));
    d.set_child(Some(&view));
    d.set_default_widget(Some(&go));

    let first_visible = {
        let list = list.clone();
        move || (0..).map_while(|i| list.row_at_index(i)).find(|r| r.is_child_visible())
    };
    let l = list.clone();
    search.connect_search_changed(move |s| {
        needle.replace(s.text().to_lowercase());
        l.invalidate_filter();
        l.invalidate_headers();
        // Enter nimmt immer etwas, das zu sehen ist
        l.select_row(first_visible().as_ref());
    });
    let g = go.clone();
    list.connect_row_selected(move |_, row| g.set_sensitive(row.is_some()));
    let g = go.clone();
    list.connect_row_activated(move |_, _| {
        g.emit_clicked();
    });
    let g = go.clone();
    search.connect_activate(move |_| {
        if g.is_sensitive() {
            g.emit_clicked();
        }
    });
    // Pfeiltasten aus dem Suchfeld in die Liste
    let keys = gtk::EventControllerKey::new();
    let l = list.clone();
    keys.connect_key_pressed(move |_, key, _, _| {
        if key != gtk::gdk::Key::Down {
            return glib::Propagation::Proceed;
        }
        if let Some(r) = l.selected_row() {
            r.grab_focus();
        }
        glib::Propagation::Stop
    });
    search.add_controller(keys);
    let dlg = d.downgrade();
    cancel.connect_clicked(move |_| {
        if let Some(d) = dlg.upgrade() {
            d.close();
        }
    });

    let dlg = d.downgrade();
    let (l, k, ct) = (list.clone(), keep.clone(), ct.to_string());
    let chosen = apps.clone();
    go.connect_clicked(move |b| {
        let Some((_, app)) = l.selected_row().and_then(|r| chosen.get(r.index() as usize)) else { return };
        if let Err(e) = crate::launch::launch(app, &files, b) {
            notify(&e);
        } else if k.is_active() {
            match app.set_as_default_for_type(&ct) {
                Ok(()) => notify(&tr!("apps-set", kind = kind.as_str(), app = app.display_name().as_str())),
                Err(e) => notify(&tr!("apps-set-failed", error = e.message())),
            }
        }
        if let Some(d) = dlg.upgrade() {
            d.close();
        }
    });

    // Vorauswahl nur, wenn eine Anwendung zum Typ passt; sonst öffnete Enter irgendetwas
    if apps.first().is_some_and(|(t, _)| *t != Group::All) {
        list.select_row(list.row_at_index(0).as_ref());
    } else {
        go.set_sensitive(false);
    }
    d.present(Some(parent));
    search.grab_focus();

    // Prüfhilfe: DM_ANWENDUNG="Name[|immer]" sucht die Anwendung und öffnet mit ihr
    if let Some(t) = test_env("DM_ANWENDUNG") {
        glib::timeout_add_local_once(std::time::Duration::from_millis(400), move || {
            let (name, rest) = t.split_once('|').unwrap_or((&t, ""));
            if let Some(i) = apps.iter().position(|(_, a)| a.display_name() == name) {
                list.select_row(list.row_at_index(i as i32).as_ref());
                keep.set_active(rest == "immer");
                go.emit_clicked();
            }
        });
    }
}
