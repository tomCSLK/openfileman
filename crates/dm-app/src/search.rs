//! Sofortsuche (Schritt 4.2) nach Entwurf „Sofortsuche“: eigene Ansicht im Fenster mit großem Suchfeld,
//! Bereich, Filter-Chips, Spalte „Eingrenzen“, Treffern mit markierter Fundstelle und Ordner, Zeile
//! „238 Treffer in 9 ms · Index aktuell (vor 2 Min.) · 1,2 Mio. Dateien“ und Tastenhinweisen.
//!
//! Der Index (Kern `index.rs`) gehört dem ganzen Programm: beim Start aus dem Zwischenspeicher geladen
//! (`~/.cache/openfileman/index.bin`), ist er älter als 15 Minuten, wird im Hintergrund neu eingelesen.
//!
//! Umschalter „Name | Inhalt“ (Schritt 4b.4, Strg+I): Text in Dateien finden (Kern `content.rs`). Der Index
//! wählt die Dateien aus, gelesen werden sie bei jeder Suche frisch; Treffer erscheinen laufend, mit der
//! Fundstelle als zweiter Zeile. Nur „Dieser Ordner“ und „Persönlicher Ordner“, nicht auf Netzlaufwerken.

use std::borrow::Cow;
use std::cell::{Cell, RefCell};
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::rc::{Rc, Weak};
use std::sync::{Arc, OnceLock};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::time::{Duration, Instant};

use adw::prelude::*;
use dm_i18n::tr;
use dm_core::content::{self, Batch, Found};
use dm_core::extract::TextCache;
use dm_core::index::{Index, Options, Periods, Results, Scope};
use dm_core::query::{self, DATE_KEYS, LARGER_KEYS, Query, TYPE_KEYS, TypeGroup, When, larger_token, type_token};
use gtk::{gio, glib};

use crate::fileops::test_env;
use crate::quicklook::Subject;

/// Ab diesem Alter wird der Index beim Start bzw. beim Öffnen der Suche neu eingelesen.
const STALE: i64 = 15 * 60;
/// So viele Treffer zeigt die Liste (gezählt werden alle).
const LIMIT: usize = 1000;
/// Inhaltssuche: so lange nach dem letzten Zeichen warten, bevor Dateien gelesen werden …
const CONTENT_DELAY: Duration = Duration::from_millis(180);
/// … und so oft werden laufend neue Treffer gezeigt.
const CONTENT_TICK: Duration = Duration::from_millis(150);

// ─── Index-Dienst ──────────────────────────────────────────────────────────────────────────────────
//
// Ein Auftrag zur Zeit im Hintergrund: laden (Zwischenspeicher), ganz einlesen (beim Start, wenn veraltet,
// sonst alle 15 Minuten, wenn der Rechner wenig zu tun hat), nachziehen (überwachte und offene Ordner, die
// sich geändert haben; etwa 0,1 s) oder Netzlaufwerke einlesen („+ Netzlaufwerke“). Wünsche, die währenddessen
// kommen, werden gemerkt und danach erledigt.

/// So viele Ordner werden höchstens überwacht (inotify; die Grenze des Systems liegt hier bei 65 536 für alle
/// Programme zusammen), flache Ebenen des persönlichen Ordners zuerst.
const WATCH_BUDGET: usize = 8000;
/// Nach einer Änderung so lange warten, ob noch mehr kommt …
const PATCH_DELAY: Duration = Duration::from_secs(2);
/// … und zwischen zwei Nachzieh-Läufen mindestens so lange Pause (z. B. während eines Kopierauftrags).
const PATCH_GAP: i64 = 10;
/// Netzlaufwerke einlesen höchstens so lange, dann abbrechen.
const NET_LIMIT: Duration = Duration::from_secs(120);

#[derive(Default)]
struct Service {
    /// Einmal angelaufen (Zeitgeber, Meldungen über Netzlaufwerke)
    started: bool,
    /// Eingeschaltet (Einstellung „Alle Dateien im Index halten“)
    on: bool,
    /// Zählt beim Ein- und Ausschalten hoch: Ergebnisse eines älteren Auftrags gelten nicht mehr
    epoch: u32,
    cancel: Arc<AtomicBool>,
    /// „Neu aufbauen“: zügig statt sparsam einlesen
    hurry: bool,
    index: Option<Arc<Index>>,
    /// Wann der Index zuletzt ersetzt wurde (Einlesen oder Nachziehen)
    updated: i64,
    /// Läuft gerade ein Auftrag?
    busy: bool,
    /// Ganzes Einlesen läuft: Zahl der Einträge bisher
    scanning: Option<usize>,
    full_wanted: bool,
    /// Geänderte Ordner, noch nicht nachgezogen
    dirty: HashSet<PathBuf>,
    patch_timer: bool,
    patch_ready: bool,
    last_patch: i64,
    net_on: bool,
    net_wanted: bool,
    net_scanning: bool,
    net_built: i64,
    net_note: Option<String>,
    monitors: HashMap<PathBuf, gio::FileMonitor>,
    /// Noch anzulegende Überwachungen (in Häppchen, damit die Oberfläche nicht stockt)
    watch_queue: Vec<PathBuf>,
    volumes: Option<gio::VolumeMonitor>,
    listeners: Vec<Weak<dyn Fn()>>,
}

thread_local! {
    static SERVICE: RefCell<Service> = RefCell::new(Service::default());
}

enum Job {
    Load,
    Full { threads: usize },
    Patch(Vec<PathBuf>),
    Net,
}

enum Msg {
    Progress(usize),
    Done { index: Option<Arc<Index>>, watch: Option<Vec<PathBuf>>, net: bool, patched: bool, note: Option<String> },
}

fn cache_path() -> Option<PathBuf> {
    // Prüfmodus: nie den echten Zwischenspeicher lesen oder schreiben
    if std::env::var_os("DM_SCHNAPPSCHUSS").is_some() {
        return None;
    }
    let cache = glib::user_cache_dir();
    // Zwischenspeicher unter dem früheren Namen (Testpaket 0.1.0) wegräumen, er wird neu angelegt
    let old = cache.join("dateimanager");
    if std::fs::remove_file(old.join("index.bin")).is_ok() {
        let _ = std::fs::remove_dir(&old);
    }
    Some(cache.join("openfileman").join("index.bin"))
}

fn roots() -> Vec<PathBuf> {
    match test_env("DM_INDEX_WURZEL") {
        Some(r) => r.split(':').map(PathBuf::from).collect(),
        None => dm_core::index::local_roots(),
    }
}

fn net_roots() -> Vec<PathBuf> {
    match test_env("DM_INDEX_NETZ") {
        Some(r) => r.split(':').map(PathBuf::from).collect(),
        None => dm_core::index::net_roots(),
    }
}

fn notify_listeners() {
    let listeners: Vec<Rc<dyn Fn()>> =
        SERVICE.with(|s| s.borrow().listeners.iter().filter_map(|w| w.upgrade()).collect());
    for l in listeners {
        l();
    }
    SERVICE.with(|s| s.borrow_mut().listeners.retain(|w| w.strong_count() > 0));
}

fn with_service<R>(f: impl FnOnce(&mut Service) -> R) -> R {
    SERVICE.with(|s| f(&mut s.borrow_mut()))
}

/// Index laden bzw. aufbauen (einmal je Programm); `refresh`: auch neu einlesen, wenn er veraltet ist.
pub fn start(refresh: bool) {
    if !crate::settings::get().index {
        return;
    }
    let first = with_service(|s| {
        let first = !s.started;
        s.started = true;
        s.on = true;
        if refresh && !first && s.index.as_ref().is_some_and(|i| now() - i.built > STALE) {
            s.full_wanted = true;
        }
        first
    });
    if first {
        with_service(|s| s.net_on = crate::settings::get().search_net);
        run_job(Job::Load);
        // regelmäßig ganz neu einlesen, wenn der Index veraltet ist und der Rechner wenig zu tun hat
        glib::timeout_add_seconds_local(60, || {
            let due = with_service(|s| s.index.as_ref().is_some_and(|i| now() - i.built > STALE));
            if due && quiet() {
                with_service(|s| s.full_wanted = true);
                pump();
            }
            glib::ControlFlow::Continue
        });
        // Netzlaufwerk ein- oder ausgehängt: Netzteil des Index anpassen
        let vm = gio::VolumeMonitor::get();
        let changed = |_: &gio::VolumeMonitor, _: &gio::Mount| {
            if with_service(|s| s.on && s.net_on || s.index.as_ref().is_some_and(|i| i.has_net())) {
                with_service(|s| s.net_wanted = true);
                pump();
            }
        };
        vm.connect_mount_added(changed);
        vm.connect_mount_removed(changed);
        with_service(|s| s.volumes = Some(vm));
    } else {
        pump();
    }
}

/// Rechner hat wenig zu tun: Last der letzten Minute unter der halben Kernzahl.
fn quiet() -> bool {
    let cpus = std::thread::available_parallelism().map_or(2, |n| n.get()) as f64;
    let load = std::fs::read_to_string("/proc/loadavg")
        .ok()
        .and_then(|t| t.split_whitespace().next().and_then(|v| v.parse::<f64>().ok()))
        .unwrap_or(0.0);
    load < cpus / 2.0
}

/// Ein Ordner hat sich geändert (Überwachung oder offener Ordner): bald nachziehen.
pub fn touched(dir: &Path) {
    let schedule = with_service(|s| {
        if !s.started || s.index.is_none() {
            return None;
        }
        s.dirty.insert(dir.to_path_buf());
        if s.patch_timer {
            return None;
        }
        s.patch_timer = true;
        let gap = (s.last_patch + PATCH_GAP - now()).max(0) as u64;
        Some(PATCH_DELAY.max(Duration::from_secs(gap)))
    });
    if let Some(delay) = schedule {
        glib::timeout_add_local_once(delay, || {
            with_service(|s| {
                s.patch_timer = false;
                s.patch_ready = true;
            });
            pump();
        });
    }
}

/// „+ Netzlaufwerke“ ein- oder ausschalten.
pub fn set_net(on: bool) {
    let changed = with_service(|s| {
        let changed = s.net_on != on;
        s.net_on = on;
        if on && (s.net_built == 0 || now() - s.net_built > STALE) {
            s.net_wanted = true;
        }
        changed
    });
    if changed {
        crate::settings::update(|st| st.search_net = on);
    }
    pump();
    notify_listeners();
}

/// Index ein- oder ausschalten. Aus heißt: Speicher, Überwachungen und Zwischenspeicher freigeben.
pub fn set_index(on: bool) {
    crate::settings::update(|s| s.index = on);
    if with_service(|s| s.on == on) {
        return;
    }
    if on {
        if with_service(|s| s.started) {
            with_service(|s| {
                s.on = true;
                s.epoch += 1;
                s.full_wanted = true;
                s.net_built = 0;
            });
            pump();
        } else {
            start(true);
        }
    } else {
        with_service(|s| {
            s.on = false;
            s.epoch += 1;
            // Ein laufendes Einlesen abbrechen
            s.cancel.store(true, Ordering::Relaxed);
            s.cancel = Arc::default();
            s.index = None;
            s.scanning = None;
            s.net_scanning = false;
            s.net_note = None;
            s.full_wanted = false;
            s.net_wanted = false;
            s.dirty.clear();
            s.watch_queue.clear();
            for (_, m) in s.monitors.drain() {
                m.cancel();
            }
        });
        remove_cache();
        crate::service::release_memory();
    }
    notify_listeners();
}

fn remove_cache() {
    if let Some(c) = cache_path() {
        let _ = std::fs::remove_file(c.with_file_name("texte.bin"));
        let _ = std::fs::remove_file(c);
    }
}

/// „Neu aufbauen“: alles ganz neu einlesen.
pub fn rebuild() {
    with_service(|s| {
        s.full_wanted = s.on;
        s.hurry = true;
        s.net_wanted |= s.on && s.net_on;
    });
    pump();
}

/// Nächsten gemerkten Auftrag starten, wenn keiner läuft.
fn pump() {
    let job = with_service(|s| {
        if s.busy || !s.on {
            return None;
        }
        if s.full_wanted {
            s.full_wanted = false;
            let threads = std::thread::available_parallelism().map_or(2, |n| n.get());
            // erstes Einlesen zügig (halbe Kernzahl), später sparsam
            let threads = if std::mem::take(&mut s.hurry) || s.index.is_none() { (threads / 2).max(2) } else { 2 };
            return Some(Job::Full { threads });
        }
        if s.patch_ready && !s.dirty.is_empty() {
            s.patch_ready = false;
            return Some(Job::Patch(s.dirty.drain().collect()));
        }
        if s.net_wanted {
            s.net_wanted = false;
            return Some(Job::Net);
        }
        None
    });
    if let Some(j) = job {
        run_job(j);
    }
}

fn run_job(job: Job) {
    let (current, cancel, epoch) = with_service(|s| {
        s.busy = true;
        match job {
            Job::Full { .. } => s.scanning = Some(0),
            Job::Net => s.net_scanning = true,
            _ => {}
        }
        (s.index.clone(), s.cancel.clone(), s.epoch)
    });
    notify_listeners();
    // Das Einlesen braucht vorübergehend viel Speicher
    let full = matches!(job, Job::Full { .. });
    let home = home();
    let (tx, rx) = async_channel::unbounded::<Msg>();
    std::thread::Builder::new()
        .name("dm-index".into())
        .spawn(move || {
            let watch = |i: &Index| Some(i.watch_dirs(&home, WATCH_BUDGET));
            let patched = matches!(job, Job::Patch(_));
            let done = |index: Option<Index>, net: bool, note: Option<String>| {
                let watch = index.as_ref().and_then(watch);
                let _ = tx.send_blocking(Msg::Done { index: index.map(Arc::new), watch, net, patched, note });
            };
            match job {
                Job::Load => done(cache_path().and_then(|c| Index::load(&c)), false, None),
                Job::Full { threads } => {
                    let last = AtomicUsize::new(0);
                    let t2 = tx.clone();
                    let progress = move |n: usize| {
                        if n / 50_000 != last.swap(n / 50_000, Ordering::Relaxed) {
                            let _ = t2.send_blocking(Msg::Progress(n));
                        }
                    };
                    let built = dm_core::index::build(&roots(), threads, &cancel, &progress);
                    let built = built.map(|local| {
                        // Zwischenspeicher nur mit dem lokalen Teil (Netzlaufwerke sind beim nächsten Start
                        // vielleicht nicht eingebunden)
                        if let Some(c) = cache_path()
                            && let Err(e) = local.save(&c)
                        {
                            eprintln!("Suchindex nicht gespeichert: {e}");
                        }
                        match &current {
                            Some(cur) if cur.has_net() => local.merge(&cur.patch(&[], |_, net| net)),
                            _ => local,
                        }
                    });
                    done(built, false, None);
                }
                Job::Patch(dirs) => done(current.map(|cur| cur.patch(&dirs, |_, _| true)), false, None),
                Job::Net => {
                    let Some(cur) = current else { return done(None, true, None) };
                    let local = if cur.has_net() { cur.patch(&[], |_, net| !net) } else { cur.patch(&[], |_, _| true) };
                    let roots: Vec<PathBuf> = net_roots().into_iter().filter(|r| r.is_dir()).collect();
                    if roots.is_empty() {
                        return done(Some(local), true, Some(tr!("index-note-no-network")));
                    }
                    let cancel = Arc::new(AtomicBool::new(false));
                    let c2 = cancel.clone();
                    std::thread::spawn(move || {
                        std::thread::sleep(NET_LIMIT);
                        c2.store(true, Ordering::Relaxed);
                    });
                    match dm_core::index::build_with(&roots, true, 4, &cancel, &|_| {}) {
                        Some(net) => done(Some(local.merge(&net)), true, None),
                        // abgebrochen: den bisherigen Stand behalten
                        None => done(None, true, Some(tr!("index-note-network-timeout"))),
                    }
                }
            }
        })
        .expect("Faden für den Suchindex");
    glib::spawn_future_local(async move {
        while let Ok(m) = rx.recv().await {
            match m {
                Msg::Progress(n) => {
                    if with_service(|s| s.epoch == epoch) {
                        with_service(|s| s.scanning = Some(n));
                        notify_listeners();
                    }
                }
                // Inzwischen aus- (und vielleicht wieder ein-)geschaltet
                Msg::Done { .. } if with_service(|s| s.epoch != epoch) => {
                    with_service(|s| s.busy = false);
                    if !with_service(|s| s.on) {
                        remove_cache();
                        crate::service::release_memory();
                    }
                    pump();
                    return;
                }
                Msg::Done { index, watch, net, patched, note } => {
                    with_service(|s| {
                        let had = s.index.is_some();
                        if let Some(i) = index {
                            s.index = Some(i);
                            s.updated = now();
                        }
                        s.scanning = None;
                        if patched {
                            s.last_patch = now();
                        }
                        if net {
                            s.net_scanning = false;
                            s.net_built = now();
                            s.net_note = note;
                        }
                        s.busy = false;
                        // nach dem Laden: fehlt der Index oder ist er veraltet → einlesen
                        if !had && s.index.as_ref().is_none_or(|i| now() - i.built > STALE) {
                            s.full_wanted = true;
                        }
                        if s.net_on && s.net_built == 0 && !s.net_scanning {
                            s.net_wanted = true;
                        }
                    });
                    if let Some(w) = watch {
                        apply_watches(w);
                    }
                    notify_listeners();
                    if full {
                        crate::service::release_memory();
                    }
                    pump();
                    return;
                }
            }
        }
        // Faden ohne Antwort beendet (sollte nicht vorkommen): nicht hängen bleiben
        with_service(|s| {
            s.busy = false;
            s.scanning = None;
            s.net_scanning = false;
        });
        pump();
    });
}

/// Überwachte Ordner auf diese Liste bringen: weggefallene beenden, neue in Häppchen anlegen.
fn apply_watches(list: Vec<PathBuf>) {
    let want: HashSet<PathBuf> = list.iter().cloned().collect();
    let start_queue = with_service(|s| {
        s.monitors.retain(|p, m| {
            let keep = want.contains(p);
            if !keep {
                m.cancel();
            }
            keep
        });
        let was_empty = s.watch_queue.is_empty();
        s.watch_queue = list.into_iter().filter(|p| !s.monitors.contains_key(p)).collect();
        was_empty && !s.watch_queue.is_empty()
    });
    if start_queue {
        glib::idle_add_local(|| {
            let batch: Vec<PathBuf> = with_service(|s| {
                let n = s.watch_queue.len().min(250);
                s.watch_queue.drain(..n).collect()
            });
            for dir in batch {
                let file = gio::File::for_path(&dir);
                let Ok(m) = file.monitor_directory(gio::FileMonitorFlags::WATCH_MOVES, None::<&gio::Cancellable>) else {
                    continue;
                };
                let d = dir.clone();
                m.connect_changed(move |_, _, _, event| {
                    use gio::FileMonitorEvent as E;
                    if !matches!(event, E::AttributeChanged | E::ChangesDoneHint | E::PreUnmount | E::Unmounted) {
                        touched(&d);
                    }
                });
                with_service(|s| s.monitors.insert(dir, m));
            }
            if with_service(|s| s.watch_queue.is_empty()) {
                glib::ControlFlow::Break
            } else {
                glib::ControlFlow::Continue
            }
        });
    }
}

/// Gemerkter Text von PDF- und Office-Dateien, für alle Fenster gemeinsam (beim ersten Gebrauch geladen,
/// nicht im Oberflächen-Faden aufrufen).
fn texts() -> &'static TextCache {
    static TEXTS: OnceLock<TextCache> = OnceLock::new();
    TEXTS.get_or_init(|| TextCache::open(cache_path().map(|p| p.with_file_name("texte.bin")), &glib::home_dir()))
}

fn now() -> i64 {
    glib::real_time() / 1_000_000
}

pub fn subscribe(f: &Rc<dyn Fn()>) {
    SERVICE.with(|s| s.borrow_mut().listeners.push(Rc::downgrade(f)));
}

/// Stand des Dienstes für die Anzeige.
#[derive(Clone)]
struct State {
    on: bool,
    index: Option<Arc<Index>>,
    scanning: Option<usize>,
    updated: i64,
    net_on: bool,
    net_scanning: bool,
    net_note: Option<String>,
}

fn current() -> State {
    with_service(|s| State {
        on: s.on,
        index: s.index.clone(),
        scanning: s.scanning,
        updated: s.updated,
        net_on: s.net_on,
        net_scanning: s.net_scanning,
        net_note: s.net_note.clone(),
    })
}

/// Stand des Index für die Einstellungen: Überschrift, Einzelheiten, lässt er sich gerade neu aufbauen?
pub fn summary() -> (String, String, bool) {
    let s = current();
    if !s.on {
        return (tr!("settings-index-off"), tr!("settings-index-off-sub"), false);
    }
    let title = match &s.index {
        Some(i) => tr!("settings-index-entries", n = i.len()),
        None => tr!("settings-index-none"),
    };
    if let Some(n) = s.scanning {
        return (title, tr!("settings-index-scanning", files = count_text(n)), false);
    }
    let Some(i) = &s.index else { return (title, tr!("settings-index-loading"), false) };
    let mut parts = Vec::new();
    if now() - i.built <= STALE {
        parts.push(tr!("settings-index-current"));
    }
    parts.extend(crate::format::when(i.built).map(|(day, time)| match day {
        crate::format::Day::Today => tr!("settings-index-read-today", time = time),
        crate::format::Day::Yesterday => tr!("settings-index-read-yesterday", time = time),
        crate::format::Day::Date(date) => tr!("settings-index-read-date", date = date, time = time),
    }));
    if let Some(size) = cache_path().and_then(|c| std::fs::metadata(c).ok()).map(|m| m.len()) {
        parts.push(tr!("settings-index-size", size = glib::format_size(size).as_str()));
    }
    if s.net_scanning {
        parts.push(tr!("settings-index-network"));
    } else {
        parts.extend(s.net_note.clone());
    }
    (title, parts.join(" · "), true)
}

/// Anzahl der überwachten Ordner (für die Prüfung).
fn watched() -> usize {
    with_service(|s| s.monitors.len())
}

// ─── Anzeige-Helfer ────────────────────────────────────────────────────────────────────────────────

/// „1,2 Mio. Dateien“, „852.533 Dateien“
fn count_text(n: usize) -> String {
    if n >= 1_000_000 {
        tr!("count-files-millions", millions = dm_i18n::decimal(n as f64 / 1e6, 1))
    } else {
        tr!("count-files", n = n)
    }
}

pub(crate) use dm_i18n::integer as thousands;

/// „vor 2 Min.“, „gerade eben“
fn age_text(secs: i64) -> String {
    match secs {
        ..60 => tr!("find-age-now"),
        60..3600 => tr!("find-age-minutes", n = secs / 60),
        3600..86_400 => tr!("find-age-hours", n = secs / 3600),
        _ => tr!("find-age-days", n = secs / 86_400),
    }
}

/// Liegt unter dem gvfs-Ordner (eingebundener Netzort)?
pub fn is_gvfs(p: &Path) -> bool {
    p.starts_with(dm_core::index::gvfs_dir())
}

/// Netzort aus einem gvfs-Pfad: Anzeige („daten auf nas“), Kennzeichen („NAS“) und Pfad unterhalb.
fn net_label(p: &Path) -> Option<(String, Cow<'static, str>)> {
    let rest = p.strip_prefix(dm_core::index::gvfs_dir()).ok()?;
    let mount = rest.components().next()?.as_os_str().to_string_lossy().into_owned();
    Some(gvfs_label(&mount))
}

/// „smb-share:server=nas,share=daten“ → („daten auf nas“, „NAS“)
fn gvfs_label(mount: &str) -> (String, Cow<'static, str>) {
    let (kind, args) = mount.split_once(':').unwrap_or((mount, ""));
    let get = |key: &str| {
        args.split(',').find_map(|kv| kv.split_once('=').filter(|(k, _)| *k == key)).map(|(_, v)| {
            glib::Uri::unescape_string(v, None::<&str>).map_or_else(|| v.to_string(), |s| s.to_string())
        })
    };
    let host = get("server").or_else(|| get("host")).unwrap_or_else(|| mount.to_string());
    let tag = match kind {
        "smb-share" | "nfs" | "afp-volume" => "NAS".into(),
        "sftp" => "SFTP".into(),
        "dav" | "davs" => "WebDAV".into(),
        "ftp" | "ftps" => "FTP".into(),
        _ => tr!("find-tag-network").into(),
    };
    let label = match get("share").or_else(|| get("volume")) {
        Some(share) => tr!("place-share", share = share, host = host),
        None => host,
    };
    (label, tag)
}

/// Pfad mit „~“ für den persönlichen Ordner bzw. dem Namen des Netzorts.
fn display_path(p: &Path, home: &Path) -> String {
    if let Ok(rest) = p.strip_prefix(dm_core::index::gvfs_dir())
        && let Some(first) = rest.components().next()
    {
        let (label, _) = gvfs_label(&first.as_os_str().to_string_lossy());
        let below = rest.strip_prefix(first).unwrap_or(Path::new(""));
        return if below.as_os_str().is_empty() { label } else { format!("{label}/{}", below.display()) };
    }
    match p.strip_prefix(home) {
        Ok(rest) if rest.as_os_str().is_empty() => "~".into(),
        Ok(rest) => format!("~/{}", rest.display()),
        Err(_) => p.display().to_string(),
    }
}

/// Kennzeichen eines Wechseldatenträgers („USB“) für die Ordnerspalte.
fn tag_of(p: &Path) -> &'static str {
    if p.starts_with("/media") || p.starts_with("/run/media") { "USB" } else { "" }
}

/// Eine Zeile der Trefferliste.
#[derive(Clone, Debug, Default, PartialEq)]
struct Row {
    name: String,
    mark: Option<(usize, usize)>,
    path: PathBuf,
    dir: String,
    tag: Cow<'static, str>,
    size: u64,
    mtime: i64,
    is_dir: bool,
    /// Inhaltssuche: Ausschnitt mit Fundstellen, Zeile in der Datei
    hit: Option<Found>,
}

fn row_of(o: &glib::Object) -> std::cell::Ref<'_, Row> {
    o.downcast_ref::<glib::BoxedAnyObject>().expect("Trefferzeile").borrow::<Row>()
}

/// Text mit gelb hinterlegten Fundstellen (Byte-Bereiche, aufsteigend).
fn marked(text: &str, marks: &[(usize, usize)]) -> String {
    let mut out = String::new();
    let mut at = 0;
    for &(a, b) in marks {
        let (Some(before), Some(hit)) = (text.get(at..a), text.get(a..b)) else { continue };
        out.push_str(&glib::markup_escape_text(before));
        out.push_str(&format!(
            "<span background=\"#fbe39a\" foreground=\"#1f1f23\">{}</span>",
            glib::markup_escape_text(hit)
        ));
        at = b;
    }
    out.push_str(&glib::markup_escape_text(&text[at..]));
    out
}

fn name_markup(r: &Row) -> String {
    marked(&r.name, r.mark.as_slice())
}

/// „1 Stelle“, „3 Stellen“
fn places_text(n: u32) -> String {
    tr!("find-places", n = n)
}

/// „480 ms“, „1,7 s“
fn duration_text(d: Duration) -> String {
    match d.as_millis() {
        ms @ ..1000 => tr!("find-millis", n = ms.max(1) as u64),
        _ => tr!("find-seconds", n = dm_i18n::decimal(d.as_secs_f64(), 1)),
    }
}

// ─── Ansicht ───────────────────────────────────────────────────────────────────────────────────────

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Area {
    Here,
    Home,
    Computer,
}

/// Was die Suche beim Öffnen vom Fenster mitbekommt.
#[derive(Clone, Default)]
pub struct Context {
    /// Ort des aktiven Bereichs (lokal), für „Dieser Ordner“
    pub here: Option<PathBuf>,
    pub hidden: bool,
}

/// Was das Lesen der Dateien bestimmt; alles andere (Typ, Ort, Datum) filtert die gefundenen danach.
#[derive(Clone, PartialEq)]
struct ScanKey {
    content: Vec<String>,
    terms: Vec<String>,
    globs: Vec<String>,
    size: (Option<u64>, Option<u64>),
    scope: PathBuf,
    hidden: bool,
}

/// Eine Inhaltssuche, laufend oder fertig. Sie behält den Index, mit dem sie begann.
struct Scan {
    key: ScanKey,
    index: Arc<Index>,
    cancel: Arc<AtomicBool>,
    /// Zeiträume und Filter aus dem aktuellen Suchtext
    query: Query,
    home: Option<u32>,
    /// Bereich steht im Index und liegt nicht auf einem Netzlaufwerk
    scope: ScopeState,
    found: Vec<Found>,
    scanned: usize,
    total: usize,
    too_big: usize,
    started: Instant,
    elapsed: Option<Duration>,
    /// Anzeige ist angestoßen
    tick: bool,
    facets_at: Option<Instant>,
}

impl Drop for Scan {
    fn drop(&mut self) {
        self.cancel.store(true, Ordering::Relaxed);
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum ScopeState {
    Ok,
    Missing,
    Net,
}

enum ScanMsg {
    Start { home: Option<u32>, scope: ScopeState, total: usize, too_big: usize },
    Batch(Batch),
    Done,
}

type Callback<A> = Option<Rc<dyn Fn(A)>>;
type OpenDir = Rc<dyn Fn(gio::File, Option<String>)>;

pub struct SearchView {
    pub root: gtk::Box,
    text: gtk::Text,
    scopes: [gtk::ToggleButton; 4],
    /// Umschalter „Name | Inhalt“
    modes: [gtk::ToggleButton; 2],
    hint: gtk::Label,
    /// Es wird nach Inhalt gesucht (Umschalter oder `inhalt:` im Suchtext)
    content_on: Cell<bool>,
    /// Vor der Inhaltssuche war „Ganzer Rechner“ gewählt
    was_computer: Cell<bool>,
    scan: RefCell<Option<Scan>>,
    chips: gtk::Box,
    status: gtk::Label,
    facets: gtk::Box,
    store: gio::ListStore,
    selection: gtk::SingleSelection,
    list: gtk::ColumnView,
    header: gtk::Box,
    mode_box: gtk::Box,
    scope_box: gtk::Box,
    scope_row: gtk::Box,
    size_col: RefCell<Option<gtk::ColumnViewColumn>>,
    /// Tastenhinweise in der Fußzeile
    keys: gtk::Box,
    footer: gtk::Label,
    area: Cell<Area>,
    /// gewählter Ort aus der Spalte „Eingrenzen“ (Ordner und Anzeige)
    place: RefCell<Option<(PathBuf, String)>>,
    /// Eintrag des Orts im Index (die Nummern ändern sich, wenn der Index aufgefrischt wird)
    place_cache: RefCell<Option<(usize, PathBuf, u32)>>,
    context: RefCell<Context>,
    generation: Cell<u64>,
    pending: Cell<bool>,
    /// Nur der Index hat sich geändert (nicht der Suchtext): Auswahl und Bildlauf behalten
    keep: Cell<bool>,
    /// Bereichs-Ordner im Index (je Index einmal gesucht): (Index, Pfad) → Eintrag
    scope_cache: RefCell<Option<(usize, PathBuf, Option<u32>)>>,
    home_cache: RefCell<Option<(usize, Option<u32>)>>,
    last: RefCell<Option<(Arc<Index>, Results, Query)>>,
    on_close: RefCell<Option<Rc<dyn Fn()>>>,
    on_open_dir: RefCell<Option<OpenDir>>,
    /// Schnellansicht: öffnen; Trefferliste neu (ist der gezeigte Treffer noch da?)
    on_quick: RefCell<Option<Rc<dyn Fn()>>>,
    on_rows: RefCell<Callback<bool>>,
    /// Mit den Pfeiltasten in der Trefferliste unterwegs: die Leertaste gehört dann nicht mehr zum Suchtext
    moved: Cell<bool>,
    /// Schnellansicht offen: der gewählte Treffer bleibt gewählt, auch wenn bessere dazukommen
    pinned: Cell<bool>,
    _listener: RefCell<Option<Rc<dyn Fn()>>>,
}

// ─── Für den Auswahldialog (10.1) ──────────────────────────────────────────────────────────────────

/// Wo der Auswahldialog sucht.
#[derive(Clone)]
pub enum Place {
    Folder(PathBuf),
    Home,
    Computer,
}

/// Ein Treffer für den Auswahldialog: Datei, Eintrag, Name mit Fundstelle (Byte-Bereich) und Ordner zum Anzeigen.
pub struct NameHit {
    pub path: PathBuf,
    pub entry: dm_core::Entry,
    pub mark: Option<(usize, usize)>,
    pub place: String,
}

pub enum NameHits {
    Found(Vec<NameHit>),
    /// Index ausgeschaltet
    Off,
    /// Wird noch geladen bzw. eingelesen; [`subscribe`] meldet sich
    Loading,
    /// Der Ordner steht nicht im Index (Netzlaufwerk, versteckt)
    Unknown,
}

/// Nach Namen suchen, auch mit der Kurzsyntax der Sofortsuche. `accepts` sortiert vor dem Begrenzen aus.
pub async fn by_name(text: &str, place: Place, hidden: bool, accepts: impl Fn(&dm_core::Entry) -> bool) -> NameHits {
    /// So viele prüft `accepts`, so viele werden gezeigt
    const LOOK_AT: usize = 5000;
    const SHOW: usize = 500;
    start(false);
    let state = current();
    if !state.on {
        return NameHits::Off;
    }
    let Some(index) = state.index else { return NameHits::Loading };
    let periods = Periods::now();
    let q = Query::parse(text, periods);
    if q.is_empty() {
        return NameHits::Found(Vec::new());
    }
    let home_path = home();
    let (idx, home2) = (index.clone(), home_path.clone());
    let found = gio::spawn_blocking(move || {
        let home_id = idx.find(&home2);
        let scope = match &place {
            Place::Folder(p) => Scope::Under(idx.find(p)?),
            Place::Home => Scope::Under(home_id?),
            Place::Computer => Scope::Everywhere,
        };
        let net = state.net_on || matches!(&place, Place::Folder(p) if is_gvfs(p));
        let threads = std::thread::available_parallelism().map_or(2, |n| n.get());
        Some(idx.search(&q, Options { scope, hidden, limit: LOOK_AT, periods, home: home_id, threads, net }))
    })
    .await;
    let Ok(Some(results)) = found else { return NameHits::Unknown };
    let hits = results.hits.iter().map(|h| {
        let r = index_row(&index, h.id, h.mark, &home_path);
        NameHit { entry: entry_of_row(&r), path: r.path, mark: r.mark, place: r.dir }
    });
    NameHits::Found(hits.filter(|h| h.entry.is_dir() || accepts(&h.entry)).take(SHOW).collect())
}

fn entry_of_row(r: &Row) -> dm_core::Entry {
    let kind = if r.is_dir { dm_core::Kind::Dir } else { dm_core::Kind::File };
    let name = r.path.file_name().map_or_else(|| r.path.clone().into_os_string(), |n| n.to_os_string());
    dm_core::Entry::new(name, kind, false, r.size, r.mtime, false, None)
}

/// Trefferzeile zu einem Eintrag des Index.
fn index_row(index: &Index, id: u32, mark: Option<(usize, usize)>, home_path: &Path) -> Row {
    let path = index.path(id);
    Row {
        name: index.name(id).to_string(),
        mark,
        dir: path.parent().map(|p| display_path(p, home_path)).unwrap_or_default(),
        tag: if index.is_net(id) { net_label(&path).map_or("NAS".into(), |(_, t)| t) } else { tag_of(&path).into() },
        path,
        size: index.size(id),
        mtime: index.mtime(id),
        is_dir: index.is_dir(id),
        hit: None,
    }
}

fn home() -> PathBuf {
    test_env("DM_INDEX_HOME").map(PathBuf::from).unwrap_or_else(glib::home_dir)
}

impl SearchView {
    pub fn new() -> Rc<Self> {
        // ─── Kopfzeile: Zurück, großes Suchfeld, Bereich, Fensterknöpfe ───
        let header = gtk::Box::new(gtk::Orientation::Horizontal, 8);
        header.add_css_class("dm-header");
        header.add_css_class("dm-search-header");
        header.append(&crate::tabs::controls(gtk::PackType::Start));
        let back = crate::window::head_button(crate::icons::draw::BACK, &tr!("find-close"));
        back.add_css_class("flat");
        header.append(&back);
        let field = gtk::Box::new(gtk::Orientation::Horizontal, 10);
        field.add_css_class("dm-bigsearch");
        field.set_hexpand(true);
        field.append(&crate::icons::widget(crate::icons::draw::SEARCH, 16, 2.0));
        let text = gtk::Text::builder().hexpand(true).placeholder_text(tr!("find-everywhere")).build();
        text.update_property(&[gtk::accessible::Property::Label(&tr!("find-term"))]);
        field.append(&text);
        let hint = gtk::Label::new(Some(&tr!("find-hint-name")));
        hint.set_ellipsize(gtk::pango::EllipsizeMode::End);
        hint.add_css_class("dm-bigsearch-hint");
        field.append(&hint);
        header.append(&field);
        let mk = |parent: &gtk::Box, label: &str| {
            let b = gtk::ToggleButton::with_label(label);
            b.add_css_class("flat");
            parent.append(&b);
            b
        };
        let mode_box = gtk::Box::new(gtk::Orientation::Horizontal, 2);
        mode_box.add_css_class("dm-scopes");
        let modes = [mk(&mode_box, &tr!("find-mode-name")), mk(&mode_box, &tr!("find-mode-content"))];
        modes[1].set_group(Some(&modes[0]));
        modes[0].set_active(true);
        modes[0].set_tooltip_text(Some(&tr!("find-mode-name-tip")));
        modes[1].set_tooltip_text(Some(&tr!("find-mode-content-tip")));
        header.append(&mode_box);
        let scope_box = gtk::Box::new(gtk::Orientation::Horizontal, 2);
        scope_box.add_css_class("dm-scopes");
        let scopes = [
            mk(&scope_box, &tr!("find-here")),
            mk(&scope_box, &tr!("find-home")),
            mk(&scope_box, &tr!("find-computer")),
            mk(&scope_box, &tr!("find-network")),
        ];
        for b in &scopes[1..3] {
            b.set_group(Some(&scopes[0]));
        }
        scopes[2].set_active(true);
        scopes[3].set_active(crate::settings::get().search_net);
        scopes[3].set_tooltip_text(Some(&tr!("find-network-tip")));
        header.append(&scope_box);
        header.append(&crate::tabs::controls(gtk::PackType::End));

        // ─── Chips und Zählzeile ───
        let chip_row = gtk::Box::new(gtk::Orientation::Horizontal, 8);
        chip_row.add_css_class("dm-chiprow");
        let chips = gtk::Box::new(gtk::Orientation::Horizontal, 8);
        // Viele Filter bei wenig Platz: lieber schieben als das Fenster verbreitern
        let chips_clip = gtk::ScrolledWindow::builder()
            .child(&chips)
            .hscrollbar_policy(gtk::PolicyType::External)
            .vscrollbar_policy(gtk::PolicyType::Never)
            .propagate_natural_width(true)
            .visible(false)
            .build();
        chip_row.append(&chips_clip);
        let add_label = gtk::Box::new(gtk::Orientation::Horizontal, 6);
        add_label.append(&crate::icons::widget(crate::icons::draw::PLUS, 12, 2.2));
        add_label.append(&gtk::Label::new(Some(&tr!("find-filter"))));
        let add = gtk::MenuButton::builder().child(&add_label).tooltip_text(tr!("find-filter-tip")).build();
        add.add_css_class("dm-chip-add");
        chip_row.append(&add);
        let spacer = gtk::Box::new(gtk::Orientation::Horizontal, 0);
        spacer.set_hexpand(true);
        chip_row.append(&spacer);
        let status = gtk::Label::new(None);
        status.add_css_class("dm-search-status");
        status.set_ellipsize(gtk::pango::EllipsizeMode::End);
        chip_row.append(&status);

        // ─── Spalte „Eingrenzen“ und Treffer ───
        let facets = gtk::Box::new(gtk::Orientation::Vertical, 16);
        facets.add_css_class("dm-facets");
        let facet_scroll = gtk::ScrolledWindow::builder()
            .child(&facets)
            .hscrollbar_policy(gtk::PolicyType::Never)
            .width_request(230)
            .hexpand(false)
            .build();
        facet_scroll.add_css_class("dm-facets-scroll");
        facet_scroll.update_property(&[gtk::accessible::Property::Label(&tr!("find-narrow"))]);

        let store = gio::ListStore::new::<glib::BoxedAnyObject>();
        let selection = gtk::SingleSelection::builder().model(&store).autoselect(true).build();
        let list = gtk::ColumnView::new(Some(selection.clone()));
        list.add_css_class("dm-list");
        list.add_css_class("dm-results");
        crate::access::name_columns(&list, &tr!("find-list"));
        list.set_reorderable(false);
        let results_scroll = gtk::ScrolledWindow::builder().child(&list).hexpand(true).vexpand(true).build();
        let body = gtk::Box::new(gtk::Orientation::Horizontal, 0);
        body.append(&facet_scroll);
        body.append(&results_scroll);
        body.set_vexpand(true);

        // ─── Fußzeile ───
        let footer_box = gtk::Box::new(gtk::Orientation::Horizontal, 16);
        footer_box.add_css_class("dm-statusbar");
        let footer = gtk::Label::new(None);
        footer.add_css_class("dm-status-main");
        footer.set_ellipsize(gtk::pango::EllipsizeMode::Middle);
        footer_box.append(&footer);
        let sp = gtk::Box::new(gtk::Orientation::Horizontal, 0);
        sp.set_hexpand(true);
        footer_box.append(&sp);
        let keys = gtk::Box::new(gtk::Orientation::Horizontal, 16);
        footer_box.append(&keys);
        for (key, t) in [
            ("↑ ↓", tr!("find-key-select")),
            ("Ctrl+I", tr!("find-key-mode")),
            ("Space", tr!("action-quick-look")),
            ("Enter", tr!("find-key-open")),
            ("Ctrl+Enter", tr!("find-key-folder")),
            ("Esc", tr!("find-key-close")),
        ] {
            let b = gtk::Box::new(gtk::Orientation::Horizontal, 5);
            let k = gtk::Label::new(Some(&crate::shortcuts::spell(key)));
            k.add_css_class("dm-kbd");
            k.set_valign(gtk::Align::Center);
            b.append(&k);
            b.append(&gtk::Label::new(Some(&t)));
            keys.append(&b);
        }

        let root = gtk::Box::new(gtk::Orientation::Vertical, 0);
        root.add_css_class("dm-searchview");
        root.append(&header);
        // Schmal: der Bereich in einer eigenen Zeile
        let scope_row = gtk::Box::new(gtk::Orientation::Horizontal, 0);
        scope_row.add_css_class("dm-chiprow");
        scope_row.set_visible(false);
        root.append(&scope_row);
        root.append(&chip_row);
        root.append(&body);
        root.append(&footer_box);

        let this = Rc::new(Self {
            root,
            header,
            mode_box,
            scope_box,
            scope_row,
            size_col: RefCell::new(None),
            keys,
            text,
            scopes,
            modes,
            hint,
            content_on: Cell::new(false),
            was_computer: Cell::new(false),
            scan: RefCell::new(None),
            chips,
            status,
            facets,
            store,
            selection,
            list,
            footer,
            area: Cell::new(Area::Computer),
            place: RefCell::new(None),
            place_cache: RefCell::new(None),
            context: RefCell::new(Context::default()),
            generation: Cell::new(0),
            pending: Cell::new(false),
            keep: Cell::new(false),
            scope_cache: RefCell::new(None),
            home_cache: RefCell::new(None),
            last: RefCell::new(None),
            on_close: RefCell::new(None),
            on_open_dir: RefCell::new(None),
            on_quick: RefCell::new(None),
            on_rows: RefCell::new(None),
            moved: Cell::new(false),
            pinned: Cell::new(false),
            _listener: RefCell::new(None),
        });
        this.build_columns();
        this.build_filter_menu(&add);

        let w = Rc::downgrade(&this);
        back.connect_clicked(move |_| with(&w, |s| s.close()));
        let w = Rc::downgrade(&this);
        this.text.connect_changed(move |_| {
            with(&w, |s| {
                s.keep.set(false);
                s.moved.set(false);
                s.schedule();
            })
        });
        for (i, b) in this.scopes.iter().enumerate() {
            let w = Rc::downgrade(&this);
            b.connect_toggled(move |b| {
                if b.is_active() {
                    with(&w, |s| {
                        s.area.set([Area::Here, Area::Home, Area::Computer][i.min(2)]);
                        s.schedule();
                    });
                }
            });
        }
        this.scopes[3].connect_toggled(|b| set_net(b.is_active()));
        this.status.connect_activate_link(|_, _| {
            set_index(true);
            glib::Propagation::Stop
        });
        for b in &this.modes {
            let w = Rc::downgrade(&this);
            b.connect_toggled(move |b| {
                if b.is_active() {
                    with(&w, |s| {
                        s.schedule();
                        s.text.grab_focus_without_selecting();
                    });
                }
            });
        }
        // Suche verlassen: nichts mehr lesen, Treffer (und ihren Index) freigeben
        let w = Rc::downgrade(&this);
        this.root.connect_unmap(move |_| with(&w, |s| drop(s.scan.take())));
        let w = Rc::downgrade(&this);
        this.list.connect_activate(move |_, pos| {
            if !crate::pane::just_clicked() {
                with(&w, |s| s.open_at(pos, false));
            }
        });
        let w = Rc::downgrade(&this);
        this.selection.connect_selected_notify(move |_| with(&w, |s| s.update_footer()));
        this.connect_keys();

        // Index fertig oder neu: Zählzeile und Treffer auffrischen
        let w = Rc::downgrade(&this);
        let listener: Rc<dyn Fn()> = Rc::new(move || {
            with(&w, |s| {
                // nur, solange die Suche zu sehen ist
                if s.root.is_mapped() {
                    if !s.pending.get() {
                        s.keep.set(true);
                    }
                    s.schedule();
                }
            })
        });
        subscribe(&listener);
        this._listener.replace(Some(listener));
        this
    }

    /// Schmales Fenster: ohne Tastenhinweise, der Suchbereich rutscht unter das Suchfeld; `small`: auch ohne „Größe“.
    pub fn set_narrow(&self, half: bool, small: bool) {
        self.keys.set_visible(!half);
        if let Some(c) = self.size_col.borrow().as_ref() {
            c.set_visible(!small);
        }
        if self.scope_row.is_visible() == half {
            return;
        }
        self.scope_row.set_visible(half);
        if half {
            self.header.remove(&self.scope_box);
            self.scope_row.append(&self.scope_box);
        } else {
            self.scope_row.remove(&self.scope_box);
            self.header.insert_child_after(&self.scope_box, Some(&self.mode_box));
        }
    }

    pub fn connect_close(&self, f: impl Fn() + 'static) {
        self.on_close.replace(Some(Rc::new(f)));
    }

    /// Ordner öffnen (im aktiven Bereich), optional mit diesem Eintrag markiert.
    pub fn connect_open_dir(&self, f: impl Fn(gio::File, Option<String>) + 'static) {
        self.on_open_dir.replace(Some(Rc::new(f)));
    }

    // ─── Schnellansicht (7.2) ───

    /// Leertaste auf einem Treffer.
    pub fn connect_quick(&self, f: impl Fn() + 'static) {
        self.on_quick.replace(Some(Rc::new(f)));
    }

    /// Die Trefferliste hat sich geändert, während die Schnellansicht offen ist; `false`: ihr Treffer ist weg.
    pub fn connect_rows(&self, f: impl Fn(bool) + 'static) {
        self.on_rows.replace(Some(Rc::new(f)));
    }

    fn quick(&self) {
        let cb = self.on_quick.borrow().clone();
        if let Some(cb) = cb {
            cb();
        }
    }

    /// Der gewählte Treffer für die Schnellansicht.
    pub fn quick_subject(&self) -> Option<Subject> {
        let at = self.selection.selected();
        let item = self.selection.selected_item()?;
        let r = row_of(&item);
        let entry = entry_of_row(&r);
        let position = (tr!("quick-position", at = at + 1, n = self.store.n_items()), tr!("quick-of-results"));
        Some(Subject { file: gio::File::for_path(&r.path), entry, position })
    }

    /// Schnellansicht auf bzw. zu. Danach geht es im Suchfeld weiter, die Leertaste öffnet sie dort wieder.
    pub fn set_quick(&self, on: bool) {
        self.pinned.set(on);
        if !on {
            self.moved.set(true);
            self.text.grab_focus_without_selecting();
        }
    }

    /// Voriger oder nächster Treffer.
    pub fn step(&self, by: i64) {
        let n = self.store.n_items() as i64;
        if n == 0 {
            return;
        }
        let sel = self.selection.selected();
        let cur = if sel == gtk::INVALID_LIST_POSITION { -1 } else { sel as i64 };
        let next = (cur + by).clamp(0, n - 1) as u32;
        self.selection.set_selected(next);
        self.list.scroll_to(next, None, gtk::ListScrollFlags::NONE, None);
        self.moved.set(true);
    }

    pub fn open_selected(&self) {
        self.open_at(self.selection.selected(), false);
    }

    /// Beim Öffnen der Suche: Ort und Einstellungen des aktiven Bereichs, optional ein Suchtext.
    pub fn present(self: &Rc<Self>, ctx: Context, text: Option<&str>) {
        start(true);
        let here_ok = ctx.here.is_some();
        self.scopes[0].set_sensitive(here_ok);
        self.scopes[0].set_tooltip_text(Some(&match &ctx.here {
            Some(p) => p.to_str().unwrap_or("").to_string(),
            None => tr!("find-here-off"),
        }));
        if !here_ok && self.area.get() == Area::Here {
            self.scopes[if self.content_on.get() { 1 } else { 2 }].set_active(true);
        }
        self.context.replace(ctx);
        self.scope_cache.replace(None);
        if let Some(t) = text.filter(|t| !t.is_empty()) {
            // aus dem Ordner-Suchfeld: dort geht es um Namen
            self.modes[0].set_active(true);
            self.text.set_text(t);
        }
        self.schedule();
        self.text.grab_focus();
        self.text.set_position(-1);
        self.test_fill();
    }

    fn close(&self) {
        let cb = self.on_close.borrow().clone();
        if let Some(cb) = cb {
            cb();
        }
    }

    // ─── Suchen ───

    /// Suche anstoßen (gebündelt bis GTK frei ist; die Suche selbst läuft im Hintergrund).
    fn schedule(self: &Rc<Self>) {
        if self.pending.replace(true) {
            return;
        }
        let w = Rc::downgrade(self);
        glib::idle_add_local_once(move || {
            with(&w, |s| {
                s.pending.set(false);
                s.run();
            })
        });
    }

    fn run(self: &Rc<Self>) {
        let state = current();
        // In den Einstellungen oder in einem anderen Fenster umgeschaltet
        self.scopes[3].set_active(state.net_on);
        let keep = self.keep.replace(false);
        let index = state.index.clone();
        let gen_now = self.generation.get() + 1;
        self.generation.set(gen_now);
        let text = self.text.text().to_string();
        let periods = Periods::now();
        let mut q = Query::parse(&text, periods);
        let by_content = self.modes[1].is_active();
        if by_content {
            let terms = std::mem::take(&mut q.terms);
            q.content.extend(terms);
        }
        let content_on = by_content || !q.content.is_empty();
        self.switch_content(content_on);
        self.show_chips(&q, self.place.borrow().as_ref().map(|(_, l)| l.as_str()));
        let Some(index) = index else {
            self.scan.replace(None);
            self.store.remove_all();
            self.facets_clear();
            self.status.set_markup(&match state.scanning {
                Some(n) => tr!("find-index-building", files = count_text(n)),
                None if !state.on => {
                    format!("{} · <a href=\"index\">{}</a>", tr!("find-index-off"), tr!("find-index-turn-on"))
                }
                None => tr!("find-index-none"),
            });
            self.update_footer();
            return;
        };
        let ctx = self.context.borrow().clone();
        let area = self.area.get();
        if content_on {
            let scope = match area {
                Area::Here => ctx.here.clone().unwrap_or_else(home),
                _ => home(),
            };
            self.run_content(index, q, scope, ctx.hidden, gen_now, keep);
            return;
        }
        self.scan.replace(None);
        q.within = self.place_id(&index);
        let key = Arc::as_ptr(&index) as usize;
        let scope_path = match area {
            Area::Here => ctx.here.clone(),
            Area::Home => Some(home()),
            Area::Computer => None,
        };
        let cached_scope = self
            .scope_cache
            .borrow()
            .as_ref()
            .filter(|(k, p, _)| *k == key && Some(p) == scope_path.as_ref())
            .map(|(_, _, id)| *id);
        // Bereich auf einem Netzlaufwerk: dort auch ohne „+ Netzlaufwerke“ suchen
        let net = state.net_on || scope_path.as_ref().is_some_and(|p| is_gvfs(p));
        let cached_home = self.home_cache.borrow().filter(|(k, _)| *k == key).map(|(_, id)| id);
        let threads = std::thread::available_parallelism().map_or(2, |n| n.get());
        let idx = index.clone();
        let q2 = q.clone();
        let w = Rc::downgrade(self);
        glib::spawn_future_local(async move {
            let home_path = home();
            let sp = scope_path.clone();
            let r = gio::spawn_blocking(move || {
                let home_id = cached_home.unwrap_or_else(|| idx.find(&home_path));
                let scope_id = match &sp {
                    None => Some(None),
                    Some(p) => {
                        let id = cached_scope.unwrap_or_else(|| idx.find(p));
                        id.map(Some)
                    }
                };
                // Bereich nicht im Index (z. B. versteckter oder gerade angelegter Ordner): nichts finden
                let results = match scope_id {
                    Some(scope_id) if !q2.is_empty() => idx.search(
                        &q2,
                        Options {
                            scope: scope_id.map_or(Scope::Everywhere, Scope::Under),
                            hidden: ctx.hidden,
                            limit: LIMIT,
                            periods,
                            home: home_id,
                            threads,
                            net,
                        },
                    ),
                    _ => Results::default(),
                };
                (results, home_id, scope_id.flatten(), scope_id.is_some())
            })
            .await;
            let Some(s) = w.upgrade() else { return };
            if s.generation.get() != gen_now {
                return;
            }
            let Ok((results, home_id, scope_id, scope_ok)) = r else { return };
            s.home_cache.replace(Some((key, home_id)));
            if let Some(p) = scope_path {
                s.scope_cache.replace(Some((key, p, scope_id)));
            }
            s.show(index, results, q, &state, scope_ok, keep);
        });
    }

    /// Gewählter Ort als Eintrag dieses Index; gibt es den Ordner nicht mehr, fällt der Filter weg.
    fn place_id(&self, index: &Arc<Index>) -> Option<u32> {
        let path = self.place.borrow().as_ref().map(|(p, _)| p.clone())?;
        let key = Arc::as_ptr(index) as usize;
        if let Some((k, p, id)) = self.place_cache.borrow().as_ref()
            && *k == key
            && *p == path
        {
            return Some(*id);
        }
        let id = index.find(&path);
        match id {
            Some(id) => drop(self.place_cache.replace(Some((key, path, id)))),
            None => drop(self.place.replace(None)),
        }
        id
    }

    // ─── Inhaltssuche ───

    /// Kopfzeile auf Namens- bzw. Inhaltssuche einstellen. Der ganze Rechner und Netzlaufwerke gehen nur
    /// nach Namen: dafür müsste alles gelesen werden, im Netz über die Leitung.
    fn switch_content(&self, on: bool) {
        self.hint.set_text(&if on { tr!("find-hint-content") } else { tr!("find-hint-name") });
        // Platz für längere Eingaben
        self.hint.set_visible(self.text.text().chars().count() <= 16);
        let placeholder = if self.modes[1].is_active() { tr!("find-in-files") } else { tr!("find-everywhere") };
        self.text.set_placeholder_text(Some(&placeholder));
        if self.content_on.replace(on) == on {
            return;
        }
        for (i, tip) in [(2, None), (3, Some(tr!("find-network-tip")))] {
            self.scopes[i].set_sensitive(!on);
            let tip = if on { Some(tr!("find-only-names")) } else { tip };
            self.scopes[i].set_tooltip_text(tip.as_deref());
        }
        if on {
            let computer = self.area.get() == Area::Computer;
            self.was_computer.set(computer);
            if computer {
                self.scopes[1].set_active(true);
            }
        } else if self.was_computer.replace(false) && self.area.get() == Area::Home {
            self.scopes[2].set_active(true);
        }
    }

    /// Suche anzeigen, die zum Suchtext passt; gelesen wird nur neu, wenn sich Begriff, Name, Größe oder
    /// Bereich geändert haben (Typ, Ort und Datum filtern die gefundenen Dateien).
    fn run_content(self: &Rc<Self>, index: Arc<Index>, q: Query, scope: PathBuf, hidden: bool, gen_now: u64, keep: bool) {
        if !q.content.iter().any(|t| t.trim().chars().count() >= 2) {
            self.scan.replace(None);
            self.last.replace(None);
            self.set_rows(Vec::new(), false, false);
            self.facets_clear();
            self.status.set_text(&if q.content.is_empty() { tr!("find-enter-text") } else { tr!("find-enter-more") });
            self.update_footer();
            return;
        }
        let key = ScanKey {
            content: q.content.clone(),
            terms: q.terms.clone(),
            globs: q.globs.clone(),
            size: (q.min_size, q.max_size),
            scope,
            hidden,
        };
        {
            let mut scan = self.scan.borrow_mut();
            if let Some(s) = scan.as_mut().filter(|s| s.key == key) {
                // Wurde der Index inzwischen ganz neu eingelesen, kann es neue Dateien geben. Einzelne
                // nachgezogene Ordner stoßen nichts an, sonst liefe die Suche bei Betrieb ständig neu.
                if s.elapsed.is_none() || s.index.built == index.built {
                    s.query = q;
                    s.facets_at = None;
                    drop(scan);
                    self.show_content(keep);
                    return;
                }
            }
        }
        // erst lesen, wenn kurz nichts mehr getippt wurde; eine laufende Suche endet sofort
        if let Some(s) = self.scan.borrow().as_ref() {
            s.cancel.store(true, Ordering::Relaxed);
        }
        self.status.set_text(&tr!("find-running"));
        let w = Rc::downgrade(self);
        glib::timeout_add_local_once(CONTENT_DELAY, move || {
            with(&w, |s| {
                if s.generation.get() == gen_now && s.root.is_mapped() {
                    s.start_scan(index, q, key, keep);
                }
            })
        });
    }

    fn start_scan(self: &Rc<Self>, index: Arc<Index>, q: Query, key: ScanKey, keep: bool) {
        let cancel = Arc::new(AtomicBool::new(false));
        let scan = Scan {
            key: key.clone(),
            index: index.clone(),
            cancel: cancel.clone(),
            query: q.clone(),
            home: None,
            scope: ScopeState::Ok,
            found: Vec::new(),
            scanned: 0,
            total: 0,
            too_big: 0,
            started: Instant::now(),
            elapsed: None,
            tick: false,
            facets_at: None,
        };
        self.scan.replace(Some(scan));
        let (tx, rx) = async_channel::unbounded();
        let stop = cancel.clone();
        // ein Kern bleibt für die Oberfläche frei
        let threads = std::thread::available_parallelism().map_or(2, |n| n.get()).saturating_sub(1).max(1);
        let home_path = home();
        drop(gio::spawn_blocking(move || {
            let home = index.find(&home_path);
            let id = index.find(&key.scope);
            let scope = match id {
                _ if is_gvfs(&key.scope) => ScopeState::Net,
                Some(id) if index.is_net(id) => ScopeState::Net,
                Some(_) => ScopeState::Ok,
                None => ScopeState::Missing,
            };
            let files = match id {
                Some(id) if scope == ScopeState::Ok => content::candidates(&index, &q, id, key.hidden),
                _ => Default::default(),
            };
            let start = ScanMsg::Start { home, scope, total: files.ids.len(), too_big: files.too_big };
            let _ = tx.try_send(start);
            content::scan(&index, &files.ids, &key.content, texts(), threads, &stop, &|b| {
                let _ = tx.try_send(ScanMsg::Batch(b));
            });
            let _ = tx.try_send(ScanMsg::Done);
            if let Err(e) = texts().save() {
                eprintln!("Zwischenspeicher der Inhaltssuche nicht geschrieben: {e}");
            }
        }));
        let w = Rc::downgrade(self);
        glib::spawn_future_local(async move {
            while let Ok(msg) = rx.recv().await {
                // ersetzt oder verlassen
                if cancel.load(Ordering::Relaxed) {
                    return;
                }
                let Some(view) = w.upgrade() else { return };
                let mut guard = view.scan.borrow_mut();
                let Some(s) = guard.as_mut() else { return };
                match msg {
                    ScanMsg::Start { home, scope, total, too_big } => {
                        (s.home, s.scope, s.total, s.too_big) = (home, scope, total, too_big);
                    }
                    ScanMsg::Batch(b) => {
                        s.scanned += b.scanned;
                        s.found.extend(b.hits);
                        if !std::mem::replace(&mut s.tick, true) {
                            let (w, cancel) = (w.clone(), cancel.clone());
                            glib::timeout_add_local_once(CONTENT_TICK, move || {
                                if cancel.load(Ordering::Relaxed) {
                                    return;
                                }
                                with(&w, |v| {
                                    let running = v.scan.borrow_mut().as_mut().is_some_and(|s| {
                                        s.tick = false;
                                        s.elapsed.is_none()
                                    });
                                    if running {
                                        v.show_content(true);
                                    }
                                });
                            });
                        }
                    }
                    ScanMsg::Done => {
                        s.elapsed = Some(s.started.elapsed());
                        s.facets_at = None;
                        drop(guard);
                        view.show_content(keep || view.store.n_items() > 0);
                    }
                }
            }
        });
    }

    /// Bisher gefundene Dateien zeigen, gefiltert nach Typ, Ort und Datum.
    fn show_content(self: &Rc<Self>, keep: bool) {
        let mut guard = self.scan.borrow_mut();
        let Some(s) = guard.as_mut() else { return };
        let index = s.index.clone();
        let mut q = s.query.clone();
        q.within = self.place_id(&index);
        let (shown, facets) = content::filter(&index, &s.found, &q, s.home, Periods::now());
        let home_path = home();
        let rows: Vec<Row> = shown
            .iter()
            .take(LIMIT)
            .map(|&i| {
                let f = &s.found[i];
                let mark = if q.terms.is_empty() {
                    None
                } else {
                    q.match_name(&dm_core::index::fold(index.name(f.id))).and_then(|(_, m)| m)
                };
                Row { hit: Some(f.clone()), ..index_row(&index, f.id, mark, &home_path) }
            })
            .collect();
        let head = match s.scope {
            ScopeState::Net => tr!("find-network-names"),
            ScopeState::Missing => tr!("find-not-indexed"),
            ScopeState::Ok => match s.elapsed {
                Some(t) => {
                    tr!("find-count-content", n = shown.len(), time = duration_text(t), files = count_text(s.total))
                }
                None => tr!("find-count-running", n = shown.len(), part = s.scanned, files = count_text(s.total)),
            },
        };
        let pdf = dm_core::extract::pdf_missing().map(|why| format!(" · {}", tr!("find-no-pdf", why = why))).unwrap_or_default();
        let tip = [
            tr!("find-content-tip"),
            tr!("find-content-skipped", files = count_text(s.too_big)),
            tr!("find-content-again"),
        ]
        .join("\n");
        // die Spalte nicht bei jedem Häppchen neu aufbauen, sonst gehen Klicks darin verloren
        let redraw = s.facets_at.is_none_or(|t| t.elapsed() > Duration::from_millis(600));
        if redraw {
            s.facets_at = Some(Instant::now());
        }
        let running = s.elapsed.is_none();
        let r = Results { hits: Vec::new(), total: shown.len(), facets, elapsed: s.elapsed.unwrap_or_default() };
        drop(guard);
        self.set_rows(rows, keep, running);
        self.status.set_markup(&format!("{head}{pdf}"));
        self.status.set_tooltip_text(Some(&tip));
        if redraw {
            self.show_facets(&index, &r, &q);
        }
        self.last.replace(Some((index, r, q)));
        self.update_footer();
    }

    // ─── Anzeigen ───

    /// Trefferliste ersetzen, nur der geänderte Teil (Bildlauf und Auswahl bleiben ruhig). `keep`: Auswahl
    /// beim selben Treffer lassen; `growing`: es kommen noch Treffer, der oberste bleibt gewählt, solange
    /// niemand einen anderen gewählt hat.
    fn set_rows(&self, rows: Vec<Row>, keep: bool, growing: bool) {
        let pinned = self.pinned.get();
        let top = growing && self.selection.selected() == 0 && !pinned;
        let before = ((keep || pinned) && !top)
            .then(|| self.selection.selected_item().map(|o| row_of(&o).path.clone()))
            .flatten();
        let again = before.and_then(|p| rows.iter().position(|r| r.path == p));
        let old = self.store.n_items() as usize;
        let same = |i: usize, r: &Row| self.store.item(i as u32).is_some_and(|o| *row_of(&o) == *r);
        let max = old.min(rows.len());
        let head = (0..max).take_while(|&i| same(i, &rows[i])).count();
        let tail = (0..max - head).take_while(|&i| same(old - 1 - i, &rows[rows.len() - 1 - i])).count();
        let n = rows.len();
        let new: Vec<glib::BoxedAnyObject> =
            rows.into_iter().skip(head).take(n - head - tail).map(glib::BoxedAnyObject::new).collect();
        if !new.is_empty() || old != n {
            self.store.splice(head as u32, (old - head - tail) as u32, &new);
        }
        match again {
            Some(pos) => self.selection.set_selected(pos as u32),
            None if n > 0 => {
                self.selection.set_selected(0);
                if !(keep && top) {
                    self.list.scroll_to(0, None, gtk::ListScrollFlags::NONE, None);
                }
            }
            None => {}
        }
        let cb = self.on_rows.borrow().clone();
        if pinned && let Some(cb) = cb {
            cb(again.is_some());
        }
    }

    fn show(self: &Rc<Self>, index: Arc<Index>, r: Results, q: Query, st: &State, scope_ok: bool, keep: bool) {
        let home_path = home();
        let rows = r.hits.iter().map(|h| index_row(&index, h.id, h.mark, &home_path)).collect();
        self.set_rows(rows, keep, false);
        // Zählzeile: „238 Treffer in 9 ms · Index aktuell (vor 2 Min.) · 1,2 Mio. Dateien“
        let mut state = match st.scanning {
            Some(n) if n > 0 => tr!("find-index-refreshing", files = count_text(n)),
            Some(_) => tr!("find-index-refreshing-start"),
            None => tr!("find-index-current", age = age_text(now() - st.updated.max(index.built))),
        };
        if st.net_on && st.net_scanning {
            state.push_str(&format!(" · {}", tr!("find-index-network")));
        } else if st.net_on
            && let Some(n) = &st.net_note
        {
            state.push_str(&format!(" · {n}"));
        }
        let files = count_text(index.len());
        let head = if q.is_empty() {
            tr!("find-enter-term")
        } else if !scope_ok && self.area.get() == Area::Here && self.context.borrow().here.as_ref().is_some_and(|p| is_gvfs(p)) {
            tr!("find-network-missing")
        } else if !scope_ok {
            tr!("find-not-indexed")
        } else {
            let time = tr!("find-millis", n = r.elapsed.as_millis().max(1) as u64);
            tr!("find-count", n = r.total, time = time)
        };
        self.status.set_markup(&format!("{head} · {state} · {files}"));
        self.status.set_tooltip_text(Some(&tr!("find-index-tip", n = watched())));
        self.show_facets(&index, &r, &q);
        self.last.replace(Some((index, r, q)));
        self.update_footer();
    }

    fn update_footer(&self) {
        let total = self.last.borrow().as_ref().map_or(0, |(_, r, _)| r.total);
        let shown = self.store.n_items() as usize;
        let sel = usize::from(self.selection.selected() != gtk::INVALID_LIST_POSITION && shown > 0);
        self.footer.set_text(&if total > shown {
            tr!("find-footer-first", n = total, shown = shown, sel = sel)
        } else {
            tr!("find-footer", n = total, sel = sel)
        });
    }

    // ─── Chips ───

    fn show_chips(self: &Rc<Self>, q: &Query, place: Option<&str>) {
        while let Some(c) = self.chips.first_child() {
            self.chips.remove(&c);
        }
        let mut items: Vec<(String, Option<String>)> = q.chips.iter().map(|c| (c.text.clone(), Some(c.token.clone()))).collect();
        if let Some(p) = place {
            items.push((tr!("find-chip-place", place = p), None));
        }
        for (label, token) in items {
            let chip = gtk::Box::new(gtk::Orientation::Horizontal, 6);
            chip.add_css_class("dm-chip");
            chip.append(&gtk::Label::new(Some(&label)));
            let x = gtk::Button::from_icon_name("window-close-symbolic");
            x.add_css_class("flat");
            x.add_css_class("circular");
            x.set_tooltip_text(Some(&tr!("find-filter-remove")));
            let w = Rc::downgrade(self);
            x.connect_clicked(move |_| {
                with(&w, |s| match &token {
                    Some(t) => s.set_text(&query::remove_token(&s.text.text(), t)),
                    None => {
                        s.place.replace(None);
                        s.schedule();
                    }
                })
            });
            chip.append(&x);
            self.chips.append(&chip);
        }
        // Ohne Chips bliebe sonst der Abstand vor „+ Filter“ stehen
        if let Some(clip) = self.chips.ancestor(gtk::ScrolledWindow::static_type()) {
            clip.set_visible(self.chips.first_child().is_some());
        }
    }

    fn set_text(&self, t: &str) {
        self.text.set_text(t.trim());
        self.text.set_position(-1);
    }

    /// „+ Filter“: häufige Filter zum Anhängen.
    fn build_filter_menu(self: &Rc<Self>, button: &gtk::MenuButton) {
        let pop = gtk::Popover::new();
        pop.add_css_class("dm-context");
        let b = gtk::Box::new(gtk::Orientation::Vertical, 0);
        let size = |s: &str| tr!("find-larger", size = s);
        let groups: [&[(String, String, &[&str])]; 3] = [
            &[
                (tr!("kind-images"), type_token(TypeGroup::Image), TYPE_KEYS),
                (tr!("kind-documents"), type_token(TypeGroup::Document), TYPE_KEYS),
                (tr!("kind-video"), type_token(TypeGroup::Video), TYPE_KEYS),
                (tr!("kind-audio"), type_token(TypeGroup::Audio), TYPE_KEYS),
                (tr!("kind-folders"), type_token(TypeGroup::Folder), TYPE_KEYS),
                (tr!("find-only-files"), query::files_token(), TYPE_KEYS),
            ],
            &[(size("1 MB"), larger_token("1M"), LARGER_KEYS), (size("100 MB"), larger_token("100M"), LARGER_KEYS)],
            &[
                (tr!("find-changed-today"), When::Today.token(), DATE_KEYS),
                (tr!("find-changed-week"), When::Week.token(), DATE_KEYS),
                (tr!("find-changed-year"), When::Year.token(), DATE_KEYS),
            ],
        ];
        for (i, g) in groups.iter().enumerate() {
            if i > 0 {
                b.append(&crate::contextmenu::separator());
            }
            for (label, token, keys) in g.iter() {
                let item = crate::contextmenu::item("", label, token);
                let (w, token, keys) = (Rc::downgrade(self), token.clone(), *keys);
                let p = pop.downgrade();
                item.connect_clicked(move |_| {
                    if let Some(p) = p.upgrade() {
                        p.popdown();
                    }
                    with(&w, |s| s.set_text(&query::replace_key(&s.text.text(), keys, Some(&token))));
                });
                b.append(&item);
            }
        }
        pop.set_child(Some(&b));
        button.set_popover(Some(&pop));
    }

    // ─── Spalte „Eingrenzen“ ───

    fn facets_clear(&self) {
        while let Some(c) = self.facets.first_child() {
            self.facets.remove(&c);
        }
    }

    fn facet_group(&self, title: &str) -> gtk::Box {
        let g = gtk::Box::new(gtk::Orientation::Vertical, 1);
        let t = gtk::Label::builder().label(title).xalign(0.0).build();
        t.add_css_class("dm-facet-title");
        g.append(&t);
        self.facets.append(&g);
        g
    }

    fn facet_item(self: &Rc<Self>, group: &gtk::Box, label: &str, count: Option<usize>, on: bool, click: impl Fn(&Rc<Self>) + 'static) {
        let b = gtk::Box::new(gtk::Orientation::Horizontal, 8);
        let l = gtk::Label::builder().label(label).xalign(0.0).hexpand(true).ellipsize(gtk::pango::EllipsizeMode::Middle).build();
        b.append(&l);
        let n = gtk::Label::new(Some(&count.map_or("—".into(), thousands)));
        n.add_css_class("dm-facet-count");
        b.append(&n);
        let button = gtk::Button::builder().child(&b).build();
        button.add_css_class("flat");
        button.add_css_class("dm-facet");
        if on {
            button.add_css_class("on");
        }
        button.set_tooltip_text(Some(label));
        let w = Rc::downgrade(self);
        button.connect_clicked(move |_| with(&w, |s| click(s)));
        group.append(&button);
    }

    fn show_facets(self: &Rc<Self>, index: &Index, r: &Results, q: &Query) {
        self.facets_clear();
        if q.is_empty() || r.total == 0 && r.facets.types.is_empty() {
            return;
        }
        let text = self.text.text().to_string();
        // Typ
        let current = query::key_value(&text, TYPE_KEYS).and_then(|v| query::single_type(&v));
        let g = self.facet_group(&tr!("field-type"));
        for &(t, n) in &r.facets.types {
            let on = current == Some(t) || q.types == [t];
            self.facet_item(&g, &t.label(), Some(n), on, move |s| {
                let new = if on { None } else { Some(type_token(t)) };
                s.set_text(&query::replace_key(&s.text.text(), TYPE_KEYS, new.as_deref()));
            });
        }
        // Ort (die häufigsten)
        let g = self.facet_group(&tr!("field-place"));
        let home_path = home();
        let top: Vec<(PathBuf, usize)> = r.facets.places.iter().take(8).map(|&(id, n)| (index.path(id), n)).collect();
        let chosen = self.place.borrow().clone();
        if let Some((path, label)) = &chosen
            && !top.iter().any(|(p, _)| p == path)
        {
            self.facet_item(&g, label, Some(r.total), true, |s| {
                s.place.replace(None);
                s.schedule();
            });
        }
        for (path, n) in top {
            let label = display_path(&path, &home_path);
            let on = chosen.as_ref().is_some_and(|(p, _)| *p == path);
            let l2 = label.clone();
            self.facet_item(&g, &label, Some(n), on, move |s| {
                s.place.replace(if on { None } else { Some((path.clone(), l2.clone())) });
                s.schedule();
            });
        }
        // Geändert
        let g = self.facet_group(&tr!("field-modified"));
        let current = query::key_value(&text, DATE_KEYS).and_then(|v| When::from_word(&v));
        let f = &r.facets;
        for (label, when, n) in [
            (tr!("find-today"), When::Today, f.today),
            (tr!("find-week"), When::Week, f.week),
            (tr!("find-year"), When::Year, f.year),
            (tr!("find-older"), When::Older, f.older),
        ] {
            let on = current == Some(when);
            self.facet_item(&g, &label, (n > 0).then_some(n), on, move |s| {
                let new = if on { None } else { Some(when.token()) };
                s.set_text(&query::replace_key(&s.text.text(), DATE_KEYS, new.as_deref()));
            });
        }
    }

    // ─── Trefferliste ───

    fn build_columns(self: &Rc<Self>) {
        let w = Rc::downgrade(self);
        let open = move |pos| with(&w, |s| s.open_at(pos, false));
        let dark = adw::StyleManager::default().is_dark();
        // Name: Symbol und Name mit markierter Fundstelle
        let f = gtk::SignalListItemFactory::new();
        let click = open.clone();
        f.connect_setup(move |_, li| {
            let li = li.downcast_ref::<gtk::ListItem>().expect("ListItem");
            let b = gtk::Box::new(gtk::Orientation::Horizontal, 10);
            let img = gtk::Image::new();
            img.set_pixel_size(18);
            b.append(&img);
            let lines = gtk::Box::new(gtk::Orientation::Vertical, 1);
            lines.set_valign(gtk::Align::Center);
            lines.set_hexpand(true);
            lines.append(&gtk::Label::builder().xalign(0.0).ellipsize(gtk::pango::EllipsizeMode::End).build());
            // Inhaltssuche: Ausschnitt mit Fundstelle, rechts die Zahl der Fundstellen
            let second = gtk::Box::new(gtk::Orientation::Horizontal, 10);
            second.add_css_class("dm-snippet");
            second.append(
                &gtk::Label::builder().xalign(0.0).hexpand(true).ellipsize(gtk::pango::EllipsizeMode::End).build(),
            );
            second.append(&gtk::Label::new(None));
            lines.append(&second);
            b.append(&lines);
            li.set_child(Some(&b));
            crate::pane::single_click(&b, li, click.clone());
        });
        f.connect_bind(move |_, li| {
            let li = li.downcast_ref::<gtk::ListItem>().expect("ListItem");
            let (Some(item), Some(b)) = (li.item(), li.child()) else { return };
            let r = row_of(&item);
            if let Some(img) = b.first_child().and_downcast::<gtk::Image>() {
                let cat = if r.is_dir {
                    dm_core::Category::Folder
                } else {
                    let (ct, _) = gio::content_type_guess(Some(&r.name), None::<&[u8]>);
                    dm_core::Category::from_mime(&ct)
                };
                if let Some(t) = crate::icons::file(cat, dark) {
                    img.set_paintable(Some(&t));
                }
            }
            let Some(lines) = b.last_child() else { return };
            if let Some(l) = lines.first_child().and_downcast::<gtk::Label>() {
                l.set_markup(&name_markup(&r));
                l.set_tooltip_text(r.path.to_str());
            }
            if let Some(second) = lines.last_child() {
                second.set_visible(r.hit.is_some());
                if let Some(h) = &r.hit
                    && let Some(text) = second.first_child().and_downcast::<gtk::Label>()
                    && let Some(count) = second.last_child().and_downcast::<gtk::Label>()
                {
                    text.set_markup(&marked(&h.snippet, &h.marks));
                    let line = h.line.map(|n| tr!("find-line", n = n, text = h.snippet.as_str()));
                    text.set_tooltip_text(line.as_deref().or(Some(&h.snippet)));
                    count.set_text(&places_text(h.count));
                }
            }
        });
        let c = gtk::ColumnViewColumn::new(Some(&tr!("field-name")), Some(f));
        c.set_expand(true);
        self.list.append_column(&c);
        // Ordner mit Kennzeichen (USB)
        let f = gtk::SignalListItemFactory::new();
        let click = open.clone();
        f.connect_setup(move |_, li| {
            let li = li.downcast_ref::<gtk::ListItem>().expect("ListItem");
            let b = gtk::Box::new(gtk::Orientation::Horizontal, 6);
            let l = gtk::Label::builder().xalign(0.0).ellipsize(gtk::pango::EllipsizeMode::Middle).build();
            l.add_css_class("dm-dim");
            b.append(&l);
            let tag = gtk::Label::new(None);
            tag.add_css_class("dm-tag");
            b.append(&tag);
            li.set_child(Some(&b));
            crate::pane::single_click(&b, li, click.clone());
        });
        f.connect_bind(|_, li| {
            let li = li.downcast_ref::<gtk::ListItem>().expect("ListItem");
            let (Some(item), Some(b)) = (li.item(), li.child()) else { return };
            let r = row_of(&item);
            if let Some(l) = b.first_child().and_downcast::<gtk::Label>() {
                l.set_text(&r.dir);
                l.set_tooltip_text(Some(&r.dir));
            }
            if let Some(t) = b.last_child().and_downcast::<gtk::Label>() {
                t.set_text(&r.tag);
                t.set_visible(!r.tag.is_empty());
                if r.tag == "USB" {
                    t.remove_css_class("net");
                } else {
                    t.add_css_class("net");
                }
            }
        });
        let c = gtk::ColumnViewColumn::new(Some(&tr!("find-folder")), Some(f));
        c.set_expand(true);
        self.list.append_column(&c);
        // Größe, Geändert
        let text_col = |title: &str, width: i32, right: bool, value: fn(&Row) -> String| {
            let f = gtk::SignalListItemFactory::new();
            let click = open.clone();
            f.connect_setup(move |_, li| {
                let li = li.downcast_ref::<gtk::ListItem>().expect("ListItem");
                let l = gtk::Label::builder().xalign(if right { 1.0 } else { 0.0 }).build();
                l.add_css_class("dm-dim");
                l.add_css_class("numeric");
                if right {
                    l.set_margin_end(8);
                }
                li.set_child(Some(&l));
                crate::pane::single_click(&l, li, click.clone());
            });
            f.connect_bind(move |_, li| {
                let li = li.downcast_ref::<gtk::ListItem>().expect("ListItem");
                let (Some(item), Some(l)) = (li.item(), li.child().and_downcast::<gtk::Label>()) else { return };
                l.set_text(&value(&row_of(&item)));
            });
            let c = gtk::ColumnViewColumn::new(Some(title), Some(f));
            crate::access::on_text_scale(&c, move |c| c.set_fixed_width(crate::access::scaled(width)));
            c
        };
        let size = text_col(&tr!("field-size"), 104, true, |r| {
            if r.is_dir { String::new() } else { glib::format_size(r.size).to_string() }
        });
        self.list.append_column(&size);
        crate::access::numeric_title(&self.list);
        self.size_col.replace(Some(size));
        // Als letzte Spalte 16 px breiter, damit auch „10:58 PM“ im Rahmen der Auswahl bleibt
        self.list.append_column(&text_col(&tr!("field-modified"), crate::format::modified_width() + 16, false, |r| crate::format::modified(r.mtime)));
    }

    /// Treffer öffnen: Ordner im aktiven Bereich, Datei mit ihrem Programm; `folder`: den Ordner, in dem er
    /// liegt (Strg+Enter), mit dem Treffer markiert.
    fn open_at(&self, pos: u32, folder: bool) {
        let Some(item) = self.store.item(pos) else { return };
        let (path, is_dir, name) = {
            let r = row_of(&item);
            (r.path.clone(), r.is_dir, r.name.clone())
        };
        let cb = self.on_open_dir.borrow().clone();
        if folder || is_dir {
            let (dir, mark) = if folder {
                (path.parent().map(Path::to_path_buf).unwrap_or(path.clone()), Some(name))
            } else {
                (path, None)
            };
            if let Some(cb) = cb {
                cb(gio::File::for_path(dir), mark);
            }
            return;
        }
        let window = self.root.root().and_downcast::<gtk::Window>();
        let status = self.status.downgrade();
        let notify = Rc::new(move |t: &str| {
            if let Some(s) = status.upgrade() {
                s.set_text(t);
            }
        });
        crate::launch::open_file(gio::File::for_path(&path), window, notify);
    }

    fn connect_keys(self: &Rc<Self>) {
        let keys = gtk::EventControllerKey::new();
        keys.set_propagation_phase(gtk::PropagationPhase::Capture);
        let w = Rc::downgrade(self);
        keys.connect_key_pressed(move |_, key, _, mods| {
            let Some(s) = w.upgrade() else { return glib::Propagation::Proceed };
            use gtk::gdk::Key;
            let ctrl = mods.contains(gtk::gdk::ModifierType::CONTROL_MASK);
            let n = s.store.n_items();
            let sel = s.selection.selected();
            match key {
                Key::Escape => {
                    s.close();
                    glib::Propagation::Stop
                }
                Key::i | Key::I if ctrl => {
                    s.modes[usize::from(!s.modes[1].is_active())].set_active(true);
                    glib::Propagation::Stop
                }
                // Inhaltssuche wiederholen (Dateien können sich geändert haben)
                Key::F5 | Key::r | Key::R if s.content_on.get() && (ctrl || key == Key::F5) => {
                    s.scan.replace(None);
                    s.schedule();
                    glib::Propagation::Stop
                }
                Key::Return | Key::KP_Enter
                    if n > 0
                        && sel != gtk::INVALID_LIST_POSITION
                        && (s.text.has_focus() || s.list.state_flags().contains(gtk::StateFlags::FOCUS_WITHIN)) =>
                {
                    s.open_at(sel, ctrl);
                    glib::Propagation::Stop
                }
                Key::Down | Key::Up | Key::Page_Down | Key::Page_Up if n > 0 && s.text.has_focus() => {
                    let step: i64 = match key {
                        Key::Down => 1,
                        Key::Up => -1,
                        Key::Page_Down => 15,
                        _ => -15,
                    };
                    s.step(step);
                    glib::Propagation::Stop
                }
                // Leertaste: im Suchfeld ein Leerzeichen, erst nach den Pfeiltasten die Schnellansicht
                Key::space | Key::KP_Space
                    if n > 0
                        && sel != gtk::INVALID_LIST_POSITION
                        && !mods.intersects(gtk::accelerator_get_default_mod_mask())
                        && (s.text.has_focus() && s.moved.get() || s.list.state_flags().contains(gtk::StateFlags::FOCUS_WITHIN)) =>
                {
                    s.quick();
                    glib::Propagation::Stop
                }
                _ => glib::Propagation::Proceed,
            }
        });
        self.root.add_controller(keys);
    }

    /// Prüfhilfen: `DM_SUCHE` (Suchtext), `DM_SUCHBEREICH=ordner|persoenlich|rechner`, `DM_SUCHORT=N` (N-ten
    /// Ort der Spalte „Eingrenzen“ wählen), `DM_SUCHMODUS=inhalt` (Umschalter auf „Inhalt“),
    /// `DM_SUCHFOLGE="text|@inhalt|@ab|@schnell|…"` mit `DM_SUCHFOLGE_MS` (Schritte nacheinander, Zählzeile im Terminal),
    /// `DM_ANTWORT=open|folder` (ersten Treffer öffnen).
    fn test_fill(self: &Rc<Self>) {
        if let Some(t) = test_env("DM_SUCHE") {
            self.text.set_text(&t);
        }
        if test_env("DM_SUCHMODUS").as_deref() == Some("inhalt") {
            self.modes[1].set_active(true);
        }
        if test_env("DM_SUCHNETZ").is_some() {
            self.scopes[3].set_active(true);
        }
        match test_env("DM_SUCHBEREICH").as_deref() {
            Some("ordner") => self.scopes[0].set_active(true),
            Some("persoenlich") => self.scopes[1].set_active(true),
            _ => {}
        }
        // nacheinander eintippen bzw. umschalten, dazu je Schritt die Zählzeile
        if let Some(steps) = test_env("DM_SUCHFOLGE") {
            let pause = test_env("DM_SUCHFOLGE_MS").and_then(|v| v.parse().ok()).unwrap_or(300);
            let w = Rc::downgrade(self);
            glib::spawn_future_local(async move {
                for step in steps.split('|').chain([""]) {
                    glib::timeout_future(Duration::from_millis(pause)).await;
                    let Some(s) = w.upgrade() else { return };
                    eprintln!("{} | {} | gewählt {:?}", s.text.text(), s.status.text(), s.selection.selected());
                    match step {
                        "" => {}
                        "@name" => s.modes[0].set_active(true),
                        "@inhalt" => s.modes[1].set_active(true),
                        "@ab" => s.step(1),
                        "@schnell" => s.quick(),
                        "@index" => start(true),
                        t => s.text.set_text(t),
                    }
                }
            });
        }
        let place = test_env("DM_SUCHORT").and_then(|n| n.parse::<usize>().ok());
        let answer = test_env("DM_ANTWORT");
        if place.is_none() && answer.is_none() {
            return;
        }
        let w = Rc::downgrade(self);
        glib::timeout_add_local_once(Duration::from_millis(700), move || {
            let Some(s) = w.upgrade() else { return };
            if let Some(n) = place {
                let pick = s.last.borrow().as_ref().and_then(|(i, r, _)| {
                    r.facets.places.get(n).map(|(id, _)| {
                        let p = i.path(*id);
                        let label = display_path(&p, &home());
                        (p, label)
                    })
                });
                s.place.replace(pick);
                s.schedule();
            }
            match answer.as_deref() {
                Some("open") => s.open_at(0, false),
                Some("folder") => s.open_at(0, true),
                _ => {}
            }
        });
    }
}

fn with(w: &Weak<SearchView>, f: impl FnOnce(&Rc<SearchView>)) {
    if let Some(s) = w.upgrade() {
        f(&s);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn anzeige() {
        assert_eq!(count_text(1_251_763), "1,3 Mio. Dateien");
        assert_eq!(count_text(852_533), "852.533 Dateien");
        assert_eq!(count_text(1), "1 Datei");
        assert_eq!(thousands(238), "238");
        assert_eq!(age_text(130), "vor 2 Min.");
        assert_eq!(age_text(10), "gerade eben");
        let home = Path::new("/home/ich");
        assert_eq!(display_path(Path::new("/home/ich/Bilder/x"), home), "~/Bilder/x");
        assert_eq!(display_path(Path::new("/usr/lib"), home), "/usr/lib");
        assert_eq!(tag_of(Path::new("/media/ich/STICK/a.png")), "USB");
        assert_eq!(gvfs_label("smb-share:server=nas,share=Meine%20Daten"), ("Meine Daten auf nas".into(), "NAS".into()));
        assert_eq!(gvfs_label("sftp:host=server,user=ich"), ("server".into(), "SFTP".into()));
        assert_eq!(gvfs_label("dav:host=127.0.0.1,port=8766,ssl=false"), ("127.0.0.1".into(), "WebDAV".into()));
        let g = dm_core::index::gvfs_dir();
        assert_eq!(display_path(&g.join("smb-share:server=nas,share=daten/Fotos/2026"), home), "daten auf nas/Fotos/2026");
        let r = Row {
            name: "Plakat <Sommerfest>.png".into(),
            mark: Some((8, 18)),
            ..Row::default()
        };
        assert_eq!(
            name_markup(&r),
            "Plakat &lt;<span background=\"#fbe39a\" foreground=\"#1f1f23\">Sommerfest</span>&gt;.png"
        );
        assert_eq!(marked("a<b", &[]), "a&lt;b");
        assert_eq!(marked("Fest & Fest", &[(0, 4), (7, 11)]).matches("<span").count(), 2);
        assert_eq!(marked("für", &[(1, 2)]), "für", "Bereich mitten im Zeichen wird übergangen");
        assert_eq!((places_text(1), places_text(1200)), ("1 Stelle".into(), "1.200 Stellen".into()));
        assert_eq!(duration_text(Duration::from_millis(1684)), "1,7 s");
        assert_eq!(duration_text(Duration::from_micros(300)), "1 ms");
    }
}
