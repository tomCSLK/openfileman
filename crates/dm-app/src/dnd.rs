//! Ziehen und Ablegen (Schritt 2.3), Verhalten wie Nautilus (für Ziehen und Ablegen gibt es keinen Entwurf):
//! Ablegen auf die Liste legt in den angezeigten Ordner, auf eine Ordnerzeile in diesen Ordner, dazu auf
//! Orte und Ordner der Seitenleiste (Papierkorb: hineinwerfen) und auf die Teile der Pfadleiste.
//!
//! Verschieben oder Kopieren: auf demselben Laufwerk wird verschoben, sonst kopiert; Strg erzwingt Kopieren,
//! Umschalt Verschieben (unter Wayland wählt der Compositor danach die Aktion, wir lesen sie aus dem Ablegen).
//! Gezogen wird eine Dateiliste (`GdkFileList`); GTK bietet daraus `text/uri-list` und die Portal-Formate an,
//! so dass auch Browser, Mailprogramme und abgeschottete Programme sie annehmen.
//!
//! Mit Alt fragt ein kleines Menü an der Ablegestelle: kopieren, verschieben oder verknüpfen (7.3).

use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;

use adw::prelude::*;
use gtk::{gdk, gio, glib};

/// Was mit dem Abgelegten geschieht
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum How {
    Copy,
    Move,
    Link,
}

/// Ablegen ausführen: Quellen (URIs), Zielordner, wie
pub type DropFn = Rc<dyn Fn(Vec<String>, gio::File, How)>;

/// Was Quelle und Ziele anbieten. `ASK` wählt unter Wayland der Compositor, wenn Alt gedrückt ist.
pub const ACTIONS: gdk::DragAction = gdk::DragAction::COPY.union(gdk::DragAction::MOVE).union(gdk::DragAction::ASK);

thread_local! {
    /// Was gerade aus diesem Programm gezogen wird (URIs), damit ein Ordner nicht auf sich selbst oder in
    /// seinen eigenen Ordner abgelegt wird.
    static DRAGGING: RefCell<Vec<String>> = const { RefCell::new(Vec::new()) };
    /// Je Fenster, was beim Ablegen geschieht (gesetzt von `window.rs`).
    static HANDLERS: RefCell<HashMap<usize, (glib::WeakRef<gtk::Window>, DropFn)>> = RefCell::new(HashMap::new());
}

pub fn register_window(window: &impl IsA<gtk::Window>, f: impl Fn(Vec<String>, gio::File, How) + 'static) {
    let w = window.upcast_ref::<gtk::Window>();
    HANDLERS.with(|h| {
        let mut h = h.borrow_mut();
        h.retain(|_, (w, _)| w.upgrade().is_some());
        h.insert(w.as_ptr() as usize, (w.downgrade(), Rc::new(f)));
    });
}

/// Das Ablegen an das Fenster des Widgets geben. `how` ist `None`, wenn erst gefragt werden soll (Menü an der
/// Stelle `x`, `y` von `widget`).
fn deliver(widget: &gtk::Widget, uris: Vec<String>, dest: gio::File, how: Option<How>, (x, y): (f64, f64)) {
    let Some(window) = widget.root().and_downcast::<gtk::Window>() else { return };
    let f = HANDLERS.with(|h| h.borrow().get(&(window.as_ptr() as usize)).map(|(_, f)| f.clone()));
    let Some(f) = f else { return };
    match how {
        Some(how) => f(uris, dest, how),
        None => ask(&window, widget, (x, y), uris, dest, f),
    }
}

/// Der erste sichtbare `GtkBox` im Fenster, von außen gesucht.
fn plain_box(w: &gtk::Widget) -> Option<gtk::Widget> {
    let children = std::iter::successors(w.first_child(), |c| c.next_sibling());
    children.filter(|c| c.is_mapped()).find_map(|c| if c.type_() == gtk::Box::static_type() { Some(c) } else { plain_box(&c) })
}

/// Menü nach dem Ablegen mit Alt. Es hängt am Fensterinhalt, weil sich das Ziel (Pfadleiste, Seitenleiste)
/// währenddessen neu aufbauen kann.
fn ask(window: &gtk::Window, widget: &gtk::Widget, (x, y): (f64, f64), uris: Vec<String>, dest: gio::File, f: DropFn) {
    use crate::contextmenu::{close_menu, item, open_at, separator};
    use crate::icons::draw;
    // Ein Kasten mit gewöhnlicher Anordnung: in der Überlagerung ganz außen (Schnellansicht) würde das Menü auf
    // die Fensterhöhe gezogen
    let Some(content) = plain_box(window.upcast_ref()) else { return };
    let at = gtk::graphene::Point::new(x as f32, y as f32);
    let at = widget.compute_point(&content, &at).unwrap_or(at);
    let menu = gtk::Box::new(gtk::Orientation::Vertical, 0);
    menu.set_width_request(230);
    let native = dest.is_native() && uris.iter().all(|u| gio::File::for_uri(u).is_native());
    let mut first = None;
    for (icon, label, how) in [
        (draw::COPY, "Hierher kopieren", How::Copy),
        (draw::FORWARD, "Hierher verschieben", How::Move),
        (draw::LINK, "Hierher verknüpfen", How::Link),
    ] {
        let b = item(icon, label, "");
        if how == How::Link && !native {
            b.set_sensitive(false);
            b.set_tooltip_text(Some("Verknüpfungen gehen nur auf lokalen Laufwerken"));
        }
        let (uris, dest, f) = (uris.clone(), dest.clone(), f.clone());
        b.connect_clicked(move |b| {
            close_menu(b);
            f(uris.clone(), dest.clone(), how);
        });
        menu.append(&b);
        first.get_or_insert(b);
    }
    menu.append(&separator());
    let cancel = item(draw::CLOSE, "Abbrechen", "Esc");
    cancel.connect_clicked(close_menu);
    menu.append(&cancel);
    open_at(&content, &gdk::Rectangle::new(at.x() as i32, at.y() as i32, 1, 1), &menu);
    if let Some(b) = first {
        b.grab_focus();
    }
}

pub fn start_drag(uris: Vec<String>) {
    DRAGGING.with(|d| *d.borrow_mut() = uris);
}

pub fn end_drag() {
    DRAGGING.with(|d| d.borrow_mut().clear());
}

/// Darf das gerade Gezogene (aus diesem Programm) nach `dest`? Nicht in sich selbst, nicht in einen eigenen
/// Unterordner und nicht in den Ordner, in dem schon alles liegt.
fn allowed(dest: &gio::File) -> bool {
    DRAGGING.with(|d| {
        let d = d.borrow();
        if d.is_empty() {
            return true;
        }
        let files: Vec<gio::File> = d.iter().map(|u| gio::File::for_uri(u)).collect();
        if files.iter().any(|f| f.equal(dest) || dest.has_prefix(f)) {
            return false;
        }
        !files.iter().all(|f| f.parent().is_some_and(|p| p.equal(dest)))
    })
}

/// Liegen Quelle und Ziel auf demselben Laufwerk? (lokal: gleiches Gerät; im Netz: gleicher Server)
fn same_filesystem(source: &gio::File, dest: &gio::File) -> bool {
    if let (Some(a), Some(b)) = (source.path(), dest.path()) {
        use std::os::unix::fs::MetadataExt;
        let dev = |p: &std::path::Path| {
            std::fs::symlink_metadata(p).ok().map(|m| m.dev()).or_else(|| {
                p.parent().and_then(|q| std::fs::metadata(q).ok()).map(|m| m.dev())
            })
        };
        return dev(&a).is_some() && dev(&a) == dev(&b);
    }
    let host = |f: &gio::File| {
        let uri = f.uri();
        uri.split_once("://").map(|(s, r)| (s.to_string(), r.split('/').next().unwrap_or("").to_string()))
    };
    source.uri_scheme() == dest.uri_scheme() && host(source) == host(dest)
}

/// Aktion für das Ablegen nach `dest`. `None`: hier nicht ablegen.
fn choose(target: &gtk::DropTarget, dest: &gio::File) -> Option<gdk::DragAction> {
    if !allowed(dest) {
        return None;
    }
    // Papierkorb: nur hineinwerfen
    if dest.has_uri_scheme("trash") {
        return Some(gdk::DragAction::MOVE);
    }
    if dest.has_uri_scheme("recent") {
        return None;
    }
    let offered = offered(target);
    if asks(target) && offered.contains(gdk::DragAction::ASK) {
        return Some(gdk::DragAction::ASK);
    }
    let offered = offered - gdk::DragAction::ASK;
    // Nur eine Aktion möglich (Quelle bietet nur Kopieren an, oder Strg/Umschalt gedrückt): diese
    if offered == gdk::DragAction::COPY || offered == gdk::DragAction::MOVE {
        return Some(offered);
    }
    let state = target.current_event_state();
    if state.contains(gdk::ModifierType::CONTROL_MASK) {
        return Some(gdk::DragAction::COPY);
    }
    if state.contains(gdk::ModifierType::SHIFT_MASK) {
        return Some(gdk::DragAction::MOVE);
    }
    // Von außen gezogen: die Liste ist vorab gelesen (`preload`), sonst wird beim Ablegen erneut entschieden
    let first = DRAGGING
        .with(|d| d.borrow().first().cloned())
        .or_else(|| target.value().and_then(|v| uris_of(&v).into_iter().next()));
    let same = match first {
        Some(u) => same_filesystem(&gio::File::for_uri(&u), dest),
        None => dest.has_uri_scheme("file"),
    };
    Some(if same { gdk::DragAction::MOVE } else { gdk::DragAction::COPY })
}

fn offered(target: &gtk::DropTarget) -> gdk::DragAction {
    target.current_drop().map(|d| d.actions()).unwrap_or(ACTIONS)
}

/// Alt gedrückt: fragen. Unter Wayland bleibt dann nur `ASK` übrig; Programme, die es nicht anbieten, erkennt
/// man an der Taste selbst.
fn asks(target: &gtk::DropTarget) -> bool {
    offered(target) == gdk::DragAction::ASK || target.current_event_state().contains(gdk::ModifierType::ALT_MASK)
}

/// Was beim Ablegen geschieht; `None`: fragen.
fn final_how(target: &gtk::DropTarget, uris: &[String], dest: &gio::File) -> Option<How> {
    if !dest.has_uri_scheme("trash") && asks(target) {
        return None;
    }
    Some(if final_moving(target, uris, dest) { How::Move } else { How::Copy })
}

/// Beim Ablegen von außen ist die Dateiliste da: Laufwerk der Quelle prüfen.
fn final_moving(target: &gtk::DropTarget, uris: &[String], dest: &gio::File) -> bool {
    if dest.has_uri_scheme("trash") {
        return true;
    }
    let offered = offered(target) - gdk::DragAction::ASK;
    if offered == gdk::DragAction::COPY {
        return false;
    }
    if offered == gdk::DragAction::MOVE {
        return true;
    }
    let state = target.current_event_state();
    if state.contains(gdk::ModifierType::CONTROL_MASK) {
        return false;
    }
    if state.contains(gdk::ModifierType::SHIFT_MASK) {
        return true;
    }
    uris.first().is_some_and(|u| same_filesystem(&gio::File::for_uri(u), dest))
}

fn uris_of(value: &glib::Value) -> Vec<String> {
    value
        .get::<gdk::FileList>()
        .map(|l| l.files().iter().map(|f| f.uri().to_string()).collect())
        .unwrap_or_default()
}

/// Verweilen beim Ziehen (4b.1): über einem Ordner öffnet er sich nach dieser Zeit, über einem Tab
/// wechselt die Ansicht zu ihm (wie in Nautilus und im Browser).
pub const FOLDER_HOVER_MS: u64 = 800;
pub const TAB_HOVER_MS: u64 = 500;

/// Zeitgeber für das Verweilen: startet neu, wenn das Ziel wechselt, und verfällt beim Verlassen.
#[derive(Default)]
pub struct Hover {
    timer: RefCell<Option<glib::SourceId>>,
}

impl Hover {
    pub fn start(self: &Rc<Self>, ms: u64, f: impl FnOnce() + 'static) {
        self.stop();
        let w = Rc::downgrade(self);
        let id = glib::timeout_add_local_once(std::time::Duration::from_millis(ms), move || {
            if let Some(h) = w.upgrade() {
                h.timer.borrow_mut().take();
            }
            f();
        });
        *self.timer.borrow_mut() = Some(id);
    }

    pub fn stop(&self) {
        if let Some(id) = self.timer.borrow_mut().take() {
            id.remove();
        }
    }
}

impl Drop for Hover {
    /// Das Ziel verschwindet (z. B. die Pfadleiste baut neu): nichts mehr öffnen.
    fn drop(&mut self) {
        self.stop();
    }
}

/// Öffnet sich ein Ordner beim Verweilen? Nicht der gezogene Ordner selbst und keiner darin.
fn may_open(dest: &gio::File) -> bool {
    !dest.has_uri_scheme("trash")
        && DRAGGING.with(|d| {
            d.borrow().iter().map(|u| gio::File::for_uri(u)).all(|f| !(f.equal(dest) || dest.has_prefix(&f)))
        })
}

/// Ablegeziel mit festem Ordner (Seitenleiste, Pfadleiste). Hervorhebung über `:drop(active)` und
/// die Klasse `dm-drop`; `open` öffnet den Ordner, wenn man beim Ziehen darüber verweilt.
pub fn folder_target(widget: &impl IsA<gtk::Widget>, dest: gio::File, open: impl Fn() + 'static) {
    let target = gtk::DropTarget::new(gdk::FileList::static_type(), ACTIONS);
    target.set_preload(true);
    let hover: Rc<Hover> = Rc::default();
    let open = Rc::new(open);
    let d = dest.clone();
    target.connect_accept(move |t, _| choose(t, &d).is_some());
    let (d, h) = (dest.clone(), hover.clone());
    target.connect_enter(move |t, _, _| {
        let a = choose(t, &d).unwrap_or(gdk::DragAction::empty());
        if !a.is_empty()
            && let Some(w) = t.widget()
        {
            w.add_css_class("dm-drop");
            if may_open(&d) {
                let o = open.clone();
                h.start(FOLDER_HOVER_MS, move || o());
            }
        }
        a
    });
    let d = dest.clone();
    target.connect_motion(move |t, _, _| choose(t, &d).unwrap_or(gdk::DragAction::empty()));
    let h = hover.clone();
    target.connect_leave(move |t| {
        h.stop();
        if let Some(w) = t.widget() {
            w.remove_css_class("dm-drop");
        }
    });
    target.connect_drop(move |t, value, x, y| {
        hover.stop();
        let Some(w) = t.widget() else { return false };
        w.remove_css_class("dm-drop");
        let uris = uris_of(value);
        if uris.is_empty() || choose(t, &dest).is_none() {
            return false;
        }
        let how = final_how(t, &uris, &dest);
        deliver(&w, uris, dest.clone(), how, (x, y));
        true
    });
    widget.add_controller(target);
}

/// Ablegeziel auf einem Tab (4b.1): legt in den Ordner, den der Tab zeigt (`dest`, beim Ablegen erfragt);
/// verweilt man darüber, wechselt `select` zu diesem Tab, auch wenn dort nicht abgelegt werden darf.
pub fn tab_target(
    widget: &impl IsA<gtk::Widget>,
    dest: impl Fn() -> Option<gio::File> + 'static,
    select: impl Fn() + 'static,
) {
    let target = gtk::DropTarget::new(gdk::FileList::static_type(), ACTIONS);
    target.set_preload(true);
    let hover: Rc<Hover> = Rc::default();
    let dest = Rc::new(dest);
    let select = Rc::new(select);
    let action = {
        let dest = dest.clone();
        move |t: &gtk::DropTarget| dest().and_then(|d| choose(t, &d)).unwrap_or(gdk::DragAction::empty())
    };
    let (a, h) = (action.clone(), hover.clone());
    target.connect_enter(move |t, _, _| {
        let act = a(t);
        if let Some(w) = t.widget() {
            if !act.is_empty() {
                w.add_css_class("dm-drop");
            }
            let s = select.clone();
            h.start(TAB_HOVER_MS, move || s());
        }
        act
    });
    target.connect_motion(move |t, _, _| action(t));
    let h = hover.clone();
    target.connect_leave(move |t| {
        h.stop();
        if let Some(w) = t.widget() {
            w.remove_css_class("dm-drop");
        }
    });
    target.connect_drop(move |t, value, x, y| {
        hover.stop();
        let Some(w) = t.widget() else { return false };
        w.remove_css_class("dm-drop");
        let uris = uris_of(value);
        let Some(d) = dest() else { return false };
        if uris.is_empty() || choose(t, &d).is_none() {
            return false;
        }
        let how = final_how(t, &uris, &d);
        deliver(&w, uris, d, how, (x, y));
        true
    });
    widget.add_controller(target);
}

/// Nur im Prüfmodus: `DM_ABLEGEN="QUELLE|QUELLE>ZIEL[,verschieben|,verknuepfen|,fragen]"` legt nach einer Sekunde ab, als wäre
/// es gezogen worden (Pfade oder URIs); ZIEL `tab:N` ist der Ordner des N-ten Tabs (ab 0, über `tab_dest`).
pub fn test_drop(window: &impl IsA<gtk::Window>, tab_dest: impl Fn(usize) -> Option<gio::File> + 'static) {
    let Some(spec) = crate::fileops::test_env("DM_ABLEGEN") else { return };
    let (spec, how) = match spec.rsplit_once(',') {
        Some((s, "verschieben")) => (s.to_string(), Some(How::Move)),
        Some((s, "verknuepfen")) => (s.to_string(), Some(How::Link)),
        Some((s, "fragen")) => (s.to_string(), None),
        _ => (spec, Some(How::Copy)),
    };
    let Some((src, dest)) = spec.split_once('>') else { return };
    let uris: Vec<String> = src.split('|').map(|s| gio::File::for_commandline_arg(s).uri().to_string()).collect();
    let dest = match dest.strip_prefix("tab:").and_then(|n| n.parse::<usize>().ok()) {
        Some(n) => match tab_dest(n) {
            Some(d) => d,
            None => return,
        },
        None => gio::File::for_commandline_arg(dest),
    };
    let w: gtk::Widget = window.upcast_ref::<gtk::Window>().clone().upcast();
    glib::timeout_add_local_once(std::time::Duration::from_millis(1000), move || {
        start_drag(uris.clone());
        let ok = allowed(&dest);
        end_drag();
        eprintln!("Ablegen nach {}: {}", dest.parse_name(), if ok { "erlaubt" } else { "nicht erlaubt" });
        if ok {
            deliver(&w, uris, dest, how, (500.0, 300.0));
        }
    });
}

/// Ablegeziel, dessen Ordner von der Stelle abhängt (Liste: Ordnerzeile oder angezeigter Ordner).
/// `resolve(x, y)` liefert den Zielordner und das hervorzuhebende Widget. Verweilt man über einem Ziel,
/// bekommt `open` dessen Ordner (die Liste öffnet ihn, wenn es nicht der angezeigte ist).
pub fn dynamic_target(
    widget: &impl IsA<gtk::Widget>,
    resolve: impl Fn(f64, f64) -> Option<(gio::File, gtk::Widget)> + 'static,
    open: impl Fn(gio::File) + 'static,
) {
    let target = gtk::DropTarget::new(gdk::FileList::static_type(), ACTIONS);
    target.set_preload(true);
    let resolve = Rc::new(resolve);
    let open = Rc::new(open);
    let hover: Rc<Hover> = Rc::default();
    let lit: Rc<RefCell<Option<gtk::Widget>>> = Rc::default();
    // Hervorheben; wechselt das Ziel, beginnt das Verweilen neu
    type Highlight = Rc<dyn Fn(Option<(gtk::Widget, gio::File)>)>;
    let highlight: Highlight = {
        let (lit, hover, open) = (lit.clone(), hover.clone(), open.clone());
        let lit_weak = Rc::downgrade(&lit);
        Rc::new(move |w: Option<(gtk::Widget, gio::File)>| {
            let mut cur = lit.borrow_mut();
            if cur.as_ref() == w.as_ref().map(|(w, _)| w) {
                return;
            }
            hover.stop();
            if let Some(old) = cur.take() {
                old.remove_css_class("dm-drop");
            }
            if let Some((new, dest)) = w {
                new.add_css_class("dm-drop");
                *cur = Some(new);
                if may_open(&dest) {
                    let (open, lit) = (open.clone(), lit_weak.clone());
                    hover.start(FOLDER_HOVER_MS, move || {
                        // Die Liste zeigt gleich anderes: Hervorhebung lösen, die nächste Bewegung sucht neu
                        if let Some(old) = lit.upgrade().and_then(|l| l.borrow_mut().take()) {
                            old.remove_css_class("dm-drop");
                        }
                        open(dest);
                    });
                }
            }
        })
    };
    let motion = {
        let (resolve, highlight) = (resolve.clone(), highlight.clone());
        move |t: &gtk::DropTarget, x: f64, y: f64| -> gdk::DragAction {
            match resolve(x, y) {
                Some((dest, w)) => match choose(t, &dest) {
                    Some(a) => {
                        highlight(Some((w, dest)));
                        a
                    }
                    None => {
                        highlight(None);
                        gdk::DragAction::empty()
                    }
                },
                None => {
                    highlight(None);
                    gdk::DragAction::empty()
                }
            }
        }
    };
    // Nur im Prüfmodus: `DM_ABLEGEN_AN="x,y"` zeigt, wohin dort abgelegt würde (Hervorhebung, Ausgabe);
    // mit `DM_VERWEILEN=1` verweilt der Zeiger dort auch (der Ordner öffnet sich)
    if let Some((x, y)) = crate::fileops::test_env("DM_ABLEGEN_AN")
        .and_then(|v| v.split_once(',').and_then(|(x, y)| Some((x.trim().parse::<f64>().ok()?, y.trim().parse::<f64>().ok()?))))
    {
        let (resolve, highlight, lit) = (resolve.clone(), highlight.clone(), lit.clone());
        let dwell = crate::fileops::test_env("DM_VERWEILEN").is_some();
        glib::timeout_add_local_once(std::time::Duration::from_millis(1200), move || {
            if let Some((dest, w)) = resolve(x, y) {
                eprintln!("Ablegen bei {x},{y}: {} ({})", dest.parse_name(), w.css_name());
                highlight(Some((w.clone(), dest)));
                if !dwell {
                    return;
                }
                glib::timeout_add_local_once(std::time::Duration::from_millis(FOLDER_HOVER_MS + 300), move || {
                    let open = lit.borrow().is_none();
                    eprintln!("Verweilen: {}", if open { "geöffnet" } else { "nicht geöffnet" });
                });
            }
        });
    }
    let m = motion.clone();
    target.connect_enter(move |t, x, y| m(t, x, y));
    target.connect_motion(move |t, x, y| motion(t, x, y));
    let h = highlight.clone();
    target.connect_leave(move |_| h(None));
    target.connect_drop(move |t, value, x, y| {
        highlight(None);
        let Some(w) = t.widget() else { return false };
        let Some((dest, _)) = resolve(x, y) else { return false };
        let uris = uris_of(value);
        if uris.is_empty() || choose(t, &dest).is_none() {
            return false;
        }
        let how = final_how(t, &uris, &dest);
        deliver(&w, uris, dest, how, (x, y));
        true
    });
    widget.add_controller(target);
}

/// Bild beim Ziehen: Symbol des ersten Eintrags, bei mehreren mit Anzahl.
pub fn drag_icon(drag: &gdk::Drag, paintable: Option<gdk::Paintable>, count: usize) {
    let icon = gtk::DragIcon::for_drag(drag);
    let overlay = gtk::Overlay::new();
    let image = gtk::Image::new();
    image.set_pixel_size(48);
    match paintable {
        Some(p) => image.set_paintable(Some(&p)),
        None => image.set_icon_name(Some("text-x-generic")),
    }
    image.set_margin_top(6);
    image.set_margin_end(10);
    overlay.set_child(Some(&image));
    if count > 1 {
        let badge = gtk::Label::new(Some(&count.to_string()));
        badge.add_css_class("dm-drag-count");
        badge.set_halign(gtk::Align::End);
        badge.set_valign(gtk::Align::Start);
        overlay.add_overlay(&badge);
    }
    icon.set_child(Some(&overlay));
    drag.set_hotspot(-12, -12);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn nicht_in_sich_selbst_und_nicht_an_den_alten_ort() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::create_dir_all(dir.path().join("a/b")).unwrap();
        std::fs::write(dir.path().join("x.txt"), "x").unwrap();
        let f = |p: &str| gio::File::for_path(dir.path().join(p));
        start_drag(vec![f("a").uri().to_string(), f("x.txt").uri().to_string()]);
        assert!(!allowed(&f("a")), "nicht auf sich selbst");
        assert!(!allowed(&f("a/b")), "nicht in den eigenen Unterordner");
        assert!(!allowed(&gio::File::for_path(dir.path())), "nicht dorthin, wo schon alles liegt");
        std::fs::create_dir(dir.path().join("c")).unwrap();
        assert!(allowed(&f("c")));
        end_drag();
        assert!(allowed(&f("a")), "von außen gezogen: alles erlaubt");
    }

    #[test]
    fn verweilen_oeffnet_nicht_das_gezogene() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::create_dir_all(dir.path().join("a/b")).unwrap();
        std::fs::create_dir(dir.path().join("c")).unwrap();
        let f = |p: &str| gio::File::for_path(dir.path().join(p));
        start_drag(vec![f("a").uri().to_string()]);
        assert!(!may_open(&f("a")), "nicht der gezogene Ordner");
        assert!(!may_open(&f("a/b")), "nicht darin");
        assert!(may_open(&f("c")));
        assert!(may_open(&gio::File::for_path(dir.path())), "der Ordner darüber darf aufgehen");
        assert!(!may_open(&gio::File::for_uri("trash:///")), "Papierkorb nur hineinwerfen");
        end_drag();
        assert!(may_open(&f("a")));
    }

    #[test]
    fn laufwerk_vergleichen() {
        let dir = tempfile::tempdir().unwrap();
        let a = gio::File::for_path(dir.path());
        let b = gio::File::for_path(dir.path().join("neu-gibt-es-noch-nicht"));
        assert!(same_filesystem(&a, &b));
        assert!(!same_filesystem(&a, &gio::File::for_uri("sftp://server/home")));
        assert!(same_filesystem(&gio::File::for_uri("sftp://server/a"), &gio::File::for_uri("sftp://server/b")));
        assert!(!same_filesystem(&gio::File::for_uri("sftp://server/a"), &gio::File::for_uri("sftp://nas/b")));
    }
}
