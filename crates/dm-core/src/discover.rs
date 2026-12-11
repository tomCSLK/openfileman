//! Server im lokalen Netz finden (Schritt 3.3), ohne Zusatzdienste auf dem Rechner:
//! - **WS-Discovery** (UDP 239.255.255.250:3702): so finden Windows-Rechner Freigaben; Samba-Server mit wsdd
//!   (z. B. OpenMediaVault, Synology) und Windows-PCs antworten. Der Rechnername kommt aus einer
//!   „Get“-Anfrage an die gemeldete Adresse (`pub:Computer`).
//! - **mDNS/DNS-SD** (UDP 224.0.0.251:5353, Antwort direkt an uns): Server, die SMB, SFTP, WebDAV, FTP, NFS
//!   oder AFP ankündigen.
//!
//! Alles mit festen Zeitlimits im Hintergrund; gvfs bräuchte dafür das Paket `wsdd` bzw. findet über mDNS
//! nur, was avahi sieht.

use std::collections::{HashMap, HashSet};
use std::io::{Read, Write};
use std::net::{IpAddr, Ipv4Addr, SocketAddr, TcpStream, ToSocketAddrs, UdpSocket};
use std::sync::mpsc;
use std::time::{Duration, Instant};

/// Ein gefundener Server.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Found {
    /// Anzeigename (Rechnername bzw. angekündigter Name)
    pub name: String,
    /// smb, sftp, dav, davs, ftp, nfs, afp
    pub scheme: String,
    /// Rechner für die Adresse (Name, wenn er sich auflösen lässt, sonst IP)
    pub host: String,
    pub port: u16,
}

impl Found {
    /// Adresse zum Verbinden, z. B. `smb://nas/` (Port nur, wenn er vom üblichen abweicht).
    pub fn uri(&self) -> String {
        let host = if self.host.contains(':') { format!("[{}]", self.host) } else { self.host.clone() };
        match crate::net::default_port(&self.scheme) {
            Some(p) if p != self.port => format!("{}://{host}:{}/", self.scheme, self.port),
            _ => format!("{}://{host}/", self.scheme),
        }
    }
}

/// Wie lange auf Antworten gewartet wird.
pub const LISTEN: Duration = Duration::from_millis(2000);

/// Sucht im Netz und meldet jeden Server einmal, sobald er bekannt ist. Blockiert etwa `LISTEN` plus die
/// Namensabfragen (je höchstens 1 s, parallel).
pub fn discover(mut report: impl FnMut(Found)) {
    let (tx, rx) = mpsc::channel::<Found>();
    let t1 = tx.clone();
    let a = std::thread::spawn(move || wsd(LISTEN, &t1));
    let b = std::thread::spawn(move || mdns(LISTEN, &tx));
    let mut seen = HashSet::new();
    for f in rx {
        if seen.insert((f.scheme.clone(), f.host.to_lowercase(), f.port)) {
            report(f);
        }
    }
    let _ = a.join();
    let _ = b.join();
}

// ─── WS-Discovery ──────────────────────────────────────────────────────────────────────────────────

const WSD_ADDR: (Ipv4Addr, u16) = (Ipv4Addr::new(239, 255, 255, 250), 3702);

fn new_uuid() -> String {
    let mut b = [0u8; 16];
    if std::fs::File::open("/dev/urandom").and_then(|mut f| f.read_exact(&mut b)).is_err() {
        let t = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap_or_default().as_nanos();
        b = (t ^ (std::process::id() as u128) << 64).to_le_bytes();
    }
    b[6] = (b[6] & 0x0f) | 0x40;
    b[8] = (b[8] & 0x3f) | 0x80;
    let h: String = b.iter().map(|x| format!("{x:02x}")).collect();
    format!("{}-{}-{}-{}-{}", &h[0..8], &h[8..12], &h[12..16], &h[16..20], &h[20..32])
}

fn probe_message(id: &str) -> String {
    format!(
        concat!(
            r#"<?xml version="1.0" encoding="utf-8"?>"#,
            r#"<soap:Envelope xmlns:soap="http://www.w3.org/2003/05/soap-envelope" "#,
            r#"xmlns:wsa="http://schemas.xmlsoap.org/ws/2004/08/addressing" "#,
            r#"xmlns:wsd="http://schemas.xmlsoap.org/ws/2005/04/discovery" "#,
            r#"xmlns:wsdp="http://schemas.xmlsoap.org/ws/2006/02/devprof">"#,
            r#"<soap:Header><wsa:To>urn:schemas-xmlsoap-org:ws:2005:04:discovery</wsa:To>"#,
            r#"<wsa:Action>http://schemas.xmlsoap.org/ws/2005/04/discovery/Probe</wsa:Action>"#,
            r#"<wsa:MessageID>urn:uuid:{}</wsa:MessageID></soap:Header>"#,
            r#"<soap:Body><wsd:Probe><wsd:Types>wsdp:Device</wsd:Types></wsd:Probe></soap:Body></soap:Envelope>"#
        ),
        id
    )
}

fn resolve_message(id: &str, endpoint: &str) -> String {
    format!(
        concat!(
            r#"<?xml version="1.0" encoding="utf-8"?>"#,
            r#"<soap:Envelope xmlns:soap="http://www.w3.org/2003/05/soap-envelope" "#,
            r#"xmlns:wsa="http://schemas.xmlsoap.org/ws/2004/08/addressing" "#,
            r#"xmlns:wsd="http://schemas.xmlsoap.org/ws/2005/04/discovery">"#,
            r#"<soap:Header><wsa:To>urn:schemas-xmlsoap-org:ws:2005:04:discovery</wsa:To>"#,
            r#"<wsa:Action>http://schemas.xmlsoap.org/ws/2005/04/discovery/Resolve</wsa:Action>"#,
            r#"<wsa:MessageID>urn:uuid:{}</wsa:MessageID></soap:Header>"#,
            r#"<soap:Body><wsd:Resolve><wsa:EndpointReference><wsa:Address>{}</wsa:Address></wsa:EndpointReference>"#,
            r#"</wsd:Resolve></soap:Body></soap:Envelope>"#
        ),
        id, endpoint
    )
}

fn get_message(id: &str, to: &str) -> String {
    format!(
        concat!(
            r#"<?xml version="1.0" encoding="utf-8"?>"#,
            r#"<soap:Envelope xmlns:soap="http://www.w3.org/2003/05/soap-envelope" "#,
            r#"xmlns:wsa="http://schemas.xmlsoap.org/ws/2004/08/addressing">"#,
            r#"<soap:Header><wsa:To>{}</wsa:To>"#,
            r#"<wsa:Action>http://schemas.xmlsoap.org/ws/2004/09/transfer/Get</wsa:Action>"#,
            r#"<wsa:MessageID>urn:uuid:{}</wsa:MessageID>"#,
            r#"<wsa:ReplyTo><wsa:Address>http://schemas.xmlsoap.org/ws/2004/08/addressing/role/anonymous</wsa:Address></wsa:ReplyTo>"#,
            r#"</soap:Header><soap:Body/></soap:Envelope>"#
        ),
        to, id
    )
}

/// Inhalt aller Elemente mit diesem lokalen Namen (Präfix egal), z. B. `XAddrs` in `<wsd:XAddrs>…</wsd:XAddrs>`.
fn elements<'a>(xml: &'a str, local: &str) -> Vec<&'a str> {
    let mut out = Vec::new();
    let mut rest = xml;
    while let Some(i) = rest.find('<') {
        rest = &rest[i + 1..];
        let Some(end) = rest.find('>') else { break };
        let tag = &rest[..end];
        let name = tag.split_whitespace().next().unwrap_or("");
        let bare = name.rsplit(':').next().unwrap_or(name);
        if bare == local && !tag.starts_with('/') && !tag.ends_with('/') {
            let body = &rest[end + 1..];
            let close = format!("</{name}>");
            if let Some(j) = body.find(&close) {
                out.push(body[..j].trim());
            }
        }
        rest = &rest[end + 1..];
    }
    out
}

/// Aus einer ProbeMatch- oder ResolveMatch-Antwort eines Rechners (`pub:Computer`, keine Drucker):
/// Endpunkt (`urn:uuid:…`) und die erste HTTP-Adresse, falls genannt.
pub(crate) fn parse_match(xml: &str) -> Option<(String, Option<String>)> {
    if !(xml.contains("ProbeMatch") || xml.contains("ResolveMatch")) {
        return None;
    }
    if !elements(xml, "Types").iter().any(|t| t.split_whitespace().any(|x| x.ends_with(":Computer"))) {
        return None;
    }
    let endpoint = elements(xml, "Address").into_iter().find(|a| a.starts_with("urn:"))?.to_string();
    let xaddr = elements(xml, "XAddrs")
        .into_iter()
        .flat_map(|x| x.split_whitespace())
        .find(|u| u.starts_with("http://"))
        .map(str::to_string);
    Some((endpoint, xaddr))
}

/// Rechnername aus der Get-Antwort: `<pub:Computer>NAS/Workgroup:WORKGROUP</pub:Computer>`.
pub(crate) fn parse_computer(xml: &str) -> Option<String> {
    let c = elements(xml, "Computer").into_iter().next()?;
    let name = c.split('/').next()?.trim();
    (!name.is_empty()).then(|| name.to_string())
}

fn wsd(listen: Duration, tx: &mpsc::Sender<Found>) {
    let Ok(sock) = UdpSocket::bind((Ipv4Addr::UNSPECIFIED, 0)) else { return };
    let _ = sock.set_multicast_ttl_v4(1);
    let _ = sock.set_read_timeout(Some(Duration::from_millis(200)));
    let msg = probe_message(&new_uuid());
    // UDP kann verloren gehen: zweimal senden
    for _ in 0..2 {
        let _ = sock.send_to(msg.as_bytes(), WSD_ADDR);
    }
    let start = Instant::now();
    // Endpunkt → Absender; ohne Adresse (XAddrs) erst „Resolve“, dann die Antwort abwarten
    let mut pending: HashMap<String, IpAddr> = HashMap::new();
    let mut asked = HashSet::new();
    let mut threads = Vec::new();
    let mut buf = vec![0u8; 16384];
    while start.elapsed() < listen {
        let Ok((n, from)) = sock.recv_from(&mut buf) else { continue };
        let xml = String::from_utf8_lossy(&buf[..n]).into_owned();
        let Some((endpoint, xaddr)) = parse_match(&xml) else { continue };
        let Some(url) = xaddr else {
            if !pending.contains_key(&endpoint) && !asked.contains(&endpoint) {
                pending.insert(endpoint.clone(), from.ip());
                let _ = sock.send_to(resolve_message(&new_uuid(), &endpoint).as_bytes(), WSD_ADDR);
            }
            continue;
        };
        if !asked.insert(endpoint.clone()) {
            continue;
        }
        pending.remove(&endpoint);
        let tx = tx.clone();
        let ip = from.ip();
        threads.push(std::thread::spawn(move || {
            let _ = tx.send(computer(ask_name(&url, &endpoint), ip));
        }));
    }
    // Ohne Adresse geblieben: wenigstens mit IP melden
    for (_, ip) in pending {
        let _ = tx.send(computer(None, ip));
    }
    for t in threads {
        let _ = t.join();
    }
}

/// Gefundener Rechner: Name als Adresse, wenn er sich zur gleichen IP auflöst, sonst die IP.
fn computer(name: Option<String>, ip: IpAddr) -> Found {
    let (name, host) = match name {
        Some(n) => {
            let host = if resolves_to(&n, ip) { n.to_lowercase() } else { ip.to_string() };
            (n, host)
        }
        None => (ip.to_string(), ip.to_string()),
    };
    Found { name, scheme: "smb".into(), host, port: 445 }
}

/// HTTP-POST „Get“ an `http://ip:port/pfad`, höchstens 1 s.
fn ask_name(url: &str, endpoint: &str) -> Option<String> {
    let rest = url.strip_prefix("http://")?;
    let (hostport, path) = rest.split_once('/').map_or((rest, "/".to_string()), |(h, p)| (h, format!("/{p}")));
    let addr: SocketAddr = hostport.to_socket_addrs().ok()?.next()?;
    let body = get_message(&new_uuid(), endpoint);
    let mut s = TcpStream::connect_timeout(&addr, Duration::from_millis(800)).ok()?;
    let _ = s.set_read_timeout(Some(Duration::from_millis(1000)));
    let _ = s.set_write_timeout(Some(Duration::from_millis(500)));
    let req = format!(
        "POST {path} HTTP/1.1\r\nHost: {hostport}\r\nContent-Type: application/soap+xml\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
        body.len()
    );
    s.write_all(req.as_bytes()).ok()?;
    let mut resp = Vec::new();
    let deadline = Instant::now() + Duration::from_millis(1000);
    let mut chunk = [0u8; 8192];
    while Instant::now() < deadline {
        match s.read(&mut chunk) {
            Ok(0) => break,
            Ok(n) => resp.extend_from_slice(&chunk[..n]),
            Err(_) => break,
        }
        if resp.len() > 256 * 1024 {
            break;
        }
    }
    parse_computer(&String::from_utf8_lossy(&resp))
}

/// Löst der Name (in höchstens 1 s) zu dieser Adresse auf? Dann ist er als Adresse brauchbar.
fn resolves_to(name: &str, ip: IpAddr) -> bool {
    let (tx, rx) = mpsc::channel();
    let n = name.to_string();
    std::thread::spawn(move || {
        let _ = tx.send((n.as_str(), 445).to_socket_addrs().map(|a| a.map(|s| s.ip()).collect::<Vec<_>>()));
    });
    matches!(rx.recv_timeout(Duration::from_millis(1000)), Ok(Ok(a)) if a.contains(&ip))
}

// ─── mDNS / DNS-SD ─────────────────────────────────────────────────────────────────────────────────

const MDNS_ADDR: (Ipv4Addr, u16) = (Ipv4Addr::new(224, 0, 0, 251), 5353);

/// Diensttypen und ihre Adress-Art.
const SERVICES: [(&str, &str); 8] = [
    ("_smb._tcp.local", "smb"),
    ("_sftp-ssh._tcp.local", "sftp"),
    ("_webdav._tcp.local", "dav"),
    ("_webdavs._tcp.local", "davs"),
    ("_ftp._tcp.local", "ftp"),
    ("_nfs._tcp.local", "nfs"),
    ("_afpovertcp._tcp.local", "afp"),
    ("_ssh._tcp.local", "sftp"),
];

const PTR: u16 = 12;
const SRV: u16 = 33;
const A: u16 = 1;

fn encode_name(name: &str) -> Vec<u8> {
    let mut v = Vec::new();
    for p in name.split('.').filter(|p| !p.is_empty()) {
        v.push(p.len() as u8);
        v.extend_from_slice(p.as_bytes());
    }
    v.push(0);
    v
}

/// Anfrage mit mehreren Fragen; Antwort per Unicast an unseren Port (Bit 15 der Klasse, RFC 6762 5.4).
pub(crate) fn query(names: &[(&str, u16)]) -> Vec<u8> {
    let mut v = vec![0, 0, 0, 0, 0, names.len() as u8, 0, 0, 0, 0, 0, 0];
    v[4] = (names.len() >> 8) as u8;
    for (n, t) in names {
        v.extend(encode_name(n));
        v.extend_from_slice(&t.to_be_bytes());
        v.extend_from_slice(&0x8001u16.to_be_bytes());
    }
    v
}

#[derive(Debug, PartialEq, Eq)]
pub(crate) enum Record {
    Ptr { name: String, target: String },
    Srv { name: String, target: String, port: u16 },
    A { name: String, ip: Ipv4Addr },
}

fn read_name(d: &[u8], mut o: usize) -> Option<(String, usize)> {
    let mut parts: Vec<String> = Vec::new();
    let mut end = None;
    let mut hops = 0;
    loop {
        let l = *d.get(o)? as usize;
        if l == 0 {
            o += 1;
            break;
        }
        if l & 0xC0 == 0xC0 {
            let p = ((l & 0x3F) << 8) | *d.get(o + 1)? as usize;
            end.get_or_insert(o + 2);
            hops += 1;
            if hops > 32 {
                return None;
            }
            o = p;
            continue;
        }
        parts.push(String::from_utf8_lossy(d.get(o + 1..o + 1 + l)?).into_owned());
        o += 1 + l;
    }
    Some((parts.join("."), end.unwrap_or(o)))
}

pub(crate) fn parse_records(d: &[u8]) -> Vec<Record> {
    let mut out = Vec::new();
    let Some(h) = d.get(..12) else { return out };
    let count = |i: usize| u16::from_be_bytes([h[i], h[i + 1]]) as usize;
    let (qd, records) = (count(4), count(6) + count(8) + count(10));
    let mut o = 12;
    for _ in 0..qd {
        let Some((_, n)) = read_name(d, o) else { return out };
        o = n + 4;
    }
    for _ in 0..records {
        let Some((name, n)) = read_name(d, o) else { return out };
        o = n;
        let Some(f) = d.get(o..o + 10) else { return out };
        let t = u16::from_be_bytes([f[0], f[1]]);
        let len = u16::from_be_bytes([f[8], f[9]]) as usize;
        o += 10;
        let Some(rd) = d.get(o..o + len) else { return out };
        match t {
            PTR => {
                if let Some((target, _)) = read_name(d, o) {
                    out.push(Record::Ptr { name, target });
                }
            }
            SRV if len >= 7 => {
                let port = u16::from_be_bytes([rd[4], rd[5]]);
                if let Some((target, _)) = read_name(d, o + 6) {
                    out.push(Record::Srv { name, target, port });
                }
            }
            A if len == 4 => out.push(Record::A { name, ip: Ipv4Addr::new(rd[0], rd[1], rd[2], rd[3]) }),
            _ => {}
        }
        o += len;
    }
    out
}

/// Aus gesammelten Einträgen die Server bilden (Name der Ankündigung, Rechner aus SRV, IP aus A).
pub(crate) fn services(records: &[Record]) -> Vec<(String, &'static str, String, u16, Option<Ipv4Addr>)> {
    let mut srv: HashMap<&str, (&str, u16)> = HashMap::new();
    let mut a: HashMap<String, Ipv4Addr> = HashMap::new();
    for r in records {
        match r {
            Record::Srv { name, target, port } => {
                srv.insert(name, (target, *port));
            }
            Record::A { name, ip } => {
                a.insert(name.to_lowercase(), *ip);
            }
            _ => {}
        }
    }
    let mut out = Vec::new();
    let mut seen = HashSet::new();
    for r in records {
        let Record::Ptr { name: service, target: instance } = r else { continue };
        let Some((_, scheme)) = SERVICES.iter().find(|(s, _)| s.eq_ignore_ascii_case(service)) else { continue };
        let Some((host, port)) = srv.get(instance.as_str()) else { continue };
        if !seen.insert((instance.clone(), *scheme)) {
            continue;
        }
        let shown = instance.strip_suffix(&format!(".{service}")).unwrap_or(instance).to_string();
        out.push((shown, *scheme, host.trim_end_matches('.').to_string(), *port, a.get(&host.to_lowercase()).copied()));
    }
    out
}

fn mdns(listen: Duration, tx: &mpsc::Sender<Found>) {
    let Ok(sock) = UdpSocket::bind((Ipv4Addr::UNSPECIFIED, 0)) else { return };
    let _ = sock.set_multicast_ttl_v4(255);
    let _ = sock.set_read_timeout(Some(Duration::from_millis(200)));
    let questions: Vec<(&str, u16)> = SERVICES.iter().map(|(s, _)| (*s, PTR)).collect();
    let q = query(&questions);
    for _ in 0..2 {
        let _ = sock.send_to(&q, MDNS_ADDR);
    }
    let start = Instant::now();
    let mut records = Vec::new();
    let mut reported = HashSet::new();
    let mut asked_srv = HashSet::new();
    let mut buf = vec![0u8; 9000];
    while start.elapsed() < listen {
        if let Ok((n, _)) = sock.recv_from(&mut buf) {
            records.extend(parse_records(&buf[..n]));
        }
        // Fehlt zu einer Ankündigung die SRV-Angabe, gezielt nachfragen
        let missing: Vec<String> = records
            .iter()
            .filter_map(|r| match r {
                Record::Ptr { name, target } if SERVICES.iter().any(|(s, _)| s.eq_ignore_ascii_case(name)) => Some(target.clone()),
                _ => None,
            })
            .filter(|i| !records.iter().any(|r| matches!(r, Record::Srv { name, .. } if name == i)))
            .filter(|i| asked_srv.insert(i.clone()))
            .collect();
        if !missing.is_empty() {
            let qs: Vec<(&str, u16)> = missing.iter().map(|m| (m.as_str(), SRV)).collect();
            let _ = sock.send_to(&query(&qs), MDNS_ADDR);
        }
        for (name, scheme, host, port, ip) in services(&records) {
            if !reported.insert((name.clone(), scheme)) {
                continue;
            }
            // „nas.local“ nur, wenn der Rechner .local-Namen auflöst (nss-mdns), sonst die IP
            let host = match ip {
                Some(ip) if !resolves_to(&host, IpAddr::V4(ip)) => ip.to_string(),
                _ => host,
            };
            let _ = tx.send(Found { name, scheme: scheme.to_string(), host, port });
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ws_discovery_antworten() {
        let pm = r#"<soap:Envelope xmlns:soap="x" xmlns:wsa="y" xmlns:wsd="z"><soap:Body><wsd:ProbeMatches>
            <wsd:ProbeMatch><wsa:EndpointReference><wsa:Address>urn:uuid:1234</wsa:Address></wsa:EndpointReference>
            <wsd:Types>wsdp:Device pub:Computer</wsd:Types>
            <wsd:XAddrs>http://192.0.2.7:5357/1234 http://[fe80::1]:5357/1234</wsd:XAddrs></wsd:ProbeMatch>
            </wsd:ProbeMatches></soap:Body></soap:Envelope>"#;
        assert_eq!(
            parse_match(pm),
            Some(("urn:uuid:1234".into(), Some("http://192.0.2.7:5357/1234".into())))
        );
        assert_eq!(parse_match("<a>Hello</a>"), None);
        // Drucker zählen nicht
        assert_eq!(parse_match(&pm.replace("pub:Computer", "wprt:PrintDeviceType")), None);
        // Windows nennt die Adresse oft erst auf „Resolve“
        let rm = pm.replace("ProbeMatch", "ResolveMatch");
        assert!(parse_match(&rm).is_some());
        assert!(resolve_message("u", "urn:uuid:1234").contains("<wsa:Address>urn:uuid:1234</wsa:Address>"));
        let get = r#"<soap:Body><wsx:Metadata><pub:Computer>SPEICHER/Workgroup:WORKGROUP</pub:Computer></wsx:Metadata>"#;
        assert_eq!(parse_computer(get).as_deref(), Some("SPEICHER"));
        assert!(probe_message("u").contains("<wsa:MessageID>urn:uuid:u</wsa:MessageID>"));
        assert_eq!(new_uuid().len(), 36);
    }

    /// Baut eine mDNS-Antwort wie ein NAS: PTR, SRV (mit Zeiger auf den Namen) und A.
    #[test]
    fn mdns_antwort() {
        let mut d = vec![0, 0, 0x84, 0, 0, 0, 0, 3, 0, 0, 0, 0];
        let svc = encode_name("_smb._tcp.local");
        let svc_at = d.len();
        // PTR _smb._tcp.local → "Speicher" + Zeiger auf den Dienst
        d.extend(&svc);
        d.extend([0, 12, 0, 1, 0, 0, 0, 120]);
        let mut inst = vec![8];
        inst.extend(b"Speicher");
        inst.extend([0xC0, svc_at as u8]);
        d.extend((inst.len() as u16).to_be_bytes());
        let inst_at = d.len();
        d.extend(&inst);
        // SRV Speicher._smb._tcp.local → speicher.local:445
        d.extend([0xC0, inst_at as u8]);
        d.extend([0, 33, 0x80, 1, 0, 0, 0, 120]);
        let host = encode_name("speicher.local");
        d.extend(((6 + host.len()) as u16).to_be_bytes());
        d.extend([0, 0, 0, 0, 1, 189]);
        let host_at = d.len();
        d.extend(&host);
        // A speicher.local → 192.0.2.9
        d.extend([0xC0, host_at as u8]);
        d.extend([0, 1, 0x80, 1, 0, 0, 0, 120, 0, 4, 192, 0, 2, 9]);

        let r = parse_records(&d);
        assert_eq!(r.len(), 3, "{r:?}");
        let s = services(&r);
        assert_eq!(
            s,
            vec![("Speicher".to_string(), "smb", "speicher.local".to_string(), 445, Some(Ipv4Addr::new(192, 0, 2, 9)))]
        );
        // kaputte Pakete brechen nicht
        assert!(parse_records(&d[..20]).len() <= 1);
        assert!(parse_records(&[0xC0; 40]).is_empty());
    }

    #[test]
    fn adressen() {
        let f = Found { name: "x".into(), scheme: "smb".into(), host: "nas".into(), port: 445 };
        assert_eq!(f.uri(), "smb://nas/");
        let f = Found { name: "x".into(), scheme: "sftp".into(), host: "192.0.2.4".into(), port: 2222 };
        assert_eq!(f.uri(), "sftp://192.0.2.4:2222/");
        assert_eq!(query(&[("_smb._tcp.local", PTR)]).len(), 12 + 17 + 4);
    }

    /// Echte Suche im Netz; nur von Hand (`cargo test -p dm-core suche_im_netz -- --ignored --nocapture`).
    #[test]
    #[ignore]
    fn suche_im_netz() {
        let start = Instant::now();
        let mut n = 0;
        discover(|f| {
            n += 1;
            let ip = f.host.parse::<IpAddr>().is_ok();
            eprintln!("{:?} gefunden nach {} ms, Name ermittelt: {}, Adresse per Name: {}", f.scheme, start.elapsed().as_millis(), f.name.parse::<IpAddr>().is_err(), !ip);
        });
        eprintln!("{n} Server in {} ms", start.elapsed().as_millis());
    }
}
