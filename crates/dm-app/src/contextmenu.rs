//! Kontextmenü (Schritt 2.4) nach Entwurf „Kontextmenü, Übertragungen“: 310 px, oben die Schnellleiste
//! (Ausschneiden, Kopieren, Umbenennen, Löschen), darunter die Einträge mit Tastenkürzel rechts. „Öffnen mit …“
//! blättert auf eine zweite Seite mit den Anwendungen (Prüfhilfe `DM_MENUSEITE=apps`).
//!
//! Die Einträge hängen an den Fensteraktionen (`win.…`); was gerade nicht geht, ist damit von selbst grau.
//! Rechtsklick ins Leere zeigt ein Menü für den angezeigten Ordner (nicht im Entwurf).

use std::rc::Rc;

use adw::prelude::*;
use gtk::{gdk, gio, glib};

use crate::launch::Program;
use crate::pane::Pane;

/// Eine Zeile: Symbol, Text, Kürzel rechts.
pub(crate) fn item(icon: &str, label: &str, key: &str) -> gtk::Button {
    let b = gtk::Box::new(gtk::Orientation::Horizontal, 10);
    b.append(&gtk::Image::from_icon_name(icon));
    b.append(&gtk::Label::builder().label(label).xalign(0.0).hexpand(true).ellipsize(gtk::pango::EllipsizeMode::End).build());
    if !key.is_empty() {
        let k = gtk::Label::new(Some(key));
        k.add_css_class("dm-menu-key");
        b.append(&k);
    }
    let button = gtk::Button::builder().child(&b).build();
    button.add_css_class("flat");
    button.add_css_class("dm-menu-item");
    button
}

/// Das Menü schließen, in dem `w` steckt.
pub(crate) fn close_menu(w: &impl IsA<gtk::Widget>) {
    if let Some(p) = w.ancestor(gtk::Popover::static_type()).and_downcast::<gtk::Popover>() {
        p.popdown();
    }
}

fn action_item(icon: &str, label: &str, key: &str, action: &str) -> gtk::Button {
    let b = item(icon, label, key);
    b.set_action_name(Some(action));
    b.connect_clicked(close_menu);
    b
}

pub(crate) fn separator() -> gtk::Separator {
    let s = gtk::Separator::new(gtk::Orientation::Horizontal);
    s.add_css_class("dm-menu-sep");
    s
}

/// Schnellleiste: Symbol über kleiner Beschriftung.
fn quick(icon: &str, label: &str, action: &str) -> gtk::Button {
    let b = gtk::Box::new(gtk::Orientation::Vertical, 4);
    b.append(&gtk::Image::from_icon_name(icon));
    let l = gtk::Label::new(Some(label));
    l.add_css_class("dm-quick-label");
    b.append(&l);
    let button = gtk::Button::builder().child(&b).action_name(action).tooltip_text(label).build();
    button.add_css_class("flat");
    button.add_css_class("dm-quick");
    button.connect_clicked(close_menu);
    button
}

/// Menü an der Stelle `(x, y)` von `anchor` öffnen. `on_item`: auf einem Eintrag (die Auswahl ist schon gesetzt),
/// sonst ins Leere (Menü für den Ordner).
pub fn popup(ctx: &crate::fileops::Ctx, pane: &Rc<Pane>, anchor: &gtk::Widget, x: f64, y: f64, on_item: bool) {
    let file = pane.single_selected().filter(|(_, e)| on_item && !e.is_dir()).map(|(f, _)| f);
    let Some(file) = file else {
        show(ctx, pane, anchor, x, y, on_item, None);
        return;
    };
    // Vorher prüfen, ob die Datei ausführbar ist, damit sich das offene Menü nicht mehr ändert (unter 1 ms;
    // antwortet die Platte nicht gleich, kommt das Menü ohne).
    let (ctx, pane, anchor) = (ctx.clone(), pane.clone(), anchor.clone());
    glib::spawn_future_local(async move {
        let found = glib::future_with_timeout(std::time::Duration::from_millis(150), crate::launch::detect(&file)).await;
        show(&ctx, &pane, &anchor, x, y, on_item, found.ok().flatten());
    });
}

fn show(
    ctx: &crate::fileops::Ctx,
    pane: &Rc<Pane>,
    anchor: &gtk::Widget,
    x: f64,
    y: f64,
    on_item: bool,
    program: Option<Program>,
) {
    let root: gtk::Widget = pane.root.clone().upcast();
    let pt = anchor
        .compute_point(&root, &gtk::graphene::Point::new(x as f32, y as f32))
        .unwrap_or_else(|| gtk::graphene::Point::new(x as f32, y as f32));
    let rect = gdk::Rectangle::new(pt.x() as i32, pt.y() as i32, 1, 1);

    // Zwei Seiten (Menü, „Öffnen mit“); gewechselt wird das Kind des Popovers, damit es seine Höhe anpasst
    let main = gtk::Box::new(gtk::Orientation::Vertical, 0);
    main.set_width_request(310);
    let first: gtk::Button;
    let mut apps_box: Option<gtk::Box> = None;

    let sel = pane.selected();
    if on_item && !sel.is_empty() {
        // Schnellleiste wie im Entwurf; im Papierkorb ist Löschen endgültig
        let bar = gtk::Box::new(gtk::Orientation::Horizontal, 2);
        bar.set_homogeneous(true);
        bar.add_css_class("dm-quickbar");
        bar.append(&quick("edit-cut-symbolic", "Ausschneiden", "win.cut"));
        bar.append(&quick("edit-copy-symbolic", "Kopieren", "win.copy"));
        bar.append(&quick("document-edit-symbolic", "Umbenennen", "win.rename"));
        let del = if pane.is_trash() { "win.delete" } else { "win.trash" };
        bar.append(&quick("user-trash-symbolic", "Löschen", del));
        main.append(&bar);

        let dirs = sel.iter().filter(|(_, e)| e.is_dir()).count();
        let first_type = sel[0].1.content_type.clone();
        let same_type = sel.iter().all(|(_, e)| e.content_type == first_type);
        let (default, apps) = if same_type { crate::launch::apps_for(&first_type) } else { (None, Vec::new()) };
        // „Öffnen mit „Bildbetrachter““ bzw. bei Ordnern „Öffnen“
        let open_label = match (&default, dirs) {
            (_, n) if n == sel.len() => "Öffnen".to_string(),
            (Some(app), _) => format!("Öffnen mit „{}“", app.display_name()),
            (None, _) => "Öffnen".to_string(),
        };
        // Programm: Enter führt es aus; ein Skript öffnet Enter im Editor, ausführen geht im Terminal
        let open = match program {
            Some(Program::Binary) => action_item("media-playback-start-symbolic", "Ausführen", "Enter", "win.open"),
            _ => action_item("document-open-symbolic", &open_label, "Enter", "win.open"),
        };
        main.append(&open);
        first = open.clone();
        if program.is_some() {
            main.append(&action_item("utilities-terminal-symbolic", "Im Terminal ausführen", "", "win.run-terminal"));
        }
        if !apps.is_empty() {
            let more = item("view-app-grid-symbolic", "Öffnen mit …", "›");
            main.append(&more);
            let files: Vec<gio::File> = sel.iter().map(|(f, _)| f.clone()).collect();
            let page = apps_page(&main, ctx, apps, default, files);
            let pg = page.clone();
            more.connect_clicked(move |b| show_page(b, &pg));
            apps_box = Some(page);
        } else if dirs == 0 && same_type {
            // noch keine passende Anwendung bekannt: gleich alle zur Wahl
            main.append(&other_app("Öffnen mit …", ctx, sel.iter().map(|(f, _)| f.clone()).collect()));
        }
        if dirs > 0 {
            main.append(&action_item("tab-new-symbolic", "In neuem Tab öffnen", "Mittelklick", "win.open-tab"));
        }
        main.append(&action_item("utilities-terminal-symbolic", "Im Terminal öffnen", "", "win.terminal"));
        main.append(&separator());
        main.append(&action_item("insert-link-symbolic", "Pfad kopieren", "Strg+Umschalt+C", "win.copy-path"));
        main.append(&action_item("view-dual-symbolic", "In anderen Bereich kopieren", "Umschalt+F5", "win.copy-to-other"));
        main.append(&action_item("package-x-generic-symbolic", "Komprimieren …", "", "win.compress"));
        main.append(&separator());
        main.append(&action_item("dialog-information-symbolic", "Eigenschaften", "Alt+Enter", "win.properties"));
    } else {
        // Ins Leere: Menü für den angezeigten Ordner
        let new_folder = action_item("folder-new-symbolic", "Neuer Ordner …", "Strg+Umschalt+N", "win.new-folder");
        main.append(&new_folder);
        first = new_folder.clone();
        main.append(&action_item("document-new-symbolic", "Neue leere Datei …", "", "win.new-file"));
        main.append(&action_item("edit-paste-symbolic", "Einfügen", "Strg+V", "win.paste"));
        main.append(&separator());
        main.append(&action_item("utilities-terminal-symbolic", "Im Terminal öffnen", "", "win.terminal"));
        main.append(&action_item("insert-link-symbolic", "Pfad kopieren", "Strg+Umschalt+C", "win.copy-path"));
        let hidden = gtk::CheckButton::with_label("Versteckte Dateien zeigen");
        hidden.set_action_name(Some("win.hidden"));
        hidden.add_css_class("dm-menu-check");
        main.append(&hidden);
        main.append(&separator());
        main.append(&action_item("dialog-information-symbolic", "Eigenschaften", "Alt+Enter", "win.properties"));
    }

    open_at(&root, &rect, &main);
    // Wie im Entwurf steht die Auswahl auf dem ersten Eintrag (Pfeiltasten, Enter)
    first.grab_focus();
    if let Some(page) = apps_box
        && crate::fileops::test_env("DM_MENUSEITE").as_deref() == Some("apps")
    {
        show_page(&main, &page);
    }
}

/// Ein Popover mit `child` an `rect` von `parent` öffnen; nach dem Schließen wird es abgehängt.
pub(crate) fn open_at(parent: &gtk::Widget, rect: &gdk::Rectangle, child: &gtk::Box) -> gtk::Popover {
    let popover = gtk::Popover::new();
    popover.add_css_class("dm-context");
    popover.set_has_arrow(false);
    popover.set_position(gtk::PositionType::Bottom);
    popover.set_halign(gtk::Align::Start);
    popover.set_parent(parent);
    popover.set_pointing_to(Some(rect));
    popover.set_child(Some(child));
    popover.connect_closed(|p| {
        // Erst nach dem Schließen abhängen (die Aktion des Eintrags läuft noch)
        let p = p.clone();
        glib::idle_add_local_once(move || {
            p.set_child(None::<&gtk::Widget>);
            p.unparent();
        });
    });
    popover.popup();
    popover
}

/// Andere Seite zeigen (Menü ↔ „Öffnen mit“). GTK 4.14 verkleinert ein offenes Popover nicht, daher ein
/// neues an derselben Stelle.
fn show_page(from: &impl IsA<gtk::Widget>, page: &gtk::Box) {
    let Some(old) = from.ancestor(gtk::Popover::static_type()).and_downcast::<gtk::Popover>() else { return };
    let (Some(parent), (true, rect)) = (old.parent(), old.pointing_to()) else { return };
    old.popdown();
    let page = page.clone();
    glib::idle_add_local_once(move || {
        // Die Seite hängt evtl. noch im alten Popover (wird gerade abgehängt)
        if let Some(p) = page.parent().and_then(|w| w.ancestor(gtk::Popover::static_type())).and_downcast::<gtk::Popover>() {
            p.set_child(None::<&gtk::Widget>);
        }
        open_at(&parent, &rect, &page);
        if let Some(b) = page.first_child() {
            b.grab_focus();
        }
    });
}

/// Zweite Seite: Anwendungen für „Öffnen mit“.
fn apps_page(
    main: &gtk::Box,
    ctx: &crate::fileops::Ctx,
    apps: Vec<gio::AppInfo>,
    default: Option<gio::AppInfo>,
    files: Vec<gio::File>,
) -> gtk::Box {
    let other = files.clone();
    let page = gtk::Box::new(gtk::Orientation::Vertical, 0);
    page.set_width_request(310);
    let back = item("go-previous-symbolic", "Öffnen mit", "");
    back.add_css_class("dm-menu-back");
    let m = main.clone();
    back.connect_clicked(move |b| show_page(b, &m));
    page.append(&back);
    page.append(&separator());
    let list = gtk::Box::new(gtk::Orientation::Vertical, 0);
    for app in apps {
        let b = gtk::Box::new(gtk::Orientation::Horizontal, 10);
        let icon = match app.icon() {
            Some(i) => gtk::Image::from_gicon(&i),
            None => gtk::Image::from_icon_name("application-x-executable"),
        };
        icon.set_pixel_size(20);
        b.append(&icon);
        b.append(&gtk::Label::builder().label(app.display_name()).xalign(0.0).hexpand(true).ellipsize(gtk::pango::EllipsizeMode::End).build());
        if default.as_ref().is_some_and(|d| d.equal(&app)) {
            let k = gtk::Label::new(Some("Standard"));
            k.add_css_class("dm-menu-key");
            b.append(&k);
        }
        let button = gtk::Button::builder().child(&b).build();
        button.add_css_class("flat");
        button.add_css_class("dm-menu-item");
        let (ctx, files) = (ctx.clone(), files.clone());
        button.connect_clicked(move |b| {
            close_menu(b);
            if let Err(e) = crate::launch::launch(&app, &files, &ctx.window) {
                ctx.toast(&e);
            }
        });
        list.append(&button);
    }
    // Viele Anwendungen: nicht höher als nötig, dann scrollen
    let scroll = gtk::ScrolledWindow::builder()
        .child(&list)
        .hscrollbar_policy(gtk::PolicyType::Never)
        .propagate_natural_height(true)
        .max_content_height(360)
        .build();
    page.append(&scroll);
    page.append(&separator());
    page.append(&other_app("Andere Anwendung, Standard ändern …", ctx, other));
    page
}

/// Öffnet den Dialog „Öffnen mit“ (alle Anwendungen, Standard festlegen).
fn other_app(label: &str, ctx: &crate::fileops::Ctx, files: Vec<gio::File>) -> gtk::Button {
    let b = item("view-app-grid-symbolic", label, "");
    let ctx = ctx.clone();
    b.connect_clicked(move |b| {
        close_menu(b);
        let c = ctx.clone();
        crate::openwith::choose(&ctx.window, files.clone(), Rc::new(move |t: &str| c.toast(t)));
    });
    b
}
