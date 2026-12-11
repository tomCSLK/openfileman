//! Mehrere auf einmal umbenennen (Schritt 2.5): neue Namen nach einer Regel berechnen (Vorschau in der
//! Oberfläche) und als ein Auftrag umbenennen. Seit 4b.2 auch nach Datum: Aufnahmedatum aus den EXIF-Daten
//! von Fotos (JPEG, TIFF und RAW, HEIF/HEIC, PNG, WebP), sonst das Änderungsdatum.
//!
//! Umbenannt wird in zwei Durchgängen über vorübergehende Namen: so klappen auch Tausch („a“ ↔ „b“), Ketten und
//! reine Groß-/Kleinschreibung auf Laufwerken, die sie nicht unterscheiden (SMB, exFAT). Vor jedem endgültigen
//! Namen wird geprüft, dass es ihn nicht gibt; eine fremde Datei wird nie ersetzt.

use gio::prelude::*;

use crate::ops::{JobId, Progress, Report, Undo, Update, check_name, file, label, split_ext};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CaseMode {
    Lower,
    Upper,
    /// Jedes Wort mit großem Anfangsbuchstaben
    Title,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Rule {
    /// Im Namen (ohne Endung) `find` durch `with` ersetzen
    Replace { find: String, with: String, case_sensitive: bool },
    /// Vorlage mit `#` für die Nummer (`##` = zweistellig usw.); ohne `#` kommt die Nummer ans Ende.
    /// Die Endung bleibt.
    Number { template: String, start: u64 },
    /// Groß-/Kleinschreibung des Namens (ohne Endung)
    Case(CaseMode),
    /// Datum je Eintrag (in der Reihenfolge der Einträge; ohne Datum bleibt der Name). Gleiche Namen
    /// (Serienbilder in derselben Sekunde) bekommen „ (2)“, „ (3)“ …
    Date { stamps: Vec<Option<Stamp>>, form: DateForm, place: DatePlace },
}

/// Datum und Uhrzeit, wie sie im Namen erscheinen (Ortszeit; EXIF kennt keine Zeitzone).
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct Stamp {
    pub year: u16,
    pub month: u8,
    pub day: u8,
    pub hour: u8,
    pub minute: u8,
    pub second: u8,
}

impl Stamp {
    /// Aus Sekunden seit 1970 (Änderungszeit), in Ortszeit.
    pub fn from_unix(secs: i64) -> Option<Self> {
        let t = gio::glib::DateTime::from_unix_local(secs).ok()?;
        Some(Self {
            year: t.year() as u16,
            month: t.month() as u8,
            day: t.day_of_month() as u8,
            hour: t.hour() as u8,
            minute: t.minute() as u8,
            second: t.seconds() as u8,
        })
    }
}

/// Wie das Datum im Namen steht. Keine Doppelpunkte: die verbieten SMB und Windows.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DateForm {
    /// 2026-12-11 14.30.05
    DateTime,
    /// 2026-12-11
    Date,
    /// 20261211_143005
    Compact,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DatePlace {
    /// Statt des Namens (die Endung bleibt)
    Replace,
    Before,
    After,
}

pub fn format_stamp(t: &Stamp, form: DateForm) -> String {
    let Stamp { year, month, day, hour, minute, second } = *t;
    match form {
        DateForm::DateTime => format!("{year:04}-{month:02}-{day:02} {hour:02}.{minute:02}.{second:02}"),
        DateForm::Date => format!("{year:04}-{month:02}-{day:02}"),
        DateForm::Compact => format!("{year:04}{month:02}{day:02}_{hour:02}{minute:02}{second:02}"),
    }
}

/// Aufnahmedatum eines Fotos aus den EXIF-Daten (Aufnahme, sonst Digitalisierung, sonst Bildzeit).
/// Liest lokal (auch über die FUSE-Pfade von GVfs) die Datei, sonst nur ihren Anfang.
pub fn photo_date(f: &gio::File) -> Option<Stamp> {
    use std::io::{BufReader, Cursor, Read};
    let reader = exif::Reader::new();
    let data = match f.path() {
        Some(p) => {
            let file = std::fs::File::open(p).ok()?;
            reader.read_from_container(&mut BufReader::new(file)).ok()?
        }
        None => {
            // Netz ohne Pfad: die ersten 512 KiB reichen für die EXIF-Daten von JPEG und den meisten anderen
            let stream = f.read(None::<&gio::Cancellable>).ok()?;
            let mut buf = Vec::new();
            stream.into_read().take(512 * 1024).read_to_end(&mut buf).ok()?;
            reader.read_from_container(&mut Cursor::new(buf)).ok()?
        }
    };
    [exif::Tag::DateTimeOriginal, exif::Tag::DateTimeDigitized, exif::Tag::DateTime].iter().find_map(|tag| {
        let field = data.get_field(*tag, exif::In::PRIMARY)?;
        let exif::Value::Ascii(v) = &field.value else { return None };
        let t = exif::DateTime::from_ascii(v.first()?).ok()?;
        (t.year > 1900 && (1..=12).contains(&t.month) && (1..=31).contains(&t.day)).then_some(Stamp {
            year: t.year,
            month: t.month,
            day: t.day,
            hour: t.hour,
            minute: t.minute,
            second: t.second,
        })
    })
}

/// Name ohne Endung und Endung; Ordner haben keine Endung.
fn parts(name: &str, dir: bool) -> (&str, &str) {
    if dir { (name, "") } else { split_ext(name) }
}

fn replace_ci(text: &str, find: &str, with: &str) -> String {
    if find.is_empty() {
        return text.to_string();
    }
    let lower = text.to_lowercase();
    let needle = find.to_lowercase();
    // Nur wenn die Kleinschreibung die Längen nicht ändert, lassen sich die Stellen übertragen
    if lower.len() != text.len() {
        return text.replace(find, with);
    }
    let mut out = String::new();
    let mut i = 0;
    while let Some(at) = lower[i..].find(&needle) {
        out.push_str(&text[i..i + at]);
        out.push_str(with);
        i += at + needle.len();
    }
    out.push_str(&text[i..]);
    out
}

fn title_case(s: &str) -> String {
    let mut out = String::new();
    let mut start = true;
    for c in s.chars() {
        if c.is_alphanumeric() {
            if start {
                out.extend(c.to_uppercase());
            } else {
                out.extend(c.to_lowercase());
            }
            start = false;
        } else {
            out.push(c);
            start = true;
        }
    }
    out
}

/// Die neuen Namen für `items` (Name, Ordner?) in dieser Reihenfolge.
pub fn plan(items: &[(String, bool)], rule: &Rule) -> Vec<String> {
    let count = items.len() as u64;
    let names = items
        .iter()
        .enumerate()
        .map(|(i, (name, dir))| {
            let (stem, ext) = parts(name, *dir);
            let stem = match rule {
                Rule::Replace { find, with, case_sensitive } => {
                    if find.is_empty() {
                        stem.to_string()
                    } else if *case_sensitive {
                        stem.replace(find.as_str(), with)
                    } else {
                        replace_ci(stem, find, with)
                    }
                }
                Rule::Number { template, start } => {
                    let n = start + i as u64;
                    match template.find('#') {
                        Some(at) => {
                            let width = template[at..].chars().take_while(|c| *c == '#').count();
                            format!("{}{:0width$}{}", &template[..at], n, &template[at + width..])
                        }
                        None => {
                            // Ohne Platzhalter: Nummer so breit wie die größte
                            let width = (start + count.saturating_sub(1)).to_string().len();
                            let sep = if template.is_empty() || template.ends_with([' ', '_', '-']) { "" } else { " " };
                            format!("{template}{sep}{n:0width$}")
                        }
                    }
                }
                Rule::Case(CaseMode::Lower) => stem.to_lowercase(),
                Rule::Case(CaseMode::Upper) => stem.to_uppercase(),
                Rule::Case(CaseMode::Title) => title_case(stem),
                Rule::Date { stamps, form, place } => match stamps.get(i).copied().flatten() {
                    None => stem.to_string(),
                    Some(t) => {
                        let date = format_stamp(&t, *form);
                        match place {
                            DatePlace::Replace => date,
                            DatePlace::Before => format!("{date} {stem}"),
                            DatePlace::After => format!("{stem} {date}"),
                        }
                    }
                },
            };
            format!("{stem}{ext}")
        })
        .collect::<Vec<_>>();
    if matches!(rule, Rule::Date { .. }) { number_duplicates(items, names) } else { names }
}

/// Doppelte neue Namen durchnummerieren: der erste bleibt, die weiteren bekommen „ (2)“ usw. vor der Endung.
fn number_duplicates(items: &[(String, bool)], mut names: Vec<String>) -> Vec<String> {
    let mut seen: std::collections::HashMap<String, u32> = std::collections::HashMap::new();
    for (i, name) in names.iter_mut().enumerate() {
        // Unverändert gebliebene nicht anfassen
        if *name == items[i].0 {
            continue;
        }
        let n = seen.entry(name.clone()).or_insert(0);
        *n += 1;
        if *n > 1 {
            let (stem, ext) = parts(name, items[i].1);
            *name = format!("{stem} ({n}){ext}");
        }
    }
    names
}

/// Probleme der Vorschau je Eintrag: ungültiger Name, doppelt in der Auswahl, gibt es schon (`exists` fragt
/// nach Namen im Ordner, die nicht zur Auswahl gehören).
pub fn problems(old: &[String], new: &[String], exists: impl Fn(&str) -> bool) -> Vec<Option<String>> {
    new.iter()
        .enumerate()
        .map(|(i, n)| {
            if let Err(m) = check_name(n) {
                return Some(m.trim_end_matches('.').to_string());
            }
            if n.starts_with('.') && !old[i].starts_with('.') {
                return Some("Ein Punkt am Anfang versteckt die Datei".into());
            }
            if new.iter().enumerate().any(|(j, m)| j != i && m == n) {
                return Some("doppelt".into());
            }
            if n != &old[i] && !old.contains(n) && exists(n) {
                return Some("gibt es schon".into());
            }
            None
        })
        .collect()
}

/// Auftrag: `pairs` = (URI, neuer Name). Unveränderte werden übersprungen.
pub(crate) fn run(
    id: JobId,
    pairs: &[(String, String)],
    updates: &async_channel::Sender<Update>,
    r: &mut Report,
) {
    let changed: Vec<(gio::File, String, String)> = pairs
        .iter()
        .map(|(uri, name)| (file(uri), name.clone()))
        .map(|(f, name)| {
            let old = label(&f);
            (f, old, name)
        })
        .filter(|(_, old, name)| old != name)
        .collect();
    if changed.is_empty() {
        return;
    }
    // Vorab prüfen, ohne etwas zu ändern
    let olds: Vec<String> = changed.iter().map(|(_, o, _)| o.clone()).collect();
    let news: Vec<String> = changed.iter().map(|(_, _, n)| n.clone()).collect();
    let probs = problems(&olds, &news, |n| {
        changed[0].0.parent().is_some_and(|p| p.child(n).query_exists(None::<&gio::Cancellable>))
    });
    for (i, p) in probs.iter().enumerate() {
        if let Some(p) = p {
            r.errors.push(format!("{} → {}: {p}", olds[i], news[i]));
        }
    }
    if !r.errors.is_empty() {
        return;
    }
    let total = changed.len() as u64 * 2;
    let progress = |done: u64, current: &str| {
        let _ = updates.send_blocking(Update::Progress(Progress {
            id,
            items_done: done,
            items_total: total,
            current: current.to_string(),
            ..Progress::default()
        }));
    };
    // 1. Durchgang: alle auf vorübergehende Namen
    let pid = std::process::id();
    let mut temp: Vec<gio::File> = Vec::new();
    for (i, (f, old, _)) in changed.iter().enumerate() {
        progress(i as u64, old);
        match f.set_display_name(&format!(".dm-umbenennen-{pid}-{i}"), None::<&gio::Cancellable>) {
            Ok(t) => temp.push(t),
            Err(e) => {
                r.errors.push(format!("{old}: {}", e.message()));
                // Zurück, was schon verschoben ist
                for (t, (_, old, _)) in temp.iter().zip(&changed) {
                    let _ = t.set_display_name(old, None::<&gio::Cancellable>);
                }
                return;
            }
        }
    }
    // 2. Durchgang: endgültige Namen, jeweils nur, wenn es sie (nun) nicht gibt
    let mut undo = Vec::new();
    for (i, (t, (f, old, new))) in temp.iter().zip(&changed).enumerate() {
        progress(changed.len() as u64 + i as u64, new);
        let taken = t.parent().is_some_and(|p| p.child(new).query_exists(None::<&gio::Cancellable>));
        let result = if taken {
            Err(format!("„{new}“ gibt es hier schon"))
        } else {
            t.set_display_name(new, None::<&gio::Cancellable>).map_err(|e| e.message().to_string())
        };
        match result {
            Ok(n) => {
                r.done.push(f.uri().to_string());
                r.results.push(n.uri().to_string());
                undo.push((n.uri().to_string(), old.clone()));
            }
            Err(m) => {
                r.errors.push(format!("{old} → {new}: {m}"));
                if t.set_display_name(old, None::<&gio::Cancellable>).is_err() {
                    r.errors.push(format!("{old}: liegt jetzt unter „{}“", label(t)));
                }
            }
        }
    }
    if !undo.is_empty() {
        r.undo = Some(Undo::RenameMany(undo));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ops::{Job, run_now};

    fn items(names: &[&str]) -> Vec<(String, bool)> {
        names.iter().map(|n| (n.to_string(), false)).collect()
    }

    #[test]
    fn regeln() {
        let it = items(&["IMG_4801.jpg", "IMG_4802.JPG", "notiz.tar.gz"]);
        let r = Rule::Replace { find: "img_".into(), with: "Foto ".into(), case_sensitive: false };
        assert_eq!(plan(&it, &r), ["Foto 4801.jpg", "Foto 4802.JPG", "notiz.tar.gz"]);
        let r = Rule::Replace { find: "img_".into(), with: "x".into(), case_sensitive: true };
        assert_eq!(plan(&it, &r)[0], "IMG_4801.jpg");
        let r = Rule::Number { template: "Sommerfest ##".into(), start: 1 };
        assert_eq!(plan(&it, &r), ["Sommerfest 01.jpg", "Sommerfest 02.JPG", "Sommerfest 03.tar.gz"]);
        let r = Rule::Number { template: "Fest".into(), start: 9 };
        assert_eq!(plan(&it, &r), ["Fest 09.jpg", "Fest 10.JPG", "Fest 11.tar.gz"]);
        assert_eq!(plan(&items(&["mein BERICHT.pdf"]), &Rule::Case(CaseMode::Title)), ["Mein Bericht.pdf"]);
        assert_eq!(plan(&[("Ordner.alt".into(), true)], &Rule::Case(CaseMode::Upper)), ["ORDNER.ALT"]);
    }

    #[test]
    fn nach_datum() {
        let it = items(&["IMG_1.jpg", "IMG_2.jpg", "IMG_3.jpg", "liste.txt"]);
        let t = Stamp { year: 2026, month: 7, day: 4, hour: 9, minute: 5, second: 3 };
        let stamps = vec![Some(t), Some(t), Some(Stamp { second: 4, ..t }), None];
        let r = Rule::Date { stamps: stamps.clone(), form: DateForm::DateTime, place: DatePlace::Replace };
        assert_eq!(
            plan(&it, &r),
            ["2026-07-04 09.05.03.jpg", "2026-07-04 09.05.03 (2).jpg", "2026-07-04 09.05.04.jpg", "liste.txt"]
        );
        let r = Rule::Date { stamps: stamps.clone(), form: DateForm::Date, place: DatePlace::Before };
        assert_eq!(plan(&it, &r)[0], "2026-07-04 IMG_1.jpg");
        let r = Rule::Date { stamps, form: DateForm::Compact, place: DatePlace::After };
        assert_eq!(plan(&it, &r)[2], "IMG_3 20260704_090504.jpg");
        assert!(Stamp::from_unix(0).is_some_and(|s| s.year == 1970 || s.year == 1969));
    }

    #[test]
    fn aufnahmedatum_aus_exif() {
        // Kleinstes JPEG mit EXIF: SOI, APP1 mit TIFF (little endian), IFD0 mit Zeiger auf die Exif-IFD,
        // darin DateTimeOriginal
        let date = b"2025:08:15 18:42:07\0";
        let mut tiff = Vec::new();
        tiff.extend_from_slice(b"II*\0");
        tiff.extend_from_slice(&8u32.to_le_bytes());
        // IFD0: 1 Eintrag, ExifIFDPointer (0x8769) LONG -> Offset 26
        tiff.extend_from_slice(&1u16.to_le_bytes());
        tiff.extend_from_slice(&0x8769u16.to_le_bytes());
        tiff.extend_from_slice(&4u16.to_le_bytes());
        tiff.extend_from_slice(&1u32.to_le_bytes());
        tiff.extend_from_slice(&26u32.to_le_bytes());
        tiff.extend_from_slice(&0u32.to_le_bytes());
        // Exif-IFD bei 26: 1 Eintrag, DateTimeOriginal (0x9003) ASCII 20 -> Offset 44
        tiff.extend_from_slice(&1u16.to_le_bytes());
        tiff.extend_from_slice(&0x9003u16.to_le_bytes());
        tiff.extend_from_slice(&2u16.to_le_bytes());
        tiff.extend_from_slice(&20u32.to_le_bytes());
        tiff.extend_from_slice(&44u32.to_le_bytes());
        tiff.extend_from_slice(&0u32.to_le_bytes());
        tiff.extend_from_slice(date);
        let mut app1 = b"Exif\0\0".to_vec();
        app1.extend_from_slice(&tiff);
        let mut jpeg = vec![0xFF, 0xD8, 0xFF, 0xE1];
        jpeg.extend_from_slice(&((app1.len() + 2) as u16).to_be_bytes());
        jpeg.extend_from_slice(&app1);
        jpeg.extend_from_slice(&[0xFF, 0xD9]);
        let dir = tempfile::tempdir().unwrap();
        let p = dir.path().join("foto.jpg");
        std::fs::write(&p, &jpeg).unwrap();
        let t = photo_date(&gio::File::for_path(&p)).expect("Datum");
        assert_eq!(format_stamp(&t, DateForm::DateTime), "2025-08-15 18.42.07");
        std::fs::write(dir.path().join("text.jpg"), "kein Bild").unwrap();
        assert_eq!(photo_date(&gio::File::for_path(dir.path().join("text.jpg"))), None);
    }

    #[test]
    fn probleme_der_vorschau() {
        let old: Vec<String> = ["a.txt", "b.txt", "c.txt"].map(String::from).to_vec();
        let new: Vec<String> = ["x.txt", "x.txt", "d.txt"].map(String::from).to_vec();
        let p = problems(&old, &new, |n| n == "d.txt");
        assert_eq!(p[0].as_deref(), Some("doppelt"));
        assert_eq!(p[2].as_deref(), Some("gibt es schon"));
        // Tausch ist erlaubt
        let new: Vec<String> = ["b.txt", "a.txt", "c.txt"].map(String::from).to_vec();
        assert!(problems(&old, &new, |_| true).iter().all(Option::is_none));
    }

    #[test]
    fn tauschen_und_zurueck() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("a.txt"), "A").unwrap();
        std::fs::write(dir.path().join("b.txt"), "B").unwrap();
        std::fs::write(dir.path().join("c.txt"), "C").unwrap();
        let u = |n: &str| gio::File::for_path(dir.path().join(n)).uri().to_string();
        let r = run_now(Job::RenameMany(vec![
            (u("a.txt"), "b.txt".into()),
            (u("b.txt"), "a.txt".into()),
            (u("c.txt"), "C.txt".into()),
        ]));
        assert!(r.errors.is_empty(), "{:?}", r.errors);
        assert_eq!(std::fs::read_to_string(dir.path().join("a.txt")).unwrap(), "B");
        assert_eq!(std::fs::read_to_string(dir.path().join("b.txt")).unwrap(), "A");
        assert_eq!(std::fs::read_to_string(dir.path().join("C.txt")).unwrap(), "C");
        let r = run_now(Job::Undo(r.undo.unwrap()));
        assert!(r.errors.is_empty(), "{:?}", r.errors);
        assert_eq!(std::fs::read_to_string(dir.path().join("a.txt")).unwrap(), "A");
        assert_eq!(std::fs::read_to_string(dir.path().join("c.txt")).unwrap(), "C");
        assert_eq!(std::fs::read_dir(dir.path()).unwrap().count(), 3, "keine vorübergehenden Namen übrig");
    }

    #[test]
    fn fremdes_wird_nicht_ersetzt() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("a.txt"), "A").unwrap();
        std::fs::write(dir.path().join("fremd.txt"), "F").unwrap();
        let u = |n: &str| gio::File::for_path(dir.path().join(n)).uri().to_string();
        let r = run_now(Job::RenameMany(vec![(u("a.txt"), "fremd.txt".into())]));
        assert_eq!(r.errors.len(), 1);
        assert_eq!(std::fs::read_to_string(dir.path().join("fremd.txt")).unwrap(), "F");
        assert_eq!(std::fs::read_to_string(dir.path().join("a.txt")).unwrap(), "A");
    }
}
