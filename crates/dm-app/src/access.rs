//! Bedienbarkeit (7.5): Namen und Ansagen für Vorleseprogramme, hoher Kontrast, Maße, die mit der Schrift wachsen.

use adw::prelude::*;
use gtk::{gdk, glib};

/// Stilregeln laden; die für hohen Kontrast nur, solange er eingestellt ist.
pub fn load_css() {
    let Some(display) = gdk::Display::default() else { return };
    // Eigene Pfeile für Menüknöpfe und Spalten: die der Themen sehen überall anders aus
    let icons = glib::Bytes::from_static(include_bytes!(concat!(env!("OUT_DIR"), "/icons.gresource")));
    if let Ok(r) = gtk::gio::Resource::from_data(&icons) {
        gtk::gio::resources_register(&r);
        gtk::IconTheme::for_display(&display).add_resource_path("/io/github/tomcslk/openfileman/icons");
    }
    let base = gtk::CssProvider::new();
    base.load_from_string(include_str!("style.css"));
    gtk::style_context_add_provider_for_display(&display, &base, gtk::STYLE_PROVIDER_PRIORITY_APPLICATION);
    let contrast = gtk::CssProvider::new();
    gtk::style_context_add_provider_for_display(&display, &contrast, gtk::STYLE_PROVIDER_PRIORITY_APPLICATION + 1);
    let apply = move |m: &adw::StyleManager| {
        contrast.load_from_string(if m.is_high_contrast() { include_str!("kontrast.css") } else { "" });
    };
    let manager = adw::StyleManager::default();
    apply(&manager);
    manager.connect_high_contrast_notify(apply);
}

/// Auswahlzeilen von libadwaita setzen ihren Pfeil im Programm, nicht über Stilregeln: gegen unseren tauschen.
pub fn combo_arrow(row: &adw::ComboRow) {
    fn swap(w: &gtk::Widget) {
        if let Some(i) = w.downcast_ref::<gtk::Image>()
            && i.icon_name().is_some_and(|n| n.ends_with("down-symbolic"))
        {
            i.set_icon_name(Some("openfileman-down-symbolic"));
            i.set_pixel_size(12);
        }
        let mut c = w.first_child();
        while let Some(w) = c {
            swap(&w);
            c = w.next_sibling();
        }
    }
    swap(row.upcast_ref());
}

/// Überschrift der zuletzt angefügten Spalte rechtsbündig wie ihre Zahlen, der Sortierpfeil davor.
pub fn numeric_title(view: &gtk::ColumnView) {
    let Some(title) = view.first_child().and_then(|h| h.last_child()) else { return };
    title.add_css_class("dm-num");
    if let Some(b) = title.first_child().and_downcast::<gtk::Box>() {
        b.set_halign(gtk::Align::End);
        if let (Some(text), Some(arrow)) = (b.first_child(), b.last_child())
            && text != arrow
        {
            b.reorder_child_after(&text, Some(&arrow));
        }
    }
}

/// Wie viel größer als üblich die Schrift eingestellt ist (GNOME: „Große Schrift“ 1,25, mit Optimierungen auch mehr).
pub fn text_scale() -> f64 {
    let dpi = gtk::Settings::default().map_or(0, |s| s.gtk_xft_dpi());
    if dpi <= 0 { 1.0 } else { (f64::from(dpi) / 1024.0 / 96.0).clamp(1.0, 3.0) }
}

/// Breite, die Text fasst und deshalb mit der Schrift wachsen muss.
pub fn scaled(px: i32) -> i32 {
    (f64::from(px) * text_scale()).round() as i32
}

/// `f` gleich und bei jeder Änderung der Schriftgröße, solange es `owner` gibt.
pub fn on_text_scale<T: IsA<glib::Object>>(owner: &T, f: impl Fn(&T) + 'static) {
    f(owner);
    let Some(settings) = gtk::Settings::default() else { return };
    let weak = owner.downgrade();
    let id = settings.connect_gtk_xft_dpi_notify(move |_| {
        if let Some(o) = weak.upgrade() {
            f(&o);
        }
    });
    let id = std::cell::Cell::new(Some(id));
    let _ = owner.add_weak_ref_notify_local(move || {
        if let Some(id) = id.take() {
            settings.disconnect(id);
        }
    });
}

/// Name für Vorleseprogramme. Ein Kürzel in Klammern am Ende („Kopieren (Strg+C)“) bleibt dem Hinweistext.
pub fn name(w: &impl IsA<gtk::Accessible>, text: &str) {
    w.update_property(&[gtk::accessible::Property::Label(without_shortcut(text))]);
}

fn without_shortcut(text: &str) -> &str {
    match text.rfind(" (") {
        Some(i) if i > 0 && text.ends_with(')') => &text[..i],
        _ => text,
    }
}

/// Spaltenansicht benennen; den Fokus hat dort die Liste darin.
pub fn name_columns(view: &gtk::ColumnView, text: &str) {
    name(view, text);
    let mut c = view.first_child();
    while let Some(w) = c {
        if w.is::<gtk::ListView>() {
            name(&w, text);
        }
        c = w.next_sibling();
    }
}

/// Hinweis am unteren Rand zeigen und ansagen (libadwaita 1.5 sagt ihn nicht selbst an).
pub fn toast(overlay: &adw::ToastOverlay, toast: adw::Toast) {
    if let Some(text) = toast.title() {
        say(overlay, &text);
    }
    // Sonst gälte der Text als Auszeichnung, und ein Name mit „&“ ließe den Hinweis leer
    toast.set_use_markup(false);
    overlay.add_toast(toast);
}

/// Vorleseprogramme `text` ansagen lassen.
pub fn say(w: &impl IsA<gtk::Widget>, text: &str) {
    // Vom Fenster aus: das kennt jedes Vorleseprogramm. Von einem Teil darin, den es noch nicht gelesen hat, schickt GTK nichts
    let from = w.root().map_or_else(|| w.clone().upcast::<gtk::Widget>(), |r| r.upcast());
    // Nur mit AT-SPI: ohne den Dienst (kein Sitzungsbus) stürzt GTK 4.14 in `announce` ab, mit GTK_A11Y=none gibt es
    // nicht einmal einen Kontext
    let off = std::env::var_os("GTK_A11Y").is_some_and(|v| v == "none");
    if !off && from.at_context().type_().name() == "GtkAtSpiContext" {
        from.announce(text, gtk::AccessibleAnnouncementPriority::Medium);
    }
}

#[cfg(test)]
mod tests {
    use super::without_shortcut;

    #[test]
    fn name_ohne_kuerzel() {
        assert_eq!(without_shortcut("Kopieren (Strg+C)"), "Kopieren");
        assert_eq!(without_shortcut("Verkleinern (−)"), "Verkleinern");
        assert_eq!(without_shortcut("Einpassen"), "Einpassen");
        assert_eq!(without_shortcut("(leer)"), "(leer)");
    }
}
