//! Auswahldialog für andere Programme (10.1), ohne Oberfläche: welche Dateien ein Dateityp-Filter zulässt, welche Endung
//! zu ihm gehört und wie ein vorgeschlagener Name aussehen darf.
//!
//! Ein Filter kommt über das Portal als Name mit Regeln: 0 = Muster („*.pdf“, auch „*.[pP][dD][fF]“), 1 = MIME-Typ
//! („image/png“, „image/*“).

use gio::glib;

use crate::ops;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Rule {
    Glob(String),
    Mime(String),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Filter {
    pub name: String,
    pub rules: Vec<Rule>,
}

impl Filter {
    /// Wie auf der Leitung: Name und (Art, Wert) je Regel. Unbekannte Arten fallen weg.
    pub fn from_wire(name: &str, rules: &[(u32, String)]) -> Self {
        let rules = rules.iter().filter_map(|(kind, v)| match kind {
            0 => Some(Rule::Glob(v.clone())),
            1 => Some(Rule::Mime(v.clone())),
            _ => None,
        });
        Self { name: name.to_string(), rules: rules.collect() }
    }

    /// Beschriftung; ohne Namen die Muster selbst.
    pub fn label(&self) -> String {
        if !self.name.trim().is_empty() {
            return self.name.clone();
        }
        let parts: Vec<&str> = self.rules.iter().map(|r| match r { Rule::Glob(v) | Rule::Mime(v) => v.as_str() }).collect();
        parts.join(", ")
    }

    /// Lässt der Filter diese Datei zu? Ohne Regeln alles.
    pub fn accepts(&self, name: &str, mime: &str) -> bool {
        self.rules.is_empty()
            || self.rules.iter().any(|r| match r {
                Rule::Glob(p) => glob(p, name),
                Rule::Mime(m) => mime_is(mime, m),
            })
    }

    /// Geht es nur um Bilder? Dann zeigt der Dialog Vorschaubilder.
    pub fn pictures(&self) -> bool {
        let picture = |r: &Rule| match r {
            Rule::Mime(m) => m.starts_with("image/"),
            Rule::Glob(p) => plain_extension(p).is_some_and(|e| {
                gio::content_type_guess(Some(format!("x{e}")), None::<&[u8]>).0.starts_with("image/")
            }),
        };
        !self.rules.is_empty() && self.rules.iter().all(picture)
    }

    /// Endungen samt Punkt, klein geschrieben, in der Reihenfolge des Filters.
    pub fn extensions(&self) -> Vec<String> {
        let mut out = Vec::new();
        for e in self.rules.iter().filter_map(|r| if let Rule::Glob(p) = r { plain_extension(p) } else { None }) {
            if !out.contains(&e) {
                out.push(e);
            }
        }
        out
    }
}

/// „*.pdf“, „*.PDF“ und „*.[pP][dD][fF]“ → „.pdf“; alles andere hat keine feste Endung.
fn plain_extension(pattern: &str) -> Option<String> {
    let rest = pattern.strip_prefix('*').filter(|r| r.starts_with('.') && r.len() > 1)?;
    let mut out = String::new();
    let mut chars = rest.chars();
    while let Some(c) = chars.next() {
        match c {
            '[' => {
                let set: String = chars.by_ref().take_while(|c| *c != ']').collect::<String>().to_lowercase();
                let mut set = set.chars();
                let first = set.next()?;
                if !set.all(|c| c == first) {
                    return None;
                }
                out.push(first);
            }
            '*' | '?' | ']' => return None,
            c => out.extend(c.to_lowercase()),
        }
    }
    Some(out)
}

/// Muster mit `*`, `?` und `[…]`, Groß- und Kleinschreibung gleich („FOTO.JPG“ passt zu „*.jpg“).
fn glob(pattern: &str, name: &str) -> bool {
    let p: Vec<char> = pattern.to_lowercase().chars().collect();
    let s: Vec<char> = name.to_lowercase().chars().collect();
    // Ein Zeichen des Musters ab `i`: passt es auf `c`, und wo geht es weiter?
    let one = |i: usize, c: char| -> Option<usize> {
        match p.get(i)? {
            '?' => Some(i + 1),
            '[' => {
                let end = (i + 2..p.len()).find(|&e| p[e] == ']')?;
                let not = matches!(p[i + 1], '!' | '^');
                let set = &p[i + 1 + usize::from(not)..end];
                let mut hit = false;
                let mut k = 0;
                while k < set.len() {
                    if k + 2 < set.len() && set[k + 1] == '-' {
                        hit |= (set[k]..=set[k + 2]).contains(&c);
                        k += 3;
                    } else {
                        hit |= set[k] == c;
                        k += 1;
                    }
                }
                (hit != not).then_some(end + 1)
            }
            x => (*x == c).then_some(i + 1),
        }
    };
    let (mut pi, mut si) = (0, 0);
    let mut star: Option<(usize, usize)> = None;
    while si < s.len() {
        if p.get(pi) == Some(&'*') {
            star = Some((pi, si));
            pi += 1;
        } else if let Some(next) = one(pi, s[si]) {
            pi = next;
            si += 1;
        } else if let Some((sp, ss)) = star {
            pi = sp + 1;
            si = ss + 1;
            star = Some((sp, si));
        } else {
            return false;
        }
    }
    p[pi..].iter().all(|c| *c == '*')
}

fn mime_is(mime: &str, wanted: &str) -> bool {
    match wanted.strip_suffix("/*") {
        Some("*") => true,
        Some(group) => mime.split('/').next() == Some(group),
        None => mime == wanted || gio::content_type_is_a(mime, wanted),
    }
}

/// Anderer Dateityp gewählt: die Endung im Namen mitziehen. Eine Endung, die zu keinem der Filter gehört, hat jemand
/// absichtlich geschrieben und bleibt.
pub fn name_for(name: &str, all: &[Filter], chosen: &Filter) -> String {
    let wanted = chosen.extensions();
    let Some(first) = wanted.first() else { return name.to_string() };
    let lower = name.to_lowercase();
    let is = |e: &String| lower.len() > e.len() && lower.ends_with(e.as_str());
    if name.is_empty() || wanted.iter().any(is) {
        return name.to_string();
    }
    // Die längste passende zuerst („.tar.gz“ vor „.gz“)
    let mut known: Vec<String> = all.iter().flat_map(|f| f.extensions()).filter(is).collect();
    known.sort_by_key(|e| std::cmp::Reverse(e.len()));
    match known.first().and_then(|e| name.get(..name.len() - e.len())) {
        Some(stem) => format!("{stem}{first}"),
        None if ops::split_ext(name).1.is_empty() => format!("{name}{first}"),
        None => name.to_string(),
    }
}

/// Vorgeschlagener Name aus einem anderen Programm: kein Pfad, keine Steuerzeichen, nicht zu lang.
pub fn suggested(name: &str) -> String {
    let clean: String = name.chars().map(|c| if c == '/' || c.is_control() { '_' } else { c }).collect();
    let clean = clean.trim();
    if matches!(clean, "." | "..") {
        return String::new();
    }
    // Gekürzt wird vor der Endung
    let (stem, ext) = ops::split_ext(clean);
    let (stem, ext) = if ext.len() > 64 { (clean, "") } else { (stem, ext) };
    let mut end = stem.len().min(255 - ext.len());
    while !stem.is_char_boundary(end) {
        end -= 1;
    }
    format!("{}{ext}", &stem[..end])
}

/// Freie Namen für mehrere Dateien auf einmal: weder vorhanden noch doppelt.
pub fn free_names(names: &[String], exists: impl Fn(&str) -> bool) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for n in names {
        let n = Some(suggested(n)).filter(|n| !n.is_empty()).unwrap_or_else(|| "_".into());
        let free = ops::unique_with(&n, |x| exists(x) || out.iter().any(|o| o == x));
        out.push(free);
    }
    out
}

/// Pfad oder Name als Bytes mit Null am Ende, wie ihn D-Bus überträgt.
pub fn path_from_bytes(bytes: &[u8]) -> Option<std::path::PathBuf> {
    use std::os::unix::ffi::OsStringExt;
    let bytes = bytes.split(|b| *b == 0).next().filter(|b| !b.is_empty())?;
    Some(std::ffi::OsString::from_vec(bytes.to_vec()).into())
}

/// „_Öffnen“ → „Öffnen“, „a__b“ → „a_b“
pub fn without_mnemonic(label: &str) -> String {
    let mut out = String::new();
    let mut chars = label.chars();
    while let Some(c) = chars.next() {
        match c {
            '_' => out.extend(chars.next()),
            c => out.push(c),
        }
    }
    out
}

/// Adresse, die jedes Programm versteht: ein Pfad auf diesem Rechner (Netzorte über gvfs-fuse); sonst `None`.
pub fn local_uri(f: &gio::File) -> Option<String> {
    use gio::prelude::FileExt;
    let path = f.path()?;
    glib::filename_to_uri(path, None).ok().map(|u| u.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn globs(name: &str, g: &[&str]) -> Filter {
        Filter { name: name.into(), rules: g.iter().map(|g| Rule::Glob((*g).into())).collect() }
    }

    #[test]
    fn muster() {
        let f = globs("Bilder", &["*.jpg", "*.[pP][nN][gG]"]);
        assert!(f.accepts("Foto.JPG", "") && f.accepts("a.png", "") && f.accepts("a.PnG", ""));
        assert!(!f.accepts("jpg", "") && !f.accepts("a.jpg.txt", ""));
        assert!(glob("*", "") && glob("a*c?", "abbcd") && !glob("a*c?", "abbc"));
        assert!(glob("[a-c]x", "bx") && !glob("[!a-c]x", "bx") && glob("[!a-c]x", "dx"));
        // Offene Klammer: passt auf nichts, hängt aber auch nicht
        assert!(!glob("*.[jp", "a.jp"));
        assert!(glob("*ü?", "Grüße.ÜB"));
    }

    #[test]
    fn mime_typen() {
        let f = Filter::from_wire("", &[(1, "image/*".into()), (1, "application/pdf".into()), (7, "x".into())]);
        assert_eq!(f.rules.len(), 2);
        assert!(f.accepts("x", "image/webp") && f.accepts("x", "application/pdf") && !f.accepts("x", "text/plain"));
        assert_eq!(f.label(), "image/*, application/pdf");
        assert!(Filter::from_wire("Alle", &[]).accepts("x", ""));
    }

    #[test]
    fn nur_bilder() {
        assert!(globs("", &["*.jpg", "*.[wW][eE][bB][pP]"]).pictures());
        assert!(Filter::from_wire("", &[(1, "image/png".into())]).pictures());
        assert!(!globs("", &["*.jpg", "*.pdf"]).pictures() && !globs("", &["*"]).pictures() && !globs("", &[]).pictures());
    }

    #[test]
    fn endung_folgt_dem_typ() {
        let (pdf, web, all) = (globs("PDF", &["*.pdf"]), globs("Webseite", &["*.html", "*.htm"]), globs("Alle", &["*"]));
        let filters = [pdf.clone(), web.clone(), all.clone()];
        assert_eq!(name_for("Rechnung.pdf", &filters, &web), "Rechnung.html");
        assert_eq!(name_for("Seite.HTM", &filters, &web), "Seite.HTM");
        assert_eq!(name_for("Rechnung", &filters, &pdf), "Rechnung.pdf");
        assert_eq!(name_for("Rechnung.pdf", &filters, &all), "Rechnung.pdf");
        // Fremde Endung bleibt, ein Name aus nichts als der Endung auch
        assert_eq!(name_for("Notiz.txt", &filters, &pdf), "Notiz.txt");
        assert_eq!(name_for("", &filters, &pdf), "");
        assert_eq!(globs("", &["*.[pP][dD][fF]", "*.PDF", "*.?x"]).extensions(), [".pdf"]);
    }

    #[test]
    fn vorschlag() {
        assert_eq!(suggested("../geheim/x.pdf"), ".._geheim_x.pdf");
        assert_eq!(suggested(" a\nb.txt "), "a_b.txt");
        assert_eq!(suggested(".."), "");
        let long = suggested(&format!("{}.pdf", "ü".repeat(300)));
        assert!(long.len() <= 255 && long.ends_with("ü.pdf"));
    }

    #[test]
    fn mehrere_freie_namen() {
        let names = ["a.txt", "a.txt", "b.txt"].map(String::from);
        assert_eq!(free_names(&names, |n| n == "a.txt"), ["a (2).txt", "a (3).txt", "b.txt"]);
    }

    #[test]
    fn aus_dem_portal() {
        assert_eq!(path_from_bytes(b"/tmp/x\0"), Some("/tmp/x".into()));
        assert_eq!(path_from_bytes(b"\0"), None);
        assert_eq!(without_mnemonic("_Hoch__laden"), "Hoch_laden");
        assert_eq!(local_uri(&gio::File::for_path("/tmp/a b")).as_deref(), Some("file:///tmp/a%20b"));
    }
}
