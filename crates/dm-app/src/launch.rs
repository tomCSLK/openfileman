//! Programme starten (Schritt 2.4): Terminal in einem Ordner, Anwendungen für „Öffnen mit“.

use std::path::{Path, PathBuf};

use adw::prelude::*;
use gtk::gio;

/// Bekannte Terminals und wie sie den Startordner nehmen (alle starten zusätzlich im Ordner).
fn workdir_args(program: &str, dir: &Path) -> Vec<String> {
    let d = dir.to_string_lossy();
    let name = Path::new(program).file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    match name.as_str() {
        n if n.starts_with("gnome-terminal") => vec![format!("--working-directory={d}")],
        "kgx" | "ptyxis" | "tilix" | "xfce4-terminal" | "mate-terminal" => vec![format!("--working-directory={d}")],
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

/// Das eingestellte Terminal: `DM_TERMINAL`, sonst die GNOME-Einstellung (unter Debian/Zorin meist
/// `x-terminal-emulator`, das auf das eigentliche Programm zeigt), sonst das erste bekannte vorhandene.
fn terminal() -> Option<PathBuf> {
    if let Some(t) = std::env::var_os("DM_TERMINAL") {
        return which(&t.to_string_lossy());
    }
    let schema = "org.gnome.desktop.default-applications.terminal";
    let configured = gio::SettingsSchemaSource::default()
        .and_then(|s| s.lookup(schema, true))
        .map(|_| gio::Settings::new(schema).string("exec").to_string())
        .filter(|s| !s.is_empty());
    configured
        .iter()
        .map(String::as_str)
        .chain(["gnome-terminal", "kgx", "ptyxis", "konsole", "xfce4-terminal", "tilix", "mate-terminal", "xterm"])
        .find_map(which)
        // x-terminal-emulator ist eine Verknüpfung (Alternativen); das Ziel verrät, welche Schalter gehen
        .map(|p| std::fs::canonicalize(&p).unwrap_or(p))
}

/// Terminal in `dir` öffnen.
pub fn open_terminal(dir: &Path) -> Result<(), String> {
    let program = terminal().ok_or("Kein Terminal gefunden")?;
    let mut cmd = std::process::Command::new(&program);
    // „gnome-terminal.wrapper“ (Debian) übersetzt Schalter; direkt gnome-terminal nehmen, wenn es daneben liegt
    let name = program.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    if name.ends_with(".wrapper") && let Some(real) = program.parent().map(|p| p.join(name.trim_end_matches(".wrapper")))
        && real.is_file()
    {
        cmd = std::process::Command::new(&real);
    }
    let prog = cmd.get_program().to_string_lossy().into_owned();
    cmd.args(workdir_args(&prog, dir)).current_dir(dir);
    let mut child = cmd.spawn().map_err(|e| format!("Terminal ließ sich nicht starten: {e}"))?;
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
    let ctx = widget.display().app_launch_context();
    app.launch(files, Some(&ctx)).map_err(|e| format!("„{}“ ließ sich nicht starten: {}", app.display_name(), e.message()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn startordner_je_terminal() {
        let d = Path::new("/tmp/x y");
        assert_eq!(workdir_args("/usr/bin/gnome-terminal", d), vec!["--working-directory=/tmp/x y"]);
        assert_eq!(workdir_args("konsole", d), vec!["--workdir", "/tmp/x y"]);
        assert!(workdir_args("/usr/bin/xterm", d).is_empty());
    }
}
