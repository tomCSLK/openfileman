//! Office-Dokumente für die Schnellansicht (Schritt 5.5): nur der Text, ohne Layout und Bilder. Word, PowerPoint,
//! LibreOffice und EPUB werden zu Absätzen, Überschriften, Listen und Tabellen ([`Doc`], dieselbe Anzeige wie bei
//! Markdown), Tabellenblätter zu ausgerichteten Spalten.
//!
//! Die Inhaltssuche liest dieselben Dateien in `extract.rs`, dort aber nur als fortlaufenden Text.

use std::collections::HashMap;
use std::fs::File;
use std::io::{BufReader, Read};
use std::path::Path;

use gio::glib;

use crate::extract::{Source, unescape};
use crate::markdown::{BREAK, Block, Doc, Kind, Run, Style};
use crate::plain::Start;
use crate::sort::natural_cmp;

/// So viel XML wird je Teil höchstens gelesen (auch gegen „ZIP-Bomben“).
const MAX_XML: u64 = 32 << 20;
/// Mehr Absätze zeigt die Schnellansicht ohnehin nicht.
const MAX_BLOCKS: usize = 4_000;
const MAX_ROWS: usize = 2_000;
const MAX_COLUMNS: usize = 60;
/// Breiteste Spalte in Zeichen, Längeres wird gekürzt
const MAX_CELL: usize = 40;

#[derive(Debug)]
pub enum Preview {
    /// `true`: das Ende fehlt
    Text(Doc, bool),
    Sheets(Start),
}

/// `None`: kein solches Dokument, verschlüsselt, beschädigt oder ohne Text.
pub fn read(path: &Path, source: Source) -> Option<Preview> {
    let mut zip = Parts(zip::ZipArchive::new(BufReader::new(File::open(path).ok()?)).ok()?);
    let name = path.file_name()?.to_string_lossy().to_lowercase();
    match source {
        Source::Docx => text(Format::Word, vec![zip.read("word/document.xml")?]),
        Source::Pptx => {
            let parts = zip.names(|n| n.starts_with("ppt/slides/slide") && n.ends_with(".xml"));
            text(Format::Slides, parts.iter().filter_map(|n| zip.read(n)).collect())
        }
        Source::Odf if name.ends_with(".ods") || name.ends_with(".ots") => sheets(ods(&zip.read("content.xml")?)),
        Source::Odf => text(Format::Odf, vec![zip.read("content.xml")?]),
        Source::Epub => {
            let parts = zip.chapters();
            text(Format::Html, parts.iter().filter_map(|n| zip.read(n)).collect())
        }
        Source::Xlsx => sheets(xlsx(&mut zip)?),
        Source::Text | Source::Pdf => None,
    }
}

struct Parts(zip::ZipArchive<BufReader<File>>);

impl Parts {
    fn read(&mut self, name: &str) -> Option<String> {
        let mut data = Vec::new();
        self.0.by_name(name).ok()?.take(MAX_XML).read_to_end(&mut data).ok()?;
        Some(String::from_utf8_lossy(&data).into_owned())
    }

    fn names(&self, wanted: impl Fn(&str) -> bool) -> Vec<String> {
        let mut names: Vec<String> = self.0.file_names().flatten().map(|n| n.into_owned()).filter(|n| wanted(n)).collect();
        names.sort_by(|a, b| natural_cmp(a.as_bytes(), b.as_bytes()));
        names
    }

    /// Kapitel eines EPUB in Lesereihenfolge, sonst nach Namen.
    fn chapters(&mut self) -> Vec<String> {
        let all = self.names(|n| [".xhtml", ".html", ".htm"].iter().any(|e| n.ends_with(e)));
        let Some(opf) = self.names(|n| n.ends_with(".opf")).first().cloned() else { return all };
        let xml = self.read(&opf).unwrap_or_default();
        let base = opf.rsplit_once('/').map(|(d, _)| format!("{d}/")).unwrap_or_default();
        let (mut files, mut spine) = (HashMap::new(), Vec::new());
        for t in Xml(&xml) {
            let Token::Open { name, attrs, .. } = t else { continue };
            match name {
                "item" => {
                    if let (Some(id), Some(href)) = (attr(attrs, "id"), attr(attrs, "href")) {
                        files.insert(id, format!("{base}{href}"));
                    }
                }
                "itemref" => spine.extend(attr(attrs, "idref")),
                _ => {}
            }
        }
        let ordered: Vec<String> = spine.iter().filter_map(|id| files.remove(id)).filter(|n| all.contains(n)).collect();
        if ordered.is_empty() { all } else { ordered }
    }
}

// ─── XML ───────────────────────────────────────────────────────────────────────────────────────────

#[derive(Debug, PartialEq)]
enum Token<'a> {
    /// Name ohne Namensraum
    Open { name: &'a str, attrs: &'a str, empty: bool },
    Close(&'a str),
    /// Noch mit `&amp;` usw.
    Text(&'a str),
}

/// Zerlegt XML in Marken und Text, nachsichtig mit Fehlern.
struct Xml<'a>(&'a str);

impl<'a> Iterator for Xml<'a> {
    type Item = Token<'a>;

    fn next(&mut self) -> Option<Token<'a>> {
        loop {
            if self.0.is_empty() {
                return None;
            }
            let start = self.0.find('<').unwrap_or(self.0.len());
            if start > 0 {
                let (text, rest) = self.0.split_at(start);
                self.0 = rest;
                return Some(Token::Text(text));
            }
            let skip = [("<!--", "-->"), ("<?", "?>"), ("<!", ">")].into_iter().find(|(s, _)| self.0.starts_with(s));
            if let Some((_, end)) = skip {
                self.0 = self.0.find(end).map_or("", |e| &self.0[e + end.len()..]);
                continue;
            }
            let Some(end) = self.0.find('>') else {
                self.0 = "";
                return None;
            };
            let tag = &self.0[1..end];
            self.0 = &self.0[end + 1..];
            let local = |t: &'a str| {
                let full = t.split(|c: char| c.is_whitespace() || c == '/').next().unwrap_or("");
                full.rsplit(':').next().unwrap_or(full)
            };
            return Some(match tag.strip_prefix('/') {
                Some(t) => Token::Close(local(t)),
                None => Token::Open { name: local(tag), attrs: tag, empty: tag.ends_with('/') },
            });
        }
    }
}

/// Wert eines Attributs (Name mit Namensraum, wie er dasteht).
fn attr(attrs: &str, name: &str) -> Option<String> {
    let mut rest = attrs;
    loop {
        let at = rest.find(name)?;
        let before = rest[..at].chars().next_back();
        rest = &rest[at + name.len()..];
        if !before.is_some_and(char::is_whitespace) {
            continue;
        }
        let Some(value) = rest.trim_start().strip_prefix('=') else { continue };
        let value = value.trim_start();
        let quote = value.chars().next().filter(|c| matches!(c, '"' | '\''))?;
        let value = &value[1..];
        let mut out = String::new();
        unescape(&value[..value.find(quote)?], &mut out);
        return Some(out);
    }
}

// ─── Fließtext ─────────────────────────────────────────────────────────────────────────────────────

#[derive(Clone, Copy, PartialEq, Eq)]
enum Format {
    Word,
    Slides,
    Odf,
    Html,
}

#[derive(Default)]
struct Table {
    rows: Vec<Vec<Vec<Run>>>,
    cell: Vec<Run>,
}

struct Walk {
    format: Format,
    doc: Doc,
    runs: Vec<Run>,
    bold: bool,
    italic: bool,
    heading: Option<u8>,
    /// Listentiefe des Absatzes; bei ODF und HTML die der offenen Listen
    depth: usize,
    item: bool,
    /// Nur dann zählt Text (Word, PowerPoint)
    in_text: bool,
    in_run: bool,
    /// Offene Absätze (ODF)
    in_paragraph: usize,
    table: Option<Table>,
    /// Tabellen in Tabellen: ihr Text landet in der äußeren Zelle
    nested: usize,
    page: usize,
}

fn text(format: Format, parts: Vec<String>) -> Option<Preview> {
    let mut w = Walk {
        format,
        doc: Doc::default(),
        runs: Vec::new(),
        bold: false,
        italic: false,
        heading: None,
        depth: 0,
        item: false,
        in_text: false,
        in_run: false,
        in_paragraph: 0,
        table: None,
        nested: 0,
        page: 0,
    };
    for p in &parts {
        if w.doc.blocks.len() > MAX_BLOCKS {
            break;
        }
        if format == Format::Slides {
            w.new_page();
        }
        w.part(p);
        w.end_paragraph();
        w.end_table();
    }
    let cut = w.doc.blocks.len() > MAX_BLOCKS;
    w.doc.blocks.truncate(MAX_BLOCKS);
    let any = w.doc.blocks.iter().any(|b| !matches!(b.kind, Kind::Heading(2)) || format == Format::Word);
    any.then_some(Preview::Text(w.doc, cut))
}

impl Walk {
    fn part(&mut self, xml: &str) {
        let mut tokens = Xml(xml);
        while let Some(t) = tokens.next() {
            if self.doc.blocks.len() > MAX_BLOCKS {
                return;
            }
            match t {
                Token::Text(t) => self.text(t),
                Token::Open { name, empty, attrs } => {
                    if !empty && self.skipped(name) {
                        // Bis zum passenden Ende überspringen
                        let mut level = 1;
                        while level > 0 {
                            match tokens.next() {
                                Some(Token::Open { name: n, empty: false, .. }) if n == name => level += 1,
                                Some(Token::Close(n)) if n == name => level -= 1,
                                None => return,
                                _ => {}
                            }
                        }
                        continue;
                    }
                    self.open(name, attrs);
                    if empty {
                        self.close(name);
                    }
                }
                Token::Close(name) => self.close(name),
            }
        }
    }

    /// Was nicht zum sichtbaren Text gehört: zweite Fassung von Textfeldern, Anmerkungen, gelöschter Text …
    fn skipped(&self, name: &str) -> bool {
        match self.format {
            Format::Word => matches!(name, "Fallback" | "del" | "moveFrom"),
            Format::Slides => matches!(name, "Fallback"),
            Format::Odf => {
                matches!(name, "tracked-changes" | "annotation" | "notes" | "automatic-styles" | "font-face-decls" | "forms" | "note-citation")
            }
            Format::Html => matches!(name, "head" | "script" | "style" | "svg" | "nav"),
        }
    }

    fn open(&mut self, name: &str, attrs: &str) {
        let on = |v: Option<String>| !v.is_some_and(|v| matches!(v.as_str(), "0" | "false" | "off" | "none"));
        match (self.format, name) {
            (Format::Word | Format::Slides, "p") => self.end_paragraph(),
            (Format::Word | Format::Slides, "r" | "fld") => {
                self.in_run = true;
                (self.bold, self.italic) = (false, false);
            }
            (Format::Word | Format::Slides, "t") => self.in_text = true,
            (Format::Word, "b") if self.in_run => self.bold = on(attr(attrs, "w:val")),
            (Format::Word, "i") if self.in_run => self.italic = on(attr(attrs, "w:val")),
            (Format::Word, "pStyle") => {
                let style = attr(attrs, "w:val").unwrap_or_default().to_lowercase();
                self.heading = if ["title", "titel"].contains(&style.as_str()) {
                    Some(1)
                } else if style.starts_with("heading") || style.contains("berschrift") {
                    Some(style.chars().find_map(|c| c.to_digit(10)).unwrap_or(1).clamp(1, 6) as u8)
                } else {
                    self.item |= style.starts_with("list");
                    None
                };
            }
            (Format::Word, "numPr") => self.item = true,
            (Format::Word, "ilvl") => {
                self.depth = attr(attrs, "w:val").and_then(|v| v.parse::<usize>().ok()).unwrap_or(0).min(7);
            }
            (Format::Slides, "rPr") if self.in_run => {
                self.bold = attr(attrs, "b").is_some_and(|v| v == "1" || v == "true");
                self.italic = attr(attrs, "i").is_some_and(|v| v == "1" || v == "true");
            }
            (Format::Slides, "pPr") => {
                self.depth = attr(attrs, "lvl").and_then(|v| v.parse::<usize>().ok()).unwrap_or(0).min(7);
            }
            (Format::Slides, "buChar" | "buAutoNum") => self.item = true,
            (Format::Word, "tab" | "br" | "cr") | (Format::Slides, "br") => {
                if self.in_run || self.format == Format::Slides {
                    self.push(if name == "tab" { "\t" } else { BREAK_TEXT });
                }
            }
            (Format::Odf, "h") => {
                self.end_paragraph();
                self.in_paragraph += 1;
                let level = attr(attrs, "text:outline-level").and_then(|v| v.parse().ok()).unwrap_or(1);
                self.heading = Some(u8::clamp(level, 1, 6));
            }
            (Format::Odf, "p") => {
                self.end_paragraph();
                self.in_paragraph += 1;
            }
            (Format::Odf, "s") => {
                let n = attr(attrs, "text:c").and_then(|v| v.parse::<usize>().ok()).unwrap_or(1);
                self.push(&" ".repeat(n.min(200)));
            }
            (Format::Odf, "tab") => self.push("\t"),
            (Format::Odf, "line-break") => self.push(BREAK_TEXT),
            (Format::Odf, "page") => self.new_page(),
            (Format::Odf, "list") | (Format::Html, "ul" | "ol") => {
                self.end_paragraph();
                self.depth += 1;
            }
            (Format::Odf, "list-item") | (Format::Html, "li") => {
                self.end_paragraph();
                self.item = true;
            }
            (Format::Html, "h1" | "h2" | "h3" | "h4" | "h5" | "h6") => {
                self.end_paragraph();
                self.heading = Some(name.as_bytes()[1] - b'0');
            }
            (Format::Html, "p" | "div" | "blockquote" | "section") => self.end_paragraph(),
            (Format::Html, "br") => self.push(BREAK_TEXT),
            (Format::Html, "b" | "strong") => self.bold = true,
            (Format::Html, "i" | "em") => self.italic = true,
            (_, "tbl" | "table") => {
                if self.table.is_some() {
                    self.nested += 1;
                } else {
                    self.end_paragraph();
                    self.table = Some(Table::default());
                }
            }
            (_, "tr" | "table-row") if self.nested == 0 => {
                if let Some(t) = &mut self.table {
                    t.rows.push(Vec::new());
                }
            }
            _ => {}
        }
    }

    fn close(&mut self, name: &str) {
        match (self.format, name) {
            (Format::Word | Format::Slides, "t") => self.in_text = false,
            (Format::Word | Format::Slides, "r" | "fld") => self.in_run = false,
            (Format::Odf, "p" | "h") => {
                self.end_paragraph();
                self.in_paragraph = self.in_paragraph.saturating_sub(1);
            }
            (Format::Word | Format::Slides, "p") => self.end_paragraph(),
            (Format::Html, "p" | "div" | "h1" | "h2" | "h3" | "h4" | "h5" | "h6" | "li" | "blockquote" | "section" | "body") => {
                self.end_paragraph();
                self.item = false;
            }
            (Format::Odf, "list-item") => {
                self.end_paragraph();
                self.item = false;
            }
            (Format::Odf, "list") | (Format::Html, "ul" | "ol") => {
                self.end_paragraph();
                self.depth = self.depth.saturating_sub(1);
            }
            (Format::Html, "b" | "strong") => self.bold = false,
            (Format::Html, "i" | "em") => self.italic = false,
            (_, "tc" | "table-cell" | "td" | "th") if self.nested == 0 => {
                self.end_paragraph();
                if let Some(t) = &mut self.table {
                    let cell = std::mem::take(&mut t.cell);
                    if let Some(row) = t.rows.last_mut()
                        && row.len() < MAX_COLUMNS
                    {
                        row.push(cell);
                    }
                }
            }
            (_, "tbl" | "table") => {
                if self.nested > 0 {
                    self.nested -= 1;
                } else {
                    self.end_paragraph();
                    self.end_table();
                }
            }
            _ => {}
        }
    }

    fn text(&mut self, raw: &str) {
        match self.format {
            Format::Word | Format::Slides if !self.in_text => return,
            Format::Odf if self.in_paragraph == 0 => return,
            _ => {}
        }
        let mut t = String::new();
        unescape(raw, &mut t);
        if matches!(self.format, Format::Html | Format::Odf) {
            // Zeilenumbrüche im XML sind nur Leerraum
            let mut out = String::with_capacity(t.len());
            let mut space = self.runs.last().is_none_or(|r| r.text.ends_with([' ', '\t', BREAK]));
            for c in t.chars() {
                let white = matches!(c, ' ' | '\n' | '\r' | '\t');
                if !(white && space) {
                    out.push(if white { ' ' } else { c });
                }
                space = white;
            }
            t = out;
        }
        self.push(&t);
    }

    fn push(&mut self, text: &str) {
        if text.is_empty() {
            return;
        }
        let style = Style { bold: self.bold, italic: self.italic, ..Default::default() };
        match self.runs.last_mut() {
            Some(r) if r.style == style => r.text.push_str(text),
            _ => self.runs.push(Run { text: text.to_string(), style }),
        }
    }

    fn end_paragraph(&mut self) {
        let mut runs = std::mem::take(&mut self.runs);
        let heading = self.heading.take();
        let own = matches!(self.format, Format::Word | Format::Slides);
        let item = std::mem::take(&mut self.item);
        let depth = if own { std::mem::take(&mut self.depth) } else { self.depth };
        if runs.iter().all(|r| r.text.trim_matches([' ', '\t', '\n', '\u{a0}', BREAK]).is_empty()) {
            // In ODF und HTML steht der Absatz im Listenpunkt: das Zeichen gehört erst ihm
            self.item = item && !own;
            return;
        }
        if let Some(t) = &mut self.table {
            // Absätze einer Zelle untereinander
            if !t.cell.is_empty() {
                t.cell.push(Run { text: BREAK_TEXT.to_string(), style: Style::default() });
            }
            t.cell.append(&mut runs);
            return;
        }
        let (kind, depth) = match heading {
            Some(n) => {
                // Die Schrift der Überschrift genügt
                runs.iter_mut().for_each(|r| r.style.bold = false);
                (Kind::Heading(n), 0)
            }
            None if item => {
                let depth = if own { depth + 1 } else { depth.max(1) };
                (Kind::Item(if depth % 2 == 1 { "•" } else { "◦" }.into()), depth)
            }
            None => (Kind::Text, if own { 0 } else { depth }),
        };
        self.doc.blocks.push(Block { kind, runs, depth, quote: false });
    }

    fn end_table(&mut self) {
        self.nested = 0;
        let Some(t) = self.table.take() else { return };
        let mut rows: Vec<_> = t.rows.into_iter().filter(|r| r.iter().any(|c| !c.is_empty())).take(400).collect();
        if rows.is_empty() {
            return;
        }
        let columns = rows.iter().map(Vec::len).max().unwrap_or(0);
        rows.iter_mut().for_each(|r| r.resize(columns, Vec::new()));
        let head = rows.remove(0);
        self.doc.blocks.push(Block { kind: Kind::Table { head, rows }, runs: Vec::new(), depth: 0, quote: false });
    }

    fn new_page(&mut self) {
        self.end_paragraph();
        self.end_table();
        self.page += 1;
        let runs = vec![Run { text: dm_i18n::tr!("quick-slide", n = self.page), style: Style::default() }];
        self.doc.blocks.push(Block { kind: Kind::Heading(2), runs, depth: 0, quote: false });
    }
}

const BREAK_TEXT: &str = "\u{2028}";

// ─── Tabellenblätter ───────────────────────────────────────────────────────────────────────────────

#[derive(Debug, Default, PartialEq)]
struct Sheet {
    name: String,
    /// Text und ob es eine Zahl ist (rechtsbündig)
    rows: Vec<Vec<(String, bool)>>,
    cut: bool,
}

/// Alle Blätter untereinander als ausgerichteter Text.
fn sheets(sheets: Vec<Sheet>) -> Option<Preview> {
    let mut out = Start { text: String::new(), lines: 0, cut: false, long_lines: false };
    let several = sheets.len() > 1;
    for mut s in sheets {
        out.cut |= s.cut;
        while s.rows.last().is_some_and(|r| r.iter().all(|c| c.0.is_empty())) {
            s.rows.pop();
        }
        if s.rows.is_empty() {
            continue;
        }
        for c in s.rows.iter_mut().flatten() {
            c.0 = c.0.split_whitespace().collect::<Vec<_>>().join(" ");
            if let Some((end, _)) = c.0.char_indices().nth(MAX_CELL) {
                c.0.truncate(end);
                c.0.push('…');
            }
        }
        let columns = s.rows.iter().map(Vec::len).max().unwrap_or(0);
        let len = |c: &(String, bool)| c.0.chars().count();
        let widths: Vec<usize> =
            (0..columns).map(|c| s.rows.iter().filter_map(|r| r.get(c)).map(len).max().unwrap_or(0)).collect();
        if several {
            if !out.text.is_empty() {
                out.text.push_str("\n\n");
            }
            out.text.push_str(&format!("── {} ──\n\n", s.name));
        }
        for (i, r) in s.rows.iter().enumerate() {
            let mut line = String::new();
            for (c, width) in r.iter().zip(&widths) {
                let fill = " ".repeat(width - len(c));
                let (left, right) = if c.1 { (fill.as_str(), "") } else { ("", fill.as_str()) };
                line.push_str(&format!("{left}{}{right}   ", c.0));
            }
            if i > 0 {
                out.text.push('\n');
            }
            out.text.push_str(line.trim_end());
        }
    }
    out.lines = out.text.lines().count();
    (out.lines > 0).then_some(Preview::Sheets(out))
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum NumberFormat {
    Plain,
    Percent,
    Date,
    Time,
    DateTime,
}

fn number_format(id: u32, codes: &HashMap<u32, String>) -> NumberFormat {
    match id {
        9 | 10 => return NumberFormat::Percent,
        14..=17 => return NumberFormat::Date,
        18..=21 | 45..=47 => return NumberFormat::Time,
        22 => return NumberFormat::DateTime,
        _ => {}
    }
    let Some(code) = codes.get(&id) else { return NumberFormat::Plain };
    // Ohne Text in Anführungszeichen, Farben und Währungen in Klammern und maskierte Zeichen
    let (mut plain, mut quoted, mut bracket, mut skip) = (String::new(), false, false, false);
    for c in code.split(';').next().unwrap_or("").chars() {
        match c {
            _ if skip => skip = false,
            '"' => quoted = !quoted,
            _ if quoted => {}
            '[' => bracket = true,
            ']' => bracket = false,
            '\\' | '_' | '*' => skip = true,
            _ if !bracket => plain.push(c.to_ascii_lowercase()),
            _ => {}
        }
    }
    let (day, hour) = (plain.contains(['d', 'y']), plain.contains(['h', 's']));
    match (day, hour) {
        _ if plain.contains("general") || plain.contains("standard") => NumberFormat::Plain,
        (true, true) => NumberFormat::DateTime,
        (true, false) => NumberFormat::Date,
        (false, true) => NumberFormat::Time,
        _ if plain.contains('%') => NumberFormat::Percent,
        _ => NumberFormat::Plain,
    }
}

/// Zahl, wie Excel sie speichert, für die Anzeige: höchstens 10 Nachkommastellen, Komma, Tage seit 1900 als Datum.
fn number(raw: &str, format: NumberFormat) -> String {
    let Ok(v) = raw.trim().parse::<f64>() else { return raw.to_string() };
    let plain = |v: f64| {
        let t = format!("{v:.10}");
        t.trim_end_matches('0').trim_end_matches('.').replace('.', ",")
    };
    let seconds = (v.fract() * 86_400.0).round() as i64;
    let time = || format!("{:02}:{:02}", seconds / 3600 % 24, seconds / 60 % 60);
    // Tag 25569 ist der 1.1.1970
    let date = || {
        let t = glib::DateTime::from_unix_utc((v.floor() as i64 - 25_569) * 86_400).ok()?;
        Some(format!("{:02}.{:02}.{}", t.day_of_month(), t.month(), t.year()))
    };
    let valid = (0.0..2_958_466.0).contains(&v);
    match format {
        NumberFormat::Percent => format!("{} %", plain(v * 100.0)),
        NumberFormat::Time if valid => time(),
        NumberFormat::Date if valid => date().unwrap_or_else(|| plain(v)),
        NumberFormat::DateTime if valid => date().map_or_else(|| plain(v), |d| format!("{d} {}", time())),
        _ if v.abs() >= 1e15 => raw.to_string(),
        _ => plain(v),
    }
}

/// „BC12“ → 54 (Spalte ab 0)
fn column(reference: &str) -> Option<usize> {
    let letters = reference.bytes().take_while(u8::is_ascii_uppercase).take(4);
    letters.fold(None, |n, b| Some(n.map_or(0, |n: usize| n + 1) * 26 + (b - b'A') as usize))
}

fn xlsx(zip: &mut Parts) -> Option<Vec<Sheet>> {
    let book = zip.read("xl/workbook.xml")?;
    let strings = shared_strings(&zip.read("xl/sharedStrings.xml").unwrap_or_default());
    let formats = cell_formats(&zip.read("xl/styles.xml").unwrap_or_default());
    let mut targets = HashMap::new();
    for t in Xml(&zip.read("xl/_rels/workbook.xml.rels").unwrap_or_default()) {
        if let Token::Open { name: "Relationship", attrs, .. } = t
            && let (Some(id), Some(to)) = (attr(attrs, "Id"), attr(attrs, "Target"))
        {
            targets.insert(id, to.strip_prefix('/').map_or_else(|| format!("xl/{to}"), str::to_string));
        }
    }
    let mut out = Vec::new();
    for t in Xml(&book) {
        let Token::Open { name: "sheet", attrs, .. } = t else { continue };
        if attr(attrs, "state").is_some_and(|s| s != "visible") {
            continue;
        }
        let Some(xml) = attr(attrs, "r:id").and_then(|id| targets.get(&id).cloned()).and_then(|n| zip.read(&n)) else { continue };
        let mut s = worksheet(&xml, &strings, &formats);
        s.name = attr(attrs, "name").unwrap_or_default();
        out.push(s);
    }
    Some(out)
}

fn shared_strings(xml: &str) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    let (mut in_t, mut phonetic) = (false, false);
    for t in Xml(xml) {
        match t {
            Token::Open { name: "si", .. } => out.push(String::new()),
            Token::Open { name: "t", empty, .. } => in_t = !empty,
            Token::Close("t") => in_t = false,
            Token::Open { name: "rPh", empty, .. } => phonetic = !empty,
            Token::Close("rPh") => phonetic = false,
            Token::Text(t) if in_t && !phonetic => {
                if let Some(s) = out.last_mut() {
                    unescape(t, s);
                }
            }
            _ => {}
        }
    }
    out
}

fn cell_formats(xml: &str) -> Vec<NumberFormat> {
    let (mut codes, mut ids, mut inside) = (HashMap::new(), Vec::new(), false);
    for t in Xml(xml) {
        match t {
            Token::Open { name: "numFmt", attrs, .. } => {
                if let (Some(id), Some(code)) = (attr(attrs, "numFmtId").and_then(|i| i.parse().ok()), attr(attrs, "formatCode")) {
                    codes.insert(id, code);
                }
            }
            Token::Open { name: "cellXfs", empty, .. } => inside = !empty,
            Token::Close("cellXfs") => inside = false,
            Token::Open { name: "xf", attrs, .. } if inside => {
                ids.push(attr(attrs, "numFmtId").and_then(|i| i.parse().ok()).unwrap_or(0));
            }
            _ => {}
        }
    }
    ids.into_iter().map(|id| number_format(id, &codes)).collect()
}

fn worksheet(xml: &str, strings: &[String], formats: &[NumberFormat]) -> Sheet {
    let mut s = Sheet::default();
    let (mut kind, mut format, mut at) = (String::new(), NumberFormat::Plain, 0);
    let (mut value, mut inside) = (String::new(), false);
    for t in Xml(xml) {
        match t {
            Token::Open { name: "row", attrs, .. } => {
                // Leere Zeilen stehen nicht in der Datei; mehr als ein paar am Stück nützen hier nichts
                let want = attr(attrs, "r").and_then(|r| r.parse::<usize>().ok()).unwrap_or(0).saturating_sub(1);
                let gap = want.saturating_sub(s.rows.len()).min(3);
                if s.rows.len() + gap >= MAX_ROWS {
                    s.cut = true;
                    break;
                }
                if !s.rows.is_empty() {
                    s.rows.extend((0..gap).map(|_| Vec::new()));
                }
                s.rows.push(Vec::new());
                at = 0;
            }
            Token::Open { name: "c", attrs, .. } => {
                at = attr(attrs, "r").and_then(|r| column(&r)).unwrap_or(at);
                kind = attr(attrs, "t").unwrap_or_default();
                let style = attr(attrs, "s").and_then(|i| i.parse::<usize>().ok()).unwrap_or(0);
                format = formats.get(style).copied().unwrap_or(NumberFormat::Plain);
                value.clear();
            }
            Token::Open { name: "v" | "t", empty, .. } => inside = !empty,
            Token::Close("v" | "t") => inside = false,
            Token::Text(t) if inside => unescape(t, &mut value),
            Token::Close("c") => {
                let cell = match kind.as_str() {
                    "s" => (value.trim().parse::<usize>().ok().and_then(|i| strings.get(i)).cloned().unwrap_or_default(), false),
                    "str" | "inlineStr" | "e" | "d" => (value.clone(), false),
                    "b" => (if value.trim() == "1" { "WAHR" } else { "FALSCH" }.to_string(), false),
                    _ if value.is_empty() => (String::new(), false),
                    _ => (number(&value, format), true),
                };
                if let Some(row) = s.rows.last_mut() {
                    if at >= MAX_COLUMNS {
                        s.cut |= !cell.0.is_empty();
                    } else if !cell.0.is_empty() {
                        row.resize(row.len().max(at + 1), Default::default());
                        row[at] = cell;
                    }
                }
                at += 1;
            }
            _ => {}
        }
    }
    s
}

/// LibreOffice speichert zu jeder Zahl auch den angezeigten Text, den nehmen wir.
fn ods(xml: &str) -> Vec<Sheet> {
    let mut out: Vec<Sheet> = Vec::new();
    let (mut row, mut repeat_row) = (Vec::new(), 1);
    let (mut cell, mut repeat, mut is_number) = (String::new(), 1, false);
    let (mut paragraph, mut note) = (0, 0);
    let count = |a: &str, n: &str| attr(a, n).and_then(|v| v.parse::<usize>().ok()).unwrap_or(1).max(1);
    for t in Xml(xml) {
        let Some(last) = out.last_mut() else {
            if let Token::Open { name: "table", attrs, .. } = t {
                out.push(Sheet { name: attr(attrs, "table:name").unwrap_or_default(), ..Default::default() });
            }
            continue;
        };
        let cell_end = |row: &mut Vec<(String, bool)>, cut: &mut bool, cell: &mut String, repeat: usize, is_number: bool| {
            let c = (std::mem::take(cell), is_number);
            let free = MAX_COLUMNS.saturating_sub(row.len());
            *cut |= repeat > free && !c.0.is_empty();
            row.extend(std::iter::repeat_n(c, repeat.min(free)));
        };
        match t {
            Token::Open { name: "table", attrs, .. } => {
                out.push(Sheet { name: attr(attrs, "table:name").unwrap_or_default(), ..Default::default() });
            }
            Token::Open { name: "table-row", attrs, .. } => {
                row = Vec::new();
                repeat_row = count(attrs, "table:number-rows-repeated");
            }
            Token::Close("table-row") => {
                let mut r = std::mem::take(&mut row);
                while r.last().is_some_and(|c: &(String, bool)| c.0.is_empty()) {
                    r.pop();
                }
                // Leerzeilen bis zum Blattende stehen als eine Zeile mit großer Wiederholung da
                let n = if r.is_empty() { repeat_row.min(3) } else { repeat_row };
                let free = MAX_ROWS.saturating_sub(last.rows.len());
                last.cut |= n > free && !r.is_empty();
                last.rows.extend(std::iter::repeat_n(r, n.min(free)));
            }
            Token::Open { name: "table-cell" | "covered-table-cell", attrs, empty } => {
                cell.clear();
                repeat = count(attrs, "table:number-columns-repeated");
                is_number = attr(attrs, "office:value-type").is_some_and(|t| t != "string");
                if empty {
                    cell_end(&mut row, &mut last.cut, &mut cell, repeat, false);
                }
            }
            Token::Close("table-cell" | "covered-table-cell") => {
                cell_end(&mut row, &mut last.cut, &mut cell, repeat, is_number);
            }
            Token::Open { name: "annotation", empty: false, .. } => note += 1,
            Token::Close("annotation") => note -= 1,
            Token::Open { name: "p", empty: false, .. } => {
                paragraph += 1;
                if !cell.is_empty() {
                    cell.push(' ');
                }
            }
            Token::Close("p") => paragraph -= 1,
            Token::Open { name: "s" | "tab" | "line-break", .. } if paragraph > 0 && note == 0 => cell.push(' '),
            Token::Text(t) if paragraph > 0 && note == 0 => unescape(t, &mut cell),
            _ => {}
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use std::io::Write;

    use super::*;

    fn zip_with(name: &str, files: &[(&str, &str)]) -> (tempfile::TempDir, std::path::PathBuf) {
        let d = tempfile::tempdir().unwrap();
        let path = d.path().join(name);
        let mut z = zip::ZipWriter::new(File::create(&path).unwrap());
        for (n, t) in files {
            z.start_file(*n, zip::write::SimpleFileOptions::default()).unwrap();
            z.write_all(t.as_bytes()).unwrap();
        }
        z.finish().unwrap();
        (d, path)
    }

    fn doc(name: &str, source: Source, files: &[(&str, &str)]) -> Vec<(Kind, usize, String)> {
        let (_d, p) = zip_with(name, files);
        let Some(Preview::Text(d, false)) = read(&p, source) else { panic!() };
        d.blocks.into_iter().map(|b| (b.kind, b.depth, b.runs.into_iter().map(|r| r.text).collect())).collect()
    }

    #[test]
    fn word() {
        let got = doc(
            "a.docx",
            Source::Docx,
            &[(
                "word/document.xml",
                "<?xml version=\"1.0\"?><w:body><w:p><w:pPr><w:pStyle w:val=\"berschrift2\"/><w:rPr><w:b/></w:rPr></w:pPr><w:r><w:t>Kopf &amp; Fuß</w:t></w:r></w:p>\
                 <w:p><w:pPr><w:tabs><w:tab w:val=\"left\"/></w:tabs></w:pPr><w:r><w:t>eins</w:t><w:tab/><w:t>zwei</w:t></w:r><w:del><w:r><w:t>weg</w:t></w:r></w:del></w:p>\
                 <w:p/><w:p><w:pPr><w:numPr><w:ilvl w:val=\"1\"/><w:numId w:val=\"1\"/></w:numPr></w:pPr><w:r><w:t>Punkt</w:t></w:r></w:p>\
                 <w:tbl><w:tr><w:tc><w:p><w:r><w:t>A</w:t></w:r></w:p><w:p><w:r><w:t>B</w:t></w:r></w:p></w:tc><w:tc><w:p/></w:tc></w:tr><w:tr><w:tc><w:p><w:r><w:t>C</w:t></w:r></w:p></w:tc></w:tr></w:tbl></w:body>",
            )],
        );
        assert_eq!(got[0], (Kind::Heading(2), 0, "Kopf & Fuß".into()));
        assert_eq!(got[1], (Kind::Text, 0, "eins\tzwei".into()));
        assert_eq!(got[2], (Kind::Item("◦".into()), 2, "Punkt".into()));
        let Kind::Table { head, rows } = &got[3].0 else { panic!() };
        assert_eq!((head.len(), rows.len(), rows[0].len()), (2, 1, 2));
        assert_eq!(head[0].iter().map(|r| r.text.as_str()).collect::<String>(), format!("A{BREAK}B"));
    }

    #[test]
    fn bold_only_in_its_run() {
        let (_d, p) = zip_with(
            "a.docx",
            &[("word/document.xml", "<w:p><w:r><w:rPr><w:b/><w:i w:val=\"0\"/></w:rPr><w:t>fett</w:t></w:r><w:r><w:t> normal</w:t></w:r></w:p>")],
        );
        let Some(Preview::Text(d, _)) = read(&p, Source::Docx) else { panic!() };
        let r = &d.blocks[0].runs;
        assert!(r[0].style.bold && !r[0].style.italic && !r[1].style.bold);
    }

    #[test]
    fn slides_in_order() {
        let slide = |t: &str| format!("<p:sld><a:p><a:pPr lvl=\"0\"><a:buChar char=\"-\"/></a:pPr><a:r><a:rPr b=\"1\"/><a:t>{t}</a:t></a:r></a:p></p:sld>");
        let got = doc(
            "a.pptx",
            Source::Pptx,
            &[("ppt/slides/slide10.xml", &slide("zehn")), ("ppt/slides/slide2.xml", &slide("zwei"))],
        );
        assert_eq!(got.iter().map(|g| g.2.as_str()).collect::<Vec<_>>(), ["Folie 1", "zwei", "Folie 2", "zehn"]);
        assert_eq!(got[1].0, Kind::Item("•".into()));
        // Nur leere Folien: kein Text
        let (_d, p) = zip_with("b.pptx", &[("ppt/slides/slide1.xml", "<p:sld/>")]);
        assert!(read(&p, Source::Pptx).is_none());
    }

    #[test]
    fn libreoffice_and_epub() {
        let got = doc(
            "a.odt",
            Source::Odf,
            &[(
                "content.xml",
                "<office:automatic-styles>weg</office:automatic-styles><text:h text:outline-level=\"1\">Titel</text:h>\n\
                 <text:p>a<text:s text:c=\"2\"/>b\n  <text:span>c</text:span></text:p>\
                 <text:list><text:list-item><text:p>Punkt</text:p></text:list-item></text:list>",
            )],
        );
        assert_eq!(got[0], (Kind::Heading(1), 0, "Titel".into()));
        assert_eq!(got[1], (Kind::Text, 0, "a  b c".into()));
        assert_eq!(got[2], (Kind::Item("•".into()), 1, "Punkt".into()));

        let opf = "<manifest><item id=\"a\" href=\"z.xhtml\"/><item id=\"b\" href=\"a.xhtml\"/></manifest><spine><itemref idref=\"a\"/><itemref idref=\"b\"/></spine>";
        let got = doc(
            "a.epub",
            Source::Epub,
            &[
                ("OEBPS/inhalt.opf", opf),
                ("OEBPS/a.xhtml", "<head><title>weg</title></head><body><p>Zweites</p></body>"),
                ("OEBPS/z.xhtml", "<body><h1>Erstes</h1><p>Ein <b>Satz</b>\n hier.<br/>Neu</p></body>"),
            ],
        );
        let texts: Vec<_> = got.iter().map(|g| g.2.clone()).collect();
        assert_eq!(texts, ["Erstes".to_string(), format!("Ein Satz hier.{BREAK}Neu"), "Zweites".into()]);
    }

    #[test]
    fn excel() {
        let (_d, p) = zip_with(
            "a.xlsx",
            &[
                ("xl/workbook.xml", "<sheets><sheet name=\"Kasse\" r:id=\"r2\"/><sheet name=\"Geheim\" state=\"hidden\" r:id=\"r1\"/><sheet name=\"Zwei\" r:id=\"r1\"/></sheets>"),
                ("xl/_rels/workbook.xml.rels", "<Relationship Id=\"r1\" Target=\"worksheets/a.xml\"/><Relationship Id=\"r2\" Target=\"/xl/worksheets/b.xml\"/>"),
                ("xl/sharedStrings.xml", "<sst><si><t>Datum</t></si><si><r><t>Be</t></r><r><t>trag</t></r></si></sst>"),
                ("xl/styles.xml", "<numFmts><numFmt numFmtId=\"164\" formatCode=\"dd/mm/yyyy\\ hh:mm\"/></numFmts><cellStyleXfs><xf numFmtId=\"9\"/></cellStyleXfs><cellXfs><xf numFmtId=\"0\"/><xf numFmtId=\"14\"/><xf numFmtId=\"164\"/><xf numFmtId=\"9\"/></cellXfs>"),
                ("xl/worksheets/b.xml", "<row r=\"1\"><c r=\"A1\" t=\"s\"><v>0</v></c><c r=\"C1\" t=\"s\"><v>1</v></c></row><row r=\"2\"><c r=\"A2\" s=\"1\"><v>46368</v></c><c r=\"C2\"><f>1+1</f><v>12.5</v></c></row><row r=\"3\"><c r=\"A3\" s=\"2\"><v>46368.75</v></c><c r=\"C3\" s=\"3\"><v>0.19</v></c></row>"),
                ("xl/worksheets/a.xml", "<row r=\"1\"><c r=\"A1\" t=\"b\"><v>1</v></c></row>"),
            ],
        );
        let Some(Preview::Sheets(s)) = read(&p, Source::Xlsx) else { panic!() };
        let want = "── Kasse ──\n\nDatum                 Betrag\n      12.12.2026        12,5\n12.12.2026 18:00        19 %\n\n── Zwei ──\n\nWAHR";
        assert_eq!(s.text.lines().map(str::trim_end).collect::<Vec<_>>().join("\n"), want, "{}", s.text);
    }

    #[test]
    fn numbers() {
        assert_eq!(number("0.30000000000000004", NumberFormat::Plain), "0,3");
        assert_eq!(number("100", NumberFormat::Plain), "100");
        assert_eq!(number("1E+20", NumberFormat::Plain), "1E+20");
        assert_eq!(number("0.5", NumberFormat::Time), "12:00");
        assert_eq!((column("A1"), column("Z9"), column("AA1"), column("7")), (Some(0), Some(25), Some(26), None));
        let codes = HashMap::from([(1, "#,##0.00\\ \"Tagessatz\"".to_string()), (2, "[$-407]d. mmm yyyy".into())]);
        assert!(number_format(1, &codes) == NumberFormat::Plain && number_format(2, &codes) == NumberFormat::Date);
    }

    #[test]
    fn open_document_sheet() {
        let xml = "<table:table table:name=\"T\"><table:table-row><table:table-cell office:value-type=\"string\"><text:p>Name</text:p></table:table-cell>\
                   <table:table-cell table:number-columns-repeated=\"2\" office:value-type=\"float\"><text:p>1,50</text:p></table:table-cell><table:table-cell table:number-columns-repeated=\"16000\"/></table:table-row>\
                   <table:table-row table:number-rows-repeated=\"1048000\"><table:table-cell table:number-columns-repeated=\"16384\"/></table:table-row></table:table>";
        let (_d, p) = zip_with("a.ods", &[("content.xml", xml)]);
        let Some(Preview::Sheets(s)) = read(&p, Source::Odf) else { panic!() };
        assert_eq!((s.text.as_str(), s.cut, s.lines), ("Name   1,50   1,50", false, 1));
    }

    /// Kaputtes XML darf weder hängen noch abstürzen.
    #[test]
    fn broken_xml() {
        for x in ["<", "<a", "<!--", "</", "<w:p><w:r><w:t>x", "<a b=>", "<a b=\"", "<text:p>ü&", "</w:p></w:tbl></text:list>"] {
            for f in [Format::Word, Format::Slides, Format::Odf, Format::Html] {
                text(f, vec![x.to_string()]);
            }
            ods(&format!("<table:table>{x}</text:p>"));
            worksheet(x, &[], &[]);
        }
        assert_eq!(attr("c r=\"A1\" t='s'", "t").as_deref(), Some("s"));
        assert_eq!(attr("c rt=\"A1\"", "t"), None);
    }
}
