//! Prüfstein-Prototyp für den Dateimanager (PLAN.md Phase 0, Schritt 2). Wegwerfcode.
//!
//! Prüft drei Dinge mit GTK4 + GIO:
//! 1. Ein Ordner mit 100 000 Dateien lädt im Hintergrund und bleibt beim Scrollen, Sortieren und Filtern flüssig.
//! 2. Dateien lassen sich aus dem Fenster in andere Programme ziehen (z. B. Upload in Firefox).
//! 3. Kopieren/Ausschneiden/Einfügen von Dateien funktioniert in beide Richtungen mit Nautilus.
//!
//! Aufruf:
//!   dm-pruefstein [ORDNER]                     Fenster öffnen (Standard: Home)
//!   dm-pruefstein --testordner ORDNER [ANZAHL] leere Testdateien anlegen (Standard 100000) und beenden

mod entry;

use std::cell::{Cell, RefCell};
use std::cmp::Ordering;
use std::path::PathBuf;
use std::rc::Rc;
use std::time::Instant;

use adw::prelude::*;
use gtk::{gdk, gio, glib};

use entry::{Data, Entry};

const APP_ID: &str = "io.github.tomcslk.DmPruefstein";
const ATTRS: &str = "standard::name,standard::display-name,standard::type,standard::size,\
                     standard::fast-content-type,standard::is-hidden,time::modified";
const BATCH: i32 = 5000;
const GNOME_COPIED: &str = "x-special/gnome-copied-files";

fn main() -> glib::ExitCode {
    let args: Vec<String> = std::env::args().collect();
    if args.get(1).map(String::as_str) == Some("--testordner") {
        return make_test_folder(&args[2..]);
    }
    let start = args
        .get(1)
        .map(|a| gio::File::for_commandline_arg(a))
        .unwrap_or_else(|| gio::File::for_path(glib::home_dir()));

    // Jeder Start ein eigenes Fenster (sonst leitet GTK an einen laufenden Prototyp um).
    let app = adw::Application::builder().application_id(APP_ID).flags(gio::ApplicationFlags::NON_UNIQUE).build();
    app.connect_activate(move |app| build_window(app, start.clone()));
    for (action, keys) in [
        ("win.copy", &["<Control>c"][..]),
        ("win.cut", &["<Control>x"]),
        ("win.paste", &["<Control>v"]),
        ("win.up", &["<Alt>Up", "BackSpace"]),
        ("win.back", &["<Alt>Left"]),
        ("win.location", &["<Control>l"]),
        ("win.filter", &["<Control>f"]),
        ("win.hidden", &["<Control>h"]),
        ("win.reload", &["F5", "<Control>r"]),
    ] {
        app.set_accels_for_action(action, keys);
    }
    // GTK soll die eigenen Argumente nicht als Optionen deuten.
    app.run_with_args(&args[..1])
}

/// Legt `anzahl` leere Dateien mit gemischten Endungen an.
fn make_test_folder(args: &[String]) -> glib::ExitCode {
    let Some(dir) = args.first().map(PathBuf::from) else {
        eprintln!("Aufruf: dm-pruefstein --testordner ORDNER [ANZAHL]");
        return glib::ExitCode::FAILURE;
    };
    let count: usize = args.get(1).and_then(|n| n.parse().ok()).unwrap_or(100_000);
    let exts = ["txt", "jpg", "pdf", "rs", "md", "png", "odt", "mp3", "zip", "html"];
    let t0 = Instant::now();
    if let Err(e) = std::fs::create_dir_all(&dir) {
        eprintln!("{}: {e}", dir.display());
        return glib::ExitCode::FAILURE;
    }
    for i in 0..count {
        let name = format!("datei-{i}.{}", exts[i % exts.len()]);
        if let Err(e) = std::fs::File::create(dir.join(name)) {
            eprintln!("Fehler bei Datei {i}: {e}");
            return glib::ExitCode::FAILURE;
        }
    }
    println!("{count} Dateien in {} angelegt ({:.1} s)", dir.display(), t0.elapsed().as_secs_f64());
    glib::ExitCode::SUCCESS
}

struct State {
    window: adw::ApplicationWindow,
    toasts: adw::ToastOverlay,
    path: gtk::Entry,
    search: gtk::SearchEntry,
    status: gtk::Label,
    view: gtk::ColumnView,
    store: gio::ListStore,
    filter: gtk::CustomFilter,
    sorted: gtk::SortListModel,
    selection: gtk::MultiSelection,
    current: RefCell<gio::File>,
    history: RefCell<Vec<gio::File>>,
    generation: Cell<u64>,
    show_hidden: Cell<bool>,
    needle: RefCell<String>,
    load_info: RefCell<String>,
}

fn build_window(app: &adw::Application, start: gio::File) {
    let store = gio::ListStore::new::<Entry>();

    let filter = gtk::CustomFilter::new(|_| true);
    let filtered = gtk::FilterListModel::new(Some(store.clone()), Some(filter.clone()));

    let dirs_first = gtk::CustomSorter::new(|a, b| {
        let (a, b) = (as_entry(a), as_entry(b));
        b.data().is_dir.cmp(&a.data().is_dir).into()
    });
    let sorter = gtk::MultiSorter::new();
    sorter.append(dirs_first);
    let sorted = gtk::SortListModel::new(Some(filtered), Some(sorter.clone()));
    // Sortiert in kleinen Schritten zwischen den Bildern, statt die Oberfläche anzuhalten.
    sorted.set_incremental(true);
    let selection = gtk::MultiSelection::new(Some(sorted.clone()));

    let view = gtk::ColumnView::new(Some(selection.clone()));
    view.set_show_column_separators(true);
    view.set_reorderable(false);
    view.set_enable_rubberband(false);
    view.add_css_class("data-table");

    let path = gtk::Entry::builder().hexpand(true).build();
    let search = gtk::SearchEntry::builder().placeholder_text("Filtern (Strg+F)").width_chars(18).build();
    let back = gtk::Button::from_icon_name("go-previous-symbolic");
    back.set_tooltip_text(Some("Zurück (Alt+Links)"));
    back.set_action_name(Some("win.back"));
    let up = gtk::Button::from_icon_name("go-up-symbolic");
    up.set_tooltip_text(Some("Übergeordneter Ordner (Alt+Hoch, Rücktaste)"));
    up.set_action_name(Some("win.up"));

    let header = adw::HeaderBar::new();
    header.pack_start(&back);
    header.pack_start(&up);
    header.set_title_widget(Some(&path));
    header.pack_end(&search);

    let scroller = gtk::ScrolledWindow::builder().child(&view).vexpand(true).build();
    let toasts = adw::ToastOverlay::new();
    toasts.set_child(Some(&scroller));

    let status = gtk::Label::builder().xalign(0.0).margin_start(12).margin_end(12).margin_top(4).margin_bottom(4).build();
    status.add_css_class("dim-label");

    let toolbar = adw::ToolbarView::new();
    toolbar.add_top_bar(&header);
    toolbar.set_content(Some(&toasts));
    toolbar.add_bottom_bar(&status);

    let window = adw::ApplicationWindow::builder()
        .application(app)
        .title("Dateimanager – Prüfstein")
        .default_width(1100)
        .default_height(720)
        .content(&toolbar)
        .build();

    let st = Rc::new(State {
        window: window.clone(),
        toasts,
        path,
        search,
        status,
        view: view.clone(),
        store,
        filter,
        sorted,
        selection,
        current: RefCell::new(start.clone()),
        history: RefCell::new(Vec::new()),
        generation: Cell::new(0),
        show_hidden: Cell::new(false),
        needle: RefCell::new(String::new()),
        load_info: RefCell::new(String::new()),
    });

    {
        let weak = Rc::downgrade(&st);
        st.filter.set_filter_func(move |obj| {
            let Some(st) = weak.upgrade() else { return true };
            let d = as_entry(obj).data();
            if d.hidden && !st.show_hidden.get() {
                return false;
            }
            let needle = st.needle.borrow();
            needle.is_empty() || d.key.contains(needle.as_str())
        });
    }

    add_columns(&st);
    // Spaltensortierung hinter „Ordner zuerst“
    if let Some(s) = view.sorter() {
        sorter.append(s);
    }
    if let Some(col) = view.columns().item(0).and_downcast::<gtk::ColumnViewColumn>() {
        view.sort_by_column(Some(&col), gtk::SortType::Ascending);
    }

    {
        let st2 = st.clone();
        st.sorted.connect_items_changed(move |_, _, _, _| update_status(&st2));
    }
    {
        let st2 = st.clone();
        st.search.connect_search_changed(move |s| {
            *st2.needle.borrow_mut() = s.text().to_lowercase();
            st2.filter.changed(gtk::FilterChange::Different);
        });
    }
    {
        let st2 = st.clone();
        st.path.connect_activate(move |e| {
            let file = gio::File::for_parse_name(&e.text());
            navigate(&st2, file);
            st2.view.grab_focus();
        });
    }
    {
        let st2 = st.clone();
        view.connect_activate(move |_, pos| activate_item(&st2, pos));
    }
    add_drop_target(&st);
    add_actions(&st);

    load(&st, start);
    window.present();
    view.grab_focus();
}

fn as_entry(obj: &glib::Object) -> &Entry {
    obj.downcast_ref::<Entry>().expect("nur Entry im Modell")
}

// ─── Spalten ──────────────────────────────────────────────────────────────────

fn add_columns(st: &Rc<State>) {
    // Name mit Symbol; jede Zeile ist zugleich Quelle zum Herausziehen.
    let factory = gtk::SignalListItemFactory::new();
    {
        let st = st.clone();
        factory.connect_setup(move |_, obj| {
            let li = obj.downcast_ref::<gtk::ListItem>().expect("ListItem");
            let row = gtk::Box::new(gtk::Orientation::Horizontal, 8);
            row.append(&gtk::Image::new());
            row.append(&gtk::Label::builder().xalign(0.0).ellipsize(gtk::pango::EllipsizeMode::Middle).build());
            add_drag_source(&st, &row, li);
            li.set_child(Some(&row));
        });
    }
    factory.connect_bind(|_, obj| {
        let li = obj.downcast_ref::<gtk::ListItem>().expect("ListItem");
        let d = li.item().and_downcast::<Entry>().expect("Entry");
        let d = d.data();
        let row = li.child().and_downcast::<gtk::Box>().expect("Box");
        let image = row.first_child().and_downcast::<gtk::Image>().expect("Image");
        image.set_from_gicon(&gio::content_type_get_symbolic_icon(&d.content_type));
        let label = row.last_child().and_downcast::<gtk::Label>().expect("Label");
        label.set_text(&d.display);
    });
    let name_sorter = gtk::CustomSorter::new(|a, b| {
        natural_cmp(as_entry(a).data().key.as_bytes(), as_entry(b).data().key.as_bytes()).into()
    });
    let col = gtk::ColumnViewColumn::new(Some("Name"), Some(factory));
    col.set_expand(true);
    col.set_resizable(true);
    col.set_sorter(Some(&name_sorter));
    st.view.append_column(&col);

    text_column(st, "Größe", 110, 1.0, |d| if d.is_dir { String::new() } else { glib::format_size(d.size).to_string() }, |a, b| a.size.cmp(&b.size));
    text_column(
        st,
        "Geändert",
        150,
        0.0,
        |d| {
            glib::DateTime::from_unix_local(d.mtime)
                .ok()
                .and_then(|t| t.format("%d.%m.%Y %H:%M").ok())
                .map(|s| s.to_string())
                .unwrap_or_default()
        },
        |a, b| a.mtime.cmp(&b.mtime),
    );
    text_column(st, "Typ", 200, 0.0, |d| gio::content_type_get_description(&d.content_type).to_string(), |a, b| {
        a.content_type.cmp(&b.content_type)
    });
}

fn text_column(
    st: &Rc<State>,
    title: &str,
    width: i32,
    xalign: f32,
    text: fn(&Data) -> String,
    cmp: fn(&Data, &Data) -> Ordering,
) {
    let factory = gtk::SignalListItemFactory::new();
    factory.connect_setup(move |_, obj| {
        let li = obj.downcast_ref::<gtk::ListItem>().expect("ListItem");
        li.set_child(Some(&gtk::Label::builder().xalign(xalign).ellipsize(gtk::pango::EllipsizeMode::End).build()));
    });
    factory.connect_bind(move |_, obj| {
        let li = obj.downcast_ref::<gtk::ListItem>().expect("ListItem");
        let e = li.item().and_downcast::<Entry>().expect("Entry");
        li.child().and_downcast::<gtk::Label>().expect("Label").set_text(&text(e.data()));
    });
    let sorter = gtk::CustomSorter::new(move |a, b| cmp(as_entry(a).data(), as_entry(b).data()).into());
    let col = gtk::ColumnViewColumn::new(Some(title), Some(factory));
    col.set_fixed_width(width);
    col.set_resizable(true);
    col.set_sorter(Some(&sorter));
    st.view.append_column(&col);
}

/// Natürliche Sortierung: „datei-2“ vor „datei-10“. Arbeitet auf Bytes; Ziffern sind ASCII.
fn natural_cmp(a: &[u8], b: &[u8]) -> Ordering {
    fn trim(s: &[u8]) -> &[u8] {
        let k = s.iter().position(|&c| c != b'0').unwrap_or(s.len());
        &s[k..]
    }
    let (mut i, mut j) = (0, 0);
    while i < a.len() && j < b.len() {
        if a[i].is_ascii_digit() && b[j].is_ascii_digit() {
            let (si, sj) = (i, j);
            while i < a.len() && a[i].is_ascii_digit() {
                i += 1;
            }
            while j < b.len() && b[j].is_ascii_digit() {
                j += 1;
            }
            let (na, nb) = (trim(&a[si..i]), trim(&b[sj..j]));
            let o = na.len().cmp(&nb.len()).then_with(|| na.cmp(nb));
            if o != Ordering::Equal {
                return o;
            }
        } else {
            let o = a[i].cmp(&b[j]);
            if o != Ordering::Equal {
                return o;
            }
            i += 1;
            j += 1;
        }
    }
    (a.len() - i).cmp(&(b.len() - j))
}

// ─── Laden und Navigieren ─────────────────────────────────────────────────────

fn navigate(st: &Rc<State>, file: gio::File) {
    let old = st.current.borrow().clone();
    if !old.equal(&file) {
        st.history.borrow_mut().push(old);
    }
    load(st, file);
}

/// Liest den Ordner über GIO in Stapeln; die Oberfläche wartet nie darauf.
fn load(st: &Rc<State>, dir: gio::File) {
    let generation = st.generation.get() + 1;
    st.generation.set(generation);
    st.current.replace(dir.clone());
    st.path.set_text(&dir.parse_name());
    st.store.remove_all();
    st.load_info.replace("lädt …".into());
    update_status(st);

    let st = st.clone();
    glib::spawn_future_local(async move {
        let t0 = Instant::now();
        let stale = || st.generation.get() != generation;
        let en = match dir
            .enumerate_children_future(ATTRS, gio::FileQueryInfoFlags::NONE, glib::Priority::DEFAULT)
            .await
        {
            Ok(en) => en,
            Err(e) => {
                if !stale() {
                    st.load_info.replace(format!("Fehler: {}", e.message()));
                    update_status(&st);
                    toast(&st, &format!("Kann {} nicht öffnen: {}", dir.parse_name(), e.message()));
                }
                return;
            }
        };
        // Jedes Einfügen lässt GTK die ganze Liste neu sortieren. Darum: der erste Stapel sofort (schnell
        // etwas zu sehen), danach gesammelt höchstens alle FLUSH_MS, vorsortiert (GTKs Sortierung ist bei
        // vorsortierten Läufen fast linear).
        const FLUSH_MS: f64 = 500.0;
        let mut first_batch_ms = None;
        let mut insert_ms = 0.0;
        let mut pending: Vec<Entry> = Vec::new();
        let mut last_flush = Instant::now();
        let flush = |pending: &mut Vec<Entry>, insert_ms: &mut f64| {
            if pending.is_empty() {
                return;
            }
            let ti = Instant::now();
            pending.sort_unstable_by(|a, b| {
                let (a, b) = (a.data(), b.data());
                b.is_dir.cmp(&a.is_dir).then_with(|| natural_cmp(a.key.as_bytes(), b.key.as_bytes()))
            });
            st.store.extend_from_slice(pending);
            pending.clear();
            *insert_ms += ti.elapsed().as_secs_f64() * 1e3;
        };
        loop {
            let batch = en.next_files_future(BATCH, glib::Priority::DEFAULT).await;
            if stale() {
                return;
            }
            match batch {
                Ok(infos) if infos.is_empty() => break,
                Ok(infos) => {
                    pending.extend(infos.iter().map(Entry::from_info));
                    if first_batch_ms.is_none() || last_flush.elapsed().as_secs_f64() * 1e3 >= FLUSH_MS {
                        flush(&mut pending, &mut insert_ms);
                        last_flush = Instant::now();
                        first_batch_ms.get_or_insert(t0.elapsed().as_secs_f64() * 1e3);
                    }
                    st.load_info
                        .replace(format!("lädt … {}", st.store.n_items() as usize + pending.len()));
                    update_status(&st);
                }
                Err(e) => {
                    toast(&st, &format!("Lesefehler: {}", e.message()));
                    break;
                }
            }
        }
        flush(&mut pending, &mut insert_ms);
        let total = t0.elapsed().as_secs_f64() * 1e3;
        st.load_info.replace(format!(
            "{} Einträge, erste Zeilen nach {:.0} ms, vollständig nach {:.0} ms",
            st.store.n_items(),
            first_batch_ms.unwrap_or(total),
            total
        ));
        eprintln!("{}: {} (davon Einsortieren {insert_ms:.0} ms)", dir.parse_name(), st.load_info.borrow());
        update_status(&st);
    });
}

fn update_status(st: &State) {
    let shown = st.sorted.n_items();
    let total = st.store.n_items();
    let filtered = if shown != total { format!(" · {shown} angezeigt") } else { String::new() };
    let hidden = if st.show_hidden.get() { " · versteckte sichtbar" } else { "" };
    st.status.set_text(&format!("{}{filtered}{hidden}", st.load_info.borrow()));
}

fn activate_item(st: &Rc<State>, pos: u32) {
    let Some(e) = st.selection.item(pos).and_downcast::<Entry>() else { return };
    let file = st.current.borrow().child(&e.data().name);
    if e.data().is_dir {
        navigate(st, file);
    } else {
        let st = st.clone();
        gtk::FileLauncher::new(Some(&file)).launch(Some(&st.window.clone()), None::<&gio::Cancellable>, move |r| {
            if let Err(e) = r {
                toast(&st, &format!("Öffnen fehlgeschlagen: {}", e.message()));
            }
        });
    }
}

fn selected_files(st: &State) -> Vec<gio::File> {
    let bits = st.selection.selection();
    let dir = st.current.borrow();
    (0..bits.size())
        .filter_map(|i| st.selection.item(bits.nth(i as u32)).and_downcast::<Entry>())
        .map(|e| dir.child(&e.data().name))
        .collect()
}

fn toast(st: &State, text: &str) {
    st.toasts.add_toast(adw::Toast::new(text));
}

// ─── Ziehen und Ablegen ───────────────────────────────────────────────────────

/// Ziehen aus einer Zeile: liefert die Auswahl (oder die Zeile selbst) als Dateiliste.
/// GTK bietet daraus `text/uri-list` und die Portal-Formate an, die auch abgeschottete Programme verstehen.
fn add_drag_source(st: &Rc<State>, row: &gtk::Box, li: &gtk::ListItem) {
    let source = gtk::DragSource::new();
    source.set_actions(gdk::DragAction::COPY | gdk::DragAction::MOVE);
    let weak_li = li.downgrade();
    let st = Rc::downgrade(st);
    source.connect_prepare(move |_, _, _| {
        let (li, st) = (weak_li.upgrade()?, st.upgrade()?);
        let pos = li.position();
        if pos == gtk::INVALID_LIST_POSITION {
            return None;
        }
        if !st.selection.is_selected(pos) {
            st.selection.select_item(pos, true);
        }
        let files = selected_files(&st);
        if files.is_empty() {
            return None;
        }
        Some(gdk::ContentProvider::for_value(&gdk::FileList::from_array(&files).to_value()))
    });
    row.add_controller(source);
}

/// Ablegen von außen (z. B. aus Nautilus): kopiert in den angezeigten Ordner, nie überschreiben.
fn add_drop_target(st: &Rc<State>) {
    let target = gtk::DropTarget::new(gdk::FileList::static_type(), gdk::DragAction::COPY | gdk::DragAction::MOVE);
    let weak = Rc::downgrade(st);
    target.connect_drop(move |t, value, _, _| {
        let Some(st) = weak.upgrade() else { return false };
        let Ok(list) = value.get::<gdk::FileList>() else { return false };
        let cut = t.current_drop().is_some_and(|d| d.actions() == gdk::DragAction::MOVE);
        glib::spawn_future_local(transfer(st, list.files(), cut));
        true
    });
    st.view.add_controller(target);
}

// ─── Zwischenablage ───────────────────────────────────────────────────────────

/// Kopieren/Ausschneiden in den Formaten, die Nautilus, Nemo und Caja lesen,
/// dazu die Dateiliste von GTK und die Pfade als Text (für Terminal und Editor).
fn copy_to_clipboard(st: &State, cut: bool) {
    let files = selected_files(st);
    if files.is_empty() {
        return;
    }
    let uris: Vec<String> = files.iter().map(|f| f.uri().to_string()).collect();
    let gnome = format!("{}\n{}", if cut { "cut" } else { "copy" }, uris.join("\n"));
    let text: Vec<String> = files
        .iter()
        .map(|f| f.path().map(|p| p.display().to_string()).unwrap_or_else(|| f.uri().to_string()))
        .collect();
    let provider = gdk::ContentProvider::new_union(&[
        gdk::ContentProvider::for_bytes(GNOME_COPIED, &glib::Bytes::from_owned(gnome.into_bytes())),
        gdk::ContentProvider::for_value(&gdk::FileList::from_array(&files).to_value()),
        gdk::ContentProvider::for_bytes("text/plain;charset=utf-8", &glib::Bytes::from_owned(text.join("\n").into_bytes())),
    ]);
    match st.view.clipboard().set_content(Some(&provider)) {
        Ok(()) => toast(st, &format!("{} {}", files.len(), if cut { "ausgeschnitten" } else { "kopiert" })),
        Err(e) => toast(st, &format!("Zwischenablage: {e}")),
    }
}

async fn paste(st: Rc<State>) {
    let clipboard = st.view.clipboard();
    let formats = clipboard.formats();
    let result = if formats.contain_mime_type(GNOME_COPIED) {
        read_gnome_copied(&clipboard).await
    } else if formats.contains_type(gdk::FileList::static_type()) {
        clipboard
            .read_value_future(gdk::FileList::static_type(), glib::Priority::DEFAULT)
            .await
            .and_then(|v| v.get::<gdk::FileList>().map_err(|e| glib::Error::new(gio::IOErrorEnum::InvalidData, &e.to_string())))
            .map(|l| (l.files(), false))
    } else {
        toast(&st, "Keine Dateien in der Zwischenablage");
        return;
    };
    match result {
        Ok((files, cut)) => transfer(st, files, cut).await,
        Err(e) => toast(&st, &format!("Einfügen: {}", e.message())),
    }
}

/// Liest „copy|cut\nURI\nURI…“.
async fn read_gnome_copied(clipboard: &gdk::Clipboard) -> Result<(Vec<gio::File>, bool), glib::Error> {
    let (stream, _) = clipboard.read_future(&[GNOME_COPIED], glib::Priority::DEFAULT).await?;
    let mut raw = Vec::new();
    loop {
        let chunk = stream.read_bytes_future(64 * 1024, glib::Priority::DEFAULT).await?;
        if chunk.is_empty() {
            break;
        }
        raw.extend_from_slice(&chunk);
    }
    let text = String::from_utf8_lossy(&raw);
    let mut lines = text.lines().map(str::trim).filter(|l| !l.is_empty());
    let cut = lines.next() == Some("cut");
    Ok((lines.map(gio::File::for_uri).collect(), cut))
}

/// Kopiert oder verschiebt in den angezeigten Ordner. Überschreibt nie; Ordner werden im Prototyp
/// nur verschoben, nicht kopiert (rekursives Kopieren kommt erst mit der Warteschlange in Phase 2).
async fn transfer(st: Rc<State>, files: Vec<gio::File>, cut: bool) {
    let dest_dir = st.current.borrow().clone();
    let (mut done, mut errors) = (0, Vec::new());
    for src in files {
        let Some(name) = src.basename() else { continue };
        let dest = dest_dir.child(&name);
        if src.equal(&dest) {
            errors.push(format!("{}: liegt schon hier", name.display()));
            continue;
        }
        let is_dir = src.query_file_type(gio::FileQueryInfoFlags::NOFOLLOW_SYMLINKS, None::<&gio::Cancellable>)
            == gio::FileType::Directory;
        let result = if cut {
            src.move_future(&dest, gio::FileCopyFlags::NOFOLLOW_SYMLINKS, glib::Priority::DEFAULT).0.await
        } else if is_dir {
            errors.push(format!("{}: Ordner kopieren kann der Prototyp nicht", name.display()));
            continue;
        } else {
            src.copy_future(&dest, gio::FileCopyFlags::NOFOLLOW_SYMLINKS, glib::Priority::DEFAULT).0.await
        };
        match result {
            Ok(()) => done += 1,
            Err(e) => errors.push(format!("{}: {}", name.display(), e.message())),
        }
    }
    let verb = if cut { "verschoben" } else { "kopiert" };
    let mut msg = format!("{done} {verb}");
    if !errors.is_empty() {
        msg.push_str(&format!(", {} Fehler ({})", errors.len(), errors[0]));
    }
    toast(&st, &msg);
    // Ohne Dateiüberwachung im Prototyp: Ordner neu laden.
    load(&st, dest_dir);
}

// ─── Aktionen und Tasten ──────────────────────────────────────────────────────

fn add_actions(st: &Rc<State>) {
    let add = |name: &str, f: Box<dyn Fn(&Rc<State>)>| {
        let action = gio::SimpleAction::new(name, None);
        let st2 = st.clone();
        action.connect_activate(move |_, _| f(&st2));
        st.window.add_action(&action);
    };
    add("copy", Box::new(|st| copy_to_clipboard(st, false)));
    add("cut", Box::new(|st| copy_to_clipboard(st, true)));
    add("paste", Box::new(|st| {
        glib::spawn_future_local(paste(st.clone()));
    }));
    add("up", Box::new(|st| {
        let parent = st.current.borrow().parent();
        if let Some(p) = parent {
            navigate(st, p);
        }
    }));
    add("back", Box::new(|st| {
        let prev = st.history.borrow_mut().pop();
        if let Some(p) = prev {
            load(st, p);
        }
    }));
    add("location", Box::new(|st| {
        st.path.grab_focus();
    }));
    add("filter", Box::new(|st| {
        st.search.grab_focus();
    }));
    add("hidden", Box::new(|st| {
        st.show_hidden.set(!st.show_hidden.get());
        st.filter.changed(gtk::FilterChange::Different);
        update_status(st);
    }));
    add("reload", Box::new(|st| {
        let dir = st.current.borrow().clone();
        load(st, dir);
    }));
}

#[cfg(test)]
mod tests {
    use super::natural_cmp;
    use std::cmp::Ordering::*;

    #[test]
    fn natuerlich_sortiert() {
        assert_eq!(natural_cmp(b"datei-2", b"datei-10"), Less);
        assert_eq!(natural_cmp(b"datei-010", b"datei-10"), Equal);
        assert_eq!(natural_cmp(b"a", b"a1"), Less);
        assert_eq!(natural_cmp(b"b", b"a10"), Greater);
    }
}
