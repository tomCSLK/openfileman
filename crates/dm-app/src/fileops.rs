//! Dateioperationen in der Oberfläche (Phase 2): Neuer Ordner, leere Datei, Umbenennen, Papierkorb,
//! endgültig löschen, Rückgängig (2.1); Zwischenablage, Kopieren und Verschieben (2.2, Fortschritt und
//! Fragen in `transfers.rs`). Die Arbeit macht die Warteschlange im Kern
//! (`dm_core::ops`, eigener Thread); hier nur Fragen, Hinweise und das Markieren danach.
//! Rückgängig gilt für das ganze Programm (wie in Nautilus), nicht je Fenster.

use std::cell::{Cell, OnceCell, RefCell};
use std::collections::HashMap;
use std::ffi::OsString;
use std::rc::Rc;

use adw::prelude::*;
use dm_core::ops::{self, CopyItem, Job, JobId, JobKind, Queue, Report, Undo, Update};
use dm_core::templates::Template;
use gtk::{gio, glib};

use crate::dnd::How;
use crate::pane::Pane;

/// Was nach einem Auftrag passieren soll
type Done = Box<dyn FnOnce(Report)>;

thread_local! {
    static QUEUE: OnceCell<Queue> = const { OnceCell::new() };
    static WAITING: RefCell<HashMap<JobId, Done>> = RefCell::new(HashMap::new());
    static UNDO: RefCell<Vec<Step>> = const { RefCell::new(Vec::new()) };
    /// Zurückgenommenes, zum Wiederholen; jeder neue Auftrag leert die Liste
    static REDO: RefCell<Vec<Step>> = const { RefCell::new(Vec::new()) };
    /// Vorlagen, wie zuletzt gelesen
    static TEMPLATES: RefCell<Vec<Template>> = const { RefCell::new(Vec::new()) };
    static UNDO_LISTENERS: RefCell<Vec<Box<dyn Fn()>>> = RefCell::new(Vec::new());
    /// Hinweis mit „Rückgängig“ oder „Wiederholen“: weicht dem nächsten solchen. Die Knöpfe gelten immer dem
    /// letzten Schritt, ein gestauter älterer Hinweis träfe den falschen.
    static STEP_TOAST: RefCell<glib::WeakRef<adw::Toast>> = RefCell::new(glib::WeakRef::new());
    /// „… zum Kopieren gemerkt“: weicht dem nächsten Hinweis, statt ihn aufzuhalten
    static CLIP_TOAST: RefCell<glib::WeakRef<adw::Toast>> = RefCell::new(glib::WeakRef::new());
    /// Zuletzt gewähltes Archivformat (für diese Sitzung)
    static LAST_FORMAT: Cell<u32> = const { Cell::new(0) };
}

/// Ein Schritt, der sich zurücknehmen bzw. wiederholen lässt.
struct Step {
    id: JobId,
    undo: Undo,
    /// „Verschieben“, für „Verschieben wiederholt“
    verb: &'static str,
}

fn verb_of(kind: JobKind) -> &'static str {
    match kind {
        JobKind::Trash | JobKind::Delete | JobKind::EmptyTrash => "Löschen",
        JobKind::Rename | JobKind::RenameMany => "Umbenennen",
        JobKind::CreateFolder | JobKind::CreateFile => "Anlegen",
        JobKind::Link => "Verknüpfen",
        JobKind::Copy => "Kopieren",
        JobKind::Move => "Verschieben",
        JobKind::Compress => "Komprimieren",
        JobKind::Extract => "Entpacken",
        JobKind::Restore => "Wiederherstellen",
        JobKind::Undo => "Rückgängig",
    }
}

/// Wo Fragen und Hinweise erscheinen.
#[derive(Clone)]
pub struct Ctx {
    pub window: adw::ApplicationWindow,
    pub toasts: adw::ToastOverlay,
}

impl Ctx {
    pub fn toast(&self, text: &str) {
        self.add(adw::Toast::new(text));
    }

    pub(crate) fn add(&self, toast: adw::Toast) {
        if let Some(t) = CLIP_TOAST.with(|c| c.borrow().upgrade()) {
            t.dismiss();
        }
        if toast.action_name().is_some_and(|a| a == "win.undo" || a == "win.redo") {
            if let Some(t) = STEP_TOAST.with(|c| c.borrow().upgrade()) {
                t.dismiss();
            }
            STEP_TOAST.with(|c| c.borrow().set(Some(&toast)));
        }
        crate::access::toast(&self.toasts, toast);
    }
}

pub fn with_queue<R>(f: impl FnOnce(&Queue) -> R) -> R {
    QUEUE.with(|q| {
        let q = q.get_or_init(|| {
            let (tx, rx) = async_channel::unbounded();
            glib::spawn_future_local(async move {
                while let Ok(update) = rx.recv().await {
                    crate::transfers::on_update(&update);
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
pub(crate) fn run(job: Job, done: impl FnOnce(Report) + 'static) -> JobId {
    let kind = job.kind();
    with_queue(|q| {
        let id = q.push(job);
        WAITING.with(|w| {
            w.borrow_mut().insert(
                id,
                Box::new(move |report: Report| {
                    // Was `Job::Undo` zurückgibt, sortiert `step` ein (Rückgängig oder Wiederholen)
                    if kind != JobKind::Undo && !report.done.is_empty() {
                        REDO.with(|s| s.borrow_mut().clear());
                        if let Some(undo) = report.undo.clone() {
                            UNDO.with(|s| s.borrow_mut().push(Step { id: report.id, undo, verb: verb_of(kind) }));
                        }
                        undo_changed();
                    }
                    done(report);
                }),
            )
        });
        id
    })
}

/// Läuft oder wartet noch ein Auftrag?
pub fn busy() -> bool {
    QUEUE.with(|q| q.get().is_some_and(Queue::busy))
}

/// Beim Beenden: Laufendes abbrechen, halb Kopiertes wegräumen lassen (höchstens 3 s warten).
pub fn shutdown() {
    QUEUE.with(|q| {
        if let Some(q) = q.get() {
            q.cancel_all(std::time::Duration::from_secs(3));
        }
    });
}

/// Vor dem Schließen des letzten Fensters bzw. Strg+Q: laufen noch Übertragungen, erst fragen.
/// `go` schließt bzw. beendet.
pub fn confirm_quit(window: &impl IsA<gtk::Widget>, go: impl Fn() + 'static) {
    if !busy() || test_env("DM_SCHNAPPSCHUSS").is_some() {
        go();
        return;
    }
    let d = adw::AlertDialog::new(
        Some("Übertragungen laufen noch"),
        Some("Beim Beenden werden sie abgebrochen. Was schon fertig übertragen ist, bleibt erhalten; eine halb kopierte Datei wird entfernt."),
    );
    d.add_response("cancel", "Weiterlaufen lassen");
    d.add_response("quit", "Abbrechen und beenden");
    d.set_response_appearance("quit", adw::ResponseAppearance::Destructive);
    d.set_default_response(Some("cancel"));
    d.set_close_response("cancel");
    d.connect_response(None, move |_, resp| {
        if resp == "quit" {
            go();
        } else {
            crate::progress::step_aside(false);
        }
    });
    crate::progress::step_aside(true);
    d.present(Some(window));
}

/// Auftrag, dessen Rückgängig als nächstes dran wäre (für den Knopf in der Übertragungskarte).
pub fn undo_top() -> Option<JobId> {
    UNDO.with(|s| s.borrow().last().map(|s| s.id))
}

pub fn can_undo() -> bool {
    UNDO.with(|s| !s.borrow().is_empty())
}

pub fn can_redo() -> bool {
    REDO.with(|s| !s.borrow().is_empty())
}

/// Fenster melden sich hier, um „Rückgängig“ und „Wiederholen“ ein- und auszuschalten.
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

/// Fehler einer Übertragung: im Fortschrittsfenster stehen sie schon, sonst wie üblich.
fn transfer_errors(ctx: &Ctx, shown: crate::transfers::Shown, heading: &str, errors: &[String]) {
    if !shown.errors {
        show_errors(ctx, heading, errors);
    }
}

/// Angaben für das Fortschrittsfenster. `sources` (URI) liegen nicht immer im selben Ordner (Suche, Vergleich): dann der
/// gemeinsame darüber.
fn route(ctx: &Ctx, what: &str, sources: &[String], to: &gio::File) -> Option<crate::transfers::Route> {
    let mut files = sources.iter().map(|u| gio::File::for_uri(u));
    let mut from = files.next()?.parent();
    for f in files {
        while let Some(dir) = from.as_ref().filter(|d| !f.has_prefix(*d)) {
            from = dir.parent();
        }
    }
    Some(crate::transfers::Route {
        what: what.to_string(),
        from: from.map_or_else(|| "mehrere Orte".to_string(), |f| crate::pathbar::trail(&f)),
        to: crate::pathbar::trail(to),
        window: ctx.window.clone(),
    })
}

pub(crate) fn show_errors(ctx: &Ctx, heading: &str, errors: &[String]) {
    if test_env("DM_ZEIT").is_some() {
        errors.iter().for_each(|e| eprintln!("{heading}: {e}"));
    }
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
    // Im Papierkorb ist Entf endgültig (mit Rückfrage)
    if pane.is_trash() {
        delete(ctx, pane);
        return;
    }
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
            ctx2.add(toast);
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
    let sel = if pane.is_trash() { pane.selected_trash() } else { pane.selected() };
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

// ─── Papierkorb: wiederherstellen, leeren (7.1) ─────────────────────────────

/// Markiertes an den ursprünglichen Ort zurück. Gibt es dort schon etwas mit dem Namen, kommt die gewohnte Frage.
pub fn restore(ctx: &Ctx, pane: &Rc<Pane>) {
    let sel = pane.selected_trash();
    if sel.is_empty() || !pane.is_trash_root() {
        return;
    }
    pane.prepare_removal();
    let entries: Vec<_> = sel.iter().map(|(_, e)| e.clone()).collect();
    let what = what(&entries);
    let title = match entries.as_slice() {
        [one] => format!("{what} → {}", crate::format::origin(one)),
        _ => what.clone(),
    };
    let (ctx2, pane2) = (ctx.clone(), pane.clone());
    let id = run(Job::Restore(uris(&sel)), move |r| {
        let done = done_entries(&sel, &r.done);
        let mut text = match done.as_slice() {
            _ if r.cancelled => "Wiederherstellen abgebrochen".to_string(),
            [] => "Nichts wiederhergestellt".to_string(),
            [one] => format!("{} liegt wieder in „{}“", self::what(&done), crate::format::origin(one)),
            _ => format!("{} wiederhergestellt", self::what(&done)),
        };
        if r.skipped > 0 {
            text.push_str(&format!(", {} übersprungen", r.skipped));
        }
        let shown = crate::transfers::finish(r.id, r.errors.is_empty() && !r.cancelled, text.clone(), &r.errors);
        if !shown.card && (!done.is_empty() || r.cancelled || r.skipped > 0) {
            let toast = adw::Toast::new(&text);
            if r.undo.is_some() {
                toast.set_button_label(Some("Rückgängig"));
                toast.set_action_name(Some("win.undo"));
            }
            ctx2.add(toast);
        }
        transfer_errors(&ctx2, shown, "Nicht alles ließ sich wiederherstellen", &r.errors);
        pane2.after_change();
    });
    crate::transfers::register(id, "Wiederherstellen", title, None);
}

/// „12 Elemente (1,3 GB) werden endgültig gelöscht. …“
fn empty_text(items: u64, bytes: Option<u64>) -> String {
    let size = bytes.map(|b| format!(" ({})", glib::format_size(b))).unwrap_or_default();
    let what = if items == 1 { format!("1 Element{size} wird") } else { format!("{items} Elemente{size} werden") };
    format!("{what} endgültig gelöscht. Das lässt sich nicht rückgängig machen.")
}

/// Papierkorb leeren, immer nach Rückfrage. Die Belegung zu zählen kann dauern: kommt sie nicht gleich, steht erst nur
/// die Anzahl da und die Größe folgt.
pub fn empty_trash(ctx: &Ctx) {
    let ctx = ctx.clone();
    glib::spawn_future_local(async move {
        let info = gio::File::for_uri(dm_core::trash::ROOT)
            .query_info_future("trash::item-count", gio::FileQueryInfoFlags::NONE, glib::Priority::DEFAULT)
            .await;
        let items = u64::from(info.map(|i| i.attribute_uint32("trash::item-count")).unwrap_or(0));
        if items == 0 {
            ctx.toast("Der Papierkorb ist schon leer");
            return;
        }
        let cancel = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
        let (tx, rx) = async_channel::bounded(1);
        let c = cancel.clone();
        let _ = std::thread::Builder::new().name("papierkorb-zaehlen".into()).spawn(move || {
            let _ = tx.send_blocking(dm_core::trash::total(&c));
        });
        let early = glib::future_with_timeout(std::time::Duration::from_millis(250), rx.recv()).await.ok().and_then(Result::ok);
        let d = adw::AlertDialog::new(Some("Papierkorb leeren?"), Some(&empty_text(items, early.map(|t| t.bytes))));
        d.add_responses(&[("cancel", "Abbrechen"), ("empty", "Papierkorb leeren")]);
        d.set_response_appearance("empty", adw::ResponseAppearance::Destructive);
        d.set_default_response(Some("cancel"));
        d.set_close_response("cancel");
        test_answer(&d);
        let ctx2 = ctx.clone();
        d.connect_response(None, move |_, resp| {
            cancel.store(true, std::sync::atomic::Ordering::Relaxed);
            if resp == "empty" {
                run_empty(&ctx2);
            }
        });
        d.present(Some(&ctx.window));
        if early.is_none()
            && let Ok(t) = rx.recv().await
        {
            d.set_body(&empty_text(items, Some(t.bytes)));
        }
    });
}

fn run_empty(ctx: &Ctx) {
    let ctx = ctx.clone();
    let id = run(Job::EmptyTrash, move |r| {
        // Aus dem Papierkorb zurückholen geht für früher Gelöschtes nicht mehr
        if !r.done.is_empty() {
            for steps in [&UNDO, &REDO] {
                steps.with(|s| s.borrow_mut().retain(|s| !matches!(s.undo, Undo::Trash { .. })));
            }
            undo_changed();
        }
        let text = if r.cancelled { "Leeren abgebrochen" } else { "Papierkorb geleert" };
        let ok = r.errors.is_empty() && !r.cancelled;
        let shown = crate::transfers::finish(r.id, ok, text.into(), &r.errors);
        if !shown.card && r.errors.is_empty() {
            ctx.toast(text);
        }
        transfer_errors(&ctx, shown, "Nicht alles wurde gelöscht", &r.errors);
    });
    crate::transfers::register(id, "Leeren", "Papierkorb".into(), None);
}

// ─── Rückgängig und Wiederholen ─────────────────────────────────────────────

/// Strg+Z
pub fn undo(ctx: &Ctx, panes: Vec<Rc<Pane>>) {
    step(ctx, panes, false);
}

/// Strg+Umschalt+Z: zuletzt Zurückgenommenes noch einmal (7.3)
pub fn redo(ctx: &Ctx, panes: Vec<Rc<Pane>>) {
    step(ctx, panes, true);
}

fn step(ctx: &Ctx, panes: Vec<Rc<Pane>>, again: bool) {
    let from = if again { &REDO } else { &UNDO };
    let Some(Step { undo: u, verb, .. }) = from.with(|s| s.borrow_mut().pop()) else {
        ctx.toast(if again { "Nichts zum Wiederholen" } else { "Nichts zum Rückgängigmachen" });
        return;
    };
    undo_changed();
    let text = match &u {
        _ if again => format!("{verb} wiederholt"),
        Undo::Trash { uris, .. } if uris.len() == 1 => "Aus dem Papierkorb zurückgeholt".to_string(),
        Undo::Trash { uris, .. } => format!("{} Elemente aus dem Papierkorb zurückgeholt", uris.len()),
        Undo::Rename { .. } => "Umbenennen rückgängig gemacht".to_string(),
        Undo::RenameMany(p) => format!("Umbenennen von {} Elementen rückgängig gemacht", p.len()),
        Undo::Create { .. } => "Angelegtes in den Papierkorb verschoben".to_string(),
        Undo::Copy { .. } => "Kopien in den Papierkorb verschoben".to_string(),
        Undo::Restore { .. } => "Wiederhergestelltes liegt wieder im Papierkorb".to_string(),
        Undo::Move { .. } => "Verschobenes ist wieder am alten Ort".to_string(),
        Undo::Link { uris } if uris.len() > 1 => "Verknüpfungen entfernt".to_string(),
        Undo::Link { .. } => "Verknüpfung entfernt".to_string(),
        Undo::Relink { .. } => "Verknüpfungen neu angelegt".to_string(),
    };
    let long = matches!(u, Undo::Move { .. });
    let ctx2 = ctx.clone();
    let id = run(Job::Undo(u), move |r| {
        // Das Gegenstück kommt auf die andere Seite: Zurückgenommenes lässt sich wiederholen und umgekehrt
        if let Some(undo) = r.undo.clone() {
            let to = if again { &UNDO } else { &REDO };
            to.with(|s| s.borrow_mut().push(Step { id: r.id, undo, verb }));
            undo_changed();
        }
        let shown = crate::transfers::finish(r.id, r.errors.is_empty() && !r.cancelled, text.clone(), &r.errors);
        if r.errors.is_empty() && !r.cancelled && !shown.card {
            let toast = adw::Toast::new(&text);
            if r.undo.is_some() {
                toast.set_button_label(Some(if again { "Rückgängig" } else { "Wiederholen" }));
                toast.set_action_name(Some(if again { "win.undo" } else { "win.redo" }));
            }
            ctx2.add(toast);
        }
        let heading = if again { "Wiederholen ging nicht ganz" } else { "Rückgängig ging nicht ganz" };
        transfer_errors(&ctx2, shown, heading, &r.errors);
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
    // Zurückverschieben über Laufwerke hinweg kann dauern: dann mit Fortschritt
    if long {
        crate::transfers::register(id, if again { "Wiederholen" } else { "Rückgängig" }, "Verschieben".into(), None);
    }
}

// ─── Zwischenablage, Kopieren, Verschieben (2.2) ────────────────────────────

/// Wie Nautilus: „copy“ oder „cut“, dann je Zeile eine URI. Damit klappt Einfügen in beide Richtungen.
const GNOME_FILES: &str = "x-special/gnome-copied-files";
const URI_LIST: &str = "text/uri-list";

/// Strg+C bzw. Strg+X: Auswahl in die Zwischenablage (auch für andere Programme).
pub fn to_clipboard(ctx: &Ctx, pane: &Rc<Pane>, cut: bool) {
    let sel = pane.selected();
    if sel.is_empty() {
        return;
    }
    let uris = uris(&sel);
    let gnome = format!("{}\n{}", if cut { "cut" } else { "copy" }, uris.join("\n"));
    let list = format!("{}\r\n", uris.join("\r\n"));
    let text = sel.iter().map(|(f, _)| f.parse_name().to_string()).collect::<Vec<_>>().join("\n");
    let provider = gtk::gdk::ContentProvider::new_union(&[
        gtk::gdk::ContentProvider::for_bytes(GNOME_FILES, &glib::Bytes::from_owned(gnome.into_bytes())),
        gtk::gdk::ContentProvider::for_bytes(URI_LIST, &glib::Bytes::from_owned(list.into_bytes())),
        gtk::gdk::ContentProvider::for_bytes("text/plain;charset=utf-8", &glib::Bytes::from_owned(text.into_bytes())),
    ]);
    if ctx.window.clipboard().set_content(Some(&provider)).is_err() {
        ctx.toast("Zwischenablage nicht verfügbar");
        return;
    }
    let entries: Vec<_> = sel.iter().map(|(_, e)| e.clone()).collect();
    let verb = if cut { "zum Verschieben" } else { "zum Kopieren" };
    let toast = adw::Toast::builder().title(format!("{} {verb} gemerkt – Einfügen mit Strg+V", what(&entries))).timeout(2).build();
    ctx.add(toast.clone());
    CLIP_TOAST.with(|c| c.borrow().set(Some(&toast)));
}

/// Liegen Dateien in der Zwischenablage (von hier oder einem anderen Dateimanager)?
pub fn clipboard_has_files(clipboard: &gtk::gdk::Clipboard) -> bool {
    let f = clipboard.formats();
    f.contain_mime_type(GNOME_FILES) || f.contain_mime_type(URI_LIST) || f.contains_type(gtk::gdk::FileList::static_type())
}

/// Strg+V: aus der Zwischenablage in den Ordner des Bereichs.
pub fn paste(ctx: &Ctx, pane: &Rc<Pane>) {
    let clipboard = ctx.window.clipboard();
    let (ctx, pane) = (ctx.clone(), pane.clone());
    glib::spawn_future_local(async move {
        let Some((cut, sources)) = read_clipboard(&clipboard).await else {
            ctx.toast("In der Zwischenablage sind keine Dateien");
            return;
        };
        let dest = pane.location();
        start_transfer(&ctx, &pane, sources, &dest, cut, Vec::new());
        // Nach dem Verschieben gibt es das Ausgeschnittene am alten Ort nicht mehr (wie Nautilus)
        // (GTK meldet danach unter GNOME/Wayland mitunter „gdk_clipboard_write_async: mime_type != NULL“: die
        // Zwischenablage-Verwaltung fragt das zurückgezogene Angebot noch einmal ab; harmlos)
        if cut && clipboard.is_local() {
            let _ = clipboard.set_content(None::<&gtk::gdk::ContentProvider>);
        }
    });
}

async fn read_clipboard(clipboard: &gtk::gdk::Clipboard) -> Option<(bool, Vec<String>)> {
    let formats = clipboard.formats();
    for mime in [GNOME_FILES, URI_LIST] {
        if !formats.contain_mime_type(mime) {
            continue;
        }
        let (stream, _) = clipboard.read_future(&[mime], glib::Priority::DEFAULT).await.ok()?;
        let out = gio::MemoryOutputStream::new_resizable();
        out.splice_future(
            &stream,
            gio::OutputStreamSpliceFlags::CLOSE_SOURCE | gio::OutputStreamSpliceFlags::CLOSE_TARGET,
            glib::Priority::DEFAULT,
        )
        .await
        .ok()?;
        let text = String::from_utf8_lossy(&out.steal_as_bytes()).into_owned();
        let mut lines = text.lines().map(str::trim).filter(|l| !l.is_empty() && !l.starts_with('#'));
        let cut = if mime == GNOME_FILES {
            match lines.next() {
                Some("cut") => true,
                Some("copy") => false,
                _ => return None,
            }
        } else {
            false
        };
        let uris: Vec<String> = lines.map(str::to_string).collect();
        return (!uris.is_empty()).then_some((cut, uris));
    }
    // Andere GTK4-Programme bieten mitunter nur eine Dateiliste an
    let value = clipboard.read_value_future(gtk::gdk::FileList::static_type(), glib::Priority::DEFAULT).await.ok()?;
    let list = value.get::<gtk::gdk::FileList>().ok()?;
    let uris: Vec<String> = list.files().iter().map(|f| f.uri().to_string()).collect();
    (!uris.is_empty()).then_some((false, uris))
}

/// Ordnervergleich: jeder Eintrag an seinen Platz, in eine oder beide Richtungen. `from` ist der aktive Bereich.
pub fn copy_each(ctx: &Ctx, from: &Rc<Pane>, to: &Rc<Pane>, items: Vec<CopyItem>) {
    let (Some(first), here) = (items.first(), from.location()) else { return };
    let back = |i: &CopyItem| {
        let d = gio::File::for_uri(&i.dest);
        d.equal(&here) || d.has_prefix(&here)
    };
    let what = match items.len() {
        1 => format!("„{}“", ops_label(&first.source)),
        n => format!("{n} Elemente"),
    };
    let (target, other, arrow) = match (items.iter().any(back), items.iter().all(back)) {
        (_, true) => (from, to, "→"),
        (true, _) => (to, from, "⇄"),
        _ => (to, from, "→"),
    };
    let dest = target.location();
    let title = format!("{what} {arrow} {}", place(&dest));
    run_transfer(ctx, target, Job::CopyEach(items), (title, what), &dest, false, vec![other.clone()]);
}

/// Umschalt+F5 / Umschalt+F6: Auswahl in den anderen Bereich kopieren bzw. verschieben.
pub fn to_other(ctx: &Ctx, from: &Rc<Pane>, to: &Rc<Pane>, moving: bool) {
    let sel = pane_uris(from);
    if !sel.is_empty() {
        start_transfer(ctx, to, sel, &to.location(), moving, vec![from.clone()]);
    }
}

/// Auswahl im selben Ordner kopieren: „Bericht (2).pdf“ (7.3)
pub fn duplicate(ctx: &Ctx, pane: &Rc<Pane>) {
    let sel = pane_uris(pane);
    if !sel.is_empty() {
        start_transfer(ctx, pane, sel, &pane.location(), false, Vec::new());
    }
}

/// Verknüpfungen auf die Auswahl, im selben Ordner (7.3)
pub fn link(ctx: &Ctx, pane: &Rc<Pane>) {
    let sel = pane_uris(pane);
    if !sel.is_empty() {
        make_links(ctx, pane, sel, &pane.location(), Vec::new());
    }
}

fn make_links(ctx: &Ctx, target: &Rc<Pane>, sources: Vec<String>, dest: &gio::File, refresh: Vec<Rc<Pane>>) {
    let (ctx, pane, dest2) = (ctx.clone(), target.clone(), dest.clone());
    run(Job::Link { sources, dest: dest.uri().to_string() }, move |r| {
        let text = match r.results.as_slice() {
            [] => None,
            [one] => Some(format!("„{}“ angelegt", ops_label(one))),
            many => Some(format!("{} Verknüpfungen angelegt", many.len())),
        };
        if let Some(text) = text {
            let toast = adw::Toast::builder().title(text).button_label("Rückgängig").action_name("win.undo").build();
            ctx.add(toast);
        }
        show_errors(&ctx, "Nicht alles ließ sich verknüpfen", &r.errors);
        if !r.results.is_empty() && pane.location().equal(&dest2) {
            pane.select_names(r.results.iter().map(|u| OsString::from(ops_label(u))).collect());
        }
        pane.after_change();
        for p in &refresh {
            p.after_change();
        }
    });
}

fn pane_uris(pane: &Pane) -> Vec<String> {
    uris(&pane.selected())
}

/// Ziel für Anzeigen: „Fotos“, bei der Wurzel der ganze Pfad.
fn place(dest: &gio::File) -> String {
    dest.basename()
        .map(|b| b.to_string_lossy().into_owned())
        .filter(|b| b != "/")
        .unwrap_or_else(|| dest.parse_name().to_string())
}

fn what_uris(uris: &[String]) -> String {
    match uris {
        [one] => format!("„{}“", ops_label(one)),
        many => format!("{} Elemente", many.len()),
    }
}

fn ops_label(uri: &str) -> String {
    let f = gio::File::for_uri(uri);
    f.basename().map(|b| b.to_string_lossy().into_owned()).unwrap_or_else(|| f.parse_name().to_string())
}

/// Kopieren oder Verschieben starten; Fortschritt und Fragen in der Übertragungskarte. `target` ist der
/// Bereich, in dem das Ergebnis danach markiert wird (wenn er dann noch dort steht).
/// `refresh`: weitere Bereiche, die danach nachlesen (wenn ihr Ort nicht überwacht wird, etwa im Netz).
fn start_transfer(
    ctx: &Ctx,
    target: &Rc<Pane>,
    sources: Vec<String>,
    dest: &gio::File,
    moving: bool,
    refresh: Vec<Rc<Pane>>,
) {
    let what = what_uris(&sources);
    let title = format!("{what} → {}", place(dest));
    let job = if moving {
        Job::Move { sources, dest: dest.uri().to_string() }
    } else {
        Job::Copy { sources, dest: dest.uri().to_string() }
    };
    run_transfer(ctx, target, job, (title, what), dest, moving, refresh);
}

fn run_transfer(
    ctx: &Ctx,
    target: &Rc<Pane>,
    job: Job,
    (title, what): (String, String),
    dest: &gio::File,
    moving: bool,
    refresh: Vec<Rc<Pane>>,
) {
    let verb = if moving { "Verschieben" } else { "Kopieren" };
    let route = match &job {
        Job::Copy { sources, .. } | Job::Move { sources, .. } => route(ctx, &what, sources, dest),
        Job::CopyEach(items) => route(ctx, &what, &items.iter().map(|i| i.source.clone()).collect::<Vec<_>>(), dest),
        _ => None,
    };
    let (ctx2, pane, dest2) = (ctx.clone(), target.clone(), dest.clone());
    let id = run(job, move |r| {
        let done_verb = if moving { "verschoben" } else { "kopiert" };
        let mut text = if r.cancelled {
            format!("{verb} abgebrochen")
        } else if r.done.is_empty() && r.skipped > 0 {
            "Nichts übertragen, alles übersprungen".to_string()
        } else {
            format!("{what} {done_verb}")
        };
        if r.skipped > 0 && !r.done.is_empty() {
            text.push_str(&format!(", {} übersprungen", r.skipped));
        }
        let ok = r.errors.is_empty() && !r.cancelled;
        let shown = crate::transfers::finish(r.id, ok, text.clone(), &r.errors);
        if !shown.card && (!r.done.is_empty() || r.cancelled) {
            let toast = adw::Toast::new(&text);
            if r.undo.is_some() {
                toast.set_button_label(Some("Rückgängig"));
                toast.set_action_name(Some("win.undo"));
            }
            ctx2.add(toast);
        }
        transfer_errors(&ctx2, shown, &format!("Beim {verb} ging nicht alles"), &r.errors);
        // Eingefügtes markieren, wenn der Bereich noch dort steht
        if pane.location().equal(&dest2) {
            let names: Vec<OsString> = r
                .results
                .iter()
                .map(|u| gio::File::for_uri(u))
                .filter(|f| f.parent().is_some_and(|p| p.equal(&dest2)))
                .filter_map(|f| f.basename().map(|b| b.into_os_string()))
                .collect();
            if !names.is_empty() {
                pane.select_names(names);
            }
        }
        pane.after_change();
        for p in &refresh {
            p.after_change();
        }
    });
    crate::transfers::register(id, verb, title, route);
}

/// Ablegen (2.3): nach `dest` kopieren, verschieben oder verknüpfen; ist `dest` der Papierkorb, hineinwerfen.
/// `target` markiert danach das Abgelegte (wenn er `dest` zeigt), `panes` lesen nach.
pub fn drop_files(ctx: &Ctx, target: &Rc<Pane>, panes: Vec<Rc<Pane>>, sources: Vec<String>, dest: &gio::File, how: How) {
    if !dest.has_uri_scheme("trash") {
        match how {
            How::Link => make_links(ctx, target, sources, dest, panes),
            _ => start_transfer(ctx, target, sources, dest, how == How::Move, panes),
        }
        return;
    }
    let what = what_uris(&sources);
    let many = sources.len() > 1;
    let ctx2 = ctx.clone();
    run(Job::Trash(sources), move |r| {
        if !r.done.is_empty() {
            let verb = if many { "wurden" } else { "wurde" };
            let toast = adw::Toast::builder()
                .title(format!("{what} {verb} in den Papierkorb verschoben"))
                .button_label("Rückgängig")
                .action_name("win.undo")
                .build();
            ctx2.add(toast);
        }
        show_errors(&ctx2, "Nicht alles kam in den Papierkorb", &r.errors);
        if !r.not_trashable.is_empty() {
            ctx2.toast(&format!(
                "{} lässt sich hier nicht in den Papierkorb verschieben (Entf bzw. Umschalt+Entf im Ordner)",
                what_uris(&r.not_trashable)
            ));
        }
        for p in &panes {
            p.after_change();
        }
    });
}

// ─── Komprimieren (2.4) ──────────────────────────────────────────────────────

/// „Komprimieren …“: Name und Format abfragen, dann als Auftrag mit Fortschritt.
pub fn compress(ctx: &Ctx, pane: &Rc<Pane>) {
    use dm_core::archive::ArchiveFormat;
    let sel = pane.selected();
    if sel.is_empty() {
        return;
    }
    let dir = pane.location();
    let entries: Vec<_> = sel.iter().map(|(_, e)| e.clone()).collect();
    let base = match entries.as_slice() {
        [one] if one.is_dir() => one.display.clone(),
        [one] => ops::split_ext(&one.display).0.to_string(),
        _ => "Archiv".to_string(),
    };
    // Gibt es das Archiv schon, gleich einen freien Namen vorschlagen („Fotos (2)“)
    let ext = ArchiveFormat::ALL[(LAST_FORMAT.with(Cell::get) as usize).min(ArchiveFormat::ALL.len() - 1)].ext();
    let free = ops::unique_name(&dir, &format!("{base}{ext}"));
    let base = free.strip_suffix(ext).map(str::to_string).unwrap_or(base);
    let d = adw::AlertDialog::new(Some("Komprimieren"), Some(&format!("{} in ein Archiv packen", what(&entries))));
    let name = gtk::Entry::builder().text(base.as_str()).activates_default(true).build();
    let labels: Vec<&str> = ArchiveFormat::ALL.iter().map(|f| f.label()).collect();
    let format = gtk::DropDown::from_strings(&labels);
    format.set_selected(LAST_FORMAT.with(Cell::get));
    let hint = gtk::Label::builder().xalign(0.0).wrap(true).visible(false).build();
    hint.add_css_class("error");
    hint.add_css_class("caption");
    let fields = gtk::Box::new(gtk::Orientation::Vertical, 8);
    fields.append(&name);
    fields.append(&format);
    fields.append(&hint);
    d.set_extra_child(Some(&fields));
    d.add_response("cancel", "Abbrechen");
    d.add_response("create", "Erstellen");
    d.set_response_appearance("create", adw::ResponseAppearance::Suggested);
    d.set_default_response(Some("create"));
    d.set_close_response("cancel");

    let chosen = |format: &gtk::DropDown| ArchiveFormat::ALL[(format.selected() as usize).min(ArchiveFormat::ALL.len() - 1)];
    // Name prüfen: leer, „/“ oder vorhanden → Hinweis, „Erstellen“ aus
    let validate = {
        let (d, name, format, hint, dir) = (d.clone(), name.clone(), format.clone(), hint.clone(), dir.clone());
        move || {
            let full = format!("{}{}", name.text().trim(), chosen(&format).ext());
            let problem = match ops::check_name(name.text().trim()) {
                Err(e) => Some(e.to_string()),
                Ok(()) if dir.child(&full).query_exists(None::<&gio::Cancellable>) => {
                    Some(format!("„{full}“ gibt es hier schon."))
                }
                Ok(()) => None,
            };
            hint.set_visible(problem.is_some());
            hint.set_text(problem.as_deref().unwrap_or(""));
            d.set_response_enabled("create", problem.is_none());
        }
    };
    validate();
    let v = validate.clone();
    name.connect_changed(move |_| v());
    let v = validate.clone();
    format.connect_selected_notify(move |_| v());

    let (ctx2, pane2) = (ctx.clone(), pane.clone());
    let (name2, format2) = (name.clone(), format.clone());
    d.connect_response(None, move |_, resp| {
        if resp != "create" {
            return;
        }
        let fmt = chosen(&format2);
        LAST_FORMAT.with(|c| c.set(format2.selected()));
        let file_name = format!("{}{}", name2.text().trim(), fmt.ext());
        let dest = dir.child(&file_name);
        let sources = uris(&sel);
        let title = format!("{} → {file_name}", what_uris(&sources));
        let route = route(&ctx2, &what_uris(&sources), &sources, &dest);
        let (ctx3, pane3, dest2) = (ctx2.clone(), pane2.clone(), dest.clone());
        let job = Job::Compress { sources, dest: dest.uri().to_string(), format: fmt };
        let id = run(job, move |r| {
            let ok = r.errors.is_empty() && !r.cancelled;
            let text = if r.cancelled { "Komprimieren abgebrochen".to_string() } else { format!("„{file_name}“ erstellt") };
            let shown = crate::transfers::finish(r.id, ok, text.clone(), &r.errors);
            if !shown.card && ok {
                let toast = adw::Toast::new(&text);
                toast.set_button_label(Some("Rückgängig"));
                toast.set_action_name(Some("win.undo"));
                ctx3.add(toast);
            }
            transfer_errors(&ctx3, shown, "Komprimieren ging nicht", &r.errors);
            if ok
                && pane3.location().equal(&dir_of(&dest2))
                && let Some(b) = dest2.basename()
            {
                pane3.select_names(vec![b.into_os_string()]);
            }
            pane3.after_change();
        });
        crate::transfers::register(id, "Komprimieren", title, route);
    });
    test_answer(&d);
    d.present(Some(&ctx.window));
    // Namen ganz markieren, damit man gleich überschreiben kann
    name.grab_focus();
    name.select_region(0, -1);
}

// ─── Entpacken ──────────────────────────────────────────────────────────────

/// Sind alles Archive (und überhaupt etwas markiert)?
pub fn all_archives(sel: &[(gio::File, dm_core::Entry)]) -> bool {
    !sel.is_empty() && sel.iter().all(|(_, e)| !e.is_dir() && dm_core::unpack::is_archive(&e.content_type))
}

/// „Hier entpacken“
pub fn extract(ctx: &Ctx, pane: &Rc<Pane>) {
    let sel = pane.selected();
    if all_archives(&sel) {
        start_extract(ctx, pane, uris(&sel), pane.location(), None);
    }
}

/// „Entpacken nach …“: erst den Ordner wählen.
pub fn extract_to(ctx: &Ctx, pane: &Rc<Pane>) {
    let sel = pane.selected();
    if !all_archives(&sel) {
        return;
    }
    let (ctx2, pane2) = (ctx.clone(), pane.clone());
    let go = move |dest: gio::File| start_extract(&ctx2, &pane2, uris(&sel), dest, None);
    if let Some(dir) = test_env("DM_ENTPACKEN_NACH") {
        return go(gio::File::for_path(dir));
    }
    let o = crate::folderpick::Options { title: "Entpacken nach".into(), accept: "Entpacken".into(), write: true };
    // Archiv im Netz oder in „Zuletzt verwendet“: beim persönlichen Ordner anfangen
    let start = Some(pane.location()).filter(|f| f.is_native()).unwrap_or_else(|| gio::File::for_path(glib::home_dir()));
    crate::folderpick::show(&ctx.window, o, &start, go);
}

fn start_extract(ctx: &Ctx, pane: &Rc<Pane>, archives: Vec<String>, dest: gio::File, password: Option<String>) {
    let place = dest.basename().map(|b| b.to_string_lossy().into_owned()).unwrap_or_default();
    let title = format!("{} → {place}", what_uris(&archives));
    let route = route(ctx, &what_uris(&archives), &archives, &dest);
    let tried = password.is_some();
    let (ctx2, pane2) = (ctx.clone(), pane.clone());
    let job = Job::Extract { archives, dest: dest.uri().to_string(), password };
    let id = run(job, move |r| {
        let ok = r.errors.is_empty() && r.locked.is_empty() && !r.cancelled;
        let text = match (&r.done[..], r.cancelled) {
            (_, true) => "Entpacken abgebrochen".to_string(),
            ([], _) if !r.locked.is_empty() => format!("{} braucht ein Kennwort", what_uris(&r.locked)),
            ([], _) => "Nichts entpackt".to_string(),
            (done, _) if pane2.location().equal(&dest) => format!("{} entpackt", what_uris(done)),
            (done, _) => format!("{} nach „{place}“ entpackt", what_uris(done)),
        };
        let shown = crate::transfers::finish(r.id, ok, text.clone(), &r.errors);
        if !shown.card && !r.done.is_empty() {
            let toast = adw::Toast::new(&text);
            if r.undo.is_some() {
                toast.set_button_label(Some("Rückgängig"));
                toast.set_action_name(Some("win.undo"));
            }
            ctx2.add(toast);
        }
        transfer_errors(&ctx2, shown, "Nicht alles wurde entpackt", &r.errors);
        if !r.results.is_empty() && pane2.location().equal(&dest) {
            let names = r.results.iter().filter_map(|u| gio::File::for_uri(u).basename());
            pane2.select_names(names.map(|b| b.into_os_string()).collect());
        }
        pane2.after_change();
        if !r.locked.is_empty() && !r.cancelled {
            ask_password(&ctx2, &pane2, r.locked, dest, tried);
        }
    });
    crate::transfers::register(id, "Entpacken", title, route);
}

/// Kennwort abfragen und die verschlüsselten Archive noch einmal versuchen. Es wird nirgends gespeichert.
fn ask_password(ctx: &Ctx, pane: &Rc<Pane>, locked: Vec<String>, dest: gio::File, wrong: bool) {
    let body = match locked.as_slice() {
        [one] => format!("„{}“ ist verschlüsselt.", ops_label(one)),
        many => format!("{} Archive sind verschlüsselt. Das Kennwort wird bei allen versucht.", many.len()),
    };
    let d = adw::AlertDialog::new(Some("Kennwort zum Entpacken"), Some(&body));
    let entry = gtk::PasswordEntry::builder().show_peek_icon(true).activates_default(true).build();
    entry.update_property(&[gtk::accessible::Property::Label("Kennwort")]);
    let hint = gtk::Label::builder().label("Das Kennwort passt nicht.").xalign(0.0).visible(wrong).build();
    hint.add_css_class("error");
    hint.add_css_class("caption");
    let fields = gtk::Box::new(gtk::Orientation::Vertical, 8);
    fields.append(&entry);
    fields.append(&hint);
    d.set_extra_child(Some(&fields));
    d.add_response("cancel", "Abbrechen");
    d.add_response("extract", "Entpacken");
    d.set_response_appearance("extract", adw::ResponseAppearance::Suggested);
    d.set_default_response(Some("extract"));
    d.set_close_response("cancel");
    d.set_response_enabled("extract", false);
    let (d2, hint2) = (d.clone(), hint.clone());
    entry.connect_changed(move |e| {
        hint2.set_visible(false);
        d2.set_response_enabled("extract", !e.text().is_empty());
    });
    let (ctx2, pane2, entry2) = (ctx.clone(), pane.clone(), entry.clone());
    d.connect_response(None, move |_, resp| {
        if resp == "extract" {
            let password = Some(entry2.text().to_string());
            start_extract(&ctx2, &pane2, locked.clone(), dest.clone(), password);
        }
    });
    d.present(Some(&ctx.window));
    entry.grab_focus();
    // Nur im Prüfmodus: `DM_KENNWORT`, nur beim ersten Mal
    if let Some(p) = test_env("DM_KENNWORT").filter(|_| !wrong) {
        entry.set_text(&p);
        test_answer(&d);
    }
}

fn dir_of(f: &gio::File) -> gio::File {
    f.parent().unwrap_or_else(|| f.clone())
}

/// Nur im Prüfmodus (`DM_SCHNAPPSCHUSS`): Eingaben, die sonst Tastatur oder Maus bräuchten.
pub fn test_env(name: &str) -> Option<String> {
    std::env::var_os("DM_SCHNAPPSCHUSS")?;
    std::env::var(name).ok()
}

/// `DM_ANTWORT=delete` beantwortet die nächste Rückfrage.
pub(crate) fn test_answer(d: &adw::AlertDialog) {
    if let Some(answer) = test_env("DM_ANTWORT") {
        let d = d.clone();
        glib::timeout_add_local_once(std::time::Duration::from_millis(400), move || {
            d.emit_by_name::<()>("response", &[&answer]);
            d.close();
        });
    }
}

// ─── Anlegen und Umbenennen ─────────────────────────────────────────────────

/// Vorlagen neu lesen (im Hintergrund; der Ordner kann groß sein oder im Netz liegen).
pub async fn load_templates() -> Vec<Template> {
    let found = gio::spawn_blocking(|| dm_core::templates::dir().map(|d| dm_core::templates::list(&d)).unwrap_or_default());
    let found = found.await.unwrap_or_default();
    TEMPLATES.with(|t| t.borrow_mut().clone_from(&found));
    found
}

/// Vorlagen, wie zuletzt gelesen
pub fn templates() -> Vec<Template> {
    TEMPLATES.with(|t| t.borrow().clone())
}

/// Was „Neu“ anlegt
#[derive(Clone)]
pub enum New {
    Folder,
    File,
    /// aus der Vorlage (7.3)
    Template(std::path::PathBuf),
}

/// Neuer Ordner (Strg+Umschalt+N), leere Datei oder Datei aus einer Vorlage: Name abfragen, anlegen, markieren.
pub fn create(ctx: &Ctx, pane: &Rc<Pane>, anchor: &gtk::Widget, new: New) {
    let folder = matches!(new, New::Folder);
    let (title, wanted) = match &new {
        New::Folder => ("Neuer Ordner".to_string(), "Neuer Ordner".to_string()),
        New::File => ("Neue leere Datei".to_string(), "Neue Datei.txt".to_string()),
        New::Template(p) => {
            let name = p.file_name().unwrap_or_default().to_string_lossy().into_owned();
            (format!("Neu aus „{name}“"), name)
        }
    };
    let p = pane.clone();
    let initial = ops::unique_with(&wanted, |n| p.has_name(n));
    let (ctx2, pane2) = (ctx.clone(), pane.clone());
    let p = pane.clone();
    name_popover(
        anchor,
        &title,
        &initial,
        !folder,
        "Anlegen",
        move |name| p.has_name(name).then(|| format!("„{name}“ gibt es hier schon.")),
        move |name| {
            let parent = pane2.location().uri().to_string();
            let job = match &new {
                New::Folder => Job::CreateFolder { parent, name: name.clone() },
                New::File => Job::CreateFile { parent, name: name.clone() },
                New::Template(p) => {
                    Job::FromTemplate { template: gio::File::for_path(p).uri().to_string(), parent, name: name.clone() }
                }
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
            crate::renamemany::dialog(ctx, pane);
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
pub(crate) fn name_popover(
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
    let refocus = Rc::new(crate::contextmenu::keep_focus(anchor));
    pop.connect_closed(move |p| {
        // Erst nach dem Schließen lösen, sonst flackert es
        let (p, refocus) = (p.clone(), refocus.clone());
        glib::idle_add_local_once(move || {
            p.unparent();
            refocus();
        });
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
