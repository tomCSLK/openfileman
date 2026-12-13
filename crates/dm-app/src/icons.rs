//! Farbige Dateisymbole wie im Entwurf (Ordner gefüllt, Dateien als Blatt mit Zeichen je Dateiart) und
//! Strichsymbole, die das Symbolthema nicht hat. Als SVG erzeugt und je Farbschema einmal zwischengespeichert.

use std::cell::RefCell;
use std::collections::HashMap;

use dm_core::Category;
use gtk::prelude::*;
use gtk::{gdk, glib};

const FOLDER: &str = "M2.5 6.5A1.5 1.5 0 0 1 4 5h5l2 2h9A1.5 1.5 0 0 1 21.5 8.5v10A1.5 1.5 0 0 1 20 20H4a1.5 1.5 0 0 1-1.5-1.5z";
const SHEET: &str = "M6 2.5h8l4.5 4.5v14.5H6z";
const LINES: &str = "M9 12h6M9 15h6M9 18h4";

/// Winkel zwischen den Teilen der Pfadleiste.
pub const CHEVRON: &str = "M9 6l6 6-6 6";

/// Strichzeichnungen der Menüs und der Schnellansicht, Formen aus dem Entwurf (Tafel „Kontextmenü“ und
/// „Schnellansicht“); was dort fehlt (Einbinden, Auswerfen …), im selben Stil.
pub mod draw {
    pub const CUT: &str = "M8.5 8.5L20 20M8.5 15.5L20 4M6 9a3 3 0 1 0 0-6 3 3 0 0 0 0 6zM6 21a3 3 0 1 0 0-6 3 3 0 0 0 0 6z";
    pub const COPY: &str = "M8 8h12v12H8zM4 16V4h12";
    pub const RENAME: &str = "M4 20h4L19 9l-4-4L4 16zM14 6l4 4";
    pub const TRASH: &str = "M4 7h16M9 7V4h6v3M6 7l1 13h10l1-13";
    pub const OPEN: &str = "M14 4h6v6M20 4l-9 9M18 14v6H4V6h6";
    pub const APPS: &str = "M4 4h7v7H4zM13 4h7v7h-7zM4 13h7v7H4zM13 13h7v7h-7z";
    pub const TAB: &str = "M3 6h18v14H3zM3 10h18M8 6V3h8v3";
    pub const TERMINAL: &str = "M4 5h16v14H4zM8 10l3 2-3 2M13 15h4";
    pub const LINK: &str = "M10 14a4 4 0 0 0 5.7 0l3-3a4 4 0 0 0-5.7-5.7l-1 1M14 10a4 4 0 0 0-5.7 0l-3 3a4 4 0 0 0 5.7 5.7l1-1";
    pub const OTHER_PANE: &str = "M3 4h18v16H3zM12 4v16M6 12h4M8 10l2 2-2 2";
    pub const COMPRESS: &str = "M3 4h18v4H3zM5 8v12h14V8M10 12h4";
    pub const EXTRACT: &str = "M3 4h18v4H3zM5 8v12h14V8M12 17.5v-6M9.5 14l2.5-2.5 2.5 2.5";
    pub const DUPLICATE: &str = "M8 8h12v12H8zM4 16V4h12M14 11v6M11 14h6";
    /// Datei mit gebogenem Pfeil (Verknüpfung)
    pub const SYMLINK: &str = "M6 3h8l4 4v14H6zM9 17a4 4 0 0 1 4-4h2M13 10.5l2.5 2.5-2.5 2.5";
    pub const FILE: &str = "M6 3h8l4 4v14H6zM14 3v4h4";
    pub const TEMPLATE: &str = "M6 3h8l4 4v14H6zM9 11h6M9 14h6M9 17h4";
    pub const INFO: &str = "M12 21a9 9 0 1 0 0-18 9 9 0 0 0 0 18zM12 11v6M12 7h.01";
    pub const EYE: &str = "M2 12s4-7 10-7 10 7 10 7-4 7-10 7S2 12 2 12zM12 15a3 3 0 1 0 0-6 3 3 0 0 0 0 6z";
    /// Wiederherstellen (Papierkorb)
    pub const RESTORE: &str = "M9 14L4 9l5-5M4 9h10a6 6 0 0 1 0 12h-3";
    pub const PLAY: &str = "M7 4.5v15l12-7.5z";
    pub const BACK: &str = "M15 18l-6-6 6-6";
    pub const FORWARD: &str = super::CHEVRON;
    pub const NEW_FOLDER: &str = "M3 6h6l2 2h10v11H3zM12 11v5M9.5 13.5h5";
    pub const NEW_FILE: &str = "M6 3h8l4 4v14H6zM12 11v6M9 14h6";
    pub const PASTE: &str = "M9 3h6v3H9zM7 5H5v16h14V5h-2";
    pub const FOLDER: &str = "M3 6h6l2 2h10v11H3z";
    pub const SERVER: &str = "M4 4h16v6H4zM4 14h16v6H4zM8 7h.01M8 17h.01";
    pub const DISK: &str = "M3 13h18v6H3zM5 13l2-8h10l2 8M17 16h.01";
    pub const EJECT: &str = "M12 5l7 9H5zM5 19h14";
    pub const PLUS: &str = "M12 5v14M5 12h14";
    pub const MINUS: &str = "M5 12h14";
    pub const CLOSE: &str = "M6 6l12 12M18 6L6 18";
    pub const FULLSCREEN: &str = "M4 9V4h5M20 9V4h-5M4 15v5h5M20 15v5h-5";
    pub const TURN_LEFT: &str = "M4 11a8 8 0 1 1 2.3 5.7M4 4v7h7";
    pub const TURN_RIGHT: &str = "M20 11a8 8 0 1 0-2.3 5.7M20 4v7h-7";
    // Kopfleiste
    pub const SIDEBAR: &str = "M3 4h18v16H3zM9 4v16";
    pub const UP: &str = "M12 19V5M5 12l7-7 7 7";
    pub const RELOAD: &str = TURN_RIGHT;
    pub const MENU: &str = "M4 6h16M4 12h16M4 18h16";
    pub const HOME: &str = "M3 11l9-7 9 7M5 10v10h14V10";
    pub const RECENT: &str = "M12 21a9 9 0 1 0 0-18 9 9 0 0 0 0 18zM12 7v5l3 2";
    // Befehlsleiste
    pub const DOWN: &str = "M6 9l6 6 6-6";
    pub const SORT: &str = "M7 4v16M3 16l4 4 4-4M17 20V4M13 8l4-4 4 4";
    pub const FILTER: &str = "M4 5h16l-6 8v6l-4-2v-4z";
    pub const DETAILS: &str = "M8 6h13M8 12h13M8 18h13M3 6h.01M3 12h.01M3 18h.01";
    pub const LIST: &str = "M4 6h6M4 12h6M4 18h6M14 6h6M14 12h6M14 18h6";
    pub const PREVIEW: &str = "M3 4h18v16H3zM15 4v16";
    pub const SLIDERS: &str = "M4 7h10M18 7h2M4 17h4M12 17h8M16 5v4M10 15v4";
    pub const SEARCH: &str = "M11 4a7 7 0 1 0 0 14 7 7 0 0 0 0-14zM20 20l-4-4";
    pub const SPLIT: &str = "M3 4h18v16H3zM12 4v16";
}

fn style(c: Category) -> (&'static str, &'static str) {
    use Category as C;
    match c {
        C::Folder => ("#5294e2", ""),
        C::Image => ("#9141ac", "M8.5 18l2.5-3 2 2 2.5-3"),
        C::Audio => ("#c64600", "M11 18v-5l3-1v5"),
        C::Video => ("#e01b24", "M10.5 12.5v5l4-2.5z"),
        C::Pdf => ("#c01c28", LINES),
        C::Document => ("#1c71d8", LINES),
        C::Spreadsheet => ("#26a269", "M9 11h6v7H9zM9 14.5h6M12 11v7"),
        C::Presentation => ("#e66100", "M9 11.5h6v4.5H9zM12 16v2"),
        C::Markdown => ("#2190a4", "M8.5 17v-4l1.75 2 1.75-2v4M14 13v4M12.5 15.5l1.5 1.5 1.5-1.5"),
        C::Text => ("#77767b", LINES),
        C::Archive => ("#986a44", "M12 9v1.5M12 12v1.5M12 15v1.5"),
        C::Other => ("#77767b", ""),
    }
}

fn mix(a: &str, b: &str, t: f64) -> String {
    let p = |h: &str| [1, 3, 5].map(|i| u8::from_str_radix(&h[i..i + 2], 16).unwrap_or(0) as f64);
    let (x, y) = (p(a), p(b));
    let c: Vec<String> = (0..3).map(|i| format!("{:02x}", (x[i] * (1.0 - t) + y[i] * t).round() as u8)).collect();
    format!("#{}", c.concat())
}

fn texture(svg: String) -> Option<gdk::Texture> {
    gdk::Texture::from_bytes(&glib::Bytes::from_owned(svg.into_bytes())).ok()
}

thread_local! {
    static FILES: RefCell<HashMap<(Category, bool, u32), Option<gdk::Texture>>> = RefCell::new(HashMap::new());
    static LINE: RefCell<HashMap<(&'static str, String), Option<gdk::Texture>>> = RefCell::new(HashMap::new());
}

/// Symbol einer Dateiart, gezeichnet in 36 px (für 18 px bei doppelter Auflösung scharf).
pub fn file(category: Category, dark: bool) -> Option<gdk::Texture> {
    file_sized(category, dark, 36)
}

/// Symbol einer Dateiart, gezeichnet in `px` Pixeln (Vorschaubereich: groß).
pub fn file_sized(category: Category, dark: bool, px: u32) -> Option<gdk::Texture> {
    FILES.with(|m| {
        m.borrow_mut()
            .entry((category, dark, px))
            .or_insert_with(|| {
                let (color, glyph) = style(category);
                let svg = if category == Category::Folder {
                    let fill = if dark { "#4f8fdc" } else { color };
                    format!(r#"<svg xmlns="http://www.w3.org/2000/svg" width="{px}" height="{px}" viewBox="0 0 24 24"><path d="{FOLDER}" fill="{fill}"/></svg>"#)
                } else {
                    let stroke = if dark { mix(color, "#ffffff", 0.25) } else { color.to_string() };
                    let tint = if dark { mix("#1e1e1e", color, 0.25) } else { mix("#ffffff", color, 0.12) };
                    let glyph_fill = if category == Category::Video { stroke.as_str() } else { "none" };
                    format!(
                        r#"<svg xmlns="http://www.w3.org/2000/svg" width="{px}" height="{px}" viewBox="0 0 24 24"><path d="{SHEET}" fill="{tint}" stroke="{stroke}" stroke-width="1.5" stroke-linejoin="round"/><path d="{glyph}" fill="{glyph_fill}" stroke="{stroke}" stroke-width="1.6" stroke-linecap="round" stroke-linejoin="round"/></svg>"#
                    )
                };
                texture(svg)
            })
            .clone()
    })
}

/// Strichsymbol in der Textfarbe des Farbschemas (16 px, gezeichnet in 32 px).
pub fn line(path: &'static str, dark: bool) -> Option<gdk::Texture> {
    stroke(path, if dark { "#f0f0f2" } else { "#2e2e33" }, 32)
}

/// Strichsymbol in einer festen Farbe, gezeichnet in `px` Pixeln (für die halbe Größe bei doppelter Auflösung).
pub fn stroke(path: &'static str, color: &str, px: u32) -> Option<gdk::Texture> {
    LINE.with(|m| {
        m.borrow_mut()
            .entry((path, format!("{color}@{px}")))
            .or_insert_with(|| {
                texture(format!(
                    r#"<svg xmlns="http://www.w3.org/2000/svg" width="{px}" height="{px}" viewBox="0 0 24 24"><path d="{path}" fill="none" stroke="{color}" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round"/></svg>"#
                ))
            })
            .clone()
    })
}

// ─── Strichsymbol als Widget ───────────────────────────────────────────────────────────────────────

mod imp {
    use std::cell::{Cell, RefCell};

    use gtk::subclass::prelude::*;
    use gtk::gsk;

    use super::*;

    /// Zeichnet einen Pfad (24 × 24) in der Textfarbe, folgt also Farbschema, Hervorhebung und „ausgegraut“.
    #[derive(Default)]
    pub struct LineIcon {
        pub path: RefCell<Option<gsk::Path>>,
        pub size: Cell<i32>,
        pub width: Cell<f32>,
    }

    #[glib::object_subclass]
    impl ObjectSubclass for LineIcon {
        const NAME: &'static str = "DmLineIcon";
        type Type = super::LineIcon;
        type ParentType = gtk::Widget;
    }

    impl ObjectImpl for LineIcon {}

    impl WidgetImpl for LineIcon {
        fn measure(&self, _: gtk::Orientation, _: i32) -> (i32, i32, i32, i32) {
            (self.size.get(), self.size.get(), -1, -1)
        }

        fn snapshot(&self, snapshot: &gtk::Snapshot) {
            let path = self.path.borrow();
            let Some(path) = path.as_ref() else { return };
            let w = self.obj();
            let size = self.size.get() as f32;
            let at = |space: i32| ((space as f32 - size) / 2.0).round();
            snapshot.save();
            snapshot.translate(&gtk::graphene::Point::new(at(w.width()), at(w.height())));
            snapshot.scale(size / 24.0, size / 24.0);
            let stroke = gsk::Stroke::new(self.width.get());
            stroke.set_line_cap(gsk::LineCap::Round);
            stroke.set_line_join(gsk::LineJoin::Round);
            snapshot.append_stroke(path, &stroke, &w.color());
            snapshot.restore();
        }
    }
}

glib::wrapper! {
    pub struct LineIcon(ObjectSubclass<imp::LineIcon>) @extends gtk::Widget, @implements gtk::Accessible, gtk::Buildable, gtk::ConstraintTarget;
}

/// Strichsymbol in `size` Pixeln mit der Strichstärke `width` (bezogen auf 24 × 24); ein leerer Pfad hält nur
/// den Platz frei.
pub fn widget(path: &str, size: i32, width: f32) -> LineIcon {
    use gtk::subclass::prelude::ObjectSubclassIsExt;
    let w: LineIcon = glib::Object::builder().property("accessible-role", gtk::AccessibleRole::Presentation).build();
    w.imp().size.set(size);
    w.imp().width.set(width);
    w.set_path(path);
    w
}

impl LineIcon {
    pub fn set_path(&self, path: &str) {
        use gtk::subclass::prelude::ObjectSubclassIsExt;
        self.imp().path.replace(if path.is_empty() { None } else { gtk::gsk::Path::parse(path).ok() });
        self.queue_draw();
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn paths_are_readable() {
        use super::draw::*;
        for p in [
            CUT, COPY, RENAME, TRASH, OPEN, APPS, TAB, TERMINAL, LINK, OTHER_PANE, COMPRESS, EXTRACT, INFO, PLAY, BACK, FORWARD,
            DUPLICATE, SYMLINK, FILE, TEMPLATE, NEW_FOLDER, NEW_FILE, PASTE, FOLDER, SERVER, DISK, EJECT, PLUS, MINUS, CLOSE, FULLSCREEN, TURN_LEFT, TURN_RIGHT,
            SIDEBAR, UP, RELOAD, MENU, HOME, RECENT, DOWN, SORT, FILTER, DETAILS, LIST, PREVIEW, SPLIT, SLIDERS, SEARCH,
        ] {
            assert!(gtk::gsk::Path::parse(p).is_ok(), "{p}");
        }
    }
}
