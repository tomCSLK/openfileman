//! Ziehen und Ablegen (Schritt 2.3), Verhalten wie Nautilus (für Ziehen und Ablegen gibt es keinen Entwurf):
//! Ablegen auf die Liste legt in den angezeigten Ordner, auf eine Ordnerzeile in diesen Ordner, dazu auf
//! Orte und Ordner der Seitenleiste (Papierkorb: hineinwerfen) und auf die Teile der Pfadleiste.
//!
//! Verschieben oder Kopieren: auf demselben Laufwerk wird verschoben, sonst kopiert; Strg erzwingt Kopieren,
//! Umschalt Verschieben (unter Wayland wählt der Compositor danach die Aktion, wir lesen sie aus dem Ablegen).
//! Gezogen wird eine Dateiliste (`GdkFileList`); GTK bietet daraus `text/uri-list` und die Portal-Formate an,
//! so dass auch Browser, Mailprogramme und abgeschottete Programme sie annehmen.

use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;

use adw::prelude::*;
use gtk::{gdk, gio, glib};

/// Ablegen ausführen: Quellen (URIs), Zielordner, verschieben?
pub type DropFn = Rc<dyn Fn(Vec<String>, gio::File, bool)>;

thread_local! {
    /// Was gerade aus diesem Programm gezogen wird (URIs), damit ein Ordner nicht auf sich selbst oder in
    /// seinen eigenen Ordner abgelegt wird.
    static DRAGGING: RefCell<Vec<String>> = const { RefCell::new(Vec::new()) };
    /// Je Fenster, was beim Ablegen geschieht (gesetzt von `window.rs`).
    static HANDLERS: RefCell<HashMap<usize, (glib::WeakRef<gtk::Window>, DropFn)>> = RefCell::new(HashMap::new());
}

pub fn register_window(window: &impl IsA<gtk::Window>, f: impl Fn(Vec<String>, gio::File, bool) + 'static) {
    let w = window.upcast_ref::<gtk::Window>();
    HANDLERS.with(|h| {
        let mut h = h.borrow_mut();
        h.retain(|_, (w, _)| w.upgrade().is_some());
        h.insert(w.as_ptr() as usize, (w.downgrade(), Rc::new(f)));
    });
}

/// Das Ablegen an das Fenster des Widgets geben.
fn deliver(widget: &gtk::Widget, uris: Vec<String>, dest: gio::File, moving: bool) {
    let Some(window) = widget.root().and_downcast::<gtk::Window>() else { return };
    let f = HANDLERS.with(|h| h.borrow().get(&(window.as_ptr() as usize)).map(|(_, f)| f.clone()));
    if let Some(f) = f {
        f(uris, dest, moving);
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
    let offered = target.current_drop().map(|d| d.actions()).unwrap_or(gdk::DragAction::COPY | gdk::DragAction::MOVE);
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

/// Beim Ablegen von außen ist die Dateiliste da: Laufwerk der Quelle prüfen.
fn final_moving(target: &gtk::DropTarget, uris: &[String], dest: &gio::File) -> bool {
    if dest.has_uri_scheme("trash") {
        return true;
    }
    let offered = target.current_drop().map(|d| d.actions()).unwrap_or(gdk::DragAction::COPY | gdk::DragAction::MOVE);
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

/// Ablegeziel mit festem Ordner (Seitenleiste, Pfadleiste). Hervorhebung über `:drop(active)` und
/// die Klasse `dm-drop`.
pub fn folder_target(widget: &impl IsA<gtk::Widget>, dest: gio::File) {
    let target = gtk::DropTarget::new(gdk::FileList::static_type(), gdk::DragAction::COPY | gdk::DragAction::MOVE);
    target.set_preload(true);
    let d = dest.clone();
    target.connect_accept(move |t, _| choose(t, &d).is_some());
    let d = dest.clone();
    target.connect_enter(move |t, _, _| {
        let a = choose(t, &d).unwrap_or(gdk::DragAction::empty());
        if !a.is_empty()
            && let Some(w) = t.widget()
        {
            w.add_css_class("dm-drop");
        }
        a
    });
    let d = dest.clone();
    target.connect_motion(move |t, _, _| choose(t, &d).unwrap_or(gdk::DragAction::empty()));
    target.connect_leave(|t| {
        if let Some(w) = t.widget() {
            w.remove_css_class("dm-drop");
        }
    });
    target.connect_drop(move |t, value, _, _| {
        let Some(w) = t.widget() else { return false };
        w.remove_css_class("dm-drop");
        let uris = uris_of(value);
        if uris.is_empty() || choose(t, &dest).is_none() {
            return false;
        }
        let moving = final_moving(t, &uris, &dest);
        deliver(&w, uris, dest.clone(), moving);
        true
    });
    widget.add_controller(target);
}

/// Nur im Prüfmodus: `DM_ABLEGEN="QUELLE|QUELLE>ZIEL[,verschieben]"` legt nach einer Sekunde ab, als wäre
/// es gezogen worden (Pfade oder URIs).
pub fn test_drop(window: &impl IsA<gtk::Window>) {
    let Some(spec) = crate::fileops::test_env("DM_ABLEGEN") else { return };
    let (spec, moving) = match spec.strip_suffix(",verschieben") {
        Some(s) => (s.to_string(), true),
        None => (spec, false),
    };
    let Some((src, dest)) = spec.split_once('>') else { return };
    let uris: Vec<String> = src.split('|').map(|s| gio::File::for_commandline_arg(s).uri().to_string()).collect();
    let dest = gio::File::for_commandline_arg(dest);
    let w: gtk::Widget = window.upcast_ref::<gtk::Window>().clone().upcast();
    glib::timeout_add_local_once(std::time::Duration::from_millis(1000), move || {
        start_drag(uris.clone());
        let ok = allowed(&dest);
        end_drag();
        eprintln!("Ablegen nach {}: {}", dest.parse_name(), if ok { "erlaubt" } else { "nicht erlaubt" });
        if ok {
            deliver(&w, uris, dest, moving);
        }
    });
}

/// Ablegeziel, dessen Ordner von der Stelle abhängt (Liste: Ordnerzeile oder angezeigter Ordner).
/// `resolve(x, y)` liefert den Zielordner und das hervorzuhebende Widget.
pub fn dynamic_target(
    widget: &impl IsA<gtk::Widget>,
    resolve: impl Fn(f64, f64) -> Option<(gio::File, gtk::Widget)> + 'static,
) {
    let target = gtk::DropTarget::new(gdk::FileList::static_type(), gdk::DragAction::COPY | gdk::DragAction::MOVE);
    target.set_preload(true);
    let resolve = Rc::new(resolve);
    let lit: Rc<RefCell<Option<gtk::Widget>>> = Rc::default();
    let highlight = {
        let lit = lit.clone();
        move |w: Option<gtk::Widget>| {
            let mut cur = lit.borrow_mut();
            if cur.as_ref() == w.as_ref() {
                return;
            }
            if let Some(old) = cur.take() {
                old.remove_css_class("dm-drop");
            }
            if let Some(new) = &w {
                new.add_css_class("dm-drop");
            }
            *cur = w;
        }
    };
    let motion = {
        let (resolve, highlight) = (resolve.clone(), highlight.clone());
        move |t: &gtk::DropTarget, x: f64, y: f64| -> gdk::DragAction {
            match resolve(x, y) {
                Some((dest, w)) => match choose(t, &dest) {
                    Some(a) => {
                        highlight(Some(w));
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
    // Nur im Prüfmodus: `DM_ABLEGEN_AN="x,y"` zeigt, wohin dort abgelegt würde (Hervorhebung, Ausgabe)
    if let Some((x, y)) = crate::fileops::test_env("DM_ABLEGEN_AN")
        .and_then(|v| v.split_once(',').and_then(|(x, y)| Some((x.trim().parse::<f64>().ok()?, y.trim().parse::<f64>().ok()?))))
    {
        let (resolve, highlight) = (resolve.clone(), highlight.clone());
        glib::timeout_add_local_once(std::time::Duration::from_millis(1200), move || {
            if let Some((dest, w)) = resolve(x, y) {
                eprintln!("Ablegen bei {x},{y}: {} ({})", dest.parse_name(), w.css_name());
                highlight(Some(w));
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
        let moving = final_moving(t, &uris, &dest);
        deliver(&w, uris, dest, moving);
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
