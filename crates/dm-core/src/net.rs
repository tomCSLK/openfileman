//! Netzorte (Phase 3): Ziel einer Adresse (Rechner, Port) und eine schnelle Probe, ob der Server antwortet,
//! bevor gvfs gefragt wird. gvfs wartet bei einem ausgeschalteten NAS lange; die Probe öffnet nur eine
//! TCP-Verbindung mit hartem Zeitlimit (Entwurf: „nicht erreichbar – nach 0,8 s abgebrochen“). Läuft im
//! Hintergrund, nie im Oberflächen-Thread.

use std::net::{SocketAddr, TcpStream, ToSocketAddrs};
use std::sync::mpsc;
use std::time::{Duration, Instant};

/// Zeitlimit für den Verbindungsaufbau (Entwurf).
pub const CONNECT_TIMEOUT: Duration = Duration::from_millis(800);
/// Zeitlimit für die Namensauflösung (z. B. „nas“ über mDNS oder den Router).
pub const RESOLVE_TIMEOUT: Duration = Duration::from_millis(1500);

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Target {
    pub scheme: String,
    pub host: String,
    pub port: u16,
}

/// Übliche Ports der Netz-Schemata von gvfs.
pub fn default_port(scheme: &str) -> Option<u16> {
    Some(match scheme {
        "smb" => 445,
        "sftp" | "ssh" => 22,
        "ftp" => 21,
        "ftps" => 990,
        "dav" | "http" => 80,
        "davs" | "https" => 443,
        "afp" => 548,
        "nfs" => 2049,
        _ => return None,
    })
}

/// Rechner und Port einer Netzadresse; `None` für lokale und virtuelle Orte (file, trash, recent …) und
/// für `smb://` ohne Rechner (Netzwerk durchsuchen).
pub fn target_of(uri: &str) -> Option<Target> {
    let u = gio::glib::Uri::parse(uri, gio::glib::UriFlags::NON_DNS).ok()?;
    let scheme = u.scheme().to_lowercase();
    let port = default_port(&scheme)?;
    let host = u.host()?.to_string();
    if host.is_empty() {
        return None;
    }
    let port = if u.port() > 0 { u.port() as u16 } else { port };
    Some(Target { scheme, host, port })
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ProbeError {
    /// Name nicht auflösbar
    UnknownHost,
    /// Rechner da, Dienst nicht (Port zu)
    Refused,
    /// Keine Antwort im Zeitlimit
    Timeout(Duration),
    Other(String),
}

impl ProbeError {
    /// Für die Meldung „„nas“ … “.
    pub fn describe(&self) -> String {
        match self {
            ProbeError::UnknownHost => "nicht gefunden (Name unbekannt)".into(),
            ProbeError::Refused => "erreichbar, aber der Dienst antwortet nicht (Verbindung abgelehnt)".into(),
            ProbeError::Timeout(d) => format!("nicht erreichbar – nach {} abgebrochen", seconds(*d)),
            ProbeError::Other(m) => format!("nicht erreichbar ({m})"),
        }
    }
}

/// 0,8 s, 1,5 s (deutsch, eine Nachkommastelle)
pub fn seconds(d: Duration) -> String {
    format!("{:.1} s", d.as_secs_f64()).replace('.', ",")
}

/// Antwortet der Server? Gibt die Zeit bis zur Verbindung zurück. Blockiert höchstens etwa
/// `RESOLVE_TIMEOUT + CONNECT_TIMEOUT` (je Adresse, höchstens zwei Adressen).
pub fn probe(t: &Target) -> Result<Duration, ProbeError> {
    probe_with(t, CONNECT_TIMEOUT)
}

pub fn probe_with(t: &Target, timeout: Duration) -> Result<Duration, ProbeError> {
    let addrs = resolve(&t.host, t.port)?;
    let mut last = ProbeError::UnknownHost;
    // IPv4 zuerst: viele Heimgeräte melden IPv6-Adressen, die nicht antworten
    let mut addrs = addrs;
    addrs.sort_by_key(|a| a.is_ipv6());
    for addr in addrs.iter().take(2) {
        let start = Instant::now();
        match TcpStream::connect_timeout(addr, timeout) {
            Ok(_) => return Ok(start.elapsed()),
            Err(e) if e.kind() == std::io::ErrorKind::ConnectionRefused => return Err(ProbeError::Refused),
            Err(e) if e.kind() == std::io::ErrorKind::TimedOut || e.kind() == std::io::ErrorKind::WouldBlock => {
                last = ProbeError::Timeout(timeout)
            }
            Err(e) => last = ProbeError::Other(e.to_string()),
        }
    }
    Err(last)
}

/// Namensauflösung mit Zeitlimit (die Bibliothek kennt keins; daher in einem eigenen Faden).
fn resolve(host: &str, port: u16) -> Result<Vec<SocketAddr>, ProbeError> {
    let (tx, rx) = mpsc::channel();
    let target = (host.trim_start_matches('[').trim_end_matches(']').to_string(), port);
    std::thread::spawn(move || {
        let _ = tx.send(target.to_socket_addrs().map(|a| a.collect::<Vec<_>>()));
    });
    match rx.recv_timeout(RESOLVE_TIMEOUT) {
        Ok(Ok(a)) if !a.is_empty() => Ok(a),
        Ok(_) => Err(ProbeError::UnknownHost),
        Err(_) => Err(ProbeError::Timeout(RESOLVE_TIMEOUT)),
    }
}

// ─── Lesezeichen (`~/.config/gtk-3.0/bookmarks`, wie Nautilus) ───────────────────────────────────────

/// Zeilen „URI [Name]“; leere Zeilen fallen weg.
pub fn parse_bookmarks(text: &str) -> Vec<(String, Option<String>)> {
    text.lines()
        .filter_map(|l| {
            let mut it = l.splitn(2, ' ');
            let uri = it.next()?.trim();
            if uri.is_empty() {
                return None;
            }
            let label = it.next().map(|x| x.trim().to_string()).filter(|x| !x.is_empty());
            Some((uri.to_string(), label))
        })
        .collect()
}

fn same_place(a: &str, b: &str) -> bool {
    a.trim_end_matches('/') == b.trim_end_matches('/')
}

/// Lesezeichen anfügen oder (gleiche Adresse) umbenennen; alle anderen Zeilen bleiben unverändert.
pub fn add_bookmark(text: &str, uri: &str, label: Option<&str>) -> String {
    let line = match label.map(str::trim).filter(|l| !l.is_empty()) {
        Some(l) => format!("{uri} {l}"),
        None => uri.to_string(),
    };
    let mut found = false;
    let mut out: Vec<String> = text
        .lines()
        .map(|l| {
            let u = l.split(' ').next().unwrap_or("");
            if !found && same_place(u, uri) {
                found = true;
                line.clone()
            } else {
                l.to_string()
            }
        })
        .collect();
    if !found {
        out.retain(|l| !l.trim().is_empty());
        out.push(line);
    }
    let mut s = out.join("\n");
    s.push('\n');
    s
}

/// Lesezeichen mit dieser Adresse entfernen.
pub fn remove_bookmark(text: &str, uri: &str) -> String {
    let mut s: String = text
        .lines()
        .filter(|l| !same_place(l.split(' ').next().unwrap_or(""), uri))
        .collect::<Vec<_>>()
        .join("\n");
    if !s.is_empty() {
        s.push('\n');
    }
    s
}

/// Grobe Prüfung einer eingegebenen Adresse; Fehlertext für den Dialog.
pub fn check_address(text: &str) -> Result<String, &'static str> {
    let t = text.trim();
    if t.is_empty() {
        return Err("Adresse fehlt");
    }
    // ohne Schema: wie Nautilus als SMB-Freigabe deuten wäre geraten; lieber nachfragen
    if !t.contains("://") {
        return Err("Adresse mit Art angeben, z. B. smb://rechner/freigabe oder sftp://rechner/");
    }
    if target_of(t).is_none() {
        let scheme = t.split("://").next().unwrap_or("");
        return Err(if default_port(&scheme.to_lowercase()).is_none() {
            "Diese Art wird nicht unterstützt (smb, sftp, ftp, dav, davs, afp, nfs)"
        } else {
            "Rechner fehlt"
        });
    }
    Ok(t.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lesezeichen() {
        let text = "file:///home/ich/Dokumente\nsmb://nas/Fotos Fotos\n";
        let b = parse_bookmarks(text);
        assert_eq!(b[1], ("smb://nas/Fotos".to_string(), Some("Fotos".to_string())));
        let t = add_bookmark(text, "sftp://server/", Some("Server"));
        assert_eq!(t, "file:///home/ich/Dokumente\nsmb://nas/Fotos Fotos\nsftp://server/ Server\n");
        let t = add_bookmark(&t, "smb://nas/Fotos/", Some("Bilder"));
        assert!(t.contains("smb://nas/Fotos/ Bilder\n") && !t.contains(" Fotos\n"), "{t}");
        let t = remove_bookmark(&t, "smb://nas/Fotos");
        assert_eq!(t, "file:///home/ich/Dokumente\nsftp://server/ Server\n");
        assert_eq!(add_bookmark("", "smb://a/b", None), "smb://a/b\n");
    }

    #[test]
    fn adressen() {
        assert!(check_address("smb://nas/Fotos").is_ok());
        assert!(check_address("nas/Fotos").is_err());
        assert!(check_address("smb:///").is_err());
        assert!(check_address("gopher://x/").is_err());
    }

    #[test]
    fn ziele() {
        let t = target_of("smb://nas.local/Fotos/Sommer").unwrap();
        assert_eq!((t.scheme.as_str(), t.host.as_str(), t.port), ("smb", "nas.local", 445));
        let t = target_of("sftp://ich@server:2222/home").unwrap();
        assert_eq!((t.host.as_str(), t.port), ("server", 2222));
        assert_eq!(target_of("smb://WORKGROUP;ich@nas/x").unwrap().host, "nas");
        assert!(target_of("smb:///").is_none(), "Netzwerk durchsuchen hat keinen Rechner");
        assert!(target_of("file:///tmp").is_none());
        assert!(target_of("trash:///").is_none());
    }

    #[test]
    fn probe_offen_und_abgelehnt() {
        let l = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let port = l.local_addr().unwrap().port();
        let t = Target { scheme: "sftp".into(), host: "127.0.0.1".into(), port };
        assert!(probe(&t).is_ok());
        drop(l);
        assert_eq!(probe(&t), Err(ProbeError::Refused));
    }

    #[test]
    fn unbekannter_name() {
        let t = Target { scheme: "smb".into(), host: "gibt-es-nicht.invalid".into(), port: 445 };
        assert!(matches!(probe(&t), Err(ProbeError::UnknownHost | ProbeError::Timeout(_))));
    }

    #[test]
    fn keine_antwort_mit_zeitlimit() {
        // 192.0.2.0/24 ist für Dokumentation reserviert (RFC 5737), dort antwortet niemand
        let t = Target { scheme: "smb".into(), host: "192.0.2.1".into(), port: 445 };
        let start = Instant::now();
        let r = probe_with(&t, Duration::from_millis(300));
        assert!(r.is_err());
        assert!(start.elapsed() < Duration::from_millis(1000), "{:?}", start.elapsed());
    }
}
