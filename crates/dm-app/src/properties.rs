//! Eigenschaften (Alt+Enter, Schritt 2.5): Typ, Größe (bei Ordnern im Hintergrund gezählt), Ort, Zeiten,
//! freier Platz und die Rechte. Rechte ändert nur der Besitzer; die Änderung gilt sofort, ohne „Übernehmen“.
//! Ohne Auswahl gilt der Dialog dem angezeigten Ordner, bei mehreren zeigt er die Summe und (4b.2) die Rechte
//! aller: weichen sie ab, steht dort „unterschiedlich“; eine Änderung gilt dann für alle markierten.

use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use adw::prelude::*;
use dm_core::Category;
use dm_core::usage::{Usage, count};
use dm_i18n::tr;
use gtk::{gio, glib};

use crate::fileops::Ctx;
use crate::pane::Pane;
use crate::preview::{grouped, place_of, rights};

const ATTRS: &str = "standard::name,standard::display-name,standard::type,standard::content-type,standard::size,\
standard::is-symlink,standard::symlink-target,time::modified,time::created,time::access,unix::mode,\
owner::user,owner::group";

/// `changed` läuft nach einer Änderung der Rechte (Vorschau neu zeigen).
pub fn show(ctx: &Ctx, pane: &Rc<Pane>, changed: impl Fn() + 'static) {
    let sel: Vec<gio::File> = pane.selected().into_iter().map(|(f, _)| f).collect();
    let files = if sel.is_empty() { vec![pane.location()] } else { sel };
    let (ctx, changed) = (ctx.clone(), Rc::new(changed));
    let parent = Some(ctx.window.clone());
    load(files, changed, parent, ctx.toasts.clone(), move |e| ctx.toast(e));
}

/// Eigenes Fenster, aufgerufen von einem anderen Programm (6.1).
pub fn show_alone(files: Vec<gio::File>) {
    if !files.is_empty() {
        load(files, Rc::new(|| ()), None, adw::ToastOverlay::new(), |e| eprintln!("{e}"));
    }
}

fn load(
    files: Vec<gio::File>,
    changed: Rc<dyn Fn()>,
    parent: Option<adw::ApplicationWindow>,
    toasts: adw::ToastOverlay,
    failed: impl Fn(&str) + 'static,
) {
    glib::spawn_future_local(async move {
        let mut infos = Vec::new();
        for f in &files {
            match f.query_info_future(ATTRS, gio::FileQueryInfoFlags::NONE, glib::Priority::DEFAULT).await {
                Ok(i) => infos.push((f.clone(), i)),
                Err(e) => {
                    failed(&tr!("props-failed", error = e.message()));
                    return;
                }
            }
        }
        build(parent.as_ref(), &toasts, infos, changed);
    });
}

fn build(window: Option<&adw::ApplicationWindow>, toasts: &adw::ToastOverlay, infos: Vec<(gio::File, gio::FileInfo)>, changed: Rc<dyn Fn()>) {
    let single = infos.len() == 1;
    let (first, info) = infos[0].clone();
    let is_dir = |i: &gio::FileInfo| i.file_type() == gio::FileType::Directory;

    let page = adw::PreferencesPage::new();
    // Kopf: Symbol, Name, Typ
    let dark = adw::StyleManager::default().is_dark();
    let category = if !single {
        Category::Other
    } else if is_dir(&info) {
        Category::Folder
    } else {
        Category::of(&entry_like(&info))
    };
    let icon = gtk::Image::builder().pixel_size(64).build();
    if let Some(t) = crate::icons::file_sized(category, dark, 128) {
        icon.set_paintable(Some(&t));
    }
    let title = if single {
        info.display_name().to_string()
    } else {
        tr!("count-items", n = infos.len())
    };
    let name = gtk::Label::builder().label(&title).wrap(true).wrap_mode(gtk::pango::WrapMode::WordChar).build();
    name.add_css_class("title-3");
    let kind_text = if single {
        let ct = info.content_type().map(|c| c.to_string()).unwrap_or_default();
        format!("{} ({ct})", gio::content_type_get_description(&ct))
    } else {
        let dirs = infos.iter().filter(|(_, i)| is_dir(i)).count();
        match (infos.len() - dirs, dirs) {
            (_, 0) => tr!("props-files"),
            (0, _) => tr!("props-folders"),
            (f, d) => format!("{}, {}", tr!("count-files", n = f), tr!("count-folders", n = d)),
        }
    };
    let kind = gtk::Label::builder().label(&kind_text).wrap(true).build();
    kind.add_css_class("dim-label");
    let head = gtk::Box::new(gtk::Orientation::Vertical, 6);
    head.set_margin_bottom(6);
    head.append(&icon);
    head.append(&name);
    head.append(&kind);
    let g = adw::PreferencesGroup::new();
    g.add(&head);
    page.add(&g);

    // Allgemein
    let general = adw::PreferencesGroup::new();
    let size_row = prop(&tr!("field-size"), "");
    general.add(&size_row);
    let content_row = prop(&tr!("field-content"), "");
    let any_dir = infos.iter().any(|(_, i)| is_dir(i));
    if any_dir {
        general.add(&content_row);
    }
    let parent = first.parent().unwrap_or_else(|| first.clone());
    general.add(&prop(&tr!("field-place"), &place_of(&parent)));
    if single {
        if info.has_attribute("standard::is-symlink") && info.is_symlink() {
            let target = info.symlink_target().map(|p| p.display().to_string()).unwrap_or_default();
            general.add(&prop(&tr!("props-link"), &target));
        }
        let time = |a: Option<glib::DateTime>| a.map(|t| crate::format::modified(t.to_unix())).unwrap_or_default();
        for (k, v) in [
            (tr!("field-modified"), time(info.modification_date_time())),
            (tr!("field-created"), time(info.creation_date_time())),
            (tr!("props-accessed"), time(info.access_date_time())),
        ] {
            if !v.is_empty() {
                general.add(&prop(&k, &v));
            }
        }
    }
    let free_row = prop(&tr!("props-free"), "");
    free_row.set_visible(false);
    general.add(&free_row);
    page.add(&general);

    // Größe: Dateien gleich, Ordner im Hintergrund gezählt
    let stop = Arc::new(AtomicBool::new(false));
    count_sizes(&infos, &size_row, &content_row, &stop);
    let fr = free_row.clone();
    let probe = if is_dir(&info) && single { first.clone() } else { parent.clone() };
    glib::spawn_future_local(async move {
        if let Ok(fs) = probe.query_filesystem_info_future("filesystem::free,filesystem::size", glib::Priority::DEFAULT).await {
            let (free, size) = (fs.attribute_uint64("filesystem::free"), fs.attribute_uint64("filesystem::size"));
            if size > 0 {
                fr.set_subtitle(&tr!("part-of", part = glib::format_size(free).as_str(), total = glib::format_size(size).as_str()));
                fr.set_visible(true);
            }
        }
    });

    // Rechte, wenn das Dateisystem sie kennt (bei mehreren: alle)
    if infos.iter().all(|(_, i)| i.has_attribute("unix::mode")) {
        page.add(&rights_group(toasts, &infos, changed));
    }

    let d = adw::Dialog::builder().title(tr!("action-properties")).content_width(440).content_height(640).build();
    let view = adw::ToolbarView::new();
    view.add_top_bar(&adw::HeaderBar::new());
    match window {
        Some(_) => view.set_content(Some(&page)),
        None => {
            toasts.set_child(Some(&page));
            view.set_content(Some(toasts));
        }
    }
    d.set_child(Some(&view));
    d.connect_closed(move |_| stop.store(true, Ordering::Relaxed));
    d.present(window);
}

/// Für die Einordnung (Symbol) reicht ein Eintrag mit Name und Typ.
fn entry_like(info: &gio::FileInfo) -> dm_core::Entry {
    dm_core::Entry::new(
        info.name().into_os_string(),
        dm_core::Kind::File,
        info.has_attribute("standard::is-symlink") && info.is_symlink(),
        info.attribute_uint64("standard::size"),
        0,
        false,
        info.content_type().map(|c| c.to_string()),
    )
}

/// Zeile „Schlüssel“ über „Wert“, der Wert lässt sich markieren und kopieren.
fn prop(key: &str, value: &str) -> adw::ActionRow {
    let row = adw::ActionRow::builder().title(key).subtitle(value).subtitle_selectable(true).build();
    row.add_css_class("dm-prop");
    row
}

fn size_text(bytes: u64) -> String {
    if bytes < 1000 {
        glib::format_size(bytes).to_string()
    } else {
        tr!("preview-size", size = glib::format_size(bytes).as_str(), bytes = grouped(bytes))
    }
}

fn content_text(u: &Usage, top_dirs: u64) -> String {
    let files = tr!("count-files", n = u.files);
    let text = match u.dirs + top_dirs {
        0 => files,
        n => format!("{files}, {}", tr!("count-folders", n = n)),
    };
    match u.unreadable {
        0 => text,
        n => tr!("props-unreadable", text = text, n = n),
    }
}

fn count_sizes(infos: &[(gio::File, gio::FileInfo)], size_row: &adw::ActionRow, content_row: &adw::ActionRow, stop: &Arc<AtomicBool>) {
    let single_dir = infos.len() == 1 && infos[0].1.file_type() == gio::FileType::Directory;
    // Bei mehreren zählen markierte Ordner mit, bei einem Ordner nur sein Inhalt
    let top_dirs =
        if single_dir { 0 } else { infos.iter().filter(|(_, i)| i.file_type() == gio::FileType::Directory).count() as u64 };
    if !infos.iter().any(|(_, i)| i.file_type() == gio::FileType::Directory) {
        let bytes: u64 = infos.iter().map(|(_, i)| i.attribute_uint64("standard::size")).sum();
        size_row.set_subtitle(&size_text(bytes));
        return;
    }
    size_row.set_subtitle(&tr!("props-counting"));
    let files: Vec<String> = infos.iter().map(|(f, _)| f.uri().to_string()).collect();
    let (tx, rx) = async_channel::unbounded::<(Usage, bool)>();
    let stop2 = stop.clone();
    std::thread::spawn(move || {
        let files: Vec<gio::File> = files.iter().map(|u| gio::File::for_uri(u)).collect();
        let tx2 = tx.clone();
        let u = count(&files, &stop2, |u| {
            let _ = tx2.send_blocking((*u, false));
        });
        let _ = tx.send_blocking((u, true));
    });
    let (size_row, content_row) = (size_row.clone(), content_row.clone());
    glib::spawn_future_local(async move {
        while let Ok((u, done)) = rx.recv().await {
            let more = if done { "" } else { " …" };
            size_row.set_subtitle(&format!("{}{more}", size_text(u.bytes)));
            content_row.set_subtitle(&format!("{}{more}", content_text(&u, top_dirs)));
        }
    });
}

// ─── Rechte ─────────────────────────────────────────────────────────────────

/// Stufe 0–2 einer Klasse (Besitzer, Gruppe, Andere) aus den drei Bits `rwx`.
fn level(bits: u32) -> u32 {
    match (bits & 4 != 0, bits & 2 != 0) {
        (true, true) => 2,
        (true, false) => 1,
        _ => 0,
    }
}

/// Bits einer Stufe; bei Dateien bleibt das Ausführen-Bit, wie es war (eigener Schalter).
fn bits_of(level: u32, dir: bool, old: u32) -> u32 {
    if dir {
        [0, 5, 7][level as usize]
    } else {
        [0, 4, 6][level as usize] | (old & 1)
    }
}

/// Neuer Modus, wenn eine Klasse (`shift` 6, 3, 0) auf `level` gesetzt wird.
fn with_level(mode: u32, shift: u32, level: u32, dir: bool) -> u32 {
    let old = (mode >> shift) & 7;
    (mode & !(7 << shift)) | (bits_of(level, dir, old) << shift)
}

/// Ausführbar: für jede Klasse, die lesen darf (wie `chmod +x` mit Rücksicht auf die Rechte).
fn with_exec(mode: u32, on: bool) -> u32 {
    if !on {
        return mode & !0o111;
    }
    let mut m = mode | 0o100;
    for shift in [3, 0] {
        if (mode >> shift) & 4 != 0 {
            m |= 1 << shift;
        }
    }
    m
}

/// Neuer Modus aus altem Modus und „ist Ordner“.
type ModeFn = Box<dyn Fn(u32, bool) -> u32>;

/// Gemeinsamer Wert oder `None`, wenn die Werte abweichen.
fn common<T: PartialEq + Copy>(mut it: impl Iterator<Item = T>) -> Option<T> {
    let first = it.next()?;
    it.all(|v| v == first).then_some(first)
}

fn rights_group(toasts: &adw::ToastOverlay, infos: &[(gio::File, gio::FileInfo)], changed: Rc<dyn Fn()>) -> adw::PreferencesGroup {
    let files: Vec<gio::File> = infos.iter().map(|(f, _)| f.clone()).collect();
    let dirs: Rc<Vec<bool>> = Rc::new(infos.iter().map(|(_, i)| i.file_type() == gio::FileType::Directory).collect());
    let modes: Rc<RefCell<Vec<u32>>> =
        Rc::new(RefCell::new(infos.iter().map(|(_, i)| i.attribute_uint32("unix::mode") & 0o7777).collect()));
    let text = |i: &gio::FileInfo, a: &str| i.attribute_string(a).map(|s| s.to_string()).unwrap_or_default();
    let users: Vec<String> = infos.iter().map(|(_, i)| text(i, "owner::user")).collect();
    let groups: Vec<String> = infos.iter().map(|(_, i)| text(i, "owner::group")).collect();
    let me = glib::user_name().to_str().map(str::to_string).unwrap_or_default();
    let foreign: Vec<&String> = users.iter().filter(|u| u.is_empty() || **u != me).collect();
    let mine = foreign.is_empty();
    let (all_dirs, no_dirs) = (dirs.iter().all(|d| *d), !dirs.iter().any(|d| *d));

    let g = adw::PreferencesGroup::builder().title(tr!("field-rights")).build();
    if !mine {
        let mut text = match common(foreign.iter().map(|s| s.as_str())) {
            Some(u) if !u.is_empty() => tr!("props-only-user", user = u),
            _ => tr!("props-only-owner"),
        };
        if infos.len() > 1 {
            text.push(' ');
            text.push_str(&tr!("props-not-yours", foreign = foreign.len(), n = infos.len()));
        }
        g.set_description(Some(&text));
    }
    let summary = prop(&tr!("props-summary"), "");
    let (read, write) = match (all_dirs, no_dirs) {
        (true, _) => (tr!("props-folder-read"), tr!("props-folder-write")),
        (_, true) => (tr!("props-file-read"), tr!("props-file-write")),
        _ => (tr!("props-mixed-read"), tr!("props-mixed-write")),
    };
    let levels = [tr!("props-none"), read, write];
    let busy = Rc::new(Cell::new(false));
    let mut combos = Vec::new();
    let owner = |v: &[String]| match common(v.iter().map(|s| s.as_str())) {
        Some(s) => s.to_string(),
        None => tr!("props-various"),
    };
    for (label, who, shift) in [
        (tr!("props-owner"), owner(&users), 6),
        (tr!("props-group"), owner(&groups), 3),
        (tr!("props-others"), String::new(), 0),
    ] {
        let model = gtk::StringList::new(&levels.each_ref().map(String::as_str));
        model.append(&tr!("props-different"));
        let row = adw::ComboRow::builder().title(label).model(&model).sensitive(mine).build();
        crate::access::combo_arrow(&row);
        if !who.is_empty() {
            row.set_subtitle(&who);
        }
        g.add(&row);
        combos.push((row, shift));
    }
    let exec = adw::SwitchRow::builder().title(tr!("props-run")).sensitive(mine).build();
    if no_dirs {
        g.add(&exec);
    }
    g.add(&summary);

    // Anzeige aus den Modi: gemeinsame Stufe oder „unterschiedlich“ (nur dann wählbar)
    let show: Rc<dyn Fn()> = {
        let (modes, combos, exec, summary, busy) = (modes.clone(), combos.clone(), exec.clone(), summary.clone(), busy.clone());
        Rc::new(move || {
            let m = modes.borrow();
            busy.set(true);
            for (row, shift) in &combos {
                let lv = common(m.iter().map(|m| level((m >> shift) & 7)));
                let model = row.model().and_downcast::<gtk::StringList>().expect("StringList");
                let has_diff = model.n_items() > 3;
                match lv {
                    Some(l) => {
                        row.set_selected(l);
                        if has_diff {
                            model.remove(3);
                        }
                    }
                    None => {
                        if !has_diff {
                            model.append(&tr!("props-different"));
                        }
                        row.set_selected(3);
                    }
                }
            }
            let ex: Vec<bool> = m.iter().map(|m| m & 0o100 != 0).collect();
            exec.set_active(ex.iter().all(|e| *e));
            exec.set_subtitle(&if common(ex.iter().copied()).is_none() { tr!("props-run-some") } else { String::new() });
            match common(m.iter().copied()) {
                Some(m) => summary.set_subtitle(&format!("{} ({m:04o})", rights(m))),
                None => summary.set_subtitle(&tr!("props-different-items", items = tr!("count-items", n = m.len()))),
            }
            busy.set(false);
        })
    };
    show();

    // Anwenden: neue Modi je Eintrag, GIO setzt sie im Hintergrund; bei Fehler bleibt dort der alte
    let apply: Rc<dyn Fn(ModeFn)> = {
        let (toasts, modes, busy, show) = (toasts.clone(), modes.clone(), busy.clone(), show.clone());
        Rc::new(move |f: ModeFn| {
            if busy.get() {
                return;
            }
            let old = modes.borrow().clone();
            let new: Vec<u32> = old.iter().zip(dirs.iter()).map(|(m, d)| f(*m, *d)).collect();
            if new == old {
                return;
            }
            modes.replace(new.clone());
            show();
            let (toasts, modes, show, changed, files) = (toasts.clone(), modes.clone(), show.clone(), changed.clone(), files.clone());
            glib::spawn_future_local(async move {
                let mut errors = Vec::new();
                for (i, file) in files.iter().enumerate() {
                    if new[i] == old[i] {
                        continue;
                    }
                    let info = gio::FileInfo::new();
                    info.set_attribute_uint32("unix::mode", new[i]);
                    if let Err(e) = file
                        .set_attributes_future(&info, gio::FileQueryInfoFlags::NOFOLLOW_SYMLINKS, glib::Priority::DEFAULT)
                        .await
                    {
                        errors.push(e.message().to_string());
                        modes.borrow_mut()[i] = old[i];
                    }
                }
                if errors.len() < files.len() {
                    changed();
                }
                if !errors.is_empty() {
                    let text = if files.len() == 1 {
                        tr!("props-rights-failed", error = errors[0].as_str())
                    } else {
                        tr!("props-rights-failed-some", n = errors.len(), total = files.len(), error = errors[0].as_str())
                    };
                    crate::access::toast(&toasts, adw::Toast::new(&text));
                    show();
                }
            });
        })
    };
    for (row, shift) in &combos {
        let (apply, shift) = (apply.clone(), *shift);
        row.connect_selected_notify(move |r| {
            let l = r.selected();
            if l < 3 {
                apply(Box::new(move |m, dir| with_level(m, shift, l, dir)));
            }
        });
    }
    let a = apply.clone();
    exec.connect_active_notify(move |s| {
        let on = s.is_active();
        a(Box::new(move |m, _| with_exec(m, on)));
    });
    test_set(&combos, &exec);
    g
}

/// Nur im Prüfmodus: `DM_RECHTE="g0,o1,x1"` stellt Gruppe, Andere, Ausführbar (u = Besitzer) nacheinander um.
fn test_set(combos: &[(adw::ComboRow, u32)], exec: &adw::SwitchRow) {
    let Some(spec) = crate::fileops::test_env("DM_RECHTE") else { return };
    let (combos, exec) = (combos.to_vec(), exec.clone());
    let mut delay = 400;
    for part in spec.split(',').map(str::trim).filter(|p| p.len() == 2) {
        let (who, v) = (part.as_bytes()[0], u32::from(part.as_bytes()[1].saturating_sub(b'0')));
        let (combos, exec) = (combos.clone(), exec.clone());
        glib::timeout_add_local_once(std::time::Duration::from_millis(delay), move || match who {
            b'u' => combos[0].0.set_selected(v),
            b'g' => combos[1].0.set_selected(v),
            b'o' => combos[2].0.set_selected(v),
            b'x' => exec.set_active(v == 1),
            _ => {}
        });
        delay += 300;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stufen_und_bits() {
        assert_eq!(level(0o6), 2);
        assert_eq!(level(0o5), 1);
        assert_eq!(level(0o0), 0);
        // Datei: Gruppe auf „Nur lesen“, Ausführen-Bit bleibt
        assert_eq!(with_level(0o775, 3, 1, false), 0o755);
        assert_eq!(with_level(0o664, 0, 0, false), 0o660);
        // Ordner: Andere auf „Nur ansehen“ = r-x
        assert_eq!(with_level(0o770, 0, 1, true), 0o775);
        // Sonderbits bleiben
        assert_eq!(with_level(0o4755, 0, 0, false), 0o4751);
        assert_eq!(with_exec(0o640, true), 0o750);
        assert_eq!(with_exec(0o755, false), 0o644);
    }
}
