//! „Mit Server verbinden …“ (Phase 3): Adresse eingeben (smb, sftp, dav, ftp …), der Server wird schon beim
//! Tippen angetestet (Hintergrund, Zeitlimit), auf Wunsch in der Seitenleiste gemerkt (Lesezeichen wie bei
//! Nautilus). Einbinden und Anmelden übernimmt der Bereich beim Öffnen (`Pane::connect_then_list`).

use std::cell::{Cell, RefCell};
use std::path::PathBuf;
use std::rc::Rc;
use std::time::Duration;

use adw::prelude::*;
use dm_core::net;
use gtk::{gio, glib};

use crate::fileops::test_env;

/// Die Lesezeichen-Datei (dieselbe wie bei Nautilus); Prüfhilfe `DM_LESEZEICHEN` nimmt eine andere.
pub fn bookmarks_path() -> PathBuf {
    test_env("DM_LESEZEICHEN")
        .map(PathBuf::from)
        .unwrap_or_else(|| glib::user_config_dir().join("gtk-3.0").join("bookmarks"))
}

/// Lesezeichen-Datei lesen, ändern und zurückschreiben (klein und lokal; im Hintergrund).
pub async fn change_bookmarks(f: impl FnOnce(&str) -> String + Send + 'static) -> Result<(), String> {
    let path = bookmarks_path();
    gio::spawn_blocking(move || {
        let old = std::fs::read_to_string(&path).unwrap_or_default();
        let new = f(&old);
        if let Some(dir) = path.parent() {
            std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
        }
        // erst daneben schreiben, dann umbenennen: die Datei ist nie halb geschrieben
        let tmp = path.with_extension("dm-neu");
        std::fs::write(&tmp, new).map_err(|e| e.to_string())?;
        std::fs::rename(&tmp, &path).map_err(|e| e.to_string())
    })
    .await
    .map_err(|_| "Lesezeichen konnten nicht geschrieben werden".to_string())?
}

/// Vorschlag für den Namen in der Seitenleiste: „Fotos auf nas“ bzw. der Rechner.
fn suggested_name(uri: &str) -> String {
    crate::pathbar::net_root_label(&gio::File::for_uri(uri))
}

/// Arten zum schnellen Einsetzen vor der Adresse.
const KINDS: [(&str, &str, &str); 4] = [
    ("SMB", "smb://", "Windows-Freigabe, NAS"),
    ("SFTP", "sftp://", "SSH-Server"),
    ("WebDAV", "davs://", "WebDAV über HTTPS"),
    ("FTP", "ftp://", "FTP-Server"),
];

pub fn dialog(window: &impl IsA<gtk::Widget>, saved: Vec<(String, Option<String>)>, open: impl Fn(gio::File) + 'static) {
    let d = adw::Dialog::builder().title("Mit Server verbinden").content_width(500).build();
    let cancel = gtk::Button::with_label("Abbrechen");
    let go = gtk::Button::with_label("Verbinden");
    go.add_css_class("suggested-action");
    go.set_sensitive(false);
    let header = adw::HeaderBar::builder().show_start_title_buttons(false).show_end_title_buttons(false).build();
    header.pack_start(&cancel);
    header.pack_end(&go);

    let page = adw::PreferencesPage::new();

    // Adresse mit Arten zum Einsetzen und Ergebnis der Probe
    let address = adw::EntryRow::builder().title("Adresse").build();
    address.set_input_purpose(gtk::InputPurpose::Url);
    let kinds = gtk::Box::new(gtk::Orientation::Horizontal, 6);
    kinds.set_margin_bottom(8);
    for (label, prefix, tip) in KINDS {
        let b = gtk::Button::with_label(label);
        b.add_css_class("pill");
        b.add_css_class("dm-kind");
        b.set_tooltip_text(Some(tip));
        let a = address.downgrade();
        b.connect_clicked(move |_| {
            let Some(a) = a.upgrade() else { return };
            let text = a.text().to_string();
            let rest = text.split_once("://").map_or(text.as_str(), |(_, r)| r).to_string();
            a.set_text(&format!("{prefix}{rest}"));
            a.grab_focus();
            a.set_position(-1);
        });
        kinds.append(&b);
    }
    let state = gtk::Box::new(gtk::Orientation::Horizontal, 6);
    state.add_css_class("dm-net-check");
    let dot = gtk::Box::new(gtk::Orientation::Horizontal, 0);
    dot.add_css_class("dm-dot");
    dot.set_valign(gtk::Align::Center);
    let state_label = gtk::Label::builder().xalign(0.0).wrap(true).hexpand(true).build();
    state.append(&dot);
    state.append(&state_label);
    state.set_margin_top(8);
    state.set_visible(false);

    let g = adw::PreferencesGroup::builder()
        .title("Server")
        .description("z. B. smb://rechner/freigabe oder sftp://benutzer@rechner/ordner")
        .build();
    g.add(&kinds);
    g.add(&address);
    g.add(&state);
    page.add(&g);

    // Merken
    let remember = adw::SwitchRow::builder().title("In der Seitenleiste merken").active(true).build();
    let name = adw::EntryRow::builder().title("Name").build();
    remember.bind_property("active", &name, "sensitive").sync_create().build();
    let g = adw::PreferencesGroup::new();
    g.add(&remember);
    g.add(&name);
    page.add(&g);

    // Gespeicherte Verbindungen: Klick setzt die Adresse, Papierkorb-Knopf entfernt das Lesezeichen
    if !saved.is_empty() {
        let g = adw::PreferencesGroup::builder().title("Gespeichert").build();
        for (uri, label) in &saved {
            let title = label.clone().unwrap_or_else(|| suggested_name(uri));
            let row = adw::ActionRow::builder().title(glib::markup_escape_text(&title)).subtitle(glib::markup_escape_text(uri)).activatable(true).build();
            let del = gtk::Button::from_icon_name("user-trash-symbolic");
            del.add_css_class("flat");
            del.set_valign(gtk::Align::Center);
            del.set_tooltip_text(Some("Aus der Seitenleiste entfernen"));
            row.add_suffix(&del);
            let (a, n, u, t) = (address.downgrade(), name.downgrade(), uri.clone(), title.clone());
            row.connect_activated(move |_| {
                if let (Some(a), Some(n)) = (a.upgrade(), n.upgrade()) {
                    a.set_text(&u);
                    n.set_text(&t);
                }
            });
            let (r, u, gw) = (row.downgrade(), uri.clone(), g.downgrade());
            del.connect_clicked(move |_| {
                let u = u.clone();
                let (r, gw) = (r.clone(), gw.clone());
                glib::spawn_future_local(async move {
                    if change_bookmarks(move |t| net::remove_bookmark(t, &u)).await.is_ok()
                        && let (Some(r), Some(g)) = (r.upgrade(), gw.upgrade())
                    {
                        g.remove(&r);
                    }
                });
            });
            g.add(&row);
        }
        page.add(&g);
    }

    // Im Netzwerk gefunden (3.3): Suche im Hintergrund, Treffer erscheinen, sobald sie da sind
    let found = adw::PreferencesGroup::builder()
        .title("Im Netzwerk gefunden")
        .description("Server, die sich im Netz melden (WS-Discovery wie bei Windows, mDNS)")
        .build();
    let again = gtk::Button::from_icon_name("view-refresh-symbolic");
    again.add_css_class("flat");
    again.set_valign(gtk::Align::Center);
    again.set_tooltip_text(Some("Erneut suchen"));
    let spinner = gtk::Spinner::new();
    let suffix = gtk::Box::new(gtk::Orientation::Horizontal, 6);
    suffix.append(&spinner);
    suffix.append(&again);
    found.set_header_suffix(Some(&suffix));
    let found_list = gtk::ListBox::builder().selection_mode(gtk::SelectionMode::None).build();
    found_list.add_css_class("boxed-list");
    found.add(&found_list);
    page.add(&found);
    let search = {
        let (list, spinner, again, address, name) =
            (found_list.downgrade(), spinner.downgrade(), again.downgrade(), address.downgrade(), name.downgrade());
        move || {
            let (Some(list), Some(spinner), Some(again)) = (list.upgrade(), spinner.upgrade(), again.upgrade()) else { return };
            list.remove_all();
            let waiting = adw::ActionRow::builder().title("Suche im Netzwerk …").build();
            waiting.add_css_class("dim-label");
            list.append(&waiting);
            spinner.start();
            again.set_sensitive(false);
            let (tx, rx) = async_channel::unbounded::<dm_core::discover::Found>();
            gio::spawn_blocking(move || dm_core::discover::discover(|f| {
                let _ = tx.send_blocking(f);
            }));
            let (address, name) = (address.clone(), name.clone());
            glib::spawn_future_local(async move {
                let mut n = 0;
                while let Ok(f) = rx.recv().await {
                    n += 1;
                    if n == 1 {
                        list.remove(&waiting);
                    }
                    let uri = f.uri();
                    let row = adw::ActionRow::builder()
                        .title(glib::markup_escape_text(&f.name))
                        .subtitle(glib::markup_escape_text(&format!("{} · {uri}", f.scheme.to_uppercase())))
                        .activatable(true)
                        .build();
                    row.add_prefix(&gtk::Image::from_icon_name("network-server-symbolic"));
                    row.add_suffix(&gtk::Image::from_icon_name("go-next-symbolic"));
                    let (a, nm, label) = (address.clone(), name.clone(), f.name.clone());
                    row.connect_activated(move |_| {
                        if let (Some(a), Some(nm)) = (a.upgrade(), nm.upgrade()) {
                            a.set_text(&uri);
                            nm.set_text(&label);
                            a.grab_focus();
                            a.set_position(-1);
                        }
                    });
                    list.append(&row);
                }
                if n == 0 {
                    waiting.set_title("Nichts gefunden");
                    waiting.set_subtitle("Adresse oben selbst eingeben, z. B. smb://rechner/");
                }
                spinner.stop();
                again.set_sensitive(true);
            });
        }
    };
    let s2 = search.clone();
    again.connect_clicked(move |_| s2());
    search();

    let hint = gtk::Label::builder()
        .label("Benutzer und Passwort werden beim Verbinden abgefragt; gemerkte Passwörter liegen im Schlüsselbund.")
        .wrap(true)
        .xalign(0.0)
        .build();
    hint.add_css_class("dim-label");
    hint.add_css_class("caption");
    let g = adw::PreferencesGroup::new();
    g.add(&hint);
    page.add(&g);

    let tv = adw::ToolbarView::new();
    tv.add_top_bar(&header);
    tv.set_content(Some(&page));
    d.set_child(Some(&tv));

    // Beim Tippen: Adresse prüfen, Namen vorschlagen (solange nicht selbst geändert), Server antesten
    let generation = Rc::new(Cell::new(0u64));
    let name_touched = Rc::new(Cell::new(false));
    let auto_name = Rc::new(RefCell::new(String::new()));
    {
        let (nt, an) = (name_touched.clone(), auto_name.clone());
        name.connect_changed(move |n| {
            if n.text() != *an.borrow() {
                nt.set(true);
            }
        });
    }
    {
        let (go, state, dot, state_label, name) = (go.clone(), state.clone(), dot.clone(), state_label.clone(), name.clone());
        let (generation, name_touched, auto_name) = (generation.clone(), name_touched.clone(), auto_name.clone());
        address.connect_changed(move |a| {
            let gen_now = generation.get() + 1;
            generation.set(gen_now);
            dot.remove_css_class("ok");
            match net::check_address(&a.text()) {
                Err(why) => {
                    go.set_sensitive(false);
                    state.set_visible(!a.text().trim().is_empty());
                    state_label.set_text(why);
                }
                Ok(uri) => {
                    go.set_sensitive(true);
                    if !name_touched.get() {
                        let s = suggested_name(&uri);
                        *auto_name.borrow_mut() = s.clone();
                        name.set_text(&s);
                    }
                    state.set_visible(true);
                    state_label.set_text("prüfe …");
                    let Some(target) = net::target_of(&uri) else { return };
                    let (generation, dot, state_label) = (generation.clone(), dot.clone(), state_label.clone());
                    // kurz warten, damit nicht jeder Tastendruck eine Probe startet
                    glib::timeout_add_local_once(Duration::from_millis(350), move || {
                        if generation.get() != gen_now {
                            return;
                        }
                        glib::spawn_future_local(async move {
                            let t = target.clone();
                            let Ok(r) = gio::spawn_blocking(move || net::probe(&t)).await else { return };
                            if generation.get() != gen_now {
                                return;
                            }
                            match r {
                                Ok(lat) => {
                                    dot.add_css_class("ok");
                                    state_label.set_text(&format!(
                                        "„{}“ antwortet ({} ms)",
                                        target.host,
                                        lat.as_millis().max(1)
                                    ));
                                }
                                Err(e) => state_label.set_text(&format!("„{}“ {}", target.host, e.describe())),
                            }
                        });
                    });
                }
            }
        });
    }

    let open = Rc::new(open);
    let connect = {
        let (d, address, remember, name, open) = (d.downgrade(), address.clone(), remember.clone(), name.clone(), open.clone());
        move || {
            let Ok(uri) = net::check_address(&address.text()) else { return };
            let file = gio::File::for_uri(&uri);
            if remember.is_active() {
                let (u, label) = (file.uri().to_string(), name.text().to_string());
                glib::spawn_future_local(async move {
                    let _ = change_bookmarks(move |t| net::add_bookmark(t, &u, Some(&label))).await;
                });
            }
            if let Some(d) = d.upgrade() {
                d.close();
            }
            open(file);
        }
    };
    let c = connect.clone();
    go.connect_clicked(move |_| c());
    let c = connect.clone();
    address.connect_entry_activated(move |_| c());
    let dw = d.downgrade();
    cancel.connect_clicked(move |_| {
        if let Some(d) = dw.upgrade() {
            d.close();
        }
    });

    d.present(Some(window));
    address.grab_focus();

    // Prüfhilfen: DM_ADRESSE füllt die Adresse, DM_ANTWORT=connect verbindet
    let fill = test_env("DM_ADRESSE");
    let answer = test_env("DM_ANTWORT");
    if fill.is_some() || answer.is_some() {
        glib::timeout_add_local_once(Duration::from_millis(300), move || {
            if let Some(f) = fill {
                address.set_text(&f);
            }
            if answer.as_deref() == Some("connect") {
                glib::timeout_add_local_once(Duration::from_millis(900), connect);
            }
        });
    }
}
