//! Anzeige von Größe, Datum und Typ.

use std::cell::RefCell;
use std::collections::HashMap;

use gtk::{gio, glib};

pub fn size(entry: &dm_core::Entry) -> String {
    if entry.is_dir() { String::new() } else { glib::format_size(entry.size).to_string() }
}

/// „Heute 14:02“, „Gestern 09:15“, sonst „03.11.2026 17:40“ (Ortszeit).
pub fn modified(mtime: i64) -> String {
    if mtime <= 0 {
        return String::new();
    }
    let (Ok(t), Ok(now)) = (glib::DateTime::from_unix_local(mtime), glib::DateTime::now_local()) else {
        return String::new();
    };
    let day = |d: &glib::DateTime| d.ymd();
    let time = t.format("%H:%M").map(|s| s.to_string()).unwrap_or_default();
    if day(&t) == day(&now) {
        format!("Heute {time}")
    } else if now.add_days(-1).is_ok_and(|y| day(&y) == day(&t)) {
        format!("Gestern {time}")
    } else {
        t.format("%d.%m.%Y %H:%M").map(|s| s.to_string()).unwrap_or_default()
    }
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
