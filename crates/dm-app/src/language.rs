//! Sprache der Oberfläche (Phase 8). Sie wird einmal beim Start festgelegt, vor GTK: dann wechseln auch die Texte aus GTK und
//! GIO und die Dateiarten („JPEG-Bild“) mit. Das geht über die Umgebungsvariable `LANGUAGE`; Programme, die openfileman
//! startet, bekommen wieder die ursprüngliche.

use std::ffi::OsString;
use std::process::Command;
use std::sync::OnceLock;

use gtk::prelude::*;
use gtk::{gdk, glib};

/// Solange der englische Katalog nicht vollständig ist (bis 8.4), bleibt die Oberfläche bei allen deutsch. Englisch
/// zeigt dann nur die Prüfhilfe `DM_SPRACHE=en`.
const ENGLISH_READY: bool = false;

const VARIABLE: &str = "LANGUAGE";

/// `LANGUAGE` vor der Umstellung; leer, solange nichts umgestellt ist
static BEFORE: OnceLock<Option<OsString>> = OnceLock::new();

/// Als Erstes im Programm aufrufen, solange es nur einen Faden gibt.
pub fn start() {
    let wish = match std::env::var("DM_SPRACHE") {
        Ok(w) => w,
        Err(_) if ENGLISH_READY => crate::settings::get().language,
        Err(_) => return,
    };
    let system: Vec<String> = glib::language_names().iter().map(|n| n.to_string()).collect();
    let lang = dm_i18n::choose(&wish, system.iter().map(String::as_str));
    dm_i18n::init(lang);
    if system.first().and_then(|n| dm_i18n::Lang::from_tag(n)) != Some(lang) {
        let _ = BEFORE.set(std::env::var_os(VARIABLE));
        // Sicher: steht am Anfang von main, es läuft noch kein zweiter Faden
        unsafe { std::env::set_var(VARIABLE, lang.id()) };
    }
}

/// Umgebung eines Programms, das openfileman startet, zurückstellen.
pub fn restore(cmd: &mut Command) {
    match BEFORE.get() {
        Some(Some(v)) => drop(cmd.env(VARIABLE, v)),
        Some(None) => drop(cmd.env_remove(VARIABLE)),
        None => (),
    }
}

/// Wie `app_launch_context` der Anzeige, mit der Sprache des Nutzers.
pub fn launch_context(widget: &impl IsA<gtk::Widget>) -> gdk::AppLaunchContext {
    let ctx = WidgetExt::display(widget).app_launch_context();
    match BEFORE.get() {
        Some(Some(v)) => ctx.setenv(VARIABLE, v),
        Some(None) => ctx.unsetenv(VARIABLE),
        None => (),
    }
    ctx
}
