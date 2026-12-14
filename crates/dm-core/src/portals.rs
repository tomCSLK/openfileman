//! Welches Programm die Auswahldialoge anderer Programme zeigt (10.1): `portals.conf` von xdg-desktop-portal.
//!
//! Es gilt nur die erste gefundene Datei; eine eigene ersetzt die des Systems also ganz. Deshalb wird deren Inhalt
//! übernommen und nur eine Zeile ergänzt. Darin steht allein openfileman: xdg-desktop-portal 1.18 nimmt aus einer Liste nicht
//! den Ersten, sondern den, der zur Oberfläche gehört. Fehlt openfileman, fällt das Portal von selbst auf das übliche zurück.

use std::io;
use std::path::{Path, PathBuf};

const GROUP: &str = "[preferred]";
const KEY: &str = "org.freedesktop.impl.portal.FileChooser";
/// Name unserer `.portal`-Datei
pub const NAME: &str = "openfileman";
/// Erste Zeile einer Datei, die es vorher nicht gab
const MARK: &str = "# Written by openfileman (Settings > General). Safe to delete.";

/// Davor, was vorher in der Zeile stand
const BEFORE: &str = "# Before openfileman: ";

pub struct Conf {
    /// `~/.config/xdg-desktop-portal`
    pub user: PathBuf,
    /// Ordner des Systems, der wichtigste zuerst
    pub system: Vec<PathBuf>,
    /// `XDG_CURRENT_DESKTOP`, klein geschrieben
    pub desktops: Vec<String>,
}

impl Conf {
    pub fn of_session() -> Self {
        let sub = |p: PathBuf| p.join("xdg-desktop-portal");
        let mut system: Vec<PathBuf> = gio::glib::system_config_dirs().into_iter().map(sub).collect();
        system.push("/etc/xdg-desktop-portal".into());
        system.push(sub(gio::glib::user_data_dir()));
        system.extend(gio::glib::system_data_dirs().into_iter().map(sub));
        system.push("/usr/share/xdg-desktop-portal".into());
        let desktops = std::env::var("XDG_CURRENT_DESKTOP").unwrap_or_default();
        Self {
            user: sub(gio::glib::user_config_dir()),
            system,
            desktops: desktops.split(':').filter(|d| !d.is_empty()).map(str::to_ascii_lowercase).collect(),
        }
    }

    fn names(&self) -> impl Iterator<Item = String> + '_ {
        self.desktops.iter().map(|d| format!("{d}-portals.conf")).chain(["portals.conf".to_string()])
    }

    fn in_dir(&self, dir: &Path) -> Option<PathBuf> {
        self.names().map(|n| dir.join(n)).find(|p| p.is_file())
    }

    fn system_file(&self) -> Option<PathBuf> {
        self.system.iter().find_map(|d| self.in_dir(d))
    }

    /// Ist openfileman eingetragen? Auch ein Eintrag für das ganze System zählt.
    pub fn is_on(&self) -> bool {
        let file = self.in_dir(&self.user).or_else(|| self.system_file());
        file.and_then(|f| std::fs::read_to_string(f).ok()).is_some_and(|t| first_is_us(&t))
    }

    pub fn set(&self, on: bool) -> io::Result<()> {
        let own = self.in_dir(&self.user);
        if on {
            let (file, text) = match own {
                Some(f) => {
                    let text = std::fs::read_to_string(&f)?;
                    (f, text)
                }
                None => {
                    let (name, text) = match self.system_file() {
                        Some(f) => (f.file_name().map(PathBuf::from), std::fs::read_to_string(&f)?),
                        None => (self.names().next().map(PathBuf::from), String::new()),
                    };
                    (self.user.join(name.unwrap_or_else(|| "portals.conf".into())), format!("{MARK}\n{text}"))
                }
            };
            return write(&file, &added(&text));
        }
        let Some(file) = own else { return Ok(()) };
        let text = std::fs::read_to_string(&file)?;
        let rest = removed(&text);
        // Nur für uns angelegt und seither nicht ergänzt: weg damit, dann gilt wieder die des Systems
        let before = self.system_file().and_then(|f| std::fs::read_to_string(f).ok()).unwrap_or_default();
        match rest.strip_prefix(MARK) {
            Some(r) if r.trim() == before.trim() || entries(r).is_empty() => std::fs::remove_file(&file),
            _ if rest == text => Ok(()),
            _ => write(&file, &rest),
        }
    }
}

/// Erst daneben schreiben, dann umbenennen: eine halbe Datei schaltete alle Portale um.
fn write(file: &Path, text: &str) -> io::Result<()> {
    // Verweise (z. B. in eine Sammlung von Einstellungsdateien) bleiben welche
    let file = std::fs::canonicalize(file).unwrap_or_else(|_| file.to_path_buf());
    let dir = file.parent().unwrap_or(Path::new("."));
    std::fs::create_dir_all(dir)?;
    let mut tmp = tempfile::Builder::new().prefix(".portals").permissions(mode()).tempfile_in(dir)?;
    io::Write::write_all(&mut tmp, text.as_bytes())?;
    tmp.persist(&file).map(|_| ()).map_err(|e| e.error)
}

fn mode() -> std::fs::Permissions {
    std::os::unix::fs::PermissionsExt::from_mode(0o644)
}

/// Zeilen mit Nummer, Schlüssel und Wert im Abschnitt `[preferred]`
fn entries(text: &str) -> Vec<(usize, &str, &str)> {
    let mut inside = false;
    let mut out = Vec::new();
    for (i, line) in text.lines().enumerate() {
        let l = line.trim();
        if l.starts_with('[') {
            inside = l == GROUP;
        } else if inside
            && !l.starts_with('#')
            && let Some((k, v)) = l.split_once('=')
        {
            out.push((i, k.trim(), v.trim()));
        }
    }
    out
}

fn parts(value: &str) -> impl Iterator<Item = &str> {
    value.split(';').map(str::trim).filter(|p| !p.is_empty())
}

fn first_is_us(text: &str) -> bool {
    entries(text).iter().find(|e| e.1 == KEY).is_some_and(|e| parts(e.2).next() == Some(NAME))
}

fn added(text: &str) -> String {
    if first_is_us(text) {
        return text.to_string();
    }
    let found = entries(text);
    let new = format!("{KEY}={NAME}");
    let mut lines: Vec<String> = text.lines().map(str::to_string).collect();
    if let Some((i, _, v)) = found.iter().find(|e| e.1 == KEY) {
        lines[*i] = format!("{BEFORE}{v}");
        lines.insert(i + 1, new);
    } else {
        match lines.iter().position(|l| l.trim() == GROUP) {
            Some(i) => lines.insert(i + 1, new),
            None => lines.extend([GROUP.to_string(), new]),
        }
    }
    lines.join("\n") + "\n"
}

fn removed(text: &str) -> String {
    let found = entries(text);
    let Some((i, _, v)) = found.iter().find(|e| e.1 == KEY) else { return text.to_string() };
    let others: Vec<&str> = parts(v).filter(|p| *p != NAME).collect();
    if others.len() == parts(v).count() {
        return text.to_string();
    }
    let mut lines: Vec<String> = text.lines().map(str::to_string).collect();
    let before = i.checked_sub(1).and_then(|b| lines[b].strip_prefix(BEFORE).map(str::to_string));
    match before {
        Some(b) => {
            lines[*i] = format!("{KEY}={b}");
            lines.remove(i - 1);
        }
        // Von Hand ergänzt: das bleibt
        None if !others.is_empty() => lines[*i] = format!("{KEY}={};", others.join(";")),
        None => {
            lines.remove(*i);
        }
    }
    lines.join("\n") + "\n"
}

#[cfg(test)]
mod tests {
    use super::*;

    const GNOME: &str = "[preferred]\ndefault=gnome;gtk;\norg.freedesktop.impl.portal.Secret=gnome-keyring;\n";

    fn conf(dir: &Path) -> Conf {
        Conf { user: dir.join("user"), system: vec![dir.join("etc"), dir.join("share")], desktops: vec!["zorin".into(), "gnome".into()] }
    }

    #[test]
    fn zeile_dazu_und_weg() {
        let on = added(GNOME);
        assert!(on.contains("\norg.freedesktop.impl.portal.FileChooser=openfileman\n"));
        assert!(on.contains("Secret=gnome-keyring;"));
        assert!(first_is_us(&on) && !first_is_us(GNOME));
        assert_eq!(added(&on), on);
        assert_eq!(removed(&on), GNOME);
        assert_eq!(removed(GNOME), GNOME);
    }

    #[test]
    fn eigene_wahl_bleibt() {
        let own = "# von mir\n[preferred]\ndefault=gnome\norg.freedesktop.impl.portal.FileChooser=kde\n";
        let on = added(own);
        assert!(on.contains("FileChooser=openfileman\n") && on.starts_with("# von mir\n"));
        assert_eq!(removed(&on), own);
        assert!(removed("[preferred]\norg.freedesktop.impl.portal.FileChooser=openfileman;gtk\n").contains("FileChooser=gtk;\n"));
        // Derselbe Schlüssel in einem anderen Abschnitt zählt nicht
        assert!(!first_is_us("[x]\norg.freedesktop.impl.portal.FileChooser=openfileman\n"));
        assert_eq!(added(""), "[preferred]\norg.freedesktop.impl.portal.FileChooser=openfileman\n");
    }

    #[test]
    fn datei_an_und_aus() {
        let d = tempfile::tempdir().unwrap();
        let c = conf(d.path());
        std::fs::create_dir_all(d.path().join("share")).unwrap();
        std::fs::write(d.path().join("share/gnome-portals.conf"), GNOME).unwrap();
        assert!(!c.is_on());
        c.set(true).unwrap();
        let file = d.path().join("user/gnome-portals.conf");
        let text = std::fs::read_to_string(&file).unwrap();
        assert!(c.is_on() && text.starts_with(MARK) && text.contains("Secret=gnome-keyring"));
        c.set(true).unwrap();
        assert_eq!(std::fs::read_to_string(&file).unwrap(), text);
        c.set(false).unwrap();
        assert!(!c.is_on() && !file.exists());
        c.set(false).unwrap();
    }

    #[test]
    fn vorhandene_datei_bleibt() {
        let d = tempfile::tempdir().unwrap();
        let c = conf(d.path());
        std::fs::create_dir_all(&c.user).unwrap();
        let file = c.user.join("portals.conf");
        std::fs::write(&file, "[preferred]\ndefault=gtk\n").unwrap();
        c.set(true).unwrap();
        assert!(c.is_on());
        c.set(false).unwrap();
        assert_eq!(std::fs::read_to_string(&file).unwrap(), "[preferred]\ndefault=gtk\n");
    }

    #[test]
    fn ohne_datei_des_systems() {
        let d = tempfile::tempdir().unwrap();
        let c = conf(d.path());
        c.set(true).unwrap();
        assert!(c.is_on() && c.user.join("zorin-portals.conf").exists());
        c.set(false).unwrap();
        assert!(!c.user.join("zorin-portals.conf").exists());
    }
}
