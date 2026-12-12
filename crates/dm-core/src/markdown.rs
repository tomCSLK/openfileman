//! Markdown für die Schnellansicht (Schritt 5.3): zerlegt den Text in Absätze und Tabellen, die Oberfläche
//! setzt daraus Schrift und Abstände. Bilder erscheinen nur mit ihrem Alternativtext, HTML nur mit seinem Text;
//! nachgeladen wird nichts.

use pulldown_cmark::{CodeBlockKind, Event, Options, Parser, Tag, TagEnd};

/// Auszeichnung innerhalb eines Absatzes.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Style {
    pub bold: bool,
    pub italic: bool,
    pub strike: bool,
    pub code: bool,
    pub image: bool,
    /// Nummer in [`Doc::links`]
    pub link: Option<usize>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Run {
    pub text: String,
    pub style: Style,
}

/// Zeilenumbruch innerhalb eines Absatzes (Unicode „Line Separator“).
pub const BREAK: char = '\u{2028}';

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Kind {
    Text,
    Heading(u8),
    /// Absatz mit Aufzählungszeichen, Nummer oder Kästchen davor
    Item(String),
    /// Ganzer Codeblock (mehrere Zeilen) mit der angegebenen Sprache
    Code(String),
    Rule,
    Table { head: Vec<Cell>, rows: Vec<Vec<Cell>> },
}

pub type Cell = Vec<Run>;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Block {
    pub kind: Kind,
    pub runs: Vec<Run>,
    /// Tiefe in Listen (0: außerhalb)
    pub depth: usize,
    pub quote: bool,
}

#[derive(Debug, Default, PartialEq, Eq)]
pub struct Doc {
    pub blocks: Vec<Block>,
    pub links: Vec<String>,
}

pub fn parse(text: &str) -> Doc {
    let options = Options::ENABLE_TABLES
        | Options::ENABLE_STRIKETHROUGH
        | Options::ENABLE_TASKLISTS
        | Options::ENABLE_YAML_STYLE_METADATA_BLOCKS;
    let mut b = Builder::default();
    for event in Parser::new_ext(text, options) {
        b.event(event);
    }
    b.finish();
    b.doc
}

#[derive(Default)]
struct Builder {
    doc: Doc,
    runs: Vec<Run>,
    /// Verschachtelte Auszeichnungen
    bold: usize,
    italic: usize,
    strike: usize,
    image: usize,
    link: Vec<usize>,
    /// Offene Listen: die nächste Nummer, `None` bei Aufzählungen
    lists: Vec<Option<u64>>,
    /// Zeichen für den nächsten Absatz (nur der erste eines Listenpunkts bekommt es)
    marker: Option<String>,
    quotes: usize,
    heading: Option<u8>,
    code: Option<String>,
    html: String,
    table: Option<(Vec<Cell>, Vec<Vec<Cell>>)>,
}

impl Builder {
    fn event(&mut self, event: Event) {
        match event {
            Event::Start(tag) => self.start(tag),
            Event::End(tag) => self.end(tag),
            Event::Text(t) => self.text(&t, false),
            Event::Code(t) => self.text(&t, true),
            Event::InlineHtml(t) => {
                let tag = t.to_ascii_lowercase();
                if tag.starts_with("<br") {
                    self.text(&BREAK.to_string(), false);
                }
            }
            Event::Html(t) => self.html.push_str(&t),
            Event::SoftBreak => self.text(" ", false),
            Event::HardBreak => self.text(&BREAK.to_string(), false),
            Event::Rule => {
                self.flush();
                self.push(Kind::Rule, Vec::new());
            }
            Event::TaskListMarker(done) => self.marker = Some(if done { "☑" } else { "☐" }.into()),
            _ => {}
        }
    }

    fn start(&mut self, tag: Tag) {
        match tag {
            Tag::Paragraph | Tag::HtmlBlock => self.flush(),
            Tag::Heading { level, .. } => {
                self.flush();
                self.heading = Some(level as u8);
            }
            Tag::BlockQuote(_) => {
                self.flush();
                self.quotes += 1;
            }
            Tag::CodeBlock(kind) => {
                self.flush();
                self.code = Some(match kind {
                    // „rust,ignore“ → rust
                    CodeBlockKind::Fenced(l) => l.split([',', ' ', '{']).next().unwrap_or_default().to_string(),
                    CodeBlockKind::Indented => String::new(),
                });
            }
            Tag::MetadataBlock(_) => {
                self.flush();
                self.code = Some("yaml".into());
            }
            Tag::List(first) => {
                self.flush();
                self.lists.push(first);
            }
            Tag::Item => {
                self.flush();
                let depth = self.lists.len();
                self.marker = Some(match self.lists.last_mut() {
                    Some(Some(n)) => {
                        *n += 1;
                        format!("{}.", *n - 1)
                    }
                    _ => if depth % 2 == 1 { "•" } else { "◦" }.into(),
                });
            }
            Tag::Emphasis => self.italic += 1,
            Tag::Strong => self.bold += 1,
            Tag::Strikethrough => self.strike += 1,
            Tag::Link { dest_url, .. } => {
                self.link.push(self.doc.links.len());
                self.doc.links.push(dest_url.to_string());
            }
            Tag::Image { .. } => {
                self.image += 1;
                self.text("🖼 ", false);
            }
            Tag::Table(_) => {
                self.flush();
                self.table = Some(Default::default());
            }
            Tag::TableRow => {
                if let Some((_, rows)) = &mut self.table {
                    rows.push(Vec::new());
                }
            }
            _ => {}
        }
    }

    fn end(&mut self, tag: TagEnd) {
        match tag {
            TagEnd::Paragraph => self.flush(),
            TagEnd::Heading(_) => {
                self.flush();
                self.heading = None;
            }
            TagEnd::BlockQuote(_) => {
                self.flush();
                self.quotes = self.quotes.saturating_sub(1);
            }
            TagEnd::CodeBlock | TagEnd::MetadataBlock(_) => {
                let lang = self.code.take().unwrap_or_default();
                let mut runs = std::mem::take(&mut self.runs);
                // Das letzte Zeilenende gehört nicht zum Code
                if let Some(last) = runs.last_mut()
                    && last.text.ends_with('\n')
                {
                    last.text.pop();
                }
                self.push(Kind::Code(lang), runs);
            }
            TagEnd::HtmlBlock => {
                let html = std::mem::take(&mut self.html);
                let text = strip_tags(&html);
                if !text.is_empty() {
                    self.text(&text, false);
                }
                self.flush();
            }
            TagEnd::List(_) => {
                self.flush();
                self.lists.pop();
            }
            TagEnd::Item => {
                self.flush();
                // Leerer Listenpunkt
                if self.marker.is_some() {
                    let kind = self.kind();
                    self.push(kind, Vec::new());
                }
            }
            TagEnd::Emphasis => self.italic = self.italic.saturating_sub(1),
            TagEnd::Strong => self.bold = self.bold.saturating_sub(1),
            TagEnd::Strikethrough => self.strike = self.strike.saturating_sub(1),
            TagEnd::Link => {
                self.link.pop();
            }
            TagEnd::Image => self.image = self.image.saturating_sub(1),
            TagEnd::TableCell => {
                let cell = std::mem::take(&mut self.runs);
                if let Some((head, rows)) = &mut self.table {
                    rows.last_mut().unwrap_or(head).push(cell);
                }
            }
            TagEnd::Table => {
                if let Some((head, rows)) = self.table.take() {
                    self.push(Kind::Table { head, rows }, Vec::new());
                }
            }
            _ => {}
        }
    }

    fn text(&mut self, text: &str, code: bool) {
        let style = Style {
            bold: self.bold > 0,
            italic: self.italic > 0,
            strike: self.strike > 0,
            code,
            image: self.image > 0,
            link: self.link.last().copied(),
        };
        match self.runs.last_mut() {
            Some(r) if r.style == style => r.text.push_str(text),
            _ => self.runs.push(Run { text: text.to_string(), style }),
        }
    }

    fn kind(&mut self) -> Kind {
        match (self.heading, self.marker.take()) {
            (Some(n), _) => Kind::Heading(n),
            (_, Some(m)) => Kind::Item(m),
            _ => Kind::Text,
        }
    }

    /// Angefangenen Absatz abschließen (enge Listen haben keine eigenen Absätze).
    fn flush(&mut self) {
        if self.code.is_some() || self.table.is_some() || self.runs.is_empty() {
            return;
        }
        let runs = std::mem::take(&mut self.runs);
        let kind = self.kind();
        self.push(kind, runs);
    }

    fn push(&mut self, kind: Kind, runs: Vec<Run>) {
        self.doc.blocks.push(Block { kind, runs, depth: self.lists.len(), quote: self.quotes > 0 });
    }

    fn finish(&mut self) {
        self.flush();
    }
}

/// Nur der Text aus einem Stück HTML (`<p align="center"><img …></p>` bleibt leer).
fn strip_tags(html: &str) -> String {
    let mut out = String::new();
    let mut rest = html;
    while let Some(start) = rest.find('<') {
        out.push_str(&rest[..start]);
        let after = &rest[start..];
        let end = if after.starts_with("<!--") { after.find("-->").map(|e| e + 3) } else { after.find('>').map(|e| e + 1) };
        match end {
            Some(e) => rest = &after[e..],
            None => {
                rest = "";
            }
        }
        out.push(' ');
    }
    out.push_str(rest);
    let text = out.split_whitespace().collect::<Vec<_>>().join(" ");
    text.replace("&nbsp;", " ").replace("&lt;", "<").replace("&gt;", ">").replace("&quot;", "\"").replace("&amp;", "&")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn plain(b: &Block) -> String {
        b.runs.iter().map(|r| r.text.as_str()).collect()
    }

    #[test]
    fn headings_styles_and_links() {
        let d = parse("# Titel\n\nEin **fetter** und *schräger* Text mit `code`\nund [Ziel](https://example.org).\n");
        assert_eq!(d.blocks[0].kind, Kind::Heading(1));
        assert_eq!(plain(&d.blocks[1]), "Ein fetter und schräger Text mit code und Ziel.");
        let find = |t: &str| d.blocks[1].runs.iter().find(|r| r.text == t).unwrap().style.clone();
        assert!(find("fetter").bold && find("schräger").italic && find("code").code);
        assert_eq!(d.links[find("Ziel").link.unwrap()], "https://example.org");
    }

    #[test]
    fn lists() {
        let d = parse("- eins\n- zwei\n  - innen\n- [x] fertig\n\n3. drei\n4. vier\n\n   Absatz dazu\n");
        let got: Vec<_> = d.blocks.iter().map(|b| (b.kind.clone(), b.depth, plain(b))).collect();
        let item = |m: &str, d, t: &str| (Kind::Item(m.into()), d, t.to_string());
        assert_eq!(
            got,
            [
                item("•", 1, "eins"),
                item("•", 1, "zwei"),
                item("◦", 2, "innen"),
                item("☑", 1, "fertig"),
                item("3.", 1, "drei"),
                item("4.", 1, "vier"),
                (Kind::Text, 1, "Absatz dazu".into()),
            ]
        );
    }

    #[test]
    fn code_quote_rule() {
        let d = parse("```rust,ignore\nfn a() {}\n\nfn b() {}\n```\n\n> Zitat\n\n---\n\nEnde");
        assert_eq!(d.blocks[0].kind, Kind::Code("rust".into()));
        assert_eq!(plain(&d.blocks[0]), "fn a() {}\n\nfn b() {}");
        assert!(d.blocks[1].quote && !d.blocks[3].quote);
        assert_eq!(d.blocks[2].kind, Kind::Rule);
    }

    #[test]
    fn tables() {
        let d = parse("| A | B |\n|---|---|\n| 1 | **2** |\n| 3 | |\n\ndanach");
        let Kind::Table { head, rows } = &d.blocks[0].kind else { panic!() };
        assert_eq!((head.len(), rows.len()), (2, 2));
        assert_eq!(rows[0][1][0].text, "2");
        assert!(rows[0][1][0].style.bold && rows[1][1].is_empty());
        assert_eq!(plain(&d.blocks[1]), "danach");
    }

    #[test]
    fn html_and_images_load_nothing() {
        let d = parse("<p align=\"center\">\n<img src=\"https://example.org/a.png\">\n</p>\n\n![Logo](logo.png) a<br>b\n\n<details><b>Mehr</b></details>");
        assert_eq!(plain(&d.blocks[0]), format!("🖼 Logo a{BREAK}b"));
        assert_eq!(plain(&d.blocks[1]), "Mehr");
    }

    #[test]
    fn front_matter_is_code() {
        let d = parse("---\ntitel: Test\n---\n\n# A\n");
        assert_eq!(d.blocks[0].kind, Kind::Code("yaml".into()));
        assert_eq!(d.blocks[1].kind, Kind::Heading(1));
    }
}
