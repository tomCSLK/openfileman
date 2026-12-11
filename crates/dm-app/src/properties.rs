//! Eigenschaften (Alt+Enter, Schritt 2.5): Typ, Größe (bei Ordnern im Hintergrund gezählt), Ort, Zeiten,
//! freier Platz und die Rechte. Rechte ändert nur der Besitzer; die Änderung gilt sofort, ohne „Übernehmen“.
//! Ohne Auswahl gilt der Dialog dem angezeigten Ordner, bei mehreren zeigt er die Summe.

use std::cell::Cell;
use std::rc::Rc;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use adw::prelude::*;
use dm_core::Category;
use dm_core::usage::{Usage, count};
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
    glib::spawn_future_local(async move {
        let mut infos = Vec::new();
        for f in &files {
            match f.query_info_future(ATTRS, gio::FileQueryInfoFlags::NONE, glib::Priority::DEFAULT).await {
                Ok(i) => infos.push((f.clone(), i)),
                Err(e) => {
                    ctx.toast(&format!("Eigenschaften nicht lesbar: {}", e.message()));
                    return;
                }
            }
        }
        build(&ctx, infos, changed);
    });
}

fn build(ctx: &Ctx, infos: Vec<(gio::File, gio::FileInfo)>, changed: Rc<dyn Fn()>) {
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
        format!("{} Elemente", infos.len())
    };
    let name = gtk::Label::builder().label(&title).wrap(true).wrap_mode(gtk::pango::WrapMode::WordChar).build();
    name.add_css_class("title-3");
    let kind_text = if single {
        let ct = info.content_type().map(|c| c.to_string()).unwrap_or_default();
        format!("{} ({ct})", gio::content_type_get_description(&ct))
    } else {
        let dirs = infos.iter().filter(|(_, i)| is_dir(i)).count();
        match (infos.len() - dirs, dirs) {
            (_, 0) => "Dateien".to_string(),
            (0, _) => "Ordner".to_string(),
            (f, d) => format!("{f} {}, {d} Ordner", if f == 1 { "Datei" } else { "Dateien" }),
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
    let size_row = prop("Größe", "");
    general.add(&size_row);
    let content_row = prop("Inhalt", "");
    let any_dir = infos.iter().any(|(_, i)| is_dir(i));
    if any_dir {
        general.add(&content_row);
    }
    let parent = first.parent().unwrap_or_else(|| first.clone());
    general.add(&prop("Ort", &place_of(&parent)));
    if single {
        if info.has_attribute("standard::is-symlink") && info.is_symlink() {
            let target = info.symlink_target().map(|p| p.display().to_string()).unwrap_or_default();
            general.add(&prop("Verknüpfung auf", &target));
        }
        let time = |a: Option<glib::DateTime>| a.map(|t| crate::format::modified(t.to_unix())).unwrap_or_default();
        for (k, v) in [
            ("Geändert", time(info.modification_date_time())),
            ("Erstellt", time(info.creation_date_time())),
            ("Zuletzt geöffnet", time(info.access_date_time())),
        ] {
            if !v.is_empty() {
                general.add(&prop(k, &v));
            }
        }
    }
    let free_row = prop("Freier Platz", "");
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
                fr.set_subtitle(&format!("{} von {}", glib::format_size(free), glib::format_size(size)));
                fr.set_visible(true);
            }
        }
    });

    // Rechte: nur für einen Eintrag, wenn das Dateisystem sie kennt
    if single && info.has_attribute("unix::mode") {
        page.add(&rights_group(ctx, &first, &info, changed));
    }

    let d = adw::Dialog::builder().title("Eigenschaften").content_width(440).content_height(640).build();
    let view = adw::ToolbarView::new();
    view.add_top_bar(&adw::HeaderBar::new());
    view.set_content(Some(&page));
    d.set_child(Some(&view));
    d.connect_closed(move |_| stop.store(true, Ordering::Relaxed));
    d.present(Some(&ctx.window));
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
        format!("{} ({} Bytes)", glib::format_size(bytes), grouped(bytes))
    }
}

fn content_text(u: &Usage, top_dirs: u64) -> String {
    let files = match u.files {
        1 => "1 Datei".to_string(),
        n => format!("{} Dateien", grouped(n)),
    };
    let dirs = u.dirs + top_dirs;
    let mut s = match dirs {
        0 => files,
        1 => format!("{files}, 1 Ordner"),
        n => format!("{files}, {} Ordner", grouped(n)),
    };
    if u.unreadable > 0 {
        s.push_str(&format!(" ({} nicht lesbar)", u.unreadable));
    }
    s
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
    size_row.set_subtitle("wird gezählt …");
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

const FILE_LEVELS: [&str; 3] = ["Kein Zugriff", "Nur lesen", "Lesen und schreiben"];
const DIR_LEVELS: [&str; 3] = ["Kein Zugriff", "Nur ansehen", "Ansehen und ändern"];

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

fn rights_group(ctx: &Ctx, file: &gio::File, info: &gio::FileInfo, changed: Rc<dyn Fn()>) -> adw::PreferencesGroup {
    let dir = info.file_type() == gio::FileType::Directory;
    let mode = Rc::new(Cell::new(info.attribute_uint32("unix::mode") & 0o7777));
    let user = info.attribute_string("owner::user").map(|s| s.to_string()).unwrap_or_default();
    let group = info.attribute_string("owner::group").map(|s| s.to_string()).unwrap_or_default();
    let mine = !user.is_empty() && glib::user_name().to_str() == Some(user.as_str());

    let g = adw::PreferencesGroup::builder().title("Rechte").build();
    if !mine {
        g.set_description(Some(&format!("Nur {} kann die Rechte ändern.", if user.is_empty() { "der Besitzer" } else { &user })));
    }
    let summary = prop("Zusammengefasst", "");
    let levels = if dir { DIR_LEVELS } else { FILE_LEVELS };
    let mut combos = Vec::new();
    for (label, who, shift) in [("Besitzer", user.as_str(), 6), ("Gruppe", group.as_str(), 3), ("Andere", "", 0)] {
        let row = adw::ComboRow::builder()
            .title(label)
            .model(&gtk::StringList::new(&levels))
            .selected(level((mode.get() >> shift) & 7))
            .sensitive(mine)
            .build();
        if !who.is_empty() {
            row.set_subtitle(who);
        }
        g.add(&row);
        combos.push((row, shift));
    }
    let exec = adw::SwitchRow::builder()
        .title("Als Programm ausführen")
        .active(mode.get() & 0o100 != 0)
        .sensitive(mine)
        .build();
    if !dir {
        g.add(&exec);
    }
    g.add(&summary);
    let show = {
        let summary = summary.clone();
        move |m: u32| summary.set_subtitle(&format!("{} ({:04o})", rights(m), m))
    };
    show(mode.get());

    // Anwenden: GIO setzt den Modus im Hintergrund; bei Fehler alte Anzeige zurück
    let busy = Rc::new(Cell::new(false));
    let apply: Rc<dyn Fn(u32)> = {
        let (file, ctx, mode, busy, combos2, exec2) = (file.clone(), ctx.clone(), mode.clone(), busy.clone(), combos.clone(), exec.clone());
        Rc::new(move |new: u32| {
            if busy.get() || new == mode.get() {
                return;
            }
            let old = mode.get();
            mode.set(new);
            show(new);
            let info = gio::FileInfo::new();
            info.set_attribute_uint32("unix::mode", new);
            let (file, ctx, mode, busy, combos, exec, show, changed) =
                (file.clone(), ctx.clone(), mode.clone(), busy.clone(), combos2.clone(), exec2.clone(), show.clone(), changed.clone());
            glib::spawn_future_local(async move {
                match file
                    .set_attributes_future(&info, gio::FileQueryInfoFlags::NOFOLLOW_SYMLINKS, glib::Priority::DEFAULT)
                    .await
                {
                    Ok(_) => changed(),
                    Err(e) => {
                        ctx.toast(&format!("Rechte nicht geändert: {}", e.message()));
                        mode.set(old);
                        show(old);
                        busy.set(true);
                        for (row, shift) in &combos {
                            row.set_selected(level((old >> shift) & 7));
                        }
                        exec.set_active(old & 0o100 != 0);
                        busy.set(false);
                    }
                }
            });
        })
    };
    for (row, shift) in &combos {
        let (apply, mode, shift) = (apply.clone(), mode.clone(), *shift);
        row.connect_selected_notify(move |r| apply(with_level(mode.get(), shift, r.selected(), dir)));
    }
    let (a, m) = (apply.clone(), mode.clone());
    exec.connect_active_notify(move |s| a(with_exec(m.get(), s.is_active())));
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
