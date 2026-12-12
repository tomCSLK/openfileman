//! Vorschaubilder nach dem freedesktop-Standard (Schritt 5.1): Ablage unter `~/.cache/thumbnails`, gemeinsam mit
//! „Dateien“ und anderen Programmen, und Erzeugen mit den im System eingetragenen Programmen (`*.thumbnailer`).
//!
//! Diese Programme lesen auch fremde Dateien (Downloads). Sie laufen deshalb immer in einer Sandbox (`bwrap`, wie bei
//! GNOME): ohne Netz, ohne den Persönlichen Ordner, nur mit dieser einen Datei zum Lesen. Ohne `bwrap` wird nichts
//! erzeugt, vorhandene Bilder werden trotzdem gezeigt.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

use gio::glib;

/// Größenstufen des Standards: Ordnername und längste Seite.
const SIZES: [(&str, u32); 4] = [("normal", 128), ("large", 256), ("x-large", 512), ("xx-large", 1024)];
/// Eigener Ordner für „daraus wird kein Bild“ (jedes Programm führt nach dem Standard seinen eigenen)
const FAIL: &str = "fail/openfileman";
/// So lange darf ein Programm für ein Bild brauchen
const TIMEOUT: Duration = Duration::from_secs(20);

/// Namen in der Sandbox. Dieselben wie bei GNOME: das AppArmor-Profil von Evince (PDF) lässt nur sie zu.
const INPUT: &str = "/tmp/gnome-desktop-file-to-thumbnail";
const OUTPUT: &str = "gnome-desktop-thumbnailer.png";

// ─── Ablage ────────────────────────────────────────────────────────────────────────────────────────

/// Dateiname eines Vorschaubildes: MD5 der Adresse.
pub fn file_name(uri: &str) -> String {
    let sum = glib::compute_checksum_for_string(glib::ChecksumType::Md5, uri);
    format!("{}.png", sum.map(|s| s.to_string()).unwrap_or_default())
}

/// Größenstufe, in der ein neues Bild für `px` Pixel abgelegt wird (etwas kleiner genügt).
pub fn size_for(px: u32) -> u32 {
    SIZES.iter().map(|(_, s)| *s).filter(|s| *s >= 256).find(|s| s * 11 / 10 >= px).unwrap_or(1024)
}

/// Wo ein Bild für `px` Pixel liegen könnte: zuerst die passende Stufe, dann größere, zuletzt kleinere, die reichen.
pub fn candidates(root: &Path, uri: &str, px: u32) -> Vec<PathBuf> {
    let name = file_name(uri);
    let want = size_for(px);
    let path = |dir: &str| root.join(dir).join(&name);
    let mut list: Vec<PathBuf> = SIZES.iter().filter(|(_, s)| *s >= want).map(|(d, _)| path(d)).collect();
    list.extend(SIZES.iter().rev().filter(|(_, s)| *s < want && s * 11 / 10 >= px).map(|(d, _)| path(d)));
    list
}

/// Ablageort eines neuen Bildes der Stufe `size`.
pub fn target(root: &Path, uri: &str, size: u32) -> PathBuf {
    let dir = SIZES.iter().find(|(_, s)| *s == size).map_or("large", |(d, _)| d);
    root.join(dir).join(file_name(uri))
}

/// Merker „daraus wird kein Bild“.
pub fn fail_marker(root: &Path, uri: &str) -> PathBuf {
    root.join(FAIL).join(file_name(uri))
}

// ─── Programme ─────────────────────────────────────────────────────────────────────────────────────

/// Dateityp → Befehl aus den `*.thumbnailer`-Dateien.
#[derive(Default, Debug)]
pub struct Registry(HashMap<String, String>);

impl Registry {
    /// `dirs` in der Reihenfolge des Vorrangs (der eigene Ordner zuerst), `disabled`: abgeschaltete Dateitypen.
    pub fn load(dirs: &[PathBuf], disabled: &[String]) -> Self {
        let mut map = HashMap::new();
        for dir in dirs {
            let Ok(rd) = std::fs::read_dir(dir.join("thumbnailers")) else { continue };
            let mut files: Vec<PathBuf> =
                rd.flatten().map(|e| e.path()).filter(|p| p.extension().is_some_and(|x| x == "thumbnailer")).collect();
            files.sort();
            for f in files {
                let Some((exec, types)) = std::fs::read_to_string(f).ok().as_deref().and_then(parse) else { continue };
                for t in types.into_iter().filter(|t| !disabled.contains(t)) {
                    map.entry(t).or_insert_with(|| exec.clone());
                }
            }
        }
        Self(map)
    }

    pub fn command(&self, content_type: &str) -> Option<&str> {
        self.0.get(content_type).map(String::as_str)
    }
}

/// Befehl und Dateitypen; `None`, wenn das Programm fehlt.
fn parse(text: &str) -> Option<(String, Vec<String>)> {
    let mut inside = false;
    let (mut exec, mut types) = (None, Vec::new());
    for line in text.lines().map(str::trim) {
        if line.starts_with('[') {
            inside = line == "[Thumbnailer Entry]";
            continue;
        }
        let Some((key, value)) = line.split_once('=').filter(|_| inside) else { continue };
        match key.trim() {
            "TryExec" => {
                glib::find_program_in_path(value.trim())?;
            }
            "Exec" => exec = Some(value.trim().to_string()),
            "MimeType" => types = value.split(';').map(str::trim).filter(|t| !t.is_empty()).map(String::from).collect(),
            _ => {}
        }
    }
    Some((exec?, types))
}

/// Befehlszeile für die Sandbox: `%i` Pfad, `%u` Adresse, `%o` Ziel, `%s` Größe.
fn arguments(exec: &str, input: &str, output: &str, size: u32) -> Option<Vec<String>> {
    let parts = glib::shell_parse_argv(exec).ok()?;
    Some(
        parts
            .iter()
            .map(|p| {
                let (p, mut out) = (p.to_string_lossy(), String::new());
                let mut chars = p.chars();
                while let Some(c) = chars.next() {
                    match (c, if c == '%' { chars.next() } else { None }) {
                        ('%', Some('i')) => out.push_str(input),
                        ('%', Some('u')) => out.push_str(&format!("file://{input}")),
                        ('%', Some('o')) => out.push_str(output),
                        ('%', Some('s')) => out.push_str(&size.to_string()),
                        ('%', Some(x)) => out.push(x),
                        _ => out.push(c),
                    }
                }
                out
            })
            .collect(),
    )
}

#[derive(Debug, PartialEq, Eq)]
pub enum MakeError {
    /// Aus dieser Datei wird kein Bild (merken und nicht wieder versuchen)
    Unusable,
    /// Liegt nicht an der Datei: Sandbox oder Programm fehlt, kein Platz …
    Setup(String),
}

/// Fertiges Bild in einem Arbeitsordner, der mit diesem Wert verschwindet.
pub struct Made {
    dir: tempfile::TempDir,
}

impl Made {
    pub fn png(&self) -> PathBuf {
        self.dir.path().join(OUTPUT)
    }
}

/// Vorschaubild von `file` mit dem Befehl `exec` erzeugen. Dauert je nach Datei 50 ms bis einige Sekunden.
pub fn make(exec: &str, file: &Path, size: u32) -> Result<Made, MakeError> {
    let setup = |e: &dyn std::fmt::Display| MakeError::Setup(e.to_string());
    let bwrap = glib::find_program_in_path("bwrap").ok_or_else(|| setup(&"bwrap fehlt"))?;
    let dir = tempfile::Builder::new().prefix("openfileman-").tempdir().map_err(|e| setup(&e))?;
    // Die Endung hilft manchen Programmen beim Erkennen; sonst bleibt vom Namen nichts
    let ext: String = file
        .extension()
        .map(|e| e.to_string_lossy().chars().filter(char::is_ascii_alphanumeric).take(16).collect())
        .unwrap_or_default();
    let input = if ext.is_empty() { INPUT.to_string() } else { format!("{INPUT}.{ext}") };
    let args = arguments(exec, &input, &format!("/tmp/{OUTPUT}"), size).filter(|a| !a.is_empty());
    let args = args.ok_or_else(|| setup(&"Befehl nicht lesbar"))?;
    let program = glib::find_program_in_path(&args[0]).ok_or_else(|| setup(&format!("{} fehlt", args[0])))?;

    // Mit niedrigem Vorrang, damit Blättern und Kopieren nicht darunter leiden
    let mut cmd = Command::new("nice");
    cmd.args(["-n", "10"]).arg(bwrap);
    cmd.args(["--unshare-all", "--new-session", "--die-with-parent", "--clearenv", "--chdir", "/"]);
    cmd.args(["--ro-bind", "/usr", "/usr"]);
    for d in ["/bin", "/lib", "/lib64", "/sbin"] {
        match std::fs::read_link(d) {
            Ok(to) => cmd.arg("--symlink").arg(to).arg(d),
            Err(_) => cmd.args(["--ro-bind-try", d, d]),
        };
    }
    for d in ["/etc/ld.so.cache", "/etc/alternatives", "/etc/fonts", "/var/cache/fontconfig"] {
        cmd.args(["--ro-bind-try", d, d]);
    }
    if !program.starts_with("/usr") {
        cmd.arg("--ro-bind").arg(&program).arg(&program);
    }
    cmd.args(["--proc", "/proc", "--dev", "/dev"]);
    cmd.arg("--bind").arg(dir.path()).arg("/tmp");
    cmd.arg("--ro-bind").arg(file).arg(&input);
    for (k, v) in [("PATH", "/usr/bin:/bin"), ("HOME", "/tmp"), ("GIO_USE_VFS", "local"), ("LC_ALL", "C.UTF-8")] {
        cmd.args(["--setenv", k, v]);
    }
    cmd.arg("--").arg(&program).args(&args[1..]);
    cmd.stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null());

    let mut child = cmd.spawn().map_err(|e| setup(&e))?;
    let start = Instant::now();
    let status = loop {
        match child.try_wait().map_err(|e| setup(&e))? {
            Some(s) => break s,
            None if start.elapsed() > TIMEOUT => {
                let _ = child.kill();
                let _ = child.wait();
                return Err(MakeError::Unusable);
            }
            None => std::thread::sleep(Duration::from_millis(4)),
        }
    };
    let made = Made { dir };
    // Kein Verweis: die Sandbox könnte sonst auf eine fremde Datei zeigen lassen
    let ok = std::fs::symlink_metadata(made.png()).is_ok_and(|m| m.is_file() && m.len() > 0);
    if status.success() && ok { Ok(made) } else { Err(MakeError::Unusable) }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Beispiel aus dem Standard.
    #[test]
    fn name_nach_standard() {
        assert_eq!(file_name("file:///home/jens/photos/me.png"), "c6ee772d9e49320e97ec29a7eb5b1697.png");
    }

    #[test]
    fn passende_stufen() {
        let dirs = |px| -> Vec<String> {
            candidates(Path::new("/c"), "file:///a", px)
                .iter()
                .map(|p| p.parent().unwrap().file_name().unwrap().to_string_lossy().into_owned())
                .collect()
        };
        assert_eq!(dirs(120), ["large", "x-large", "xx-large", "normal"]);
        assert_eq!(dirs(240), ["large", "x-large", "xx-large"]);
        assert_eq!(dirs(300), ["x-large", "xx-large"]);
        assert_eq!(size_for(268), 256);
        assert_eq!(size_for(5000), 1024);
        assert!(target(Path::new("/c"), "file:///a", 512).starts_with("/c/x-large"));
    }

    #[test]
    fn programme_lesen() {
        let d = tempfile::tempdir().unwrap();
        let (eigen, system) = (d.path().join("eigen"), d.path().join("system"));
        for p in [&eigen, &system] {
            std::fs::create_dir_all(p.join("thumbnailers")).unwrap();
        }
        let write = |dir: &Path, name: &str, text: &str| std::fs::write(dir.join("thumbnailers").join(name), text).unwrap();
        write(&eigen, "a.thumbnailer", "[Thumbnailer Entry]\nTryExec=sh\nExec=sh eigen %i\nMimeType=image/x-a;\n");
        write(&system, "a.thumbnailer", "[Thumbnailer Entry]\nExec=sh system %i\nMimeType=image/x-a;image/x-b;image/x-c\n");
        write(&system, "b.thumbnailer", "[Thumbnailer Entry]\nTryExec=gibt-es-nicht-xyz\nExec=x %i\nMimeType=image/x-d;\n");
        write(&system, "c.txt", "[Thumbnailer Entry]\nExec=x\nMimeType=image/x-e;\n");
        let r = Registry::load(&[eigen, system], &["image/x-c".into()]);
        assert_eq!(r.command("image/x-a"), Some("sh eigen %i"));
        assert_eq!(r.command("image/x-b"), Some("sh system %i"));
        for t in ["image/x-c", "image/x-d", "image/x-e"] {
            assert_eq!(r.command(t), None, "{t}");
        }
    }

    #[test]
    fn platzhalter() {
        let a = arguments("prog -s %s '%u' %i --aus=%o 100%%", "/tmp/e.pdf", "/tmp/a.png", 256).unwrap();
        assert_eq!(a, ["prog", "-s", "256", "file:///tmp/e.pdf", "/tmp/e.pdf", "--aus=/tmp/a.png", "100%"]);
        assert!(arguments("prog 'offen", "", "", 1).is_none());
    }

    /// Handtest (braucht bwrap und Benutzer-Namensräume): Das Programm sieht nur seine eine Datei, kein Netz, und
    /// kann die Datei nicht ändern.
    #[test]
    #[ignore]
    fn sandbox() {
        let d = tempfile::tempdir().unwrap();
        let f = d.path().join("mein bild $(x).dat");
        std::fs::write(&f, "Inhalt").unwrap();
        let home = glib::home_dir();
        let run = |script: &str| make(&format!("sh -c '{script}'"), &f, 128);
        assert_eq!(std::fs::read_to_string(run("cat %i > %o").unwrap().png()).unwrap(), "Inhalt");
        assert!(run(&format!("ls {} && echo x > %o", home.display())).is_err(), "Persönlicher Ordner sichtbar");
        assert!(run("test $(wc -l < /proc/net/dev) -gt 3 && echo x > %o").is_err(), "Netz sichtbar");
        assert!(run("echo boese > %i && echo x > %o").is_err(), "Datei beschreibbar");
        assert_eq!(std::fs::read_to_string(&f).unwrap(), "Inhalt");
        assert!(run("ln -s /etc/passwd %o").is_err(), "Verweis angenommen");
        assert!(run("exit 3").is_err());
    }
}
