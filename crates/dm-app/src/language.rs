//! Sprache der Oberfläche (Phase 8). Sie wird einmal beim Start festgelegt, vor GTK: dann wechseln auch die Texte aus GTK und
//! GIO und die Dateiarten („JPEG-Bild“) mit. Das geht über die Umgebungsvariable `LANGUAGE`; Programme, die openfileman
//! startet, bekommen wieder die ursprüngliche.

use std::ffi::OsString;
use std::process::Command;
use std::sync::OnceLock;

use dm_i18n::Lang;
use gtk::prelude::*;
use gtk::{gdk, glib};

const VARIABLE: &str = "LANGUAGE";

/// `LANGUAGE` vor der Umstellung; leer, solange nichts umgestellt ist
static BEFORE: OnceLock<Option<OsString>> = OnceLock::new();

/// Sprache des Systems, vor der Umstellung ermittelt
static SYSTEM: OnceLock<Lang> = OnceLock::new();

/// Als Erstes im Programm aufrufen, solange es nur einen Faden gibt.
pub fn start() {
    dm_core::region::init();
    let wish = std::env::var("DM_SPRACHE").unwrap_or_else(|_| crate::settings::get().language);
    let names = glib::language_names();
    let system: Vec<&str> = names.iter().map(|n| n.as_str()).collect();
    let _ = SYSTEM.set(dm_i18n::choose("", system.iter().copied()));
    let lang = dm_i18n::choose(&wish, system.iter().copied());
    dm_i18n::init(lang);
    if std::env::var_os("DM_LANGE_TEXTE").is_some() {
        dm_i18n::stretch_all();
    }
    if system.first().and_then(|n| Lang::from_tag(n)) != Some(lang) {
        let _ = BEFORE.set(std::env::var_os(VARIABLE));
        // Sicher: steht am Anfang von main, es läuft noch kein zweiter Faden
        unsafe { std::env::set_var(VARIABLE, lang.id()) };
    }
}

/// Gewünschte Sprache laut Einstellungen; gilt erst nach einem Neustart.
pub fn wanted() -> Lang {
    Lang::from_tag(&crate::settings::get().language).unwrap_or_else(system)
}

/// Sprache ohne eigene Auswahl („Wie das System (Deutsch)“).
pub fn system() -> Lang {
    SYSTEM.get().copied().unwrap_or(Lang::En)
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
