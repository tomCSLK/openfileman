//! Programme starten (Schritt 2.4): Terminal in einem Ordner, Anwendungen für „Öffnen mit“, Dateien öffnen und
//! ausführbare Dateien starten.

use std::io::Read;
use std::os::unix::fs::PermissionsExt;
use std::os::unix::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::rc::Rc;
use std::time::{Duration, Instant};

use adw::prelude::*;
use dm_i18n::tr;
use gtk::{gio, glib};

/// Bekannte Terminals und wie sie den Startordner nehmen (alle starten zusätzlich im Ordner).
fn workdir_args(program: &str, dir: &Path) -> Vec<String> {
    let d = dir.to_string_lossy();
    let name = Path::new(program).file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    match name.as_str() {
        n if n.starts_with("gnome-terminal") => vec![format!("--working-directory={d}")],
        "kgx" | "ptyxis" | "tilix" | "xfce4-terminal" | "mate-terminal" | "velocitty" => vec![format!("--working-directory={d}")],
        "konsole" => vec!["--workdir".into(), d.into_owned()],
        _ => Vec::new(),
    }
}

fn which(program: &str) -> Option<PathBuf> {
    if program.contains('/') {
        return Path::new(program).is_file().then(|| PathBuf::from(program));
    }
    std::env::var_os("PATH")?.to_str()?.split(':').map(|d| Path::new(d).join(program)).find(|p| p.is_file())
}

/// Wo die Oberfläche ihr Terminal nennt. Unter Cinnamon gibt es auch die GNOME-Einstellung, sie kommt dort erst danach.
fn terminal_schemas(desktop: &str) -> &'static [&'static str] {
    const GNOME: &str = "org.gnome.desktop.default-applications.terminal";
    const CINNAMON: &str = "org.cinnamon.desktop.default-applications.terminal";
    if desktop.split(':').any(|d| d.eq_ignore_ascii_case("X-Cinnamon")) { &[CINNAMON, GNOME] } else { &[GNOME] }
}

/// Das eingestellte Terminal: `DM_TERMINAL`, sonst die Einstellung der Oberfläche, sonst `x-terminal-emulator` (Vorgabe von
/// Debian, zeigt auf das eigentliche Programm), sonst das erste bekannte vorhandene.
fn terminal() -> Option<PathBuf> {
    if let Some(t) = std::env::var_os("DM_TERMINAL") {
        return which(&t.to_string_lossy());
    }
    let source = gio::SettingsSchemaSource::default();
    let configured: Vec<String> = terminal_schemas(&std::env::var("XDG_CURRENT_DESKTOP").unwrap_or_default())
        .iter()
        .filter(|schema| source.as_ref().is_some_and(|s| s.lookup(schema, true).is_some()))
        .map(|schema| gio::Settings::new(schema).string("exec").to_string())
        .filter(|s| !s.is_empty())
        .collect();
    configured
        .iter()
        .map(String::as_str)
        .chain(["x-terminal-emulator", "gnome-terminal", "kgx", "ptyxis", "konsole", "xfce4-terminal", "tilix", "mate-terminal", "velocitty", "xterm"])
        .find_map(which)
        // x-terminal-emulator ist eine Verknüpfung (Alternativen); das Ziel verrät, welche Schalter gehen
        .map(|p| std::fs::canonicalize(&p).unwrap_or(p))
}

/// Terminal in `dir` öffnen.
pub fn open_terminal(dir: &Path) -> Result<(), String> {
    start_terminal(dir, &[])
}

/// Wie die Terminals den auszuführenden Befehl nehmen.
fn exec_args(program: &str) -> &'static [&'static str] {
    let name = Path::new(program).file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    match name.as_str() {
        n if n.starts_with("gnome-terminal") => &["--"],
        "kgx" | "ptyxis" | "velocitty" => &["--"],
        "xfce4-terminal" | "mate-terminal" => &["-x"],
        _ => &["-e"],
    }
}

/// Terminal im Ordner `dir`, mit `command` darin (leer: die übliche Shell).
fn start_terminal(dir: &Path, command: &[&std::ffi::OsStr]) -> Result<(), String> {
    let program = terminal().ok_or_else(|| tr!("launch-no-terminal"))?;
    let mut cmd = Command::new(&program);
    // „gnome-terminal.wrapper“ (Debian) übersetzt Schalter; direkt gnome-terminal nehmen, wenn es daneben liegt
    let name = program.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    if name.ends_with(".wrapper") && let Some(real) = program.parent().map(|p| p.join(name.trim_end_matches(".wrapper")))
        && real.is_file()
    {
        cmd = Command::new(&real);
    }
    let prog = cmd.get_program().to_string_lossy().into_owned();
    cmd.args(workdir_args(&prog, dir)).current_dir(dir);
    if !command.is_empty() {
        cmd.args(exec_args(&prog)).args(command);
    }
    crate::language::restore(&mut cmd);
    let mut child = cmd.spawn().map_err(|e| tr!("launch-terminal-failed", error = e.to_string()))?;
    // Nicht als Zombie zurücklassen
    std::thread::spawn(move || {
        let _ = child.wait();
    });
    Ok(())
}

/// Anwendungen für einen Typ: Standard zuerst, dann empfohlene, dann weitere.
pub fn apps_for(content_type: &str) -> (Option<gio::AppInfo>, Vec<gio::AppInfo>) {
    let default = gio::AppInfo::default_for_type(content_type, false);
    let mut list: Vec<gio::AppInfo> = Vec::new();
    for a in default
        .iter()
        .cloned()
        .chain(gio::AppInfo::recommended_for_type(content_type))
        .chain(gio::AppInfo::all_for_type(content_type))
    {
        if a.should_show() && !list.iter().any(|b| b.equal(&a)) {
            list.push(a);
        }
    }
    (default, list)
}

/// Dateien mit einer bestimmten Anwendung öffnen.
pub fn launch(app: &gio::AppInfo, files: &[gio::File], widget: &impl IsA<gtk::Widget>) -> Result<(), String> {
    let ctx = crate::language::launch_context(&widget.display());
    app.launch(files, Some(&ctx)).map_err(|e| tr!("launch-failed", name = app.display_name().as_str(), error = e.message()))
}

// ─── Ausführbare Dateien ───────────────────────────────────────────────────────────────────────────

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Program {
    /// Übersetztes Programm (auch AppImage): „Öffnen“ startet es
    Binary,
    /// Skript: „Öffnen“ zeigt es im Editor, ausführen nur auf Wunsch im Terminal
    Script,
}

/// Lässt sich die Datei ausführen? Nötig sind das Recht dazu und ein passender Anfang; das Recht allein genügt
/// nicht (auf USB-Sticks mit FAT haben es alle Dateien). Liest die Datei an, nicht im Oberflächen-Faden aufrufen.
fn program_of(path: &Path) -> Option<Program> {
    let meta = std::fs::metadata(path).ok()?;
    if !meta.is_file() || meta.permissions().mode() & 0o111 == 0 {
        return None;
    }
    let mut head = Vec::new();
    std::fs::File::open(path).ok()?.take(20).read_to_end(&mut head).ok()?;
    if head.starts_with(b"#!") {
        return Some(Program::Script);
    }
    if head.len() < 20 || !head.starts_with(b"\x7fELF") {
        return None;
    }
    let kind = if head[5] == 2 { u16::from_be_bytes([head[16], head[17]]) } else { u16::from_le_bytes([head[16], head[17]]) };
    // 2 = Programm, 3 = Programm oder Bibliothek; Bibliotheken haben das Recht oft auch
    let name = path.file_name()?.to_string_lossy();
    let library = name.ends_with(".so") || name.contains(".so.");
    (kind == 2 || kind == 3 && !library).then_some(Program::Binary)
}

/// Wie [`program_of`], im Hintergrund. Nur Dateien auf diesem Rechner, nichts von Netzlaufwerken.
pub async fn detect(file: &gio::File) -> Option<Program> {
    let path = file.path().filter(|p| file.has_uri_scheme("file") && !p.starts_with(dm_core::index::gvfs_dir()))?;
    gio::spawn_blocking(move || program_of(&path)).await.ok().flatten()
}

/// Datei öffnen: Programme starten, alles andere mit der Standardanwendung.
pub fn open_file(file: gio::File, window: Option<gtk::Window>, notify: Rc<dyn Fn(&str)>) {
    glib::spawn_future_local(async move {
        if detect(&file).await == Some(Program::Binary)
            && let Some(path) = file.path()
        {
            run(&path, window.as_ref(), notify).await;
            return;
        }
        crate::openwith::open(file, window, notify).await;
    });
}

fn name_of(path: &Path) -> String {
    path.file_name().unwrap_or_default().to_string_lossy().into_owned()
}

/// Programm starten, in seinem Ordner und unabhängig von openfileman (es läuft weiter, wenn das Fenster zugeht).
async fn run(path: &Path, window: Option<&gtk::Window>, notify: Rc<dyn Fn(&str)>) {
    let name = name_of(path);
    let mut cmd = Command::new(path);
    cmd.current_dir(path.parent().unwrap_or(Path::new("/")))
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .process_group(0);
    // Damit das neue Fenster nach vorn kommen darf (Wayland)
    if let Some(w) = window
        && let Ok(app) =
            gio::AppInfo::create_from_commandline("true", Some(&name), gio::AppInfoCreateFlags::SUPPORTS_STARTUP_NOTIFICATION)
        && let Some(token) = WidgetExt::display(w).app_launch_context().startup_notify_id(Some(&app), &[])
    {
        cmd.env("XDG_ACTIVATION_TOKEN", token.as_str()).env("DESKTOP_STARTUP_ID", token.as_str());
    }
    crate::language::restore(&mut cmd);
    let mut child = match cmd.spawn() {
        Ok(c) => c,
        Err(e) => {
            notify(&tr!("launch-failed", name = name, error = e.to_string()));
            return;
        }
    };
    let (tx, rx) = async_channel::bounded(1);
    std::thread::spawn(move || {
        let start = Instant::now();
        let status = child.wait();
        // Nur ein Fehler gleich nach dem Start ist eine Meldung wert
        if let Ok(s) = status
            && !s.success()
            && start.elapsed() < Duration::from_secs(5)
        {
            let _ = tx.send_blocking(s);
        }
    });
    // Scheitert es sofort, kommt nur die Fehlermeldung (Hinweise stehen sonst hintereinander an)
    let started = name.clone();
    let say = notify.clone();
    let early = glib::timeout_add_local_once(Duration::from_millis(400), move || say(&tr!("launch-started", name = started.as_str())));
    if let Ok(status) = rx.recv().await {
        if glib::MainContext::default().find_source_by_id(&early).is_some() {
            early.remove();
        }
        let why = status.code().map_or_else(|| status.to_string(), |c| tr!("launch-code", code = c.to_string()));
        notify(&tr!("launch-ended", name = name, why = why));
    }
}

/// Zeigt die Ausgabe und lässt das Terminal offen, bis Enter gedrückt wird. `$0`: Programm, `$1`: [`end_text`].
const IN_TERMINAL: &str = r#""$0"; code=$?; printf "\n$1" "$code"; read -r _"#;

/// Schlusszeile im Terminal, mit `%s` für den Rückgabewert
fn end_text() -> String {
    tr!("launch-terminal-done", code = "%s")
}

/// Programm oder Skript in einem Terminal ausführen, in seinem Ordner.
pub fn run_in_terminal(path: &Path) -> Result<(), String> {
    let dir = path.parent().unwrap_or(Path::new("/"));
    start_terminal(dir, &["sh".as_ref(), "-c".as_ref(), IN_TERMINAL.as_ref(), path.as_os_str(), end_text().as_ref()])
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn programme_erkennen() {
        let d = tempfile::tempdir().unwrap();
        let file = |name: &str, data: &[u8], mode: u32| {
            let p = d.path().join(name);
            std::fs::write(&p, data).unwrap();
            std::fs::set_permissions(&p, std::fs::Permissions::from_mode(mode)).unwrap();
            p
        };
        let elf = |kind: u8| {
            let mut v = b"\x7fELF\x02\x01\x01".to_vec();
            v.resize(16, 0);
            v.extend([kind, 0, 62, 0]);
            v
        };
        assert_eq!(program_of(&file("prog", &elf(3), 0o755)), Some(Program::Binary));
        assert_eq!(program_of(&file("fest", &elf(2), 0o755)), Some(Program::Binary));
        assert_eq!(program_of(&file("ohne-recht", &elf(3), 0o644)), None);
        assert_eq!(program_of(&file("libx.so.6", &elf(3), 0o755)), None, "Bibliothek");
        assert_eq!(program_of(&file("modul.o", &elf(1), 0o755)), None);
        assert_eq!(program_of(&file("los.sh", b"#!/bin/sh\n", 0o755)), Some(Program::Script));
        assert_eq!(program_of(&file("brief.txt", b"Text auf einem FAT-Stick", 0o755)), None);
        assert_eq!(program_of(d.path()), None);
        assert_eq!(program_of(&std::env::current_exe().unwrap()), Some(Program::Binary));
    }

    /// Das Skript für das Terminal: Pfad mit Leerzeichen und Sonderzeichen, Rückgabewert in der Meldung.
    #[test]
    fn befehl_im_terminal() {
        let d = tempfile::tempdir().unwrap();
        let p = d.path().join("mein $(x) 'prog");
        std::fs::write(&p, "#!/bin/sh\necho Hallo\nexit 3\n").unwrap();
        std::fs::set_permissions(&p, std::fs::Permissions::from_mode(0o755)).unwrap();
        let out = Command::new("sh").args(["-c", IN_TERMINAL]).arg(&p).arg(end_text()).stdin(Stdio::null()).output().unwrap();
        let text = String::from_utf8(out.stdout).unwrap();
        assert!(text.starts_with("Hallo\n") && text.contains("Code 3"), "{text}");
        assert_eq!(exec_args("/usr/bin/gnome-terminal"), ["--"]);
        assert_eq!(exec_args("xterm"), ["-e"]);
        assert_eq!(exec_args("/usr/bin/velocitty"), ["--"]);
        assert_eq!(workdir_args("/usr/bin/velocitty", Path::new("/a b")), ["--working-directory=/a b"]);
    }

    #[test]
    fn terminal_der_oberflaeche() {
        assert!(terminal_schemas("X-Cinnamon")[0].starts_with("org.cinnamon."));
        assert_eq!(terminal_schemas("zorin:GNOME"), ["org.gnome.desktop.default-applications.terminal"]);
        assert_eq!(terminal_schemas(""), terminal_schemas("GNOME"));
    }

    #[test]
    fn startordner_je_terminal() {
        let d = Path::new("/tmp/x y");
        assert_eq!(workdir_args("/usr/bin/gnome-terminal", d), vec!["--working-directory=/tmp/x y"]);
        assert_eq!(workdir_args("konsole", d), vec!["--workdir", "/tmp/x y"]);
        assert!(workdir_args("/usr/bin/xterm", d).is_empty());
    }
}
