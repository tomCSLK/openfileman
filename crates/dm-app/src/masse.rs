//! Prüfhilfen `DM_MASSE`: was die Mindestbreite bestimmt (1) und ob die Teile einer Reihe zueinander passen (2).

use adw::prelude::*;
use gtk::graphene::Rect;

fn children(w: &gtk::Widget) -> impl Iterator<Item = gtk::Widget> + use<> {
    let mut next = w.first_child();
    std::iter::from_fn(move || {
        let c = next.take()?;
        next = c.next_sibling();
        Some(c)
    })
}

/// Sichtbare Teile ab 200 px Mindestbreite.
pub fn min_widths(w: &gtk::Widget, depth: usize) {
    let (min, ..) = w.measure(gtk::Orientation::Horizontal, -1);
    if !w.is_visible() || min < 200 {
        return;
    }
    println!("{}{} {:?} min {min}, ist {}", "  ".repeat(depth), w.type_(), w.css_classes().join("."), w.width());
    for c in children(w) {
        min_widths(&c, depth + 1);
    }
}

/// Was man in einem Teil sieht: Texte, Bilder, Schalter, ohne die Abstände ringsum.
fn visible_parts(w: &gtk::Widget, root: &gtk::Widget, out: &mut Vec<Rect>) {
    if !w.is_mapped() || w.opacity() == 0.0 {
        return;
    }
    let empty = w.downcast_ref::<gtk::Label>().is_some_and(|l| l.text().is_empty());
    if w.is::<gtk::Label>() || w.is::<gtk::Image>() || w.is::<gtk::Picture>() || w.is::<gtk::Switch>() || w.is::<gtk::ProgressBar>() || w.is::<gtk::Text>() {
        if let Some(b) = w.compute_bounds(root).filter(|b| !empty && b.width() > 0.0 && b.height() > 0.0) {
            out.push(b);
        }
        return;
    }
    for c in children(w) {
        visible_parts(&c, root, out);
    }
}

fn name(w: &gtk::Widget) -> String {
    let classes = w.css_classes().join(".");
    let text = w.downcast_ref::<gtk::Label>().map(|l| l.text().chars().take(18).collect::<String>()).unwrap_or_default();
    format!("{}{}{}{}", w.type_().name().trim_start_matches("Gtk"), if classes.is_empty() { "" } else { "." }, classes, if text.is_empty() { text } else { format!(" „{text}“") })
}

/// Waagerechte Reihen, deren Teile nicht auf einer Höhe stehen (SCHIEF) oder um 1 bis 4 px verschieden hoch sind (HOEHE).
pub fn rows(w: &gtk::Widget, root: &gtk::Widget) {
    if !w.is_mapped() {
        return;
    }
    let horizontal = w.downcast_ref::<gtk::Box>().is_some_and(|b| b.orientation() == gtk::Orientation::Horizontal) || w.is::<gtk::CenterBox>();
    if horizontal && w.height() < 70 {
        let mut mids = Vec::new();
        let mut heights = Vec::new();
        for c in children(w) {
            let mut parts = Vec::new();
            visible_parts(&c, root, &mut parts);
            let (top, bottom) = parts.iter().fold((f32::MAX, f32::MIN), |(t, b), r| (t.min(r.y()), b.max(r.y() + r.height())));
            if !parts.is_empty() {
                mids.push(((top + bottom) / 2.0, name(&c)));
            }
            // Flächen, die man als solche sieht
            let c2 = if c.is::<gtk::MenuButton>() { c.first_child().unwrap_or(c) } else { c };
            if (c2.is::<gtk::Button>() || c2.is::<gtk::Editable>() || c2.has_css_class("linked") || c2.css_classes().iter().any(|k| k.starts_with("dm-")))
                && c2.is_mapped()
                && let Some(b) = c2.compute_bounds(root)
            {
                heights.push((b.height(), b.y(), name(&c2)));
            }
        }
        let (lo, hi) = mids.iter().fold((f32::MAX, f32::MIN), |(l, h), m| (l.min(m.0), h.max(m.0)));
        if hi - lo >= 1.0 && mids.len() > 1 {
            println!("SCHIEF {:.1} in {}: {}", hi - lo, name(w), mids.iter().map(|m| format!("{:.1} {}", m.0, m.1)).collect::<Vec<_>>().join(" | "));
        }
        let (lo, hi) = heights.iter().fold((f32::MAX, f32::MIN), |(l, h), m| (l.min(m.0), h.max(m.0)));
        if hi - lo >= 1.0 && hi - lo <= 8.0 && heights.len() > 1 {
            println!("HOEHE {:.0} in {}: {}", hi - lo, name(w), heights.iter().map(|m| format!("{:.0}@{:.0} {}", m.0, m.1, m.2)).collect::<Vec<_>>().join(" | "));
        }
    }
    for c in children(w) {
        rows(&c, root);
    }
}
