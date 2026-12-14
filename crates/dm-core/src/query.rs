//! Suchtext der Sofortsuche (Phase 4) mit Kurzsyntax:
//! - Wörter: alle müssen im Namen vorkommen (ohne Groß-/Kleinschreibung), `"mit Leerzeichen"` als ein Begriff
//! - Muster: `*.jpg`, `IMG_48??.*` (der ganze Name muss passen)
//! - `größer:1M`, `kleiner:500k` (k, M, G, T; 1000er-Schritte wie die Anzeige)
//! - `geändert:heute|gestern|woche|monat|jahr|2026|2026-09|2026-09-14`
//! - `typ:bilder|dokumente|videos|audio|archive|code|ordner|dateien`, `ext:pdf`
//! - `inhalt:wort`, `inhalt:"zwei Wörter"`: Text in der Datei (Inhaltssuche, `content.rs`)
//!
//! Die Umlaute dürfen auch als ae/oe/ue/ss geschrieben werden (`groesser:`), englische Schlüssel gehen auch
//! (`size>`, `larger:`, `modified:`, `type:`).

use dm_i18n::tr;
use gio::glib;

use crate::index::{Periods, fold};

/// Grobe Dateiart für Filter und die Spalte „Eingrenzen“ (aus der Endung, ohne die Datei zu lesen).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
#[repr(u8)]
pub enum TypeGroup {
    Folder = 0,
    Image,
    Document,
    Video,
    Audio,
    Archive,
    Code,
    Other,
}

impl TypeGroup {
    pub const COUNT: usize = 8;
    /// Reihenfolge der Spalte „Eingrenzen“ (Entwurf: Bilder, Dokumente, Videos, Audio, Ordner)
    pub const ALL: [Self; 8] =
        [Self::Image, Self::Document, Self::Video, Self::Audio, Self::Folder, Self::Archive, Self::Code, Self::Other];

    pub fn from_u8(v: u8) -> Self {
        match v {
            0 => Self::Folder,
            1 => Self::Image,
            2 => Self::Document,
            3 => Self::Video,
            4 => Self::Audio,
            5 => Self::Archive,
            6 => Self::Code,
            _ => Self::Other,
        }
    }

    pub fn label(self) -> String {
        match self {
            Self::Folder => tr!("kind-folders"),
            Self::Image => tr!("kind-images"),
            Self::Document => tr!("kind-documents"),
            Self::Video => tr!("kind-video"),
            Self::Audio => tr!("kind-audio"),
            Self::Archive => tr!("kind-archives"),
            Self::Code => tr!("kind-code"),
            Self::Other => tr!("kind-other"),
        }
    }

    /// Art einer Datei aus ihrer Endung.
    pub fn of_name(name: &str) -> Self {
        let Some((_, ext)) = name.rsplit_once('.') else { return Self::Other };
        if ext.len() > 8 {
            return Self::Other;
        }
        let ext = ext.to_ascii_lowercase();
        const IMAGE: &[&str] = &[
            "jpg", "jpeg", "png", "gif", "webp", "bmp", "tif", "tiff", "heic", "heif", "svg", "ico", "avif", "jxl",
            "raw", "cr2", "cr3", "nef", "arw", "dng", "orf", "rw2", "xcf", "psd", "kra",
        ];
        const VIDEO: &[&str] = &["mp4", "mkv", "avi", "mov", "webm", "m4v", "mpg", "mpeg", "wmv", "flv", "3gp", "mts", "m2ts", "vob", "ogv"];
        const AUDIO: &[&str] = &["mp3", "flac", "ogg", "oga", "opus", "wav", "m4a", "aac", "wma", "aiff", "aif", "mid", "midi", "ape", "alac"];
        const DOCUMENT: &[&str] = &[
            "pdf", "doc", "docx", "odt", "rtf", "txt", "md", "xls", "xlsx", "ods", "csv", "ppt", "pptx", "odp", "epub",
            "tex", "odg", "vsdx", "pages", "numbers", "key", "djvu", "xps",
        ];
        const ARCHIVE: &[&str] =
            &["zip", "tar", "gz", "tgz", "bz2", "tbz2", "xz", "txz", "zst", "7z", "rar", "deb", "rpm", "iso", "lz", "lzma", "cab"];
        const CODE: &[&str] = &[
            "rs", "py", "js", "ts", "tsx", "jsx", "c", "h", "cc", "cpp", "hpp", "java", "kt", "go", "rb", "php", "sh",
            "bash", "html", "htm", "css", "scss", "json", "toml", "yaml", "yml", "xml", "sql", "lua", "swift", "adb",
            "ads", "gpr", "cs", "vue", "ini", "conf", "cmake", "mk",
        ];
        let e = ext.as_str();
        if IMAGE.contains(&e) {
            Self::Image
        } else if VIDEO.contains(&e) {
            Self::Video
        } else if AUDIO.contains(&e) {
            Self::Audio
        } else if DOCUMENT.contains(&e) {
            Self::Document
        } else if ARCHIVE.contains(&e) {
            Self::Archive
        } else if CODE.contains(&e) {
            Self::Code
        } else {
            Self::Other
        }
    }
}

/// Ein Filter als Chip in der Oberfläche (Entwurf: „Typ: Bilder“, „Größe: über 1 MB“, „Geändert: 2026“).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Chip {
    pub text: String,
    /// Wort im Suchtext, das diesen Filter setzt (zum Entfernen)
    pub token: String,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Query {
    /// Wörter, kleingeschrieben
    pub terms: Vec<String>,
    /// Muster mit * und ?, kleingeschrieben
    pub globs: Vec<String>,
    /// Wörter, die im Inhalt der Datei stehen müssen, kleingeschrieben
    pub content: Vec<String>,
    pub min_size: Option<u64>,
    pub max_size: Option<u64>,
    /// geändert ab (einschließlich) / vor (ausschließlich), Unix-Sekunden
    pub after: Option<i64>,
    pub before: Option<i64>,
    pub types: Vec<TypeGroup>,
    /// nur Dateien (keine Ordner)
    pub files_only: bool,
    /// nur an diesem Ort (Eintrag im Index; aus der Spalte „Ort“, siehe `Index::place`)
    pub within: Option<u32>,
    pub chips: Vec<Chip>,
}

/// Wörter mit Anführungszeichen als ein Wort.
fn tokens(text: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut cur = String::new();
    let mut quoted = false;
    for c in text.chars() {
        match c {
            '"' => quoted = !quoted,
            c if c.is_whitespace() && !quoted => {
                if !cur.is_empty() {
                    out.push(std::mem::take(&mut cur));
                }
            }
            c => cur.push(c),
        }
    }
    if !cur.is_empty() {
        out.push(cur);
    }
    out
}

/// Größe für Chips wie im Entwurf: „1 MB“, „1,5 GB“, „500 kB“ (1000er-Schritte).
pub fn short_size(v: u64) -> String {
    let units = [(1e12, "TB"), (1e9, "GB"), (1e6, "MB"), (1e3, "kB")];
    for (f, u) in units {
        if v as f64 >= f {
            let x = v as f64 / f;
            let t = if (x - x.round()).abs() < 0.05 { format!("{}", x.round()) } else { dm_i18n::decimal(x, 1) };
            return format!("{t} {u}");
        }
    }
    tr!("find-bytes", n = v)
}

/// „1M“, „1,5G“, „500k“, „2MB“ → Bytes (1000er-Schritte).
pub fn parse_size(s: &str) -> Option<u64> {
    let s = s.trim().to_lowercase().replace(',', ".");
    let s = s.strip_suffix('b').unwrap_or(&s);
    let (num, factor) = match s.chars().last()? {
        'k' => (&s[..s.len() - 1], 1e3),
        'm' => (&s[..s.len() - 1], 1e6),
        'g' => (&s[..s.len() - 1], 1e9),
        't' => (&s[..s.len() - 1], 1e12),
        _ => (s, 1.0),
    };
    let v: f64 = num.parse().ok()?;
    (v >= 0.0).then_some((v * factor) as u64)
}

fn local(y: i32, m: i32, d: i32) -> Option<i64> {
    glib::DateTime::from_local(y, m, d, 0, 0, 0.0).ok().map(|t| t.to_unix())
}

/// Zeitraum für „geändert:…“: (ab, vor, Text für den Chip).
pub fn parse_period(s: &str, p: Periods) -> Option<(Option<i64>, Option<i64>, String)> {
    let s = s.trim().to_lowercase();
    let now = glib::DateTime::now_local().ok()?;
    if let Some(w) = When::from_word(&s) {
        return Some(match w {
            When::Today => (Some(p.today), None, tr!("find-when-today")),
            When::Yesterday => (Some(p.today - 86_400), Some(p.today), tr!("find-when-yesterday")),
            When::Week => (Some(p.week), None, tr!("find-when-week")),
            When::Month => (local(now.year(), now.month(), 1), None, tr!("find-when-month")),
            When::Year => (Some(p.year), None, tr!("find-when-year")),
            When::Older => (None, Some(p.year), tr!("find-when-older")),
        });
    }
    let parts: Vec<i32> = s.split('-').map(|x| x.parse().ok()).collect::<Option<Vec<_>>>()?;
    Some(match parts.as_slice() {
        [y] if (1970..=2200).contains(y) => (local(*y, 1, 1), local(y + 1, 1, 1), y.to_string()),
        [y, m] if (1..=12).contains(m) => {
            let (ny, nm) = if *m == 12 { (y + 1, 1) } else { (*y, m + 1) };
            (local(*y, *m, 1), local(ny, nm, 1), format!("{m:02}/{y}"))
        }
        [y, m, d] => {
            let start = local(*y, *m, *d)?;
            (Some(start), Some(start + 86_400), crate::region::date(&glib::DateTime::from_unix_local(start).ok()?))
        }
        _ => return None,
    })
}

/// Schlüssel der Kurzsyntax, wie [`key_of`] sie schreibt. Deutsch und Englisch gelten immer, egal in welcher Sprache die
/// Oberfläche ist; die Filter schreiben sie in deren Sprache ([`type_token`] und die folgenden).
pub const TYPE_KEYS: &[&str] = &["typ", "type", "art"];
pub const DATE_KEYS: &[&str] = &["geaendert", "modified", "datum", "date"];
pub const LARGER_KEYS: &[&str] = &["groesser", "larger", "bigger"];

/// Zeitraum mit eigenem Wort
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum When {
    Today,
    Yesterday,
    Week,
    Month,
    Year,
    Older,
}

impl When {
    pub fn from_word(word: &str) -> Option<Self> {
        Some(match key_of(word).as_str() {
            "heute" | "today" => Self::Today,
            "gestern" | "yesterday" => Self::Yesterday,
            "woche" | "week" => Self::Week,
            "monat" | "month" => Self::Month,
            "jahr" | "year" => Self::Year,
            "aelter" | "older" => Self::Older,
            _ => return None,
        })
    }

    /// „geändert:heute“
    pub fn token(self) -> String {
        match self {
            Self::Today => tr!("find-token-today"),
            Self::Yesterday => tr!("find-token-yesterday"),
            Self::Week => tr!("find-token-week"),
            Self::Month => tr!("find-token-month"),
            Self::Year => tr!("find-token-year"),
            Self::Older => tr!("find-token-older"),
        }
    }
}

/// „typ:bilder“
pub fn type_token(g: TypeGroup) -> String {
    match g {
        TypeGroup::Folder => tr!("find-token-folders"),
        TypeGroup::Image => tr!("find-token-images"),
        TypeGroup::Document => tr!("find-token-documents"),
        TypeGroup::Video => tr!("find-token-videos"),
        TypeGroup::Audio => tr!("find-token-audio"),
        TypeGroup::Archive => tr!("find-token-archives"),
        TypeGroup::Code => tr!("find-token-code"),
        TypeGroup::Other => tr!("find-token-other"),
    }
}

/// „typ:dateien“
pub fn files_token() -> String {
    tr!("find-token-files")
}

/// „größer:1M“
pub fn larger_token(size: &str) -> String {
    tr!("find-token-larger", size = size)
}

/// Einzige Art hinter `typ:`, für den Haken in „Eingrenzen“.
pub fn single_type(value: &str) -> Option<TypeGroup> {
    match parse_types(value)? {
        (t, false) if t.len() == 1 => Some(t[0]),
        _ => None,
    }
}

fn parse_types(s: &str) -> Option<(Vec<TypeGroup>, bool)> {
    let mut out = Vec::new();
    let mut files_only = false;
    for part in s.to_lowercase().split([',', '|']) {
        let g = match part.trim() {
            "bild" | "bilder" | "foto" | "fotos" | "image" | "images" => TypeGroup::Image,
            "dokument" | "dokumente" | "doc" | "docs" | "document" | "documents" => TypeGroup::Document,
            "video" | "videos" | "film" | "filme" => TypeGroup::Video,
            "audio" | "musik" | "music" | "ton" => TypeGroup::Audio,
            "archiv" | "archive" | "archives" => TypeGroup::Archive,
            "code" | "quelltext" => TypeGroup::Code,
            "ordner" | "folder" | "folders" | "verzeichnis" => TypeGroup::Folder,
            "andere" | "other" => TypeGroup::Other,
            "datei" | "dateien" | "file" | "files" => {
                files_only = true;
                continue;
            }
            _ => return None,
        };
        if !out.contains(&g) {
            out.push(g);
        }
    }
    Some((out, files_only))
}

/// Schlüssel ohne Umlaute und Großschreibung (`Größer` → `groesser`).
fn key_of(k: &str) -> String {
    k.to_lowercase().replace('ä', "ae").replace('ö', "oe").replace('ü', "ue").replace('ß', "ss")
}

/// Muster mit `*` und `?` auf UTF-8-Bytes (`?` steht für ein ganzes Zeichen); häufige Formen direkt.
pub fn glob_match(p: &str, s: &str) -> bool {
    let wild = |x: &str| x.contains(['*', '?']);
    if let Some(rest) = p.strip_prefix('*') {
        if !wild(rest) {
            return s.ends_with(rest);
        }
        if let Some(mid) = rest.strip_suffix('*')
            && !wild(mid)
        {
            return s.contains(mid);
        }
    } else if let Some(head) = p.strip_suffix('*')
        && !wild(head)
    {
        return s.starts_with(head);
    }
    let (p, s) = (p.as_bytes(), s.as_bytes());
    let step = |b: u8| match b {
        0..0x80 => 1,
        0xC0..0xE0 => 2,
        0xE0..0xF0 => 3,
        _ => 4,
    };
    let (mut pi, mut si) = (0, 0);
    let (mut star, mut mark) = (None, 0);
    while si < s.len() {
        if pi < p.len() && p[pi] == b'?' {
            pi += 1;
            si += step(s[si]);
        } else if pi < p.len() && p[pi] == s[si] {
            pi += 1;
            si += 1;
        } else if pi < p.len() && p[pi] == b'*' {
            star = Some(pi);
            mark = si;
            pi += 1;
        } else if let Some(st) = star {
            pi = st + 1;
            mark += step(s[mark]);
            si = mark;
        } else {
            return false;
        }
    }
    while pi < p.len() && p[pi] == b'*' {
        pi += 1;
    }
    pi == p.len() && si == s.len()
}

impl Query {
    pub fn parse(text: &str, p: Periods) -> Query {
        let mut q = Query::default();
        for tok in tokens(text) {
            let (key, value) = match tok.split_once(':') {
                Some((k, v)) if !k.is_empty() && !v.is_empty() => (key_of(k), v.to_string()),
                _ => match tok.split_once(['>', '<']) {
                    // size>1M, size<10k
                    Some((k, v)) if !k.is_empty() && !v.is_empty() => {
                        let gt = tok.contains('>');
                        (format!("{}{}", key_of(k), if gt { ">" } else { "<" }), v.to_string())
                    }
                    _ => (String::new(), String::new()),
                },
            };
            let handled = match key.as_str() {
                k if LARGER_KEYS.contains(&k) || matches!(k, "size>" | "groesse>") => parse_size(&value).map(|v| {
                    q.min_size = Some(v);
                    q.chips.push(Chip { text: tr!("find-chip-larger", size = short_size(v)), token: tok.clone() });
                }),
                "kleiner" | "smaller" | "size<" | "groesse<" => parse_size(&value).map(|v| {
                    q.max_size = Some(v);
                    q.chips.push(Chip { text: tr!("find-chip-smaller", size = short_size(v)), token: tok.clone() });
                }),
                k if DATE_KEYS.contains(&k) => parse_period(&value, p).map(|(a, b, t)| {
                    q.after = a;
                    q.before = b;
                    q.chips.push(Chip { text: tr!("find-chip-modified", when = t), token: tok.clone() });
                }),
                k if TYPE_KEYS.contains(&k) => parse_types(&value).map(|(t, files)| {
                    let mut text: Vec<String> = t.iter().map(|g| g.label()).collect();
                    if files {
                        text.push(tr!("kind-files"));
                    }
                    q.types.extend(t);
                    q.files_only |= files;
                    q.chips.push(Chip { text: tr!("find-chip-type", types = text.join(", ")), token: tok.clone() });
                }),
                "inhalt" | "content" | "text" => {
                    q.chips.push(Chip { text: tr!("find-chip-content", text = value.as_str()), token: tok.clone() });
                    q.content.push(fold(&value));
                    Some(())
                }
                "ext" | "endung" | "extension" => {
                    let e = fold(value.trim_start_matches('.'));
                    q.chips.push(Chip { text: tr!("find-chip-extension", ext = format!(".{e}")), token: tok.clone() });
                    q.globs.push(format!("*.{e}"));
                    Some(())
                }
                _ => None,
            };
            if handled.is_some() {
                continue;
            }
            let t = fold(&tok);
            if t.contains(['*', '?']) {
                q.chips.push(Chip { text: tr!("find-chip-name", name = tok.as_str()), token: tok.clone() });
                q.globs.push(t);
            } else {
                q.terms.push(t);
            }
        }
        q
    }

    /// Leer: nichts eingegeben (dann wird nicht gesucht).
    pub fn is_empty(&self) -> bool {
        self.terms.is_empty()
            && self.globs.is_empty()
            && self.content.is_empty()
            && self.min_size.is_none()
            && self.max_size.is_none()
            && self.after.is_none()
            && self.before.is_none()
            && self.types.is_empty()
            && !self.files_only
            && self.within.is_none()
    }

    /// Sucht jemand ausdrücklich nach versteckten Dateien (`.bashrc`, `.*`)?
    pub fn wants_hidden(&self) -> bool {
        self.terms.iter().chain(&self.globs).any(|t| t.starts_with('.'))
    }

    /// Passt der (kleingeschriebene) Name? Dann Güte (0 = gleich, 1 = beginnt mit, 2 = am Wortanfang,
    /// 3 = irgendwo) und Fundstelle des ersten Worts.
    pub fn match_name(&self, name: &str) -> Option<(u8, Option<(usize, usize)>)> {
        let mut first = None;
        for t in &self.terms {
            let pos = name.find(t.as_str())?;
            if first.is_none() {
                first = Some((t, pos));
            }
        }
        if !self.globs.iter().all(|g| glob_match(g, name)) {
            return None;
        }
        let Some((t, pos)) = first else { return Some((1, None)) };
        // bessere Fundstelle: ein Vorkommen am Wortanfang, falls das erste mitten im Wort liegt
        let boundary = |i: usize| i == 0 || !name[..i].chars().next_back().is_some_and(|c| c.is_alphanumeric());
        let pos = if boundary(pos) {
            pos
        } else {
            name.match_indices(t.as_str()).map(|(i, _)| i).find(|&i| boundary(i)).unwrap_or(pos)
        };
        let score = if name.len() == t.len() {
            0
        } else if pos == 0 {
            1
        } else if boundary(pos) {
            2
        } else {
            3
        };
        Some((score, Some((pos, pos + t.len()))))
    }

    /// Passen Art, Größe und Datum?
    pub fn accepts(&self, group: TypeGroup, size: u64, mtime: i64, is_dir: bool) -> bool {
        self.type_ok(group, is_dir) && self.size_ok(size, is_dir) && self.date_ok(mtime)
    }

    /// Nur der Typ-Filter (`typ:`, `ext:`); die Spalte „Eingrenzen“ zählt Typen ohne ihn.
    pub fn type_ok(&self, group: TypeGroup, is_dir: bool) -> bool {
        !(self.files_only && is_dir) && (self.types.is_empty() || self.types.contains(&group))
    }

    pub fn size_ok(&self, size: u64, is_dir: bool) -> bool {
        if self.min_size.is_none() && self.max_size.is_none() {
            return true;
        }
        !is_dir && !self.min_size.is_some_and(|m| size < m) && !self.max_size.is_some_and(|m| size > m)
    }

    /// Nur der Zeitraum (`geändert:`); die Spalte zählt Zeiträume ohne ihn.
    pub fn date_ok(&self, mtime: i64) -> bool {
        !self.after.is_some_and(|a| mtime < a) && !self.before.is_some_and(|b| mtime >= b)
    }
}

/// Suchtext ohne alle Wörter mit einem dieser Schlüssel (`typ:…`), dazu optional ein neues Wort hinten an.
pub fn replace_key(text: &str, keys: &[&str], new: Option<&str>) -> String {
    let mut out: Vec<String> = tokens(text)
        .into_iter()
        .filter(|t| !t.split_once(':').is_some_and(|(k, _)| keys.contains(&key_of(k).as_str())))
        .map(|t| if t.contains(char::is_whitespace) { format!("\"{t}\"") } else { t })
        .collect();
    if let Some(n) = new {
        out.push(n.to_string());
    }
    out.join(" ")
}

/// Wert des ersten Worts mit einem dieser Schlüssel, kleingeschrieben (`typ:Bilder` → `bilder`).
pub fn key_value(text: &str, keys: &[&str]) -> Option<String> {
    tokens(text).into_iter().find_map(|t| {
        let (k, v) = t.split_once(':')?;
        keys.contains(&key_of(k).as_str()).then(|| key_of(v))
    })
}

/// Suchtext ohne das Wort eines Chips (× am Chip).
pub fn remove_token(text: &str, token: &str) -> String {
    let mut out: Vec<String> = Vec::new();
    let mut removed = false;
    for t in tokens(text) {
        if !removed && t == token {
            removed = true;
            continue;
        }
        out.push(if t.contains(char::is_whitespace) { format!("\"{t}\"") } else { t });
    }
    out.join(" ")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn kurzsyntax() {
        let p = Periods::now();
        let q = Query::parse("Sommerfest *.JPG größer:1M geändert:2026 typ:bilder", p);
        assert_eq!(q.terms, ["sommerfest"]);
        assert_eq!(q.globs, ["*.jpg"]);
        assert_eq!(q.min_size, Some(1_000_000));
        assert!(q.after.is_some() && q.before.unwrap() - q.after.unwrap() >= 365 * 86_400 - 3600);
        assert_eq!(q.types, [TypeGroup::Image]);
        let chips: Vec<&str> = q.chips.iter().map(|c| c.text.as_str()).collect();
        assert_eq!(chips, ["Name: *.JPG", "Größe: über 1 MB", "Geändert: 2026", "Typ: Bilder"]);
        // andere Schreibweisen
        assert_eq!(Query::parse("groesser:1,5g", p).min_size, Some(1_500_000_000));
        assert_eq!(Query::parse("size>500k", p).min_size, Some(500_000));
        assert_eq!(Query::parse("kleiner:2MB", p).max_size, Some(2_000_000));
        assert_eq!(Query::parse("ext:.PDF", p).globs, ["*.pdf"]);
        assert!(Query::parse("typ:dateien", p).files_only);
        // Unbekanntes bleibt ein Wort, Anführungszeichen halten zusammen
        assert_eq!(Query::parse("foo:bar \"Plakat Sommer\"", p).terms, ["foo:bar", "plakat sommer"]);
        assert!(Query::parse("  ", p).is_empty());
        assert!(Query::parse(".bashrc", p).wants_hidden());
        // Inhalt, auch als Wortgruppe
        let q = Query::parse("plan inhalt:Fest inhalt:\"zwei Wörter\"", p);
        assert_eq!((q.terms, q.content), (vec!["plan".to_string()], vec!["fest".to_string(), "zwei wörter".to_string()]));
        assert_eq!(q.chips[1].text, "Inhalt: zwei Wörter");
        assert_eq!(remove_token("plan inhalt:\"zwei Wörter\"", "inhalt:zwei Wörter"), "plan");
    }

    #[test]
    fn fundstelle() {
        let p = Periods::default();
        let q = Query::parse("fest", p);
        assert_eq!(q.match_name("fest"), Some((0, Some((0, 4)))));
        assert_eq!(q.match_name("festplatte"), Some((1, Some((0, 4)))));
        assert_eq!(q.match_name("sommer fest"), Some((2, Some((7, 11)))));
        assert_eq!(q.match_name("sommerfest"), Some((3, Some((6, 10)))));
        // Wortanfang wird bevorzugt
        assert_eq!(q.match_name("sommerfest-fest"), Some((2, Some((11, 15)))));
        assert_eq!(Query::parse("a b", p).match_name("xa"), None);
        let q = Query::parse("img_48??.*", p);
        assert!(q.match_name("img_4801.jpg").is_some());
        assert!(q.match_name("img_481.jpg").is_none());
        assert!(glob_match("*.jpg", "a.jpg") && !glob_match("*.jpg", "a.jpeg"));
        assert!(glob_match("ab*", "abc") && glob_match("*fest*", "sommerfest 1") && !glob_match("x*", "ax"));
        assert!(glob_match("b?hne.*", "bühne.jpg"), "? steht für ein Zeichen, auch ü");
        assert!(glob_match("a*b*c", "axxbyyc") && !glob_match("a*b*c", "axxbyy"));
    }

    #[test]
    fn kuerzel_der_filter_gelten_in_jeder_sprache() {
        let p = Periods::now();
        for lang in dm_i18n::Lang::ALL {
            let t = |key: &str| dm_i18n::text_in(lang, key);
            for (key, want) in [
                ("find-token-folders", TypeGroup::Folder),
                ("find-token-images", TypeGroup::Image),
                ("find-token-documents", TypeGroup::Document),
                ("find-token-videos", TypeGroup::Video),
                ("find-token-audio", TypeGroup::Audio),
                ("find-token-archives", TypeGroup::Archive),
                ("find-token-code", TypeGroup::Code),
                ("find-token-other", TypeGroup::Other),
            ] {
                assert_eq!(Query::parse(&t(key), p).types, [want], "{lang:?} {key}");
                assert_eq!(single_type(&key_value(&t(key), TYPE_KEYS).unwrap()), Some(want), "{lang:?} {key}");
            }
            assert!(Query::parse(&t("find-token-files"), p).files_only, "{lang:?}");
            for (key, want) in [
                ("find-token-today", When::Today),
                ("find-token-yesterday", When::Yesterday),
                ("find-token-week", When::Week),
                ("find-token-month", When::Month),
                ("find-token-year", When::Year),
                ("find-token-older", When::Older),
            ] {
                assert_eq!(When::from_word(&key_value(&t(key), DATE_KEYS).unwrap()), Some(want), "{lang:?} {key}");
            }
        }
        assert_eq!(Query::parse(&larger_token("1M"), p).min_size, Some(1_000_000));
        assert_eq!(Query::parse("larger:1M", p).min_size, Some(1_000_000));
        assert_eq!(replace_key("x larger:1M", LARGER_KEYS, Some("größer:100M")), "x größer:100M");
    }

    #[test]
    fn zeitraeume_und_groessen() {
        let p = Periods::now();
        let (a, b, _) = parse_period("2026-09", p).unwrap();
        assert_eq!(b.unwrap() - a.unwrap(), 30 * 86_400);
        assert!(parse_period("2026-13", p).is_none());
        assert_eq!(parse_period("heute", p).unwrap().0, Some(p.today));
        assert_eq!(parse_period("Älter", p).unwrap().1, Some(p.year));
        assert_eq!(parse_size("3"), Some(3));
        assert_eq!(short_size(1_500_000_000), "1,5 GB");
        assert_eq!(short_size(500_000), "500 kB");
        assert_eq!(parse_size("x"), None);
        let q = Query::parse("größer:1M", p);
        assert!(!q.accepts(TypeGroup::Folder, 0, 0, true), "Ordner haben keine Größe");
        assert!(q.accepts(TypeGroup::Image, 2_000_000, 0, false));
        assert_eq!(remove_token("a größer:1M \"b c\"", "größer:1M"), "a \"b c\"");
        assert_eq!(replace_key("x Typ:bilder y", &["typ"], Some("typ:videos")), "x y typ:videos");
        assert_eq!(key_value("x geändert:Älter", &["geaendert"]).as_deref(), Some("aelter"));
        assert_eq!(TypeGroup::of_name("Foto.HEIC"), TypeGroup::Image);
        assert_eq!(TypeGroup::of_name("README"), TypeGroup::Other);
    }
}
