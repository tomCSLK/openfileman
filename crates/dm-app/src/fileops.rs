//! Dateioperationen in der Oberfläche (Phase 2, Schritt 2.1): Neuer Ordner, leere Datei, Umbenennen,
//! Papierkorb, endgültig löschen, Rückgängig. Die Arbeit macht die Warteschlange im Kern
//! (`dm_core::ops`, eigener Thread); hier nur Fragen, Hinweise und das Markieren danach.
//! Rückgängig gilt für das ganze Programm (wie in Nautilus), nicht je Fenster.

use std::cell::{OnceCell, RefCell};
use std::collections::HashMap;
use std::ffi::OsString;
use std::rc::Rc;

use adw::prelude::*;
use dm_core::ops::{self, Job, JobId, Queue, Report, Undo, Update};
use gtk::{gio, glib};

use crate::pane::Pane;

/// Was nach einem Auftrag passieren soll
type Done = Box<dyn FnOnce(Report)>;

thread_local! {
    static QUEUE: OnceCell<Queue> = const { OnceCell::new() };
    static WAITING: RefCell<HashMap<JobId, Done>> = RefCell::new(HashMap::new());
    static UNDO: RefCell<Vec<Undo>> = const { RefCell::new(Vec::new()) };
    static UNDO_LISTENERS: RefCell<Vec<Box<dyn Fn()>>> = RefCell::new(Vec::new());
}

/// Wo Fragen und Hinweise erscheinen.
#[derive(Clone)]
pub struct Ctx {
    pub window: adw::ApplicationWindow,
    pub toasts: adw::ToastOverlay,
}

impl Ctx {
    fn toast(&self, text: &str) {
        self.toasts.add_toast(adw::Toast::new(text));
    }
}

fn with_queue<R>(f: impl FnOnce(&Queue) -> R) -> R {
    QUEUE.with(|q| {
        let q = q.get_or_init(|| {
            let (tx, rx) = async_channel::unbounded();
            glib::spawn_future_local(async move {
                while let Ok(update) = rx.recv().await {
                    if let Update::Finished { report, .. } = update {
                        let done = WAITING.with(|w| w.borrow_mut().remove(&report.id));
                        if let Some(done) = done {
                            done(report);
                        }
                    }
                }
            });
            Queue::new(tx)
        });
        f(q)
    })
}

/// Auftrag einreihen; `done` läuft im Hauptthread, wenn er fertig ist. Rückgängig wird hier gemerkt.
fn run(job: Job, done: impl FnOnce(Report) + 'static) {
    let remember = !matches!(job, Job::Undo(_));
    with_queue(|q| {
        let id = q.push(job);
        WAITING.with(|w| {
            w.borrow_mut().insert(
                id,
                Box::new(move |report: Report| {
                    if remember && let Some(u) = report.undo.clone() {
                        UNDO.with(|s| s.borrow_mut().push(u));
                        undo_changed();
                    }
                    done(report);
                }),
            )
        });
    });
}

pub fn can_undo() -> bool {
    UNDO.with(|s| !s.borrow().is_empty())
}

/// Fenster melden sich hier, um „Rückgängig“ ein- und auszuschalten.
pub fn connect_undo_changed(f: impl Fn() + 'static) {
    UNDO_LISTENERS.with(|l| l.borrow_mut().push(Box::new(f)));
}

fn undo_changed() {
    UNDO_LISTENERS.with(|l| l.borrow().iter().for_each(|f| f()));
}

/// „„Bericht.pdf““, „3 Dateien“, „2 Ordner“, „5 Elemente“
fn what(entries: &[dm_core::Entry]) -> String {
    match entries {
        [one] => format!("„{}“", one.display),
        _ if entries.iter().all(|e| e.is_dir()) => format!("{} Ordner", entries.len()),
        _ if entries.iter().all(|e| !e.is_dir()) => format!("{} Dateien", entries.len()),
        _ => format!("{} Elemente", entries.len()),
    }
}

/// Erledigte Einträge der Auswahl (nach URI).
fn done_entries(sel: &[(gio::File, dm_core::Entry)], done: &[String]) -> Vec<dm_core::Entry> {
    sel.iter().filter(|(f, _)| done.iter().any(|u| *u == f.uri())).map(|(_, e)| e.clone()).collect()
}

fn show_errors(ctx: &Ctx, heading: &str, errors: &[String]) {
    match errors {
        [] => {}
        [one] => ctx.toast(one),
        many => {
            let mut body: Vec<String> = many.iter().take(12).cloned().collect();
            if many.len() > 12 {
                body.push(format!("… und {} weitere", many.len() - 12));
            }
            let d = adw::AlertDialog::new(Some(heading), Some(&body.join("\n")));
            d.add_response("ok", "Schließen");
            d.present(Some(&ctx.window));
        }
    }
}

fn uris(sel: &[(gio::File, dm_core::Entry)]) -> Vec<String> {
    sel.iter().map(|(f, _)| f.uri().to_string()).collect()
}

// ─── Papierkorb und Löschen ─────────────────────────────────────────────────

pub fn trash(ctx: &Ctx, pane: &Rc<Pane>) {
    let sel = pane.selected();
    if sel.is_empty() {
        return;
    }
    pane.prepare_removal();
    let (ctx2, pane2) = (ctx.clone(), pane.clone());
    run(Job::Trash(uris(&sel)), move |r| {
        let done = done_entries(&sel, &r.done);
        if !done.is_empty() {
            let verb = if done.len() == 1 { "wurde" } else { "wurden" };
            let toast = adw::Toast::builder()
                .title(format!("{} {verb} in den Papierkorb verschoben", what(&done)))
                .button_label("Rückgängig")
                .action_name("win.undo")
                .build();
            ctx2.toasts.add_toast(toast);
        }
        show_errors(&ctx2, "Nicht alles kam in den Papierkorb", &r.errors);
        if !r.not_trashable.is_empty() {
            let rest: Vec<_> = sel.iter().filter(|(f, _)| r.not_trashable.iter().any(|u| *u == f.uri())).cloned().collect();
            confirm_delete(&ctx2, &pane2, rest, true);
        }
        pane2.after_change();
    });
}

/// Umschalt+Entf: endgültig löschen, nach Rückfrage.
pub fn delete(ctx: &Ctx, pane: &Rc<Pane>) {
    let sel = pane.selected();
    if !sel.is_empty() {
        confirm_delete(ctx, pane, sel, false);
    }
}

fn confirm_delete(ctx: &Ctx, pane: &Rc<Pane>, sel: Vec<(gio::File, dm_core::Entry)>, no_trash: bool) {
    let entries: Vec<_> = sel.iter().map(|(_, e)| e.clone()).collect();
    let heading = format!("{} endgültig löschen?", what(&entries));
    let body = if no_trash {
        "Hier gibt es keinen Papierkorb. Endgültig Gelöschtes lässt sich nicht zurückholen."
    } else {
        "Endgültig Gelöschtes lässt sich nicht zurückholen."
    };
    let d = adw::AlertDialog::new(Some(&heading), Some(body));
    d.add_response("cancel", "Abbrechen");
    d.add_response("delete", "Endgültig löschen");
    d.set_response_appearance("delete", adw::ResponseAppearance::Destructive);
    d.set_default_response(Some("cancel"));
    d.set_close_response("cancel");
    test_answer(&d);
    let (ctx2, pane2) = (ctx.clone(), pane.clone());
    d.connect_response(None, move |_, resp| {
        if resp != "delete" {
            return;
        }
        pane2.prepare_removal();
        let (ctx3, pane3, sel) = (ctx2.clone(), pane2.clone(), sel.clone());
        run(Job::Delete(uris(&sel)), move |r| {
            let done = done_entries(&sel, &r.done);
            if !done.is_empty() {
                let verb = if done.len() == 1 { "wurde" } else { "wurden" };
                ctx3.toast(&format!("{} {verb} endgültig gelöscht", what(&done)));
            }
            show_errors(&ctx3, "Nicht alles wurde gelöscht", &r.errors);
            pane3.after_change();
        });
    });
    d.present(Some(&ctx.window));
}

// ─── Rückgängig ─────────────────────────────────────────────────────────────

pub fn undo(ctx: &Ctx, panes: Vec<Rc<Pane>>) {
    let Some(u) = UNDO.with(|s| s.borrow_mut().pop()) else {
        ctx.toast("Nichts zum Rückgängigmachen");
        return;
    };
    undo_changed();
    let text = match &u {
        Undo::Trash { uris, .. } if uris.len() == 1 => "Aus dem Papierkorb zurückgeholt".to_string(),
        Undo::Trash { uris, .. } => format!("{} Elemente aus dem Papierkorb zurückgeholt", uris.len()),
        Undo::Rename { .. } => "Umbenennen rückgängig gemacht".to_string(),
        Undo::Create { .. } => "Angelegtes in den Papierkorb verschoben".to_string(),
    };
    let ctx2 = ctx.clone();
    run(Job::Undo(u), move |r| {
        if r.errors.is_empty() {
            ctx2.toast(&text);
        }
        show_errors(&ctx2, "Rückgängig ging nicht ganz", &r.errors);
        // Zurückgeholtes markieren, wo es gerade zu sehen ist
        for pane in &panes {
            let loc = pane.location();
            let names: Vec<OsString> = r
                .results
                .iter()
                .map(|u| gio::File::for_uri(u))
                .filter(|f| f.parent().is_some_and(|p| p.equal(&loc)))
                .filter_map(|f| f.basename().map(|b| b.into_os_string()))
                .collect();
            if !names.is_empty() {
                pane.select_names(names);
            }
            pane.after_change();
        }
    });
}

/// Nur im Prüfmodus (`DM_SCHNAPPSCHUSS`): Eingaben, die sonst Tastatur oder Maus bräuchten.
fn test_env(name: &str) -> Option<String> {
    std::env::var_os("DM_SCHNAPPSCHUSS")?;
    std::env::var(name).ok()
}

/// `DM_ANTWORT=delete` beantwortet die nächste Rückfrage.
fn test_answer(d: &adw::AlertDialog) {
    if let Some(answer) = test_env("DM_ANTWORT") {
        let d = d.clone();
        glib::timeout_add_local_once(std::time::Duration::from_millis(400), move || {
            d.emit_by_name::<()>("response", &[&answer]);
            d.close();
        });
    }
}

// ─── Anlegen und Umbenennen ─────────────────────────────────────────────────

/// Neuer Ordner (Strg+Umschalt+N) bzw. leere Datei: Name abfragen, anlegen, markieren.
pub fn create(ctx: &Ctx, pane: &Rc<Pane>, anchor: &gtk::Widget, folder: bool) {
    let wanted = if folder { "Neuer Ordner" } else { "Neue Datei.txt" };
    let p = pane.clone();
    let initial = ops::unique_with(wanted, |n| p.has_name(n));
    let (title, button) = if folder { ("Neuer Ordner", "Anlegen") } else { ("Neue leere Datei", "Anlegen") };
    let (ctx2, pane2) = (ctx.clone(), pane.clone());
    let p = pane.clone();
    name_popover(
        anchor,
        title,
        &initial,
        !folder,
        button,
        move |name| p.has_name(name).then(|| format!("„{name}“ gibt es hier schon.")),
        move |name| {
            let parent = pane2.location().uri().to_string();
            let job = if folder {
                Job::CreateFolder { parent, name: name.clone() }
            } else {
                Job::CreateFile { parent, name: name.clone() }
            };
            pane2.select_names(vec![OsString::from(&name)]);
            let (ctx3, pane3) = (ctx2.clone(), pane2.clone());
            run(job, move |r| {
                show_errors(&ctx3, "Anlegen fehlgeschlagen", &r.errors);
                pane3.after_change();
                pane3.focus_list();
            });
        },
    );
}

/// F2: einen Eintrag umbenennen, Feld direkt am Eintrag; nur der Name ohne Endung ist vorgewählt.
pub fn rename(ctx: &Ctx, pane: &Rc<Pane>) {
    let sel = pane.selected();
    let [(file, entry)] = sel.as_slice() else {
        if sel.len() > 1 {
            ctx.toast("Mehrere auf einmal umbenennen kommt mit Schritt 2.5");
        }
        return;
    };
    let anchor = pane.widget_of_selected().unwrap_or_else(|| pane.root.clone().upcast());
    let old = entry.name.to_string_lossy().into_owned();
    let (ctx2, pane2, uri) = (ctx.clone(), pane.clone(), file.uri().to_string());
    let p = pane.clone();
    let old2 = old.clone();
    let initial = old.clone();
    name_popover(
        &anchor,
        "Umbenennen",
        &initial,
        !entry.is_dir(),
        "Umbenennen",
        move |name| (name != old2 && p.has_name(name)).then(|| format!("„{name}“ gibt es hier schon.")),
        move |name| {
            if name == old {
                pane2.focus_list();
                return;
            }
            pane2.select_names(vec![OsString::from(&name)]);
            let (ctx3, pane3) = (ctx2.clone(), pane2.clone());
            run(Job::Rename { uri: uri.clone(), name }, move |r| {
                show_errors(&ctx3, "Umbenennen fehlgeschlagen", &r.errors);
                pane3.after_change();
                pane3.focus_list();
            });
        },
    );
}

/// Kleines Feld für einen Namen, an `anchor` geheftet. `taken` liefert eine Meldung, wenn der Name nicht geht.
fn name_popover(
    anchor: &gtk::Widget,
    title: &str,
    initial: &str,
    stem_only: bool,
    button: &str,
    taken: impl Fn(&str) -> Option<String> + 'static,
    ok: impl Fn(String) + 'static,
) {
    let pop = gtk::Popover::new();
    pop.add_css_class("dm-name-popover");
    let bx = gtk::Box::new(gtk::Orientation::Vertical, 8);
    bx.set_margin_top(6);
    bx.set_margin_bottom(6);
    bx.set_margin_start(6);
    bx.set_margin_end(6);
    let head = gtk::Label::builder().label(title).xalign(0.0).build();
    head.add_css_class("heading");
    let entry = gtk::Entry::builder().text(initial).width_chars(32).activates_default(true).build();
    let error = gtk::Label::builder().xalign(0.0).wrap(true).max_width_chars(36).visible(false).build();
    error.add_css_class("error");
    error.add_css_class("caption");
    let btn = gtk::Button::with_label(button);
    btn.add_css_class("suggested-action");
    btn.set_halign(gtk::Align::End);
    bx.append(&head);
    bx.append(&entry);
    bx.append(&error);
    bx.append(&btn);
    pop.set_child(Some(&bx));
    pop.set_default_widget(Some(&btn));
    pop.set_parent(anchor);
    pop.connect_closed(|p| {
        // Erst nach dem Schließen lösen, sonst flackert es
        let p = p.clone();
        glib::idle_add_local_once(move || p.unparent());
    });

    let taken = Rc::new(taken);
    let check = {
        let (entry, error, btn, taken) = (entry.clone(), error.clone(), btn.clone(), taken.clone());
        move || {
            let name = entry.text().to_string();
            let msg = ops::check_name(&name).err().map(str::to_string).or_else(|| taken(&name));
            error.set_visible(msg.is_some());
            error.set_text(msg.as_deref().unwrap_or(""));
            btn.set_sensitive(msg.is_none());
            msg.is_none()
        }
    };
    let check = Rc::new(check);
    let c = check.clone();
    entry.connect_changed(move |_| {
        c();
    });
    let ok = Rc::new(ok);
    let submit = {
        let (entry, pop, check) = (entry.clone(), pop.clone(), check.clone());
        move || {
            if check() {
                let name = entry.text().to_string();
                pop.popdown();
                ok(name);
            }
        }
    };
    let submit = Rc::new(submit);
    let s = submit.clone();
    btn.connect_clicked(move |_| s());
    let s = submit.clone();
    entry.connect_activate(move |_| s());
    check();
    pop.popup();
    // Prüfmodus: Text eintragen und bestätigen, als hätte jemand getippt
    if let Some(text) = test_env("DM_EINGABE") {
        let (e, s) = (entry.clone(), submit.clone());
        glib::timeout_add_local_once(std::time::Duration::from_millis(400), move || {
            e.set_text(&text);
            s();
        });
    }
    // Bei Dateien nur den Namen ohne Endung vorwählen (wie Nautilus und der Windows-Explorer), Ordner ganz
    let stem = if stem_only { ops::split_ext(initial).0.chars().count() as i32 } else { -1 };
    let e = entry.clone();
    glib::idle_add_local_once(move || {
        e.grab_focus();
        e.select_region(0, stem);
    });
}
