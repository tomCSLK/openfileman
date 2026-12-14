//! Kontextmenü (Schritt 2.4) nach Entwurf „Kontextmenü, Übertragungen“: 310 px, oben die Schnellleiste
//! (Ausschneiden, Kopieren, Umbenennen, Löschen), darunter die Einträge mit Tastenkürzel rechts. „Öffnen mit …“
//! blättert auf eine zweite Seite mit den Anwendungen (Prüfhilfe `DM_MENUSEITE=apps`).
//!
//! Die Einträge hängen an den Fensteraktionen (`win.…`); was gerade nicht geht, ist damit von selbst grau.
//! Rechtsklick ins Leere zeigt ein Menü für den angezeigten Ordner (nicht im Entwurf).

use std::rc::Rc;

use adw::prelude::*;
use dm_core::templates::Template;
use dm_i18n::tr;
use gtk::{gdk, gio, glib};

use crate::icons::{self, draw};
use crate::launch::Program;
use crate::pane::Pane;

/// Eine Zeile: Symbol (Pfad aus [`draw`], leer: nur Abstand), Text, Kürzel rechts (wie in [`crate::shortcuts::spell`]).
pub(crate) fn item(icon: &str, label: &str, key: &str) -> gtk::Button {
    let b = gtk::Box::new(gtk::Orientation::Horizontal, 10);
    b.append(&icons::widget(icon, 16, 1.8));
    b.append(&gtk::Label::builder().label(label).xalign(0.0).hexpand(true).ellipsize(gtk::pango::EllipsizeMode::End).build());
    if !key.is_empty() {
        let k = gtk::Label::new(Some(&crate::shortcuts::spell(key)));
        k.add_css_class("dm-menu-key");
        b.append(&k);
    }
    let button = gtk::Button::builder().child(&b).build();
    button.add_css_class("flat");
    button.add_css_class("dm-menu-item");
    follow_pointer(&button);
    button
}

/// Hervorgehoben ist immer genau ein Eintrag, der mit dem Fokus: anfangs der erste (Entwurf), dann folgt er
/// Pfeiltasten und Maus.
fn follow_pointer(b: &gtk::Button) {
    let motion = gtk::EventControllerMotion::new();
    motion.connect_motion(|m, _, _| {
        if let Some(w) = m.widget().filter(|w| !w.has_focus()) {
            w.grab_focus();
        }
    });
    b.add_controller(motion);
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
    b.append(&icons::widget(icon, 18, 1.8));
    let l = gtk::Label::new(Some(label));
    l.add_css_class("dm-quick-label");
    b.append(&l);
    let button = gtk::Button::builder().child(&b).action_name(action).tooltip_text(label).build();
    button.add_css_class("flat");
    button.add_css_class("dm-quick");
    follow_pointer(&button);
    button.connect_clicked(close_menu);
    button
}

/// Menü an der Stelle `(x, y)` von `anchor` öffnen. `on_item`: auf einem Eintrag (die Auswahl ist schon gesetzt),
/// sonst ins Leere (Menü für den Ordner).
pub fn popup(ctx: &crate::fileops::Ctx, pane: &Rc<Pane>, anchor: &gtk::Widget, x: f64, y: f64, on_item: bool) {
    // Ins Leere: Vorlagen vorher nachlesen; dauert das, gelten die zuletzt gelesenen
    if !on_item && !pane.is_virtual() {
        let (ctx, pane, anchor) = (ctx.clone(), pane.clone(), anchor.clone());
        glib::spawn_future_local(async move {
            let load = crate::fileops::load_templates();
            let _ = glib::future_with_timeout(std::time::Duration::from_millis(100), load).await;
            show(&ctx, &pane, &anchor, x, y, false, None);
        });
        return;
    }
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
    if pane.is_trash() {
        // Papierkorb (7.1): nur, was dort geht. In einem Ordner darin lässt sich nur ansehen
        if on_item && !sel.is_empty() {
            let top = if pane.is_trash_root() {
                action_item(draw::RESTORE, &tr!("action-restore"), "", "win.restore")
            } else {
                action_item(draw::OPEN, &tr!("action-open"), "Enter", "win.open")
            };
            main.append(&top);
            first = top;
            main.append(&action_item(draw::EYE, &tr!("action-quick-look"), "Space", "win.quick-look"));
            if pane.is_trash_root() {
                main.append(&separator());
                let del = action_item(draw::CLOSE, &tr!("action-delete-forever-more"), "Del", "win.delete");
                del.add_css_class("dm-danger");
                main.append(&del);
            }
            main.append(&separator());
            main.append(&action_item(draw::INFO, &tr!("action-properties"), "Alt+Enter", "win.properties"));
        } else {
            first = action_item(draw::TRASH, &tr!("action-empty-trash"), "", "win.empty-trash");
            first.add_css_class("dm-danger");
            main.append(&first);
        }
    } else if on_item && !sel.is_empty() {
        // Schnellleiste wie im Entwurf
        let bar = gtk::Box::new(gtk::Orientation::Horizontal, 2);
        bar.set_homogeneous(true);
        bar.add_css_class("dm-quickbar");
        bar.append(&quick(draw::CUT, &tr!("action-cut"), "win.cut"));
        bar.append(&quick(draw::COPY, &tr!("action-copy"), "win.copy"));
        bar.append(&quick(draw::RENAME, &tr!("action-rename"), "win.rename"));
        bar.append(&quick(draw::TRASH, &tr!("action-delete"), "win.trash"));
        main.append(&bar);

        let dirs = sel.iter().filter(|(_, e)| e.is_dir()).count();
        let first_type = sel[0].1.content_type.clone();
        let same_type = sel.iter().all(|(_, e)| e.content_type == first_type);
        let (default, apps) = if same_type { crate::launch::apps_for(&first_type) } else { (None, Vec::new()) };
        // „Öffnen mit „Bildbetrachter““ bzw. bei Ordnern „Öffnen“
        let open_label = match (&default, dirs) {
            (_, n) if n == sel.len() => tr!("action-open"),
            (Some(app), _) => tr!("context-open-app", app = app.display_name().as_str()),
            (None, _) => tr!("action-open"),
        };
        // Programm: Enter führt es aus; ein Skript öffnet Enter im Editor, ausführen geht im Terminal
        let open = match program {
            Some(Program::Binary) => action_item(draw::PLAY, &tr!("action-run"), "Enter", "win.open"),
            _ => action_item(draw::OPEN, &open_label, "Enter", "win.open"),
        };
        main.append(&open);
        first = open.clone();
        if program.is_some() {
            main.append(&action_item(draw::TERMINAL, &tr!("action-run-terminal"), "", "win.run-terminal"));
        }
        if !apps.is_empty() {
            let more = item(draw::APPS, &tr!("action-open-with-more"), "›");
            main.append(&more);
            let files: Vec<gio::File> = sel.iter().map(|(f, _)| f.clone()).collect();
            let page = apps_page(&main, ctx, apps, default, files);
            let pg = page.clone();
            more.connect_clicked(move |b| show_page(b, &pg));
            apps_box = Some(page);
        } else if dirs == 0 && same_type {
            // noch keine passende Anwendung bekannt: gleich alle zur Wahl
            main.append(&other_app(&tr!("action-open-with-more"), ctx, sel.iter().map(|(f, _)| f.clone()).collect()));
        }
        // Bei Dateien grau (die Aktion gilt nur für Ordner), damit das Menü immer gleich aussieht
        main.append(&action_item(draw::TAB, &tr!("action-open-tab"), "MiddleClick", "win.open-tab"));
        main.append(&action_item(draw::TERMINAL, &tr!("action-open-terminal"), "", "win.terminal"));
        main.append(&separator());
        main.append(&action_item(draw::LINK, &tr!("action-copy-path"), "Ctrl+Shift+C", "win.copy-path"));
        main.append(&action_item(draw::OTHER_PANE, &tr!("action-copy-other"), "Shift+F5", "win.copy-to-other"));
        main.append(&action_item(draw::DUPLICATE, &tr!("action-duplicate"), "Ctrl+D", "win.duplicate"));
        main.append(&action_item(draw::SYMLINK, &tr!("action-link"), "Ctrl+M", "win.link"));
        main.append(&action_item(draw::COMPRESS, &tr!("action-compress"), "", "win.compress"));
        if crate::fileops::all_archives(&sel) {
            main.append(&action_item(draw::EXTRACT, &tr!("action-extract-here"), "", "win.extract"));
            main.append(&action_item(draw::FOLDER, &tr!("action-extract-to"), "", "win.extract-to"));
        }
        main.append(&separator());
        main.append(&action_item(draw::INFO, &tr!("action-properties"), "Alt+Enter", "win.properties"));
    } else {
        // Ins Leere: Menü für den angezeigten Ordner
        let new_folder = action_item(draw::NEW_FOLDER, &tr!("context-new-folder"), "Ctrl+Shift+N", "win.new-folder");
        main.append(&new_folder);
        first = new_folder.clone();
        main.append(&action_item(draw::NEW_FILE, &tr!("context-new-file"), "", "win.new-file"));
        let templates = crate::fileops::templates();
        if !templates.is_empty() && !pane.is_virtual() {
            let more = item(draw::TEMPLATE, &tr!("context-new-template-more"), "›");
            main.append(&more);
            let page = templates_page(&main, &templates);
            let pg = page.clone();
            more.connect_clicked(move |b| show_page(b, &pg));
            apps_box = Some(page);
        }
        main.append(&action_item(draw::PASTE, &tr!("action-paste"), "Ctrl+V", "win.paste"));
        main.append(&separator());
        main.append(&action_item(draw::TERMINAL, &tr!("action-open-terminal"), "", "win.terminal"));
        main.append(&action_item(draw::LINK, &tr!("action-copy-path"), "Ctrl+Shift+C", "win.copy-path"));
        let hidden = gtk::CheckButton::with_label(&tr!("context-hidden"));
        hidden.set_action_name(Some("win.hidden"));
        hidden.add_css_class("dm-menu-check");
        main.append(&hidden);
        main.append(&separator());
        main.append(&action_item(draw::INFO, &tr!("action-properties"), "Alt+Enter", "win.properties"));
    }

    open_at(&root, &rect, &main);
    // Wie im Entwurf steht die Auswahl auf dem ersten Eintrag (Pfeiltasten, Enter)
    first.grab_focus();
    if let Some(page) = apps_box
        && crate::fileops::test_env("DM_MENUSEITE").as_deref() .is_some_and(|s| s == "apps" || s == "vorlagen")
    {
        show_page(&main, &page);
    }
}

/// Merkt sich den Fokus vor dem Öffnen eines Popovers; der Aufruf danach gibt ihn zurück. GTK gibt ihn beim
/// Schließen manchmal an irgendeinen Knopf (z. B. „Öffnen“ in der Vorschau), den dann die Leertaste drückt.
/// Hat inzwischen etwas anderes den Fokus übernommen (Namensfeld, Dialog, Schnellansicht), bleibt es dabei.
pub(crate) fn keep_focus(parent: &impl IsA<gtk::Widget>) -> impl Fn() + 'static {
    let window = parent.root().and_downcast::<gtk::Window>();
    let before = window.as_ref().and_then(gtk::prelude::GtkWindowExt::focus).map(|f| f.downgrade());
    let window = window.map(|w| w.downgrade());
    move || {
        let Some(window) = window.as_ref().and_then(|w| w.upgrade()) else { return };
        let Some(before) = before.as_ref().and_then(|f| f.upgrade()).filter(|f| f.is_mapped()) else { return };
        let stray = gtk::prelude::GtkWindowExt::focus(&window).is_none_or(|f| {
            // Nicht mehr sichtbar: noch das geschlossene Feld, GTK wählt gleich selbst einen Nachfolger
            !f.is_mapped()
                || f.is::<gtk::Button>()
                    && f.ancestor(adw::Dialog::static_type()).is_none()
                    && f.ancestor(gtk::Popover::static_type()).is_none()
        });
        if stray {
            before.grab_focus();
        }
    }
}

/// Pfeiltasten, Tab, Pos1 und Ende im Menü. Selbst gemacht: Ein `GtkPopover` kennt nur Tab, und auch das führt
/// hier hinaus in die Dateiliste dahinter.
fn arrow_keys(popover: &gtk::Popover) {
    let keys = gtk::EventControllerKey::new();
    keys.set_propagation_phase(gtk::PropagationPhase::Capture);
    keys.connect_key_pressed(|c, key, _, _| {
        let Some(pop) = c.widget().and_downcast::<gtk::Popover>() else { return glib::Propagation::Proceed };
        let mut items = Vec::new();
        collect_items(pop.upcast_ref(), &mut items);
        let quick = |w: &gtk::Widget| w.has_css_class("dm-quick");
        let n = items.len();
        let cur = items.iter().position(|w| w.has_focus());
        let at = cur.unwrap_or(0);
        let target = match key {
            _ if n == 0 => return glib::Propagation::Proceed,
            gdk::Key::Home => 0,
            gdk::Key::End => n - 1,
            // In der Schnellleiste nebeneinander, sonst untereinander
            gdk::Key::Left if quick(&items[at]) => at.saturating_sub(1),
            gdk::Key::Right if quick(&items[at]) && items.get(at + 1).is_some_and(quick) => at + 1,
            gdk::Key::Down | gdk::Key::KP_Down | gdk::Key::Tab if cur.is_some() => {
                // Aus der Schnellleiste gleich zum ersten Eintrag darunter
                (1..=n).map(|i| (at + i) % n).find(|i| !(quick(&items[at]) && quick(&items[*i]))).unwrap_or(at)
            }
            gdk::Key::Up | gdk::Key::KP_Up | gdk::Key::ISO_Left_Tab if cur.is_some() => {
                let up = (1..=n).map(|i| (at + n - i) % n).find(|i| !(quick(&items[at]) && quick(&items[*i]))).unwrap_or(at);
                // Hinauf in die Schnellleiste: auf ihren ersten Knopf
                if quick(&items[up]) { items.iter().position(quick).unwrap_or(up) } else { up }
            }
            gdk::Key::Down | gdk::Key::Up | gdk::Key::Tab | gdk::Key::ISO_Left_Tab => 0,
            _ => return glib::Propagation::Proceed,
        };
        items[target].grab_focus();
        glib::Propagation::Stop
    });
    popover.add_controller(keys);
}

/// Wählbare Einträge unter `w`, in Reihenfolge.
fn collect_items(w: &gtk::Widget, out: &mut Vec<gtk::Widget>) {
    let mut child = w.first_child();
    while let Some(c) = child {
        if c.is::<gtk::Button>() || c.is::<gtk::CheckButton>() {
            if c.is_sensitive() && c.is_mapped() {
                out.push(c.clone());
            }
        } else {
            collect_items(&c, out);
        }
        child = c.next_sibling();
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
    arrow_keys(&popover);
    let refocus = std::rc::Rc::new(keep_focus(parent));
    popover.connect_closed(move |p| {
        // Erst nach dem Schließen abhängen (die Aktion des Eintrags läuft noch)
        let (p, refocus) = (p.clone(), refocus.clone());
        glib::idle_add_local_once(move || {
            p.set_child(None::<&gtk::Widget>);
            p.unparent();
            refocus();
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

/// Zweite Seite im Menü des Ordners: Vorlagen, die aus Unterordnern als „Briefe / Mahnung.odt“.
fn templates_page(main: &gtk::Box, templates: &[Template]) -> gtk::Box {
    fn add(list: &gtk::Box, templates: &[Template], prefix: &str) {
        for t in templates {
            let label = format!("{prefix}{}", t.name());
            match t {
                Template::File(p) => {
                    let b = action_item(draw::FILE, &label, "", "win.new-from");
                    b.set_action_target_value(Some(&gio::File::for_path(p).uri().to_string().to_variant()));
                    list.append(&b);
                }
                Template::Folder(_, inner) => add(list, inner, &format!("{label} / ")),
            }
        }
    }
    let list = gtk::Box::new(gtk::Orientation::Vertical, 0);
    add(&list, templates, "");
    let page = gtk::Box::new(gtk::Orientation::Vertical, 0);
    page.set_width_request(310);
    page.append(&back_item(main, &tr!("context-new-template")));
    page.append(&separator());
    page.append(&long_list(&list));
    page
}

/// Kopf der zweiten Seite: zurück zum Menü
fn back_item(main: &gtk::Box, label: &str) -> gtk::Button {
    let back = item(draw::BACK, label, "");
    back.add_css_class("dm-menu-back");
    let m = main.clone();
    back.connect_clicked(move |b| show_page(b, &m));
    back
}

/// Viele Einträge: nicht höher als nötig, dann scrollen
fn long_list(list: &gtk::Box) -> gtk::ScrolledWindow {
    gtk::ScrolledWindow::builder()
        .child(list)
        .hscrollbar_policy(gtk::PolicyType::Never)
        .propagate_natural_height(true)
        .max_content_height(360)
        .build()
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
    page.append(&back_item(main, &tr!("action-open-with")));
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
            let k = gtk::Label::new(Some(&tr!("context-default-app")));
            k.add_css_class("dm-menu-key");
            b.append(&k);
        }
        let button = gtk::Button::builder().child(&b).build();
        button.add_css_class("flat");
        button.add_css_class("dm-menu-item");
        follow_pointer(&button);
        let (ctx, files) = (ctx.clone(), files.clone());
        button.connect_clicked(move |b| {
            close_menu(b);
            if let Err(e) = crate::launch::launch(&app, &files, &ctx.window) {
                ctx.toast(&e);
            }
        });
        list.append(&button);
    }
    page.append(&long_list(&list));
    page.append(&separator());
    page.append(&other_app(&tr!("action-other-app"), ctx, other));
    page
}

/// Öffnet den Dialog „Öffnen mit“ (alle Anwendungen, Standard festlegen).
fn other_app(label: &str, ctx: &crate::fileops::Ctx, files: Vec<gio::File>) -> gtk::Button {
    let b = item(draw::APPS, label, "");
    let ctx = ctx.clone();
    b.connect_clicked(move |b| {
        close_menu(b);
        let c = ctx.clone();
        crate::openwith::choose(&ctx.window, files.clone(), Rc::new(move |t: &str| c.toast(t)));
    });
    b
}
