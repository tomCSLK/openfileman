//! Fremde Programme, die eine Datei lesen (Vorschaubilder, PDF-Seiten, 7z): immer in einer Sandbox (`bwrap`, wie bei
//! GNOME), ohne Netz, ohne den Persönlichen Ordner, nur mit dieser einen Datei zum Lesen.

use std::io::{self, Read};
use std::path::Path;
use std::process::{Child, Command, Stdio};
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use gio::glib;

/// Befehl vorbereiten: `program` sieht `file` als `input` (unter `/tmp`) und darf nur in `dir` schreiben, ohne
/// `dir` nirgends. Die Argumente des Programms hängt der Aufrufer an. `None`: `bwrap` oder das Programm fehlt.
pub fn command(program: &str, file: &Path, input: &str, dir: Option<&Path>) -> Option<Command> {
    let bwrap = glib::find_program_in_path("bwrap")?;
    let program = glib::find_program_in_path(program)?;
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
    // `localtime`: 7z nennt Zeiten in Ortszeit
    for d in ["/etc/ld.so.cache", "/etc/localtime", "/etc/alternatives", "/etc/fonts", "/var/cache/fontconfig"] {
        cmd.args(["--ro-bind-try", d, d]);
    }
    if !program.starts_with("/usr") {
        cmd.arg("--ro-bind").arg(&program).arg(&program);
    }
    cmd.args(["--proc", "/proc", "--dev", "/dev"]);
    match dir {
        Some(d) => cmd.arg("--bind").arg(d).arg("/tmp"),
        None => cmd.args(["--tmpfs", "/tmp"]),
    };
    cmd.arg("--ro-bind").arg(file).arg(input);
    for (k, v) in [("PATH", "/usr/bin:/bin"), ("HOME", "/tmp"), ("GIO_USE_VFS", "local"), ("LC_ALL", "C.UTF-8")] {
        cmd.args(["--setenv", k, v]);
    }
    cmd.arg("--").arg(&program);
    cmd.stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null());
    Some(cmd)
}

/// Hinweis für die Oberfläche, wenn [`blocked`] zutrifft.
pub const BLOCKED: &str = "Das System lässt die Sandbox (bubblewrap) nicht zu.";

/// Letzte Probe: wann, und ob die Sandbox gesperrt war
static PROBE: Mutex<Option<(Instant, bool)>> = Mutex::new(None);

/// Verbietet das System die Sandbox? Ubuntu lässt sie ab Werk nur Programmen mit eigenem AppArmor-Profil (unseres
/// liegt im Paket). `bwrap` endet dann mit 1, wie viele Programme bei einer kaputten Datei; deshalb nach einem
/// Fehlschlag hier fragen. Probiert es mit `true` aus (wenige Millisekunden); was geht, bleibt gemerkt, eine Sperre
/// nur kurz, falls sie inzwischen behoben ist. Fehlt `bwrap`, ist das keine Sperre.
pub fn blocked() -> bool {
    let mut probe = PROBE.lock().unwrap();
    if let Some((at, blocked)) = *probe
        && (!blocked || at.elapsed() < Duration::from_secs(30))
    {
        return blocked;
    }
    let Some(mut cmd) = command("true", Path::new("/usr/bin/true"), "/tmp/datei", None) else { return false };
    let Ok(mut child) = cmd.spawn() else { return false };
    let blocked = matches!(wait(&mut child, Duration::from_secs(5), &AtomicBool::new(false)), Ok(Some(false)));
    *probe = Some((Instant::now(), blocked));
    blocked
}

/// Wie [`blocked`], aber ohne selbst zu probieren: war sie bei der letzten Probe gesperrt?
pub fn known_blocked() -> bool {
    PROBE.lock().unwrap().is_some_and(|(_, blocked)| blocked)
}

/// Auf das Ende warten; nach der Zeit oder bei Abbruch wird das Programm beendet (`None`), sonst: erfolgreich?
pub fn wait(child: &mut Child, limit: Duration, cancel: &AtomicBool) -> io::Result<Option<bool>> {
    let start = Instant::now();
    loop {
        if let Some(s) = child.try_wait()? {
            return Ok(Some(s.success()));
        }
        if start.elapsed() > limit || cancel.load(Ordering::Relaxed) {
            let _ = child.kill();
            let _ = child.wait();
            return Ok(None);
        }
        std::thread::sleep(Duration::from_millis(4));
    }
}

pub struct Output {
    pub success: bool,
    /// Zeitgrenze oder Abbruch: die Ausgabe hört mittendrin auf
    pub cut: bool,
    pub stdout: Vec<u8>,
    pub stderr: Vec<u8>,
}

/// Ausführen und die Ausgabe einsammeln, höchstens `max` Bytes (was darüber geht, fehlt am Ende). Nach der
/// Zeitgrenze gibt es, was bis dahin kam, ohne `success`.
pub fn output(mut cmd: Command, limit: Duration, max: u64, cancel: &AtomicBool) -> Option<Output> {
    let mut child = cmd.stdout(Stdio::piped()).stderr(Stdio::piped()).spawn().ok()?;
    let (out, err) = (child.stdout.take()?, child.stderr.take()?);
    // Beide Kanäle bis zum Ende leeren, sonst bliebe das Programm an einer vollen Leitung hängen
    fn drain(mut from: impl Read + Send + 'static, max: u64) -> std::thread::JoinHandle<Vec<u8>> {
        std::thread::spawn(move || {
            let mut data = Vec::new();
            let _ = Read::by_ref(&mut from).take(max).read_to_end(&mut data);
            let _ = io::copy(&mut from, &mut io::sink());
            data
        })
    }
    let (out, err) = (drain(out, max), drain(err, 64 << 10));
    let ended = wait(&mut child, limit, cancel);
    let (stdout, stderr) = (out.join().ok()?, err.join().ok()?);
    let ended = ended.ok()?;
    Some(Output { success: ended == Some(true), cut: ended.is_none(), stdout, stderr })
}
