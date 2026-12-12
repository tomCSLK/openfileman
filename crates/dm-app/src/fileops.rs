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
use dm_core::ops::{self, Job, JobId, Queue, Report, Undo, Update};
use gtk::{gio, glib};

use crate::pane::Pane;

/// Was nach einem Auftrag passieren soll
type Done = Box<dyn FnOnce(Report)>;

thread_local! {
    static QUEUE: OnceCell<Queue> = const { OnceCell::new() };
    static WAITING: RefCell<HashMap<JobId, Done>> = RefCell::new(HashMap::new());
    static UNDO: RefCell<Vec<(JobId, Undo)>> = const { RefCell::new(Vec::new()) };
    static UNDO_LISTENERS: RefCell<Vec<Box<dyn Fn()>>> = RefCell::new(Vec::new());
    /// „… zum Kopieren gemerkt“: weicht dem nächsten Hinweis, statt ihn aufzuhalten
    static CLIP_TOAST: RefCell<glib::WeakRef<adw::Toast>> = RefCell::new(glib::WeakRef::new());
    /// Zuletzt gewähltes Archivformat (für diese Sitzung)
    static LAST_FORMAT: Cell<u32> = const { Cell::new(0) };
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
        self.toasts.add_toast(toast);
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
    let remember = !matches!(job, Job::Undo(_));
    with_queue(|q| {
        let id = q.push(job);
        WAITING.with(|w| {
            w.borrow_mut().insert(
                id,
                Box::new(move |report: Report| {
                    if remember && let Some(u) = report.undo.clone() {
                        UNDO.with(|s| s.borrow_mut().push((report.id, u)));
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
        }
    });
    d.present(Some(window));
}

/// Auftrag, dessen Rückgängig als nächstes dran wäre (für den Knopf in der Übertragungskarte).
pub fn undo_top() -> Option<JobId> {
    UNDO.with(|s| s.borrow().last().map(|(id, _)| *id))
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

pub(crate) fn show_errors(ctx: &Ctx, heading: &str, errors: &[String]) {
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
    let Some((_, u)) = UNDO.with(|s| s.borrow_mut().pop()) else {
        ctx.toast("Nichts zum Rückgängigmachen");
        return;
    };
    undo_changed();
    let text = match &u {
        Undo::Trash { uris, .. } if uris.len() == 1 => "Aus dem Papierkorb zurückgeholt".to_string(),
        Undo::Trash { uris, .. } => format!("{} Elemente aus dem Papierkorb zurückgeholt", uris.len()),
        Undo::Rename { .. } => "Umbenennen rückgängig gemacht".to_string(),
        Undo::RenameMany(p) => format!("Umbenennen von {} Elementen rückgängig gemacht", p.len()),
        Undo::Create { .. } => "Angelegtes in den Papierkorb verschoben".to_string(),
        Undo::Copy { .. } => "Kopien in den Papierkorb verschoben".to_string(),
        Undo::Move { .. } => "Verschobenes ist wieder am alten Ort".to_string(),
    };
    let long = matches!(u, Undo::Move { .. });
    let ctx2 = ctx.clone();
    let id = run(Job::Undo(u), move |r| {
        let shown = crate::transfers::finish(r.id, r.errors.is_empty(), text.clone());
        if r.errors.is_empty() && !shown {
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
    // Zurückverschieben über Laufwerke hinweg kann dauern: dann mit Fortschritt
    if long {
        crate::transfers::register(id, "Rückgängig", "Verschieben".into());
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

/// Umschalt+F5 / Umschalt+F6: Auswahl in den anderen Bereich kopieren bzw. verschieben.
/// Ordnervergleich (2.6): diese Namen aus `from` in den Ordner von `to` kopieren.
pub fn copy_names(ctx: &Ctx, from: &Rc<Pane>, to: &Rc<Pane>, names: &[OsString]) {
    let dir = from.location();
    let sources: Vec<String> = names.iter().map(|n| dir.child(n).uri().to_string()).collect();
    if !sources.is_empty() {
        start_transfer(ctx, to, sources, &to.location(), false, vec![from.clone()]);
    }
}

pub fn to_other(ctx: &Ctx, from: &Rc<Pane>, to: &Rc<Pane>, moving: bool) {
    let sel = pane_uris(from);
    if !sel.is_empty() {
        start_transfer(ctx, to, sel, &to.location(), moving, vec![from.clone()]);
    }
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
    let verb = if moving { "Verschieben" } else { "Kopieren" };
    let title = format!("{} → {}", what_uris(&sources), place(dest));
    let what = what_uris(&sources);
    let job = if moving {
        Job::Move { sources, dest: dest.uri().to_string() }
    } else {
        Job::Copy { sources, dest: dest.uri().to_string() }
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
        let shown = crate::transfers::finish(r.id, ok, text.clone());
        if !shown && (!r.done.is_empty() || r.cancelled) {
            let toast = adw::Toast::new(&text);
            if r.undo.is_some() {
                toast.set_button_label(Some("Rückgängig"));
                toast.set_action_name(Some("win.undo"));
            }
            ctx2.add(toast);
        }
        show_errors(&ctx2, &format!("Beim {verb} ging nicht alles"), &r.errors);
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
    crate::transfers::register(id, verb, title);
}

/// Ablegen (2.3): nach `dest` kopieren oder verschieben; ist `dest` der Papierkorb, hineinwerfen.
/// `target` markiert danach das Abgelegte (wenn er `dest` zeigt), `panes` lesen nach.
pub fn drop_files(ctx: &Ctx, target: &Rc<Pane>, panes: Vec<Rc<Pane>>, sources: Vec<String>, dest: &gio::File, moving: bool) {
    if !dest.has_uri_scheme("trash") {
        start_transfer(ctx, target, sources, dest, moving, panes);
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
        let (ctx3, pane3, dest2) = (ctx2.clone(), pane2.clone(), dest.clone());
        let job = Job::Compress { sources, dest: dest.uri().to_string(), format: fmt };
        let id = run(job, move |r| {
            let ok = r.errors.is_empty() && !r.cancelled;
            let text = if r.cancelled { "Komprimieren abgebrochen".to_string() } else { format!("„{file_name}“ erstellt") };
            let shown = crate::transfers::finish(r.id, ok, text.clone());
            if !shown && ok {
                let toast = adw::Toast::new(&text);
                toast.set_button_label(Some("Rückgängig"));
                toast.set_action_name(Some("win.undo"));
                ctx3.add(toast);
            }
            show_errors(&ctx3, "Komprimieren ging nicht", &r.errors);
            if ok
                && pane3.location().equal(&dir_of(&dest2))
                && let Some(b) = dest2.basename()
            {
                pane3.select_names(vec![b.into_os_string()]);
            }
            pane3.after_change();
        });
        crate::transfers::register(id, "Komprimieren", title);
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
    let d = gtk::FileDialog::builder()
        .title("Entpacken nach")
        .accept_label("Entpacken")
        .initial_folder(&pane.location())
        .modal(true)
        .build();
    d.select_folder(Some(&ctx.window), None::<&gio::Cancellable>, move |r| {
        // Fehler heißt hier: abgebrochen
        if let Ok(dest) = r {
            go(dest);
        }
    });
}

fn start_extract(ctx: &Ctx, pane: &Rc<Pane>, archives: Vec<String>, dest: gio::File, password: Option<String>) {
    let place = dest.basename().map(|b| b.to_string_lossy().into_owned()).unwrap_or_default();
    let title = format!("{} → {place}", what_uris(&archives));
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
        let shown = crate::transfers::finish(r.id, ok, text.clone());
        if !shown && !r.done.is_empty() {
            let toast = adw::Toast::new(&text);
            if r.undo.is_some() {
                toast.set_button_label(Some("Rückgängig"));
                toast.set_action_name(Some("win.undo"));
            }
            ctx2.add(toast);
        }
        show_errors(&ctx2, "Nicht alles wurde entpackt", &r.errors);
        if !r.results.is_empty() && pane2.location().equal(&dest) {
            let names = r.results.iter().filter_map(|u| gio::File::for_uri(u).basename());
            pane2.select_names(names.map(|b| b.into_os_string()).collect());
        }
        pane2.after_change();
        if !r.locked.is_empty() && !r.cancelled {
            ask_password(&ctx2, &pane2, r.locked, dest, tried);
        }
    });
    crate::transfers::register(id, "Entpacken", title);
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
