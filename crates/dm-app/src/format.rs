//! Anzeige von Größe, Datum und Typ.

use std::cell::RefCell;
use std::collections::HashMap;

use dm_i18n::tr;
use gtk::{gio, glib};

pub fn size(entry: &dm_core::Entry) -> String {
    if entry.is_dir() { String::new() } else { glib::format_size(entry.size).to_string() }
}

pub enum Day {
    Today,
    Yesterday,
    /// „03.11.2026“
    Date(String),
}

/// Tag und Uhrzeit („14:02“) in Ortszeit.
pub fn when(mtime: i64) -> Option<(Day, String)> {
    if mtime <= 0 {
        return None;
    }
    let (Ok(t), Ok(now)) = (glib::DateTime::from_unix_local(mtime), glib::DateTime::now_local()) else { return None };
    let day = |d: &glib::DateTime| d.ymd();
    let time = t.format("%H:%M").map(|s| s.to_string()).unwrap_or_default();
    let day = if day(&t) == day(&now) {
        Day::Today
    } else if now.add_days(-1).is_ok_and(|y| day(&y) == day(&t)) {
        Day::Yesterday
    } else {
        Day::Date(t.format("%d.%m.%Y").map(|s| s.to_string()).unwrap_or_default())
    };
    Some((day, time))
}

/// „Heute 14:02“, „Gestern 09:15“, sonst „03.11.2026 17:40“ (Ortszeit).
pub fn modified(mtime: i64) -> String {
    match when(mtime) {
        Some((Day::Today, time)) => tr!("date-today", time = time),
        Some((Day::Yesterday, time)) => tr!("date-yesterday", time = time),
        Some((Day::Date(date), time)) => format!("{date} {time}"),
        None => String::new(),
    }
}

/// Papierkorb: Ordner, aus dem ein Eintrag stammt („~/Dokumente/Verein“, „USB-Stick/Belege“).
pub fn origin(entry: &dm_core::Entry) -> String {
    let Some(dir) = entry.trashed.as_ref().and_then(|t| t.from.parent()) else { return String::new() };
    let home = glib::home_dir();
    if let Ok(rest) = dir.strip_prefix(&home) {
        return if rest.as_os_str().is_empty() { "~".into() } else { format!("~/{}", rest.display()) };
    }
    // Eingesteckte Datenträger: /media/NAME/… bzw. /run/media/NAME/…, ohne den Teil davor
    let user = glib::user_name();
    for base in ["/media", "/run/media"] {
        if let Ok(rest) = dir.strip_prefix(std::path::Path::new(base).join(&user))
            && !rest.as_os_str().is_empty()
        {
            return rest.display().to_string();
        }
    }
    dir.display().to_string()
}

/// Papierkorb: wann gelöscht.
pub fn deleted(entry: &dm_core::Entry) -> String {
    entry.trashed.as_ref().map(|t| modified(t.when)).unwrap_or_default()
}

thread_local! {
    static DESCRIPTIONS: RefCell<HashMap<String, String>> = RefCell::new(HashMap::new());
}

/// Beschreibung des MIME-Typs („PNG-Bild“), je Typ einmal nachgeschlagen.
pub fn kind(entry: &dm_core::Entry) -> String {
    DESCRIPTIONS.with(|d| {
        d.borrow_mut()
            .entry(entry.content_type.clone())
            .or_insert_with(|| gio::content_type_get_description(&entry.content_type).to_string())
            .clone()
    })
}
