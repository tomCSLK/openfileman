//! Texte der Oberfläche in mehreren Sprachen (Phase 8), mit Fluent: Mehrzahl und Satzbau stehen im Katalog, nicht im
//! Programm. Die Kataloge liegen in `locales/<sprache>/*.ftl` und sind fest eingebaut.
//!
//! ```ignore
//! tr!("settings-title")                     // „Einstellungen“
//! tr!("settings-manager-back", name = n)    // „Zurück zu „Dateien““
//! tr!("count-files", n = 12)                // „12 Dateien“; Zahlen werden gegliedert (1.234)
//! ```
//!
//! Deutsch ist die Ausgangssprache. Ohne [`init`] gilt sie auch, zum Beispiel in den Tests. Die Tests unten achten darauf,
//! dass alle Kataloge dieselben Texte mit denselben Werten haben, dass jeder Text im Programm vorkommt und umgekehrt.

use std::sync::OnceLock;

use fluent_bundle::concurrent::FluentBundle;
use fluent_bundle::{FluentArgs, FluentResource};

pub use fluent_bundle::FluentValue;

/// Eine Sprache der Oberfläche. Für eine weitere: hier eintragen und einen Katalog unter `locales/` anlegen.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Lang {
    De,
    En,
}

const CATALOGS: [(Lang, &[(&str, &str)]); 2] = [
    (
        Lang::De,
        &[
            ("common", include_str!("../../../locales/de/common.ftl")),
            ("settings", include_str!("../../../locales/de/settings.ftl")),
            ("window", include_str!("../../../locales/de/window.ftl")),
            ("sidebar", include_str!("../../../locales/de/sidebar.ftl")),
            ("files", include_str!("../../../locales/de/files.ftl")),
            ("dialogs", include_str!("../../../locales/de/dialogs.ftl")),
            ("quicklook", include_str!("../../../locales/de/quicklook.ftl")),
            ("search", include_str!("../../../locales/de/search.ftl")),
            ("choose", include_str!("../../../locales/de/choose.ftl")),
        ],
    ),
    (
        Lang::En,
        &[
            ("common", include_str!("../../../locales/en/common.ftl")),
            ("settings", include_str!("../../../locales/en/settings.ftl")),
            ("window", include_str!("../../../locales/en/window.ftl")),
            ("sidebar", include_str!("../../../locales/en/sidebar.ftl")),
            ("files", include_str!("../../../locales/en/files.ftl")),
            ("dialogs", include_str!("../../../locales/en/dialogs.ftl")),
            ("quicklook", include_str!("../../../locales/en/quicklook.ftl")),
            ("search", include_str!("../../../locales/en/search.ftl")),
            ("choose", include_str!("../../../locales/en/choose.ftl")),
        ],
    ),
];

impl Lang {
    pub const ALL: [Self; 2] = [Self::De, Self::En];

    /// Kürzel wie in `LANGUAGE`
    pub fn id(self) -> &'static str {
        match self {
            Self::De => "de",
            Self::En => "en",
        }
    }

    /// Eigener Name, in jeder Sprache gleich: so findet ihn auch, wer die eingestellte nicht versteht
    pub fn own_name(self) -> &'static str {
        match self {
            Self::De => "Deutsch",
            Self::En => "English",
        }
    }

    /// Aus „de“, „de_AT.UTF-8“, „en-GB“, „sr@latin“
    pub fn from_tag(tag: &str) -> Option<Self> {
        let short = tag.split(['_', '-', '.', '@']).next()?;
        Self::ALL.into_iter().find(|l| l.id().eq_ignore_ascii_case(short))
    }

    /// Trennzeichen für Tausender und Nachkommastellen, solange [`set_region`] keine anderen nennt
    fn separators(self) -> Separators {
        match self {
            Self::De => (".".into(), ",".into()),
            Self::En => (",".into(), ".".into()),
        }
    }
}

type Separators = (String, String);

static REGION: OnceLock<Separators> = OnceLock::new();

/// Trennzeichen der Region des Systems (`LC_NUMERIC`). Zahlen richten sich wie Datum und Größen nach der Region, nicht nach der
/// Sprache: wer das Programm auf Englisch stellt, behält sonst zwei Schreibweisen nebeneinander (1,234 und 1,2 MB).
/// `thousands` darf leer sein, dann wird nicht gegliedert.
pub fn set_region(thousands: &str, decimal: &str) {
    let _ = REGION.set((thousands.into(), if decimal.is_empty() { "." } else { decimal }.into()));
}

fn separators(lang: Lang) -> Separators {
    REGION.get().cloned().unwrap_or_else(|| lang.separators())
}

/// Welche Sprache gilt: die gewünschte, sonst die erste bekannte des Systems, sonst Englisch.
pub fn choose<'a>(wish: &str, system: impl IntoIterator<Item = &'a str>) -> Lang {
    Lang::from_tag(wish).or_else(|| system.into_iter().find_map(Lang::from_tag)).unwrap_or(Lang::En)
}

static CURRENT: OnceLock<Lang> = OnceLock::new();

/// Sprache festlegen: einmal beim Start, vor dem ersten Text. Später gilt weiter die erste.
pub fn init(lang: Lang) {
    let _ = CURRENT.set(lang);
}

pub fn lang() -> Lang {
    CURRENT.get().copied().unwrap_or(Lang::De)
}

type Bundle = FluentBundle<FluentResource>;

fn bundle(lang: Lang) -> &'static Bundle {
    static BUNDLES: [OnceLock<Bundle>; Lang::ALL.len()] = [const { OnceLock::new() }; Lang::ALL.len()];
    BUNDLES[lang as usize].get_or_init(|| {
        let mut b = FluentBundle::new_concurrent(vec![lang.id().parse().expect("gültiges Kürzel")]);
        // Fluent setzt um eingesetzte Werte unsichtbare Zeichen für Schriften von rechts nach links; sie stören beim Kopieren,
        // in Vorlesenamen und in den Tests
        b.set_use_isolating(false);
        b.set_formatter(Some(match lang {
            Lang::De => |v, _| number(v, Lang::De),
            Lang::En => |v, _| number(v, Lang::En),
        }));
        for (_, text) in files(lang) {
            // Fehlerhafte Zeilen lässt Fluent aus; dass es keine gibt, prüfen die Tests
            let r = FluentResource::try_new(text.to_string()).unwrap_or_else(|(r, _)| r);
            let _ = b.add_resource(r);
        }
        b
    })
}

fn files(lang: Lang) -> &'static [(&'static str, &'static str)] {
    CATALOGS.iter().find(|c| c.0 == lang).map_or(&[], |c| c.1)
}

/// Eingesetzte Zahlen gliedern. Nachkommastellen bringt [`decimal`] als fertigen Text mit.
fn number(v: &FluentValue, lang: Lang) -> Option<String> {
    match v {
        FluentValue::Number(n) if n.value.fract() == 0.0 => Some(group(n.value as i64, lang)),
        _ => None,
    }
}

fn group(n: i64, lang: Lang) -> String {
    let digits = n.unsigned_abs().to_string();
    let (thousands, _) = separators(lang);
    let mut out = if n < 0 { "-".to_string() } else { String::new() };
    for (i, c) in digits.chars().enumerate() {
        if i > 0 && (digits.len() - i).is_multiple_of(3) {
            out.push_str(&thousands);
        }
        out.push(c);
    }
    out
}

/// „852.533“ bzw. „852,533“
pub fn integer(n: usize) -> String {
    group(n as i64, lang())
}

/// „1,2“ bzw. „1.2“
pub fn decimal(value: f64, digits: usize) -> String {
    format!("{value:.digits$}").replace('.', &separators(lang()).1)
}

fn lookup(lang: Lang, key: &str, args: &[(&'static str, FluentValue)]) -> Option<String> {
    let b = bundle(lang);
    let pattern = b.get_message(key)?.value()?;
    let args: FluentArgs = args.iter().map(|(k, v)| (*k, v.clone())).collect();
    let mut errors = Vec::new();
    let text = b.format_pattern(pattern, Some(&args), &mut errors);
    debug_assert!(errors.is_empty(), "{key}: {errors:?}");
    Some(text.into_owned())
}

/// Für [`tr!`]. Fehlt ein Text, kommt der deutsche, zuletzt sein Name.
pub fn text(key: &str, args: &[(&'static str, FluentValue)]) -> String {
    let text = lookup(lang(), key, args).or_else(|| lookup(Lang::De, key, args)).unwrap_or_else(|| key.to_string());
    // Die Kürzel der Suche müssen bleiben, wie sie sind
    if STRETCHED.get().is_some() && !key.starts_with("find-token-") { stretch(&text) } else { text }
}

static STRETCHED: OnceLock<()> = OnceLock::new();

/// Prüfhilfe: alle Texte etwa 40 % länger zeigen, so lang wie in anderen Sprachen. Passt die Oberfläche dann noch?
pub fn stretch_all() {
    let _ = STRETCHED.set(());
}

/// Verdoppelt Selbstlaute, außer in Auszeichnungen (`<b>`, `&amp;`).
fn stretch(text: &str) -> String {
    let mut out = String::with_capacity(text.len() * 3 / 2);
    let mut inside = None;
    for c in text.chars() {
        out.push(c);
        match (inside, c) {
            (None, '<') => inside = Some('>'),
            (None, '&') => inside = Some(';'),
            (Some(end), c) if c == end || end == ';' && c == ' ' => inside = None,
            (None, 'a' | 'e' | 'i' | 'o' | 'u' | 'ä' | 'ö' | 'ü') => out.push(c),
            _ => {}
        }
    }
    out
}

/// Text ohne Werte in einer bestimmten Sprache, für Prüfungen über alle Sprachen.
pub fn text_in(lang: Lang, key: &str) -> String {
    lookup(lang, key, &[]).unwrap_or_default()
}

/// Text in der Sprache der Oberfläche. Der Name muss als fester Text dastehen, sonst finden ihn die Tests nicht.
#[macro_export]
macro_rules! tr {
    ($key:literal $(, $name:ident = $value:expr)* $(,)?) => {
        $crate::text($key, &[$((stringify!($name), $crate::FluentValue::from($value))),*])
    };
}

#[cfg(test)]
mod tests {
    use std::collections::{BTreeMap, BTreeSet};
    use std::path::Path;

    use fluent_syntax::ast::{Entry, Expression, InlineExpression, Pattern, PatternElement};

    use super::*;

    type Vars = BTreeSet<String>;

    fn vars_inline(e: &InlineExpression<&str>, out: &mut Vars) {
        match e {
            InlineExpression::VariableReference { id } => drop(out.insert(id.name.to_string())),
            InlineExpression::Placeable { expression } => vars_expression(expression, out),
            InlineExpression::StringLiteral { .. } | InlineExpression::NumberLiteral { .. } => (),
            _ => panic!("Verweise und Funktionen kommen hier nicht vor: {e:?}"),
        }
    }

    fn vars_expression(e: &Expression<&str>, out: &mut Vars) {
        match e {
            Expression::Inline(i) => vars_inline(i, out),
            Expression::Select { selector, variants } => {
                vars_inline(selector, out);
                variants.iter().for_each(|v| vars_pattern(&v.value, out));
            }
        }
    }

    fn vars_pattern(p: &Pattern<&str>, out: &mut Vars) {
        for e in &p.elements {
            if let PatternElement::Placeable { expression } = e {
                vars_expression(expression, out);
            }
        }
    }

    /// Alle Texte einer Sprache mit den Werten, die sie einsetzen.
    fn catalog(lang: Lang) -> BTreeMap<String, Vars> {
        let mut all = BTreeMap::new();
        for (file, text) in files(lang) {
            let r = fluent_syntax::parser::parse(*text).unwrap_or_else(|(_, e)| panic!("{}/{file}.ftl: {e:?}", lang.id()));
            for entry in &r.body {
                match entry {
                    Entry::Message(m) => {
                        let mut vars = Vars::new();
                        vars_pattern(m.value.as_ref().expect("Text fehlt"), &mut vars);
                        assert!(m.attributes.is_empty(), "{}: Attribute kommen hier nicht vor", m.id.name);
                        let twice = all.insert(m.id.name.to_string(), vars).is_some();
                        assert!(!twice, "{}/{file}.ftl: „{}“ doppelt", lang.id(), m.id.name);
                    }
                    Entry::Term(t) => panic!("{}: Begriffe kommen hier nicht vor", t.id.name),
                    Entry::Junk { content } => panic!("{}/{file}.ftl: {content}", lang.id()),
                    _ => (),
                }
            }
        }
        all
    }

    /// `tr!(…)` ab der Klammer: Name und Werte.
    fn call(s: &str) -> Option<(String, Vars)> {
        let (key, mut rest) = s.trim_start().strip_prefix('"')?.split_once('"')?;
        let (mut depth, mut vars, mut quoted) = (0, Vars::new(), false);
        while let Some(c) = rest.chars().next() {
            rest = &rest[c.len_utf8()..];
            match c {
                '\\' if quoted => rest = &rest[rest.chars().next().map_or(0, char::len_utf8)..],
                '"' => quoted = !quoted,
                _ if quoted => (),
                '(' | '[' | '{' => depth += 1,
                ')' | ']' | '}' if depth > 0 => depth -= 1,
                ')' => return Some((key.to_string(), vars)),
                ',' if depth == 0 => {
                    if let Some((name, _)) = rest.split_once('=')
                        && !name.trim().is_empty()
                        && name.trim().chars().all(|c| c.is_ascii_alphanumeric() || c == '_')
                    {
                        vars.insert(name.trim().to_string());
                    }
                }
                _ => (),
            }
        }
        None
    }

    /// Alle Aufrufe im Programm: Datei, Name, Werte.
    fn calls() -> Vec<(String, String, Vars)> {
        let mut out = Vec::new();
        for dir in ["../dm-app/src", "../dm-core/src"] {
            let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join(dir);
            for f in std::fs::read_dir(&dir).unwrap() {
                let f = f.unwrap().path();
                assert!(f.is_file(), "Unterordner im Quelltext: hier mit durchsuchen");
                let text = std::fs::read_to_string(&f).unwrap();
                let name = f.file_name().unwrap().to_string_lossy().into_owned();
                for (at, _) in text.match_indices("tr!(") {
                    // include_str!(…) ist keiner
                    if text[..at].ends_with(|c: char| c.is_alphanumeric()) {
                        continue;
                    }
                    let part = &text[at + "tr!(".len()..];
                    let (key, vars) = call(part).unwrap_or_else(|| panic!("{name}: tr! nicht lesbar: {part:.60}"));
                    out.push((name.clone(), key, vars));
                }
            }
        }
        out
    }

    #[test]
    fn kataloge_passen_zusammen() {
        let de = catalog(Lang::De);
        for lang in Lang::ALL {
            let other = catalog(lang);
            for (key, vars) in &de {
                assert_eq!(Some(vars), other.get(key), "{}: „{key}“ fehlt oder setzt andere Werte ein", lang.id());
            }
            for key in other.keys() {
                assert!(de.contains_key(key), "{}: „{key}“ gibt es im Deutschen nicht", lang.id());
            }
            let names = |l| files(l).iter().map(|f| f.0).collect::<Vec<_>>();
            assert_eq!(names(lang), names(Lang::De));
        }
    }

    #[test]
    fn programm_und_kataloge_passen_zusammen() {
        let de = catalog(Lang::De);
        let calls = calls();
        for (file, key, vars) in &calls {
            assert_eq!(de.get(key), Some(vars), "{file}: „{key}“ fehlt oder bekommt andere Werte");
        }
        for key in de.keys() {
            assert!(calls.iter().any(|c| c.1 == *key), "„{key}“ kommt im Programm nicht vor");
        }
    }

    #[test]
    fn englisch_ist_uebersetzt() {
        for (file, text) in files(Lang::En) {
            for line in text.lines().filter(|l| !l.starts_with('#')) {
                assert!(!line.contains(['ä', 'ö', 'ü', 'ß', 'Ä', 'Ö', 'Ü', '„', '‚']), "en/{file}.ftl: {line}");
            }
        }
    }

    #[test]
    fn aufrufe_lesen() {
        let v = |names: &[&str]| names.iter().map(|n| n.to_string()).collect::<Vars>();
        assert_eq!(call("\"a-b\")"), Some(("a-b".into(), v(&[]))));
        assert_eq!(call("\"a\", n = f(x, y), name = \"c, d = (\")"), Some(("a".into(), v(&["n", "name"]))));
        assert_eq!(call("\n    \"a\",\n    n = 1,\n)"), Some(("a".into(), v(&["n"]))));
        assert_eq!(call("key)"), None);
    }

    #[test]
    fn mehrzahl_und_zahlen() {
        let files = |l, n: usize| lookup(l, "count-files", &[("n", n.into())]).unwrap();
        assert_eq!(files(Lang::De, 1), "1 Datei");
        assert_eq!(files(Lang::De, 0), "0 Dateien");
        assert_eq!(files(Lang::De, 852_533), "852.533 Dateien");
        assert_eq!(files(Lang::En, 1), "1 file");
        assert_eq!(files(Lang::En, 852_533), "852,533 files");
        assert_eq!((integer(1_234), integer(999), decimal(1.25, 1)), ("1.234".into(), "999".into(), "1,2".into()));
        // Eingesetzter Text bleibt, wie er ist
        assert_eq!(lookup(Lang::En, "settings-manager-back", &[("name", "1000 {x}".into())]).unwrap(), "Back to “1000 {x}”");
    }

    #[test]
    fn laengere_texte() {
        assert_eq!(stretch("<b>Rename</b> &amp; more"), "<b>Reenaamee</b> &amp; mooree");
    }

    #[test]
    fn sprache_waehlen() {
        let system = ["de_AT.UTF-8", "de_AT", "de", "C"];
        assert_eq!(choose("", system), Lang::De);
        assert_eq!(choose("en", system), Lang::En);
        assert_eq!(choose("quatsch", system), Lang::De);
        assert_eq!(choose("", ["en_GB.UTF-8", "en_GB", "en", "C"]), Lang::En);
        // Unbekannt: Englisch; zweite Wahl des Nutzers zählt
        assert_eq!(choose("", ["fr_FR.UTF-8", "fr", "C"]), Lang::En);
        assert_eq!(choose("", ["fr", "de", "C"]), Lang::De);
        assert_eq!(choose("", ["C"]), Lang::En);
        for (i, l) in Lang::ALL.into_iter().enumerate() {
            assert_eq!(l as usize, i, "Reihenfolge in ALL");
            assert_eq!(Lang::from_tag(l.id()), Some(l));
            assert!(!super::files(l).is_empty());
        }
    }
}
