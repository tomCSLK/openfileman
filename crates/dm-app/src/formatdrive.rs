//! Wechseldatenträger formatieren (7.7c): Dialog, Rückfrage und Ablauf. Was geht, entscheidet `dm_core::disks`,
//! mit UDisks2 spricht `drives.rs`.
//!
//! Ablauf: ansehen, Dateisystem und Bezeichnung wählen, deutlich nachfragen, aushängen, formatieren, einhängen.
//! Vor dem Aushängen und unmittelbar vor dem Formatieren wird geprüft, ob noch derselbe Datenträger steckt.

use std::cell::RefCell;
use std::path::PathBuf;
use std::rc::Rc;
use std::time::Duration;

use adw::prelude::*;
use dm_core::disks::{self, Plan};
use dm_core::label;
use dm_i18n::tr;
use gtk::{gio, glib};

use crate::drives;
use crate::renamemany::boxed;
use crate::sidebar::{AsideFn, BackFn};

thread_local! {
    /// Datenträger, die gerade formatiert werden (Objekte bei UDisks2)
    static RUNNING: RefCell<Vec<String>> = const { RefCell::new(Vec::new()) };
}

/// Wird gerade etwas formatiert?
pub fn running() -> bool {
    RUNNING.with(|r| !r.borrow().is_empty())
}

/// Merkt einen Datenträger als „in Arbeit“, solange es lebt.
struct Running(String);

impl Running {
    fn new(disk: &str) -> Self {
        RUNNING.with(|r| r.borrow_mut().push(disk.to_string()));
        Self(disk.to_string())
    }

    fn is(disk: &str) -> bool {
        RUNNING.with(|r| r.borrow().iter().any(|d| d == disk))
    }
}

impl Drop for Running {
    fn drop(&mut self) {
        RUNNING.with(|r| r.borrow_mut().retain(|d| *d != self.0));
    }
}

/// Woher der Dialog kommt: Fenster, Hinweise und Wegschicken der Bereiche, die das Laufwerk zeigen.
#[derive(Clone)]
pub struct Host {
    pub root: gtk::Widget,
    pub notify: Rc<dyn Fn(&str)>,
    pub aside: Option<AsideFn>,
}

/// Was gewählt wurde.
#[derive(Clone)]
struct Choice {
    whole: bool,
    fs: String,
    label: String,
}

/// Laufwerk zu einem Gerät wie `/dev/sdb1` ansehen und den Dialog öffnen.
pub fn open(host: Host, device: String) {
    glib::spawn_future_local(async move {
        let plan = match drives::plan(&device).await {
            Ok(p) => p,
            Err(e) => return (host.notify)(&tr!("format-not-here", error = e)),
        };
        if Running::is(&plan.disk.path) {
            return (host.notify)(&tr!("format-already"));
        }
        let mut missing = Vec::new();
        for fs in disks::systems(plan.disk.size) {
            if !drives::can_format(fs).await {
                missing.push(fs);
            }
        }
        let used = used(&plan).await;
        // Ab jetzt zählt das Gerät, das formatiert wird: ein entsperrter Inhalt verschwindet beim Sperren
        let device = plan.target(false).device.clone();
        dialog(host, device, plan, missing, used);
    });
}

/// Belegter Platz, soweit das Laufwerk eingehängt ist.
async fn used(plan: &Plan) -> Option<u64> {
    let mount = plan.touched(false).iter().find_map(|b| b.mounts.first().cloned())?;
    let info = gio::File::for_path(mount).query_filesystem_info_future("filesystem::used", glib::Priority::DEFAULT).await.ok()?;
    Some(info.attribute_uint64("filesystem::used")).filter(|u| *u > 0)
}

/// Dateisystem in der Auswahl. Unter 512 MB wird aus FAT kein FAT32.
fn system_name(fs: &str, size: u64) -> String {
    if fs == "vfat" && size >= 512 << 20 { "FAT32".into() } else { label::fs_name(fs) }
}

fn about(fs: &str) -> String {
    match fs {
        "vfat" => tr!("format-about-vfat"),
        "exfat" => tr!("format-about-exfat"),
        "ntfs" => tr!("format-about-ntfs"),
        _ => tr!("format-about-ext4"),
    }
}

fn size_text(size: u64) -> String {
    glib::format_size(size).to_string()
}

/// Bezeichnung des Laufwerks; bei einem entsperrten verschlüsselten die seines Inhalts.
fn label_of(plan: &Plan, whole: bool) -> String {
    let target = plan.target(whole);
    let inner = plan.inner.iter().find(|i| i.backing.as_deref() == Some(&target.path));
    if target.label.is_empty() { inner.map(|i| i.label.clone()).unwrap_or_default() } else { target.label.clone() }
}

/// Wie das Laufwerk in Fragen heißt: Bezeichnung, sonst Hersteller und Modell, sonst Gerät.
fn name_of(plan: &Plan, whole: bool) -> String {
    let drive = plan.drive.as_ref().map(|d| d.name.clone()).filter(|n| !n.is_empty());
    let target = plan.target(whole);
    let own = Some(label_of(plan, whole)).filter(|l| !l.is_empty());
    let whole = target.path == plan.disk.path;
    (if whole { drive.or(own) } else { own.or(drive) }).unwrap_or_else(|| target.device.clone())
}

fn dialog(host: Host, device: String, plan: Plan, missing: Vec<&'static str>, used: Option<u64>) {
    let root = host.root.clone();
    let d = adw::Dialog::builder().title(tr!("format-title")).content_width(crate::access::scaled(480)).build();
    let cancel = gtk::Button::with_label(&tr!("action-cancel"));
    let go = gtk::Button::with_label(&tr!("action-format-more"));
    go.add_css_class("suggested-action");
    let header = adw::HeaderBar::builder().show_start_title_buttons(false).show_end_title_buttons(false).build();
    header.pack_start(&cancel);
    header.pack_end(&go);

    // Um welches Laufwerk geht es?
    let only_whole = plan.part.is_none();
    let about_drive = {
        let (plan, used) = (plan.clone(), used);
        move |whole: bool| {
            let t = plan.target(whole);
            let label = label_of(&plan, whole);
            let mut s = if label.is_empty() || (whole && !only_whole) {
                tr!("format-size", size = size_text(t.size))
            } else {
                tr!("format-size-label", size = size_text(t.size), label = label)
            };
            if let Some(used) = used.filter(|_| !whole || only_whole) {
                s = format!("{s} · {}", tr!("format-used", used = size_text(used)));
            }
            s
        }
    };
    let title = plan.drive.as_ref().map(|d| d.name.clone()).filter(|n| !n.is_empty()).unwrap_or_else(|| tr!("format-drive"));
    let what = adw::ActionRow::builder().title(glib::markup_escape_text(&title)).build();
    what.add_prefix(&crate::icons::widget(crate::icons::draw::DISK, 24, 1.6));
    let whole = adw::SwitchRow::builder()
        .title(tr!("format-whole"))
        .subtitle(tr!("format-whole-sub", size = size_text(plan.disk.size)))
        .visible(plan.whole && !only_whole)
        .build();
    let systems = disks::systems(plan.disk.size);
    let names: Vec<String> = systems.iter().map(|s| system_name(s, plan.disk.size)).collect();
    let list = gtk::StringList::new(&names.iter().map(String::as_str).collect::<Vec<_>>());
    let system = adw::ComboRow::builder().title(tr!("format-system-kind")).model(&list).build();
    crate::access::combo_arrow(&system);
    let wanted = disks::preselect(&plan.target(false).fs, plan.disk.size);
    let start = if missing.contains(&wanted) { systems.iter().position(|s| !missing.contains(s)) } else { None };
    let start = start.or_else(|| systems.iter().position(|s| *s == wanted)).unwrap_or(0);
    system.set_selected(start as u32);
    let name = adw::EntryRow::builder().title(tr!("format-label")).text(label_of(&plan, false)).build();
    let hint = gtk::Label::builder().xalign(0.0).wrap(true).selectable(true).can_focus(false).build();
    hint.add_css_class("caption");

    let note = gtk::Label::builder().label(tr!("format-note")).xalign(0.0).wrap(true).build();
    note.add_css_class("dim-label");
    note.add_css_class("caption");

    let form = gtk::Box::new(gtk::Orientation::Vertical, 18);
    form.append(&boxed(&[what.upcast_ref(), whole.upcast_ref()]));
    let fields = gtk::Box::new(gtk::Orientation::Vertical, 8);
    fields.append(&boxed(&[system.upcast_ref(), name.upcast_ref()]));
    fields.append(&hint);
    form.append(&fields);
    form.append(&note);
    for set in [gtk::Widget::set_margin_top, gtk::Widget::set_margin_bottom, gtk::Widget::set_margin_start, gtk::Widget::set_margin_end] {
        set(form.upcast_ref(), 18);
    }
    let page = gtk::ScrolledWindow::builder().hscrollbar_policy(gtk::PolicyType::Never).propagate_natural_height(true).child(&form).build();

    // Zweite Seite, solange formatiert wird
    let spinner = gtk::Spinner::builder().width_request(32).height_request(32).halign(gtk::Align::Center).build();
    let busy_title = gtk::Label::builder().wrap(true).justify(gtk::Justification::Center).build();
    busy_title.add_css_class("title-4");
    let busy_note = gtk::Label::builder().label(tr!("format-running-sub")).wrap(true).justify(gtk::Justification::Center).build();
    let hide = gtk::Button::builder().label(tr!("progress-hide")).halign(gtk::Align::Center).build();
    hide.add_css_class("pill");
    let busy = gtk::Box::builder().orientation(gtk::Orientation::Vertical).spacing(14).valign(gtk::Align::Center).build();
    for (w, side) in [(spinner.upcast_ref::<gtk::Widget>(), 0), (busy_title.upcast_ref(), 24), (busy_note.upcast_ref(), 24), (hide.upcast_ref(), 0)] {
        w.set_margin_start(side);
        w.set_margin_end(side);
        busy.append(w);
    }
    let stack = gtk::Stack::new();
    stack.add_named(&page, Some("form"));
    stack.add_named(&busy, Some("busy"));

    let view = adw::ToolbarView::new();
    view.add_top_bar(&header);
    view.set_content(Some(&stack));
    d.set_child(Some(&view));

    // Auswahl lesen; `None`, solange etwas nicht stimmt
    let read = {
        let (whole, system, name, missing, systems) = (whole.clone(), system.clone(), name.clone(), missing.clone(), systems.clone());
        move || -> Option<Choice> {
            let fs = *systems.get(system.selected() as usize)?;
            let label = label::check(fs, &name.text()).ok()?;
            (!missing.contains(&fs)).then(|| Choice { whole: only_whole || whole.is_active(), fs: fs.to_string(), label })
        }
    };
    let refresh = {
        let (go, system, name, hint, what, whole, read) =
            (go.clone(), system.clone(), name.clone(), hint.clone(), what.clone(), whole.clone(), read.clone());
        move || {
            let Some(&fs) = systems.get(system.selected() as usize) else { return };
            system.set_subtitle(&about(fs));
            what.set_subtitle(&glib::markup_escape_text(&about_drive(only_whole || whole.is_active())));
            let (text, wrong) = if missing.contains(&fs) {
                (tr!("format-package", fs = label::fs_name(fs), package = disks::package(fs)), true)
            } else {
                match label::check(fs, &name.text()) {
                    Ok(_) => (label::hint(fs), false),
                    Err(e) => (e, true),
                }
            };
            hint.set_text(&text);
            if wrong { hint.add_css_class("error") } else { hint.remove_css_class("error") }
            go.set_sensitive(read().is_some());
        }
    };
    refresh();
    let r = refresh.clone();
    system.connect_selected_notify(move |_| r());
    let r = refresh.clone();
    whole.connect_active_notify(move |_| r());
    name.connect_changed(move |_| refresh());

    let dw = d.downgrade();
    let close = move |_: &gtk::Button| {
        if let Some(d) = dw.upgrade() {
            d.close();
        }
    };
    cancel.connect_clicked(close.clone());
    hide.connect_clicked(close);

    // Nachfragen, dann läuft es
    let ask = {
        let (dw, plan) = (d.downgrade(), plan);
        move || {
            let (Some(d), Some(choice)) = (dw.upgrade(), read()) else { return };
            let start = {
                let (dw, host, device, plan, choice) = (d.downgrade(), host.clone(), device.clone(), plan.clone(), choice.clone());
                let (stack, spinner, busy_title, header, hide) = (stack.clone(), spinner.clone(), busy_title.clone(), header.clone(), hide.clone());
                move || {
                    let name = name_of(&plan, choice.whole);
                    let text = tr!("format-running", name = name);
                    busy_title.set_text(&text);
                    header.set_visible(false);
                    stack.set_visible_child_name("busy");
                    spinner.start();
                    hide.grab_focus();
                    crate::access::say(&stack, &text);
                    let (dw, host, device, plan, choice) = (dw.clone(), host.clone(), device.clone(), plan.clone(), choice.clone());
                    glib::spawn_future_local(async move {
                        let r = run(&host, &device, &plan, &choice).await;
                        if let Some(d) = dw.upgrade() {
                            d.close();
                        }
                        match r {
                            Ok(done) => (host.notify)(&done),
                            Err(e) if e.is_empty() => {}
                            Err(e) => {
                                let d = adw::AlertDialog::new(Some(&tr!("format-failed")), Some(&e));
                                d.add_response("close", &tr!("action-dismiss"));
                                d.present(Some(&host.root));
                            }
                        }
                    });
                }
            };
            confirm(&d, &plan, &choice, used, start);
        }
    };
    let ask = Rc::new(ask);
    let a = ask.clone();
    go.connect_clicked(move |_| a());
    name.connect_entry_activated(move |_| ask());

    d.present(Some(&root));
    system.grab_focus();
    test_fill(&whole, &system, &name, &go);
}

/// Letzte Frage vor dem Löschen: nennt Laufwerk, Größe und was verloren geht. Vorbelegt ist „Abbrechen“.
fn confirm(over: &adw::Dialog, plan: &Plan, choice: &Choice, used: Option<u64>, start: impl Fn() + 'static) {
    let target = plan.target(choice.whole);
    let mut body = Vec::new();
    let name = name_of(plan, choice.whole);
    if let Some(d) = plan.drive.as_ref().filter(|d| !d.name.is_empty() && d.name != name) {
        body.push(tr!("format-ask-drive", name = d.name.as_str(), size = size_text(target.size)));
    } else {
        body.push(size_text(target.size));
    }
    let whole = target.path == plan.disk.path;
    let parts = plan.lost_parts();
    if whole && parts.len() > 1 {
        let list: Vec<String> = parts
            .iter()
            .map(|p| match p.label.as_str() {
                "" => tr!("format-part-unnamed", size = size_text(p.size)),
                l => tr!("format-part", label = l, size = size_text(p.size)),
            })
            .collect();
        body.push(tr!("format-ask-parts", parts = list.join(", ")));
    }
    body.push(match used.filter(|_| !whole || parts.len() < 2) {
        Some(used) => tr!("format-ask-body-used", used = size_text(used)),
        None => tr!("format-ask-body"),
    });
    let d = adw::AlertDialog::new(Some(&tr!("format-ask", name = name)), Some(&body.join("\n\n")));
    d.add_responses(&[("cancel", &tr!("action-cancel")), ("format", &tr!("format-go"))]);
    d.set_response_appearance("format", adw::ResponseAppearance::Destructive);
    d.set_default_response(Some("cancel"));
    d.set_close_response("cancel");
    d.connect_response(None, move |_, r| {
        if r == "format" {
            start();
        }
    });
    d.present(Some(over));
    crate::fileops::test_answer(&d);
}

/// Steckt noch das Laufwerk, das im Dialog stand?
async fn check(device: &str, plan: &Plan) -> Result<Plan, String> {
    match drives::plan(device).await {
        Ok(now) if now.same(plan) => Ok(now),
        _ => Err(tr!("format-changed")),
    }
}

/// Ausgehängtes zurückholen, wenn doch nichts formatiert wurde.
async fn bring_back(away: Vec<(String, BackFn)>) {
    for (path, back) in away {
        if let Ok(root) = drives::mount(&path).await {
            back(&root, true);
        }
    }
}

/// Aushängen, formatieren, einhängen. Liefert den Hinweis für danach; ein leerer Fehler heißt, dass beim Aushängen
/// abgebrochen wurde.
async fn run(host: &Host, device: &str, plan: &Plan, choice: &Choice) -> Result<String, String> {
    if Running::is(&plan.disk.path) {
        return Err(tr!("format-already"));
    }
    let _running = Running::new(&plan.disk.path);
    let now = check(device, plan).await?;
    let mut away: Vec<(String, BackFn)> = Vec::new();
    if let Err(e) = unmount(host, &now, choice.whole, &mut away).await {
        bring_back(away).await;
        return Err(if e.is_empty() { e } else { format!("{e}\n\n{}", tr!("format-failed-kept")) });
    }
    // Was jetzt noch eingehängt oder entsperrt ist, steht nicht in der Seitenleiste
    let ready = async {
        let now = check(device, plan).await?;
        drives::release(&now, choice.whole).await.map_err(|e| format!("{}\n\n{}", tr!("format-reason", error = e), tr!("format-failed-kept")))?;
        check(device, plan).await
    };
    let now = match ready.await {
        Ok(now) => now,
        Err(e) => {
            bring_back(away).await;
            return Err(e);
        }
    };
    match drives::format(&now, choice.whole, &choice.fs, &choice.label).await {
        Ok(path) => {
            let done = match choice.label.as_str() {
                "" => tr!("format-done-unnamed"),
                l => tr!("format-done", name = l),
            };
            match drives::mount(&path).await {
                Ok(root) => {
                    for (_, back) in away {
                        back(&root, false);
                    }
                    Ok(done)
                }
                Err(e) => Ok(tr!("format-done-not-mounted", done = done, error = e)),
            }
        }
        Err(e) => {
            let kept = check(device, plan).await.is_ok();
            if kept {
                bring_back(away).await;
            }
            let after = if kept { tr!("format-failed-kept") } else { tr!("format-failed-lost") };
            Err(format!("{}\n\n{after}", tr!("format-reason", error = e)))
        }
    }
}

/// Alles aushängen, was in der Seitenleiste steht. Bereiche, die dort sind, gehen in den persönlichen Ordner.
async fn unmount(host: &Host, plan: &Plan, whole: bool, away: &mut Vec<(String, BackFn)>) -> Result<(), String> {
    let mounted: Vec<(String, PathBuf)> =
        plan.touched(whole).iter().filter_map(|b| Some((b.path.clone(), b.mounts.first()?.clone()))).collect();
    for (path, root) in mounted {
        let root = gio::File::for_path(root);
        let Some(m) = gio::VolumeMonitor::get().mounts().into_iter().find(|m| m.root().equal(&root)) else { continue };
        let back = host.aside.as_ref().map(|f| f(&root));
        // kurz warten, bis die Bereiche ihre Überwachung dort beendet haben
        glib::timeout_future(Duration::from_millis(150)).await;
        let op = gtk::MountOperation::new(host.root.root().and_downcast::<gtk::Window>().as_ref());
        let r = m.unmount_with_operation_future(gio::MountUnmountFlags::NONE, Some(&op)).await;
        if let Err(e) = r {
            if let Some(back) = back {
                back(&root, true);
            }
            let name = m.name();
            return Err(if e.matches(gio::IOErrorEnum::FailedHandled) || e.matches(gio::IOErrorEnum::Cancelled) {
                String::new()
            } else if e.matches(gio::IOErrorEnum::Busy) {
                tr!("side-busy", name = name.as_str())
            } else {
                tr!("side-unmount-failed", name = name.as_str(), error = e.message())
            });
        }
        away.push((path, back.unwrap_or_else(|| Box::new(|_, _| {}))));
    }
    Ok(())
}

/// Prüfhilfe `DM_FORMATIEREN="dateisystem|bezeichnung[|ganz]"` füllt den Dialog, `DM_ANTWORT=format` bestätigt ihn
/// und die Rückfrage.
fn test_fill(whole: &adw::SwitchRow, system: &adw::ComboRow, name: &adw::EntryRow, go: &gtk::Button) {
    let Some(text) = crate::fileops::test_env("DM_FORMATIEREN") else { return };
    let (whole, system, name, go) = (whole.clone(), system.clone(), name.clone(), go.clone());
    glib::timeout_add_local_once(Duration::from_millis(400), move || {
        let mut f = text.split('|');
        let fs = f.next().unwrap_or_default();
        let list = system.model().and_downcast::<gtk::StringList>();
        let found = list.and_then(|l| (0..l.n_items()).find(|i| l.string(*i).is_some_and(|s| s.eq_ignore_ascii_case(fs))));
        if let Some(i) = found {
            system.set_selected(i);
        }
        if let Some(label) = f.next() {
            name.set_text(label);
        }
        whole.set_active(f.next() == Some("ganz"));
        if crate::fileops::test_env("DM_ANTWORT").is_some() {
            go.emit_clicked();
        }
    });
}
