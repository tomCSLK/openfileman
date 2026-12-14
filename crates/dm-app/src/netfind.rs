//! Server im Netz für die Seitenleiste (Schritt 4b.3): eine Suche für alle Fenster.
//!
//! Gesucht wird wie im Dialog „Mit Server verbinden …“ (WS-Discovery und mDNS, `dm_core::discover`), einmal
//! beim Start und auf Wunsch über „Netz absuchen“. Neue Treffer kommen sofort dazu; was bei einer erneuten
//! Suche nicht mehr antwortet, fällt am Ende heraus. Keine Portprüfung im Subnetz (Entscheidung 2026-12-11).

use std::cell::RefCell;

use dm_core::discover::Found;
use gtk::{gio, glib};

#[derive(Default)]
struct State {
    found: Vec<Found>,
    running: bool,
    /// Mindestens einmal gesucht
    done_once: bool,
    /// Benachrichtigt bei jeder Änderung; `false` meldet sich ab
    listeners: Vec<Box<dyn Fn() -> bool>>,
}

thread_local! {
    static STATE: RefCell<State> = RefCell::new(State::default());
}

/// Bisher gefundene Server.
pub fn found() -> Vec<Found> {
    STATE.with(|s| s.borrow().found.clone())
}

/// Suche läuft gerade.
pub fn running() -> bool {
    STATE.with(|s| s.borrow().running)
}

/// Fertig gesucht (wenigstens einmal) und nichts gefunden.
pub fn nothing() -> bool {
    STATE.with(|s| {
        let s = s.borrow();
        s.done_once && !s.running && s.found.is_empty()
    })
}

/// Bei Änderungen `f` aufrufen, solange es `true` liefert.
pub fn subscribe(f: impl Fn() -> bool + 'static) {
    STATE.with(|s| s.borrow_mut().listeners.push(Box::new(f)));
}

/// Einmal suchen, falls noch nie gesucht wurde (erstes Fenster).
pub fn start_once() {
    let first = STATE.with(|s| {
        let s = s.borrow();
        !s.done_once && !s.running
    });
    if first {
        start();
    }
}

fn changed() {
    // Zuhörer außerhalb der Ausleihe aufrufen (sie lesen den Zustand)
    let listeners = STATE.with(|s| std::mem::take(&mut s.borrow_mut().listeners));
    let keep: Vec<_> = listeners.into_iter().filter(|f| f()).collect();
    STATE.with(|s| {
        let mut s = s.borrow_mut();
        let added = std::mem::take(&mut s.listeners);
        s.listeners = keep;
        s.listeners.extend(added);
    });
}

/// Suche starten (läuft sie schon, passiert nichts).
pub fn start() {
    if running() {
        return;
    }
    STATE.with(|s| s.borrow_mut().running = true);
    changed();
    let (tx, rx) = async_channel::unbounded::<Found>();
    // Prüfhilfe DM_NETZFUND="name|smb|host[|port];…": nachgebaute Treffer statt der Suche (keine echten Namen)
    // (DM_NETZFUND_MS: so lange „sucht“ sie danach noch)
    if let Some(fake) = crate::fileops::test_env("DM_NETZFUND") {
        let wait = crate::fileops::test_env("DM_NETZFUND_MS").and_then(|v| v.parse().ok()).unwrap_or(0);
        gio::spawn_blocking(move || {
            for e in fake.split(';').filter(|e| !e.is_empty()) {
                let mut p = e.split('|');
                let (name, scheme, host) = (p.next().unwrap_or(""), p.next().unwrap_or("smb"), p.next().unwrap_or("127.0.0.1"));
                let port = p.next().and_then(|v| v.parse().ok()).or(dm_core::net::default_port(scheme)).unwrap_or(0);
                let _ = tx.send_blocking(Found { name: name.into(), scheme: scheme.into(), host: host.into(), port });
            }
            std::thread::sleep(std::time::Duration::from_millis(wait));
        });
    } else {
        gio::spawn_blocking(move || {
            dm_core::discover::discover(|f| {
                let _ = tx.send_blocking(f);
            })
        });
    }
    glib::spawn_future_local(async move {
        let mut seen: Vec<Found> = Vec::new();
        while let Ok(f) = rx.recv().await {
            seen.push(f.clone());
            let new = STATE.with(|s| {
                let mut s = s.borrow_mut();
                if s.found.contains(&f) {
                    false
                } else {
                    s.found.push(f);
                    s.found.sort_by_cached_key(|f| (dm_core::sort::order(&f.name), f.scheme.clone()));
                    true
                }
            });
            if new {
                changed();
            }
        }
        STATE.with(|s| {
            let mut s = s.borrow_mut();
            s.found.retain(|f| seen.contains(f));
            s.running = false;
            s.done_once = true;
        });
        changed();
    });
}
