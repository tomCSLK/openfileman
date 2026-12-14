//! Region des Systems: Schreibweise von Datum, Uhrzeit und Zahlen und die Reihenfolge der Namen (`sort.rs`). Sie richten sich nach
//! `LC_TIME`, `LC_NUMERIC` und `LC_COLLATE`, nicht nach der Sprache der Oberfläche (`dm-i18n`).

use std::ffi::{CStr, c_char};
use std::sync::OnceLock;

use gio::glib;

/// Region übernehmen. Als Erstes im Programm, solange es nur einen Faden gibt; GTK macht dasselbe erst beim Start der Oberfläche.
pub fn init() {
    // Sicher: ein Faden, und die Texte aus localeconv werden gleich kopiert
    let (thousands, decimal) = unsafe {
        libc::setlocale(libc::LC_ALL, c"".as_ptr());
        let l = &*libc::localeconv();
        (copy(l.thousands_sep), copy(l.decimal_point))
    };
    dm_i18n::set_region(&thousands, &decimal);
}

/// # Safety
/// `p` ist null oder zeigt auf einen Text mit 0 am Ende.
unsafe fn copy(p: *const c_char) -> String {
    if p.is_null() { String::new() } else { unsafe { CStr::from_ptr(p) }.to_string_lossy().into_owned() }
}

/// „03.11.2026“
pub fn date(t: &glib::DateTime) -> String {
    static FORMAT: OnceLock<String> = OnceLock::new();
    text(t, FORMAT.get_or_init(|| date_format(&info(libc::D_FMT))))
}

/// „14:02“, je nach Region auch „2:02 PM“
pub fn time(t: &glib::DateTime) -> String {
    static FORMAT: OnceLock<&str> = OnceLock::new();
    text(t, FORMAT.get_or_init(|| time_format(&info(libc::T_FMT))))
}

fn text(t: &glib::DateTime, format: &str) -> String {
    t.format(format).map(|s| s.to_string()).unwrap_or_default()
}

fn info(item: libc::nl_item) -> String {
    // Sicher: der Text wird gleich kopiert, und nach `init` ändert niemand mehr die Region
    unsafe { copy(libc::nl_langinfo(item)) }
}

/// Das Jahr immer vierstellig: 03/11/26 sagt nicht, was davon das Jahr ist.
fn date_format(region: &str) -> String {
    if region.is_empty() {
        return "%Y-%m-%d".into();
    }
    region.replace("%y", "%Y").replace("%D", "%m/%d/%Y")
}

/// Ohne Sekunden; zwölf Stunden nur, wo die Region so zählt.
fn time_format(region: &str) -> &'static str {
    if ["%r", "%I", "%p", "%l"].iter().any(|f| region.contains(f)) { "%-I:%M %p" } else { "%H:%M" }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn schreibweisen() {
        let t = glib::DateTime::from_local(2026, 11, 3, 14, 2, 0.0).unwrap();
        let date = |f: &str| text(&t, &date_format(f));
        assert_eq!(date("%d.%m.%Y"), "03.11.2026");
        assert_eq!(date("%d/%m/%y"), "03/11/2026");
        assert_eq!(text(&t, time_format("%T")), "14:02");
        assert_eq!(text(&t, time_format("%r")).replace('\u{202f}', " ").to_uppercase(), "2:02 PM");
    }
}
