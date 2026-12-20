//! Namen auf dem D-Bus halten und beobachten (12.1).
//!
//! Wie `gio::bus_own_name_on_connection` und `gio::bus_watch_name_on_connection`, nur ohne deren Absturz: Endet der Bus (Abmelden),
//! meldet GLib „Name verloren“ bzw. „verschwunden“ ohne Verbindung, und gio 0.22 bricht beim Auslesen der fehlenden Verbindung das
//! ganze Programm ab. Hier liest niemand die Angaben aus. `gio::bus_own_name` käme damit zurecht, meldet sich aber erst an, wenn
//! die Hauptschleife läuft, und das ist für „Im Ordner anzeigen“ zu spät (siehe `service.rs`).

use gtk::glib::translate::{IntoGlib, ToGlibPtr};
use gtk::{gio, glib};

/// Gehaltener Name; ohne [`Owned::release`] bleibt er bis zum Ende des Programms.
pub struct Owned(u32);

impl Owned {
    pub fn release(self) {
        // Sicher: die Nummer stammt aus `own` und wird nur einmal zurückgegeben
        unsafe { gio::ffi::g_bus_unown_name(self.0) }
    }
}

/// Beobachteter Name; ohne [`Watched::release`] bis zum Ende des Programms.
pub struct Watched(u32);

impl Watched {
    pub fn release(self) {
        // Sicher: wie bei `Owned`
        unsafe { gio::ffi::g_bus_unwatch_name(self.0) }
    }
}

fn closure(f: impl Fn() + 'static) -> glib::Closure {
    glib::Closure::new_local(move |_| {
        f();
        None
    })
}

/// Namen anfordern; die Anfrage geht sofort hinaus. Die Meldungen kommen in der Hauptschleife dieses Fadens.
pub fn own(bus: &gio::DBusConnection, name: &str, flags: gio::BusNameOwnerFlags, acquired: impl Fn() + 'static, lost: impl Fn() + 'static) -> Owned {
    let (acquired, lost) = (closure(acquired), closure(lost));
    // Sicher: gültige Zeiger für die Dauer des Aufrufs, GLib hält Verbindung und Rückrufe danach selbst
    Owned(unsafe {
        gio::ffi::g_bus_own_name_on_connection_with_closures(
            bus.to_glib_none().0,
            name.to_glib_none().0,
            flags.into_glib(),
            acquired.to_glib_none().0,
            lost.to_glib_none().0,
        )
    })
}

/// Melden, wenn `name` verschwindet (oder schon fehlt).
pub fn on_vanished(bus: &gio::DBusConnection, name: &str, vanished: impl Fn() + 'static) -> Watched {
    let (appeared, vanished) = (closure(|| ()), closure(vanished));
    // Sicher: wie bei `own`
    Watched(unsafe {
        gio::ffi::g_bus_watch_name_on_connection_with_closures(
            bus.to_glib_none().0,
            name.to_glib_none().0,
            gio::BusNameWatcherFlags::NONE.into_glib(),
            appeared.to_glib_none().0,
            vanished.to_glib_none().0,
        )
    })
}

#[cfg(test)]
mod tests {
    use std::cell::Cell;
    use std::io::{BufRead, BufReader};
    use std::process::{Command, Stdio};
    use std::rc::Rc;
    use std::time::{Duration, Instant};

    use super::*;

    /// Der Bus endet, während Namen gehalten und beobachtet werden: es kommt die Meldung, kein Absturz.
    #[test]
    fn bus_endet() {
        let mut daemon = Command::new("dbus-daemon")
            .args(["--session", "--nofork", "--print-address"])
            .stdout(Stdio::piped())
            .spawn()
            .expect("dbus-daemon fehlt (Paket dbus-daemon)");
        let mut address = String::new();
        BufReader::new(daemon.stdout.take().unwrap()).read_line(&mut address).unwrap();

        let context = glib::MainContext::new();
        let until = |done: &dyn Fn() -> bool| {
            let start = Instant::now();
            while !done() && start.elapsed() < Duration::from_secs(10) {
                context.iteration(false);
                std::thread::sleep(Duration::from_millis(5));
            }
            done()
        };
        context
            .with_thread_default(|| {
                let flags = gio::DBusConnectionFlags::AUTHENTICATION_CLIENT | gio::DBusConnectionFlags::MESSAGE_BUS_CONNECTION;
                let bus = gio::DBusConnection::for_address_sync(address.trim(), flags, None, gio::Cancellable::NONE).unwrap();
                let [acquired, lost, vanished] = [(); 3].map(|()| Rc::new(Cell::new(false)));
                let set = |c: &Rc<Cell<bool>>| {
                    let c = c.clone();
                    move || c.set(true)
                };
                let name = "io.github.tomcslk.openfileman.Test";
                let owned = own(&bus, name, gio::BusNameOwnerFlags::NONE, set(&acquired), set(&lost));
                assert!(until(&|| acquired.get()), "Name nicht bekommen");
                let watched = on_vanished(&bus, name, set(&vanished));
                // Erst wenn der Name gesehen wurde, ist sein Verschwinden eine Meldung wert
                let settled = Instant::now();
                until(&|| settled.elapsed() > Duration::from_millis(200));
                assert!(!lost.get() && !vanished.get());
                daemon.kill().unwrap();
                daemon.wait().unwrap();
                assert!(until(&|| lost.get() && vanished.get()), "keine Meldung nach dem Ende des Busses");
                owned.release();
                watched.release();
            })
            .unwrap();
    }
}
