//! Farbige Dateisymbole wie im Entwurf (Ordner gefüllt, Dateien als Blatt mit Zeichen je Dateiart) und
//! Strichsymbole, die das Symbolthema nicht hat. Als SVG erzeugt und je Farbschema einmal zwischengespeichert.

use std::cell::RefCell;
use std::collections::HashMap;

use dm_core::Category;
use gtk::{gdk, glib};

const FOLDER: &str = "M2.5 6.5A1.5 1.5 0 0 1 4 5h5l2 2h9A1.5 1.5 0 0 1 21.5 8.5v10A1.5 1.5 0 0 1 20 20H4a1.5 1.5 0 0 1-1.5-1.5z";
const SHEET: &str = "M6 2.5h8l4.5 4.5v14.5H6z";
const LINES: &str = "M9 12h6M9 15h6M9 18h4";

/// Strichsymbol „Filter“ (Trichter); fehlt im Adwaita-Symbolthema.
pub const FUNNEL: &str = "M4 5h16l-6 8v6l-4-2v-4z";
/// Winkel zwischen den Teilen der Pfadleiste.
pub const CHEVRON: &str = "M9 6l6 6-6 6";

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
