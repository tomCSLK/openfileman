//! Inhaltssuche (Schritt 4b.4): Text in Dateien finden, ohne eigenen Textindex. Der Namensindex ([`Index`])
//! wählt die Dateien aus ([`candidates`]), gelesen werden sie bei jeder Suche frisch und parallel ([`scan`]),
//! zuletzt geänderte zuerst; Treffer kommen laufend. Die Filter der Oberfläche (Typ, Ort, Datum) wirken danach
//! auf die gefundenen Dateien ([`filter`]), ohne neu zu lesen.

use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};

use memchr::memmem::Finder;

use crate::extract::{Source, TextCache, read_text};
use crate::index::{DIR, Facets, HIDDEN, Index, NET, NONE, Periods, ROOT, SKIP_DIRS, SYMLINK, fold};
use crate::query::{Query, TypeGroup};

/// Zeichen vor und nach der Fundstelle im Ausschnitt.
const BEFORE: usize = 28;
const AFTER: usize = 200;

/// Eine Datei mit Treffern.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Found {
    pub id: u32,
    /// Zahl der Fundstellen (alle Wörter zusammen)
    pub count: u32,
    /// Ausschnitt um die erste gute Fundstelle, eine Zeile
    pub snippet: String,
    /// Fundstellen im Ausschnitt (Byte-Bereiche)
    pub marks: Vec<(usize, usize)>,
    /// Zeile in der Datei (nur Text und Code)
    pub line: Option<u32>,
}

/// Dateien, die durchsucht werden.
#[derive(Clone, Debug, Default)]
pub struct Candidates {
    pub ids: Vec<u32>,
    /// Zu große Dateien, ausgelassen
    pub too_big: usize,
}

/// Zwischenstand bzw. Ende einer Suche.
#[derive(Clone, Debug, Default)]
pub struct Batch {
    pub hits: Vec<Found>,
    /// Durchsuchte Dateien in diesem Häppchen
    pub scanned: usize,
}

/// Dateien unter `scope`, die Text enthalten können und zu Name, Muster und Größe von `q` passen, zuletzt
/// geänderte zuerst. Nicht dabei: Netzlaufwerke, Verknüpfungen, versteckte (außer `hidden`) sowie Bau- und
/// Paketordner unterhalb von `scope` (`target`, `node_modules` …).
pub fn candidates(index: &Index, q: &Query, scope: u32, hidden: bool) -> Candidates {
    const UNKNOWN: u8 = 0;
    const IN: u8 = 1;
    const OUT: u8 = 2;
    let nodes = &index.nodes;
    // je Ordner einmal bestimmen, ob er zum Bereich gehört
    let mut state = vec![UNKNOWN; nodes.len()];
    state[scope as usize] = IN;
    let mut chain = Vec::new();
    let mut res = Candidates::default();
    for (i, n) in nodes.iter().enumerate() {
        if n.flags & (DIR | ROOT | SYMLINK | NET) != 0 || n.size == 0 || n.parent == NONE {
            continue;
        }
        if !hidden && n.flags & HIDDEN != 0 && nodes[scope as usize].flags & HIDDEN == 0 {
            continue;
        }
        let mut cur = n.parent;
        chain.clear();
        let verdict = loop {
            if state[cur as usize] != UNKNOWN {
                break state[cur as usize];
            }
            chain.push(cur);
            if SKIP_DIRS.contains(&index.name(cur)) {
                break OUT;
            }
            cur = nodes[cur as usize].parent;
            if cur == NONE {
                break OUT;
            }
        };
        for &c in &chain {
            state[c as usize] = verdict;
        }
        if verdict == OUT {
            continue;
        }
        let name = &index.lower[n.off as usize..n.off as usize + n.len as usize];
        let Some(source) = Source::of_name(name) else { continue };
        if !q.size_ok(n.size, false) || q.match_name(name).is_none() {
            continue;
        }
        if n.size > source.max_size() {
            res.too_big += 1;
        } else {
            res.ids.push(i as u32);
        }
    }
    res.ids.sort_by_key(|&i| (u32::MAX - nodes[i as usize].mtime, i));
    res
}

/// Durchsucht die Dateien `ids` nach `terms` (kleingeschrieben, alle müssen vorkommen). `emit` bekommt laufend
/// Häppchen aus mehreren Fäden; `cancel` bricht zwischen zwei Dateien ab.
pub fn scan(
    index: &Index,
    ids: &[u32],
    terms: &[String],
    cache: &TextCache,
    threads: usize,
    cancel: &AtomicBool,
    emit: &(dyn Fn(Batch) + Sync),
) {
    const STEP: usize = 16;
    let matcher = Matcher::new(terms);
    if matcher.terms.is_empty() {
        return;
    }
    let next = AtomicUsize::new(0);
    std::thread::scope(|s| {
        for _ in 0..threads.clamp(1, 32) {
            s.spawn(|| {
                loop {
                    let lo = next.fetch_add(STEP, Ordering::Relaxed);
                    if lo >= ids.len() {
                        return;
                    }
                    let mut batch = Batch::default();
                    for &id in &ids[lo..(lo + STEP).min(ids.len())] {
                        if cancel.load(Ordering::Relaxed) {
                            return;
                        }
                        batch.scanned += 1;
                        let path = index.path(id);
                        let hit = match Source::of_name(index.name(id)) {
                            Some(Source::Text) => read_text(&path).and_then(|t| matcher.find(id, &t, true)),
                            Some(src) => cache.get(&path, src, cancel).and_then(|t| matcher.find(id, &t, false)),
                            None => None,
                        };
                        batch.hits.extend(hit);
                    }
                    emit(batch);
                }
            });
        }
    });
}

struct Matcher<'a> {
    terms: Vec<(&'a str, Finder<'a>)>,
    /// Ein Begriff enthält ein Leerzeichen: Zeilenumbrüche im Text gelten dann auch als eines
    phrase: bool,
}

impl<'a> Matcher<'a> {
    fn new(terms: &'a [String]) -> Self {
        let mut list: Vec<(&str, Finder)> = Vec::new();
        for t in terms.iter().map(|t| t.trim()).filter(|t| !t.is_empty()) {
            if !list.iter().any(|(x, _)| *x == t) {
                list.push((t, Finder::new(t)));
            }
        }
        Self { phrase: list.iter().any(|(t, _)| t.contains(' ')), terms: list }
    }

    /// `lines`: Text- oder Code-Datei (Zeilennummer, Ausschnitt endet am Zeilenende).
    fn find(&self, id: u32, text: &str, lines: bool) -> Option<Found> {
        // gleiche Byte-Positionen wie im Original
        let mut low = if text.is_ascii() { text.to_ascii_lowercase() } else { fold(text) }.into_bytes();
        if self.phrase {
            for b in &mut low {
                if matches!(*b, b'\n' | b'\r' | b'\t') {
                    *b = b' ';
                }
            }
        }
        if !self.terms.iter().all(|(_, f)| f.find(&low).is_some()) {
            return None;
        }
        let count: usize = self.terms.iter().map(|(_, f)| f.find_iter(&low).count()).sum();
        // Ausschnitt dort, wo möglichst alle Wörter nah beieinander stehen
        let (first, finder) = &self.terms[0];
        let mut best = (0usize, 0usize);
        for (n, pos) in finder.find_iter(&low).take(200).enumerate() {
            let near = &low[pos.saturating_sub(BEFORE)..(pos + AFTER).min(low.len())];
            let score = self.terms[1..].iter().filter(|(_, f)| f.find(near).is_some()).count();
            if n == 0 || score > best.0 {
                best = (score, pos);
            }
            if best.0 + 1 == self.terms.len() {
                break;
            }
        }
        let pos = best.1;
        let (snippet, marks) = self.snippet(text, pos, pos + first.len(), lines);
        let line = lines.then(|| memchr::memchr_iter(b'\n', &text.as_bytes()[..pos]).count() as u32 + 1);
        Some(Found { id, count: count.min(u32::MAX as usize) as u32, snippet, marks, line })
    }

    fn snippet(&self, text: &str, a: usize, b: usize, lines: bool) -> (String, Vec<(usize, usize)>) {
        let before = &text[..a];
        let line_start = if lines { before.rfind('\n').map_or(0, |i| i + 1) } else { 0 };
        let mut start = before.char_indices().rev().nth(BEFORE - 1).map_or(0, |(i, _)| i);
        let mut cut = start > line_start;
        if cut {
            // am Wortanfang beginnen, wenn einer in der Nähe ist
            if let Some(i) = text[start..a].find(char::is_whitespace) {
                start += i;
            }
        } else {
            start = line_start;
        }
        let rest = &text[b..];
        let mut end = rest.char_indices().nth(AFTER).map_or(text.len(), |(i, _)| b + i);
        if lines && let Some(i) = text[b..end].find('\n') {
            end = b + i;
        }
        let mut out = String::new();
        cut &= !text[line_start..start].trim().is_empty();
        if cut {
            out.push_str("… ");
        }
        // Leerraum und Umbrüche zu einem Leerzeichen, Steuerzeichen weg
        let mut gap = true;
        for c in text[start..end].chars() {
            if c.is_whitespace() {
                if !gap {
                    out.push(' ');
                }
                gap = true;
            } else if !c.is_control() {
                out.push(c);
                gap = false;
            }
        }
        out.truncate(out.trim_end().len());
        let low = fold(&out);
        let mut marks: Vec<(usize, usize)> =
            self.terms.iter().flat_map(|(t, f)| f.find_iter(low.as_bytes()).map(|i| (i, i + t.len()))).collect();
        marks.sort_unstable();
        // überlappende Fundstellen zusammenfassen
        let mut merged: Vec<(usize, usize)> = Vec::new();
        for (a, b) in marks {
            match merged.last_mut() {
                Some(l) if a <= l.1 => l.1 = l.1.max(b),
                _ => merged.push((a, b)),
            }
        }
        (out, merged)
    }
}

/// Filter der Oberfläche (Typ, Ort, Geändert) auf gefundene Dateien: Positionen in `found`, zuletzt geänderte
/// zuerst, dazu die Zählungen der Spalte „Eingrenzen“ (jede Gruppe ohne ihren eigenen Filter, wie bei der
/// Namenssuche).
pub fn filter(index: &Index, found: &[Found], q: &Query, home: Option<u32>, p: Periods) -> (Vec<usize>, Facets) {
    let mut keep = Vec::new();
    let mut f = Facets::default();
    let mut types = [0usize; TypeGroup::COUNT];
    let mut places: HashMap<u32, usize> = HashMap::new();
    for (i, x) in found.iter().enumerate() {
        let (group, m) = (index.group(x.id), index.mtime(x.id));
        let type_ok = q.type_ok(group, false);
        let date_ok = q.date_ok(m);
        let place = if q.within.is_some() || type_ok && date_ok { index.place(x.id, home) } else { None };
        let within_ok = q.within.is_none_or(|w| place == Some(w));
        if date_ok && within_ok {
            types[group as usize] += 1;
        }
        if type_ok
            && date_ok
            && let Some(pl) = place
        {
            *places.entry(pl).or_default() += 1;
        }
        if type_ok && within_ok {
            f.today += usize::from(m >= p.today);
            f.week += usize::from(m >= p.week);
            f.year += usize::from(m >= p.year);
            f.older += usize::from(m < p.year);
        }
        if type_ok && date_ok && within_ok {
            keep.push(i);
        }
    }
    keep.sort_by_key(|&i| (-index.mtime(found[i].id), found[i].id));
    f.types = TypeGroup::ALL.iter().map(|g| (*g, types[*g as usize])).filter(|(_, c)| *c > 0).collect();
    f.places = places.into_iter().collect();
    f.places.sort_unstable_by(|a, b| b.1.cmp(&a.1).then(a.0.cmp(&b.0)));
    (keep, f)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::index::build;
    use std::path::Path;
    use std::sync::Mutex;

    fn run(index: &Index, scope: &Path, text: &str, hidden: bool) -> Vec<(String, Found)> {
        let q = Query::parse(text, Periods::default());
        let cache = TextCache::open(None, scope);
        let c = candidates(index, &q, index.find(scope).unwrap(), hidden);
        let all = Mutex::new(Vec::new());
        let scanned = AtomicUsize::new(0);
        scan(index, &c.ids, &q.content, &cache, 4, &AtomicBool::new(false), &|b| {
            scanned.fetch_add(b.scanned, Ordering::Relaxed);
            all.lock().unwrap().extend(b.hits);
        });
        assert_eq!(scanned.into_inner(), c.ids.len());
        let mut v: Vec<(String, Found)> =
            all.into_inner().unwrap().into_iter().map(|f| (index.name(f.id).to_string(), f)).collect();
        v.sort_by(|a, b| a.0.cmp(&b.0));
        v
    }

    fn names(v: &[(String, Found)]) -> Vec<&str> {
        v.iter().map(|(n, _)| n.as_str()).collect()
    }

    #[test]
    fn inhalte_finden() {
        let d = tempfile::tempdir().unwrap();
        let r = d.path();
        for p in ["Verein", "projekt/target", "projekt/src", ".geheim"] {
            std::fs::create_dir_all(r.join(p)).unwrap();
        }
        std::fs::write(r.join("Verein/plan.txt"), "Liste\n\n  Aufbau zum SOMMERFEST ab 14 Uhr, bitte\n  pünktlich. Sommerfest!\n").unwrap();
        std::fs::write(r.join("Verein/notiz.md"), "Das große\nSommerfest wird schön").unwrap();
        std::fs::write(r.join("Verein/foto.jpg"), "sommerfest").unwrap();
        std::fs::write(r.join("projekt/src/main.rs"), "// Übung: sommerfest").unwrap();
        std::fs::write(r.join("projekt/target/out.txt"), "sommerfest").unwrap();
        std::fs::write(r.join(".geheim/x.txt"), "sommerfest").unwrap();
        std::fs::write(r.join("leer.txt"), "").unwrap();
        std::fs::write(r.join("bin.dat"), b"sommerfest\0").unwrap();
        let idx = build(&[r.to_path_buf()], 2, &AtomicBool::new(false), &|_| {}).unwrap();

        let v = run(&idx, r, "inhalt:Sommerfest", false);
        assert_eq!(names(&v), ["main.rs", "notiz.md", "plan.txt"]);
        let plan = &v[2].1;
        assert_eq!((plan.count, plan.line), (2, Some(3)));
        assert_eq!(plan.snippet, "Aufbau zum SOMMERFEST ab 14 Uhr, bitte");
        assert_eq!(plan.marks, [(11, 21)]);
        // Bauordner selbst als Bereich geht, versteckte auf Wunsch
        assert_eq!(names(&run(&idx, &r.join("projekt/target"), "inhalt:sommerfest", false)), ["out.txt"]);
        assert_eq!(run(&idx, r, "inhalt:sommerfest", true).len(), 4);
        assert_eq!(names(&run(&idx, &r.join(".geheim"), "inhalt:sommerfest", false)), ["x.txt"]);
        // alle Wörter, Umlaute ohne Groß/klein, Wortgruppe auch über den Zeilenumbruch
        assert_eq!(names(&run(&idx, r, "inhalt:sommerfest inhalt:ÜBUNG", false)), ["main.rs"]);
        assert_eq!(names(&run(&idx, r, "\"inhalt:große sommerfest\"", false)), ["notiz.md"]);
        // mit Namen und Muster verbinden
        assert_eq!(names(&run(&idx, r, "plan inhalt:sommerfest", false)), ["plan.txt"]);
        assert_eq!(names(&run(&idx, r, "*.md inhalt:sommerfest", false)), ["notiz.md"]);

        // Filter danach: Zählungen ohne den eigenen Filter
        let found: Vec<Found> = v.into_iter().map(|(_, f)| f).collect();
        let q = Query::parse("inhalt:sommerfest typ:code", Periods::default());
        let (keep, f) = filter(&idx, &found, &q, idx.find(r), Periods::default());
        assert_eq!(keep, [0]);
        assert_eq!(f.types, [(TypeGroup::Document, 2), (TypeGroup::Code, 1)]);
        assert_eq!(f.places.len(), 1);
    }

    #[test]
    fn ausschnitt() {
        let terms = ["fest".to_string(), "tanz".to_string()];
        let m = Matcher::new(&terms);
        let t = format!("fest {} Musik und\tTanz beim großen Fest {}", "x ".repeat(400), "y ".repeat(400));
        let f = m.find(0, &t, false).unwrap();
        assert!(f.snippet.starts_with("… ") && f.snippet.contains("Tanz beim großen Fest"), "{}", f.snippet);
        assert!(f.marks.iter().all(|&(a, b)| ["Tanz", "Fest"].contains(&&f.snippet[a..b])), "{:?}", f.marks);
        assert_eq!(f.marks.len(), 2);
        assert_eq!(f.line, None);
        assert!(m.find(0, "nur fest", true).is_none());
        // viele Umlaute an den Schnittstellen dürfen nicht zum Absturz führen
        let t = format!("{}fest tanz{}", "ü".repeat(500), "€".repeat(500));
        assert!(m.find(0, &t, true).unwrap().snippet.contains("fest tanz"));
    }

    /// Handtest: persönlicher Ordner, nur Zeiten und Zahlen.
    /// `cargo test --release -p dm-core inhalt_platte -- --ignored --nocapture`
    #[test]
    #[ignore]
    fn inhalt_platte() {
        let home = std::path::PathBuf::from(std::env::var_os("HOME").unwrap());
        let idx = build(std::slice::from_ref(&home), 8, &AtomicBool::new(false), &|_| {}).unwrap();
        let cache = TextCache::open(None, &home);
        for (round, text) in ["inhalt:sommerfest", "inhalt:sommerfest", "inhalt:und", "\"inhalt:für die\""].iter().enumerate() {
            let q = Query::parse(text, Periods::now());
            let t = std::time::Instant::now();
            let c = candidates(&idx, &q, idx.find(&home).unwrap(), false);
            let t_c = t.elapsed();
            let n = AtomicUsize::new(0);
            let first = Mutex::new(None);
            scan(&idx, &c.ids, &q.content, &cache, 7, &AtomicBool::new(false), &|b| {
                if !b.hits.is_empty() {
                    first.lock().unwrap().get_or_insert(t.elapsed());
                }
                n.fetch_add(b.hits.len(), Ordering::Relaxed);
            });
            println!(
                "Lauf {round} {text}: {} Dateien ({} zu groß), Auswahl {t_c:?}, erster Treffer {:?}, gesamt {:?}, {} Treffer, {} PDF/Office gemerkt",
                c.ids.len(), c.too_big, first.into_inner().unwrap(), t.elapsed(), n.into_inner(), cache.len()
            );
        }
    }
}
