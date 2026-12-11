//! Mehrere auf einmal umbenennen (Schritt 2.5, F2 bei mehreren markierten): Ersetzen, Nummerieren,
//! Groß-/Kleinschreibung oder (4b.2) Datum, mit Vorschau jeder Zeile vor dem Umbenennen. Die Regeln und das
//! Umbenennen selbst stecken im Kern (`dm_core::rename`). Das Aufnahmedatum (EXIF) wird erst gelesen, wenn
//! die Seite „Datum“ aufgeht, im Hintergrund.

use std::cell::{Cell, RefCell};
use std::ffi::OsString;
use std::rc::Rc;

use adw::prelude::*;
use dm_core::ops::Job;
use dm_core::rename::{CaseMode, DateForm, DatePlace, Rule, Stamp, photo_date, plan, problems};
use gtk::{gio, glib};

use crate::fileops::{Ctx, test_env};
use crate::pane::Pane;

struct Form {
    stack: gtk::Stack,
    find: adw::EntryRow,
    with: adw::EntryRow,
    exact: adw::SwitchRow,
    template: adw::EntryRow,
    start: adw::SpinRow,
    case: [gtk::CheckButton; 3],
    date_source: adw::ComboRow,
    date_form: adw::ComboRow,
    date_place: adw::ComboRow,
    /// Änderungsdatum je Eintrag (sofort bekannt)
    modified: Vec<Option<Stamp>>,
    /// Aufnahmedatum je Eintrag, sobald gelesen (`None` in der äußeren Hülle: noch nicht da)
    taken: RefCell<Option<Vec<Option<Stamp>>>>,
}

impl Form {
    /// Datum je Eintrag nach gewählter Quelle; während die EXIF-Daten noch gelesen werden, keins.
    fn stamps(&self) -> Vec<Option<Stamp>> {
        if self.date_source.selected() == 1 {
            return self.modified.clone();
        }
        match self.taken.borrow().as_ref() {
            Some(t) => t.iter().zip(&self.modified).map(|(t, m)| t.or(*m)).collect(),
            None => vec![None; self.modified.len()],
        }
    }

    fn rule(&self) -> Rule {
        match self.stack.visible_child_name().as_deref() {
            Some("date") => Rule::Date {
                stamps: self.stamps(),
                form: [DateForm::DateTime, DateForm::Date, DateForm::Compact][self.date_form.selected().min(2) as usize],
                place: [DatePlace::Replace, DatePlace::Before, DatePlace::After][self.date_place.selected().min(2) as usize],
            },
            Some("number") => Rule::Number { template: self.template.text().to_string(), start: self.start.value() as u64 },
            Some("case") => {
                let modes = [CaseMode::Lower, CaseMode::Upper, CaseMode::Title];
                Rule::Case(self.case.iter().zip(modes).find(|(b, _)| b.is_active()).map_or(CaseMode::Title, |(_, m)| m))
            }
            _ => Rule::Replace {
                find: self.find.text().to_string(),
                with: self.with.text().to_string(),
                case_sensitive: self.exact.is_active(),
            },
        }
    }
}

/// Eine Zeile der Vorschau: alter Name → neuer Name, darunter ggf. das Problem.
struct Row {
    new: gtk::Label,
    problem: gtk::Label,
    /// Hinweis (Seite „Datum“: kein Aufnahmedatum, Änderungsdatum genommen)
    hint: gtk::Label,
}

pub fn dialog(ctx: &Ctx, pane: &Rc<Pane>) {
    let sel = pane.selected();
    if sel.len() < 2 {
        return;
    }
    let items: Vec<(String, bool)> =
        sel.iter().map(|(_, e)| (e.name.to_string_lossy().into_owned(), e.is_dir())).collect();
    let olds: Vec<String> = items.iter().map(|(n, _)| n.clone()).collect();
    let uris: Vec<String> = sel.iter().map(|(f, _)| f.uri().to_string()).collect();
    let modified: Vec<Option<Stamp>> = sel.iter().map(|(_, e)| Stamp::from_unix(e.mtime)).collect();
    let photos: Vec<Option<String>> =
        sel.iter().map(|(f, e)| (!e.is_dir()).then(|| f.uri().to_string())).collect();

    let d = adw::Dialog::builder()
        .title(format!("{} Elemente umbenennen", items.len()))
        .content_width(560)
        .build();
    let cancel = gtk::Button::with_label("Abbrechen");
    let go = gtk::Button::with_label("Umbenennen");
    go.add_css_class("suggested-action");
    let header = adw::HeaderBar::builder().show_start_title_buttons(false).show_end_title_buttons(false).build();
    header.pack_start(&cancel);
    header.pack_end(&go);

    // Regeln als drei Seiten
    let stack = gtk::Stack::builder().vhomogeneous(false).transition_type(gtk::StackTransitionType::Crossfade).build();
    let find = adw::EntryRow::builder().title("Suchen").build();
    let with = adw::EntryRow::builder().title("Ersetzen durch").build();
    let exact = adw::SwitchRow::builder().title("Groß-/Kleinschreibung beachten").build();
    let g = boxed(&[find.upcast_ref(), with.upcast_ref(), exact.upcast_ref()]);
    stack.add_titled(&g, Some("replace"), "Ersetzen");

    let folder = pane.location().basename().map(|b| b.to_string_lossy().into_owned()).unwrap_or_default();
    let template = adw::EntryRow::builder()
        .title("Name, # steht für die Nummer")
        .text(if folder.is_empty() || folder == "/" { "Datei ##".to_string() } else { format!("{folder} ##") })
        .build();
    let start = adw::SpinRow::with_range(0.0, 999_999.0, 1.0);
    start.set_title("Beginnen bei");
    start.set_value(1.0);
    let g = boxed(&[template.upcast_ref(), start.upcast_ref()]);
    let note = gtk::Label::builder()
        .label("„##“ gibt zwei Stellen (01, 02 …), ohne # kommt die Nummer ans Ende. Die Reihenfolge ist die der Ansicht, die Endung bleibt.")
        .wrap(true)
        .xalign(0.0)
        .build();
    note.add_css_class("dim-label");
    note.add_css_class("caption");
    let page = gtk::Box::new(gtk::Orientation::Vertical, 8);
    page.append(&g);
    page.append(&note);
    stack.add_titled(&page, Some("number"), "Nummerieren");

    let labels = ["kleinbuchstaben", "GROSSBUCHSTABEN", "Jedes Wort Groß"];
    let case: [gtk::CheckButton; 3] = labels.map(|_| gtk::CheckButton::new());
    let rows: Vec<adw::ActionRow> = labels
        .iter()
        .zip(&case)
        .map(|(l, b)| {
            if !std::ptr::eq(b, &case[0]) {
                b.set_group(Some(&case[0]));
            }
            let r = adw::ActionRow::builder().title(*l).activatable_widget(b).build();
            r.add_prefix(b);
            r
        })
        .collect();
    case[2].set_active(true);
    let g = boxed(&rows.iter().map(|r| r.upcast_ref()).collect::<Vec<_>>());
    stack.add_titled(&g, Some("case"), "Groß/klein");

    let combo = |title: &str, items: &[&str]| adw::ComboRow::builder().title(title).model(&gtk::StringList::new(items)).build();
    let date_source = combo("Datum", &["Aufnahme, sonst Änderung", "Änderungsdatum"]);
    let date_form = combo("Form", &["2026-07-04 18.30.05", "2026-07-04", "20260704_183005"]);
    let date_place = combo("Stelle", &["Statt des Namens", "Vor dem Namen", "Hinter dem Namen"]);
    let g = boxed(&[date_source.upcast_ref(), date_form.upcast_ref(), date_place.upcast_ref()]);
    let note = gtk::Label::builder()
        .label("Das Aufnahmedatum steht in Fotos (JPEG, HEIC, TIFF, RAW, PNG, WebP). Gleiche Namen bekommen „ (2)“, „ (3)“ …, die Endung bleibt.")
        .wrap(true)
        .xalign(0.0)
        .build();
    note.add_css_class("dim-label");
    note.add_css_class("caption");
    let page = gtk::Box::new(gtk::Orientation::Vertical, 8);
    page.append(&g);
    page.append(&note);
    stack.add_titled(&page, Some("date"), "Datum");

    let switcher = gtk::StackSwitcher::builder().stack(&stack).halign(gtk::Align::Center).build();

    // Vorschau
    let summary = gtk::Label::builder().xalign(0.0).build();
    summary.add_css_class("heading");
    let list = gtk::ListBox::builder().selection_mode(gtk::SelectionMode::None).valign(gtk::Align::Start).build();
    list.add_css_class("boxed-list");
    let mut preview = Vec::new();
    for old in &olds {
        let line = gtk::Box::new(gtk::Orientation::Horizontal, 8);
        let o = gtk::Label::builder().label(old).xalign(0.0).ellipsize(gtk::pango::EllipsizeMode::Middle).hexpand(true).build();
        o.set_width_chars(10);
        o.add_css_class("dim-label");
        let arrow = gtk::Label::new(Some("→"));
        arrow.add_css_class("dim-label");
        let n = gtk::Label::builder().xalign(0.0).ellipsize(gtk::pango::EllipsizeMode::Middle).hexpand(true).build();
        n.set_width_chars(10);
        line.append(&o);
        line.append(&arrow);
        line.append(&n);
        let problem = gtk::Label::builder().xalign(0.0).visible(false).build();
        problem.add_css_class("error");
        problem.add_css_class("caption");
        let hint = gtk::Label::builder().xalign(0.0).visible(false).build();
        hint.add_css_class("dim-label");
        hint.add_css_class("caption");
        let col = gtk::Box::new(gtk::Orientation::Vertical, 2);
        col.set_margin_top(8);
        col.set_margin_bottom(8);
        col.set_margin_start(12);
        col.set_margin_end(12);
        col.append(&line);
        col.append(&problem);
        col.append(&hint);
        list.append(&col);
        preview.push(Row { new: n, problem, hint });
    }
    let scroll = gtk::ScrolledWindow::builder()
        .child(&list)
        .hscrollbar_policy(gtk::PolicyType::Never)
        .propagate_natural_height(true)
        .max_content_height(380)
        .build();

    let content = gtk::Box::new(gtk::Orientation::Vertical, 12);
    content.set_margin_top(12);
    content.set_margin_bottom(18);
    content.set_margin_start(18);
    content.set_margin_end(18);
    content.append(&switcher);
    content.append(&stack);
    content.append(&summary);
    content.append(&scroll);
    let view = adw::ToolbarView::new();
    view.add_top_bar(&header);
    view.set_content(Some(&content));
    d.set_child(Some(&view));
    d.set_default_widget(Some(&go));

    let form = Rc::new(Form {
        stack: stack.clone(),
        find,
        with,
        exact,
        template,
        start,
        case,
        date_source,
        date_form,
        date_place,
        modified,
        taken: RefCell::new(None),
    });
    let planned: Rc<RefCell<Vec<String>>> = Rc::default();

    // Vorschau nach jeder Änderung neu berechnen
    let update = {
        let (form, planned, go, summary, pane) = (form.clone(), planned.clone(), go.clone(), summary.clone(), pane.clone());
        let (items, olds) = (items.clone(), olds.clone());
        move || {
            let news = plan(&items, &form.rule());
            let probs = problems(&olds, &news, |n| pane.has_name(n));
            let on_date = form.stack.visible_child_name().as_deref() == Some("date");
            let reading = on_date && form.date_source.selected() == 0 && form.taken.borrow().is_none();
            // Ohne Aufnahmedatum: Hinweis, dass das Änderungsdatum genommen wurde
            let fallback: Vec<bool> = match (on_date && form.date_source.selected() == 0, form.taken.borrow().as_ref()) {
                (true, Some(t)) => t.iter().map(Option::is_none).collect(),
                _ => vec![false; olds.len()],
            };
            for (row, f) in preview.iter().zip(&fallback) {
                row.hint.set_visible(*f);
                row.hint.set_text(if *f { "kein Aufnahmedatum, Änderungsdatum genommen" } else { "" });
            }
            let mut changed = 0;
            for ((row, (old, new)), p) in preview.iter().zip(olds.iter().zip(&news)).zip(&probs) {
                row.new.set_text(new);
                if new != old {
                    changed += 1;
                    row.new.remove_css_class("dim-label");
                } else {
                    row.new.add_css_class("dim-label");
                }
                row.problem.set_visible(p.is_some());
                row.problem.set_text(p.as_deref().unwrap_or(""));
            }
            let bad = probs.iter().filter(|p| p.is_some()).count();
            summary.set_text(&match (bad, changed) {
                _ if reading => "Aufnahmedaten werden gelesen …".to_string(),
                (0, 0) => "Noch keine Änderung".to_string(),
                (0, 1) => "1 Element wird umbenannt".to_string(),
                (0, n) => format!("{n} Elemente werden umbenannt"),
                (1, _) => "1 Name geht so nicht".to_string(),
                (n, _) => format!("{n} Namen gehen so nicht"),
            });
            go.set_sensitive(!reading && bad == 0 && changed > 0);
            *planned.borrow_mut() = news;
        }
    };
    let update = Rc::new(update);
    for e in [&form.find, &form.with, &form.template] {
        let u = update.clone();
        e.connect_changed(move |_| u());
    }
    let u = update.clone();
    form.exact.connect_active_notify(move |_| u());
    for c in [&form.date_source, &form.date_form, &form.date_place] {
        let u = update.clone();
        c.connect_selected_notify(move |_| u());
    }
    // Aufnahmedaten beim ersten Öffnen der Seite „Datum“ im Hintergrund lesen
    let started = Rc::new(Cell::new(false));
    let read_photos = {
        let (form, update, started) = (form.clone(), update.clone(), started.clone());
        move || {
            if started.replace(true) {
                return;
            }
            let (tx, rx) = async_channel::bounded::<Vec<Option<Stamp>>>(1);
            let photos = photos.clone();
            std::thread::spawn(move || {
                let dates =
                    photos.iter().map(|u| u.as_ref().and_then(|u| photo_date(&gio::File::for_uri(u)))).collect();
                let _ = tx.send_blocking(dates);
            });
            let (form, update) = (form.clone(), update.clone());
            glib::spawn_future_local(async move {
                if let Ok(dates) = rx.recv().await {
                    form.taken.replace(Some(dates));
                    update();
                }
            });
        }
    };
    let u = update.clone();
    form.start.connect_value_notify(move |_| u());
    for b in &form.case {
        let u = update.clone();
        b.connect_toggled(move |_| u());
    }
    let (u, f) = (update.clone(), form.clone());
    stack.connect_visible_child_name_notify(move |s| {
        if s.visible_child_name().as_deref() == Some("date") {
            read_photos();
        }
        u();
        // Gleich ins erste Feld der Seite
        match s.visible_child_name().as_deref() {
            Some("number") => f.template.grab_focus(),
            Some("replace") => f.find.grab_focus(),
            _ => false,
        };
    });
    // Ersetzen: vorschlagen, was alle Namen gemeinsam am Anfang haben („IMG_“)
    let prefix = common_prefix(&olds);
    if !prefix.is_empty() {
        form.find.set_text(&prefix);
    }
    update();

    let dd = d.clone();
    cancel.connect_clicked(move |_| {
        dd.close();
    });
    let (dd, ctx2, pane2) = (d.clone(), ctx.clone(), pane.clone());
    go.connect_clicked(move |_| {
        let news = planned.borrow().clone();
        let pairs: Vec<(String, String)> = uris
            .iter()
            .zip(olds.iter().zip(&news))
            .filter(|(_, (o, n))| o != n)
            .map(|(u, (_, n))| (u.clone(), n.clone()))
            .collect();
        dd.close();
        if pairs.is_empty() {
            return;
        }
        let names: Vec<OsString> = pairs.iter().map(|(_, n)| OsString::from(n)).collect();
        let (ctx3, pane3) = (ctx2.clone(), pane2.clone());
        crate::fileops::run(Job::RenameMany(pairs), move |r| {
            crate::fileops::show_errors(&ctx3, "Umbenennen ging nicht ganz", &r.errors);
            if !r.done.is_empty() {
                let text = match r.done.len() {
                    1 => "1 Element umbenannt".to_string(),
                    n => format!("{n} Elemente umbenannt"),
                };
                let toast = adw::Toast::new(&text);
                toast.set_button_label(Some("Rückgängig"));
                toast.set_action_name(Some("win.undo"));
                ctx3.add(toast);
                pane3.select_names(names.clone());
            }
            pane3.after_change();
            pane3.focus_list();
        });
    });
    test_fill(&form, &go);
    d.present(Some(&ctx.window));
    form.find.grab_focus();
}

fn boxed(rows: &[&gtk::Widget]) -> gtk::ListBox {
    let list = gtk::ListBox::builder().selection_mode(gtk::SelectionMode::None).build();
    list.add_css_class("boxed-list");
    for r in rows {
        list.append(*r);
    }
    list
}

/// Gemeinsamer Anfang aller Namen, nur wenn er nach einem Trenner endet („IMG_“, „Scan “), sonst leer.
fn common_prefix(names: &[String]) -> String {
    let Some(first) = names.first() else { return String::new() };
    let mut len = first.len();
    for n in &names[1..] {
        len = first.bytes().zip(n.bytes()).take(len).take_while(|(a, b)| a == b).count();
    }
    while !first.is_char_boundary(len) {
        len -= 1;
    }
    let p = &first[..len];
    match p.rfind(['_', ' ', '-', '.']) {
        Some(i) if i > 0 => p[..=i].to_string(),
        _ => String::new(),
    }
}

/// Nur im Prüfmodus: `DM_UMBENENNEN="ersetzen|SUCHEN|DURCH"`, `"nummer|VORLAGE|START"`,
/// `"gross|klein|GROSS|wort"` oder `"datum|QUELLE|FORM|STELLE"` (je Auswahl ab 0) füllt den Dialog;
/// `DM_ANTWORT=rename` bestätigt (beim Datum, sobald die Aufnahmedaten gelesen sind).
fn test_fill(form: &Rc<Form>, go: &gtk::Button) {
    let fill = test_env("DM_UMBENENNEN");
    let answer = test_env("DM_ANTWORT");
    if fill.is_none() && answer.is_none() {
        return;
    }
    let (form, go) = (form.clone(), go.clone());
    glib::timeout_add_local_once(std::time::Duration::from_millis(400), move || {
        if let Some(fill) = fill {
            let parts: Vec<&str> = fill.split('|').collect();
            match parts.as_slice() {
                ["ersetzen", find, with] => {
                    form.stack.set_visible_child_name("replace");
                    form.find.set_text(find);
                    form.with.set_text(with);
                }
                ["nummer", template, start] => {
                    form.stack.set_visible_child_name("number");
                    form.template.set_text(template);
                    form.start.set_value(start.parse().unwrap_or(1.0));
                }
                ["gross", mode] => {
                    form.stack.set_visible_child_name("case");
                    let i = match *mode {
                        "klein" => 0,
                        "GROSS" => 1,
                        _ => 2,
                    };
                    form.case[i].set_active(true);
                }
                ["datum", source, f, place] => {
                    form.stack.set_visible_child_name("date");
                    form.date_source.set_selected(source.parse().unwrap_or(0));
                    form.date_form.set_selected(f.parse().unwrap_or(0));
                    form.date_place.set_selected(place.parse().unwrap_or(0));
                }
                _ => eprintln!("DM_UMBENENNEN nicht verstanden: {fill}"),
            }
        }
        if answer.as_deref() == Some("rename") {
            // Erst klicken, wenn der Knopf bereit ist (Aufnahmedaten gelesen)
            let tries = Rc::new(Cell::new(0));
            glib::timeout_add_local(std::time::Duration::from_millis(100), move || {
                tries.set(tries.get() + 1);
                if go.is_sensitive() || tries.get() > 50 {
                    go.emit_clicked();
                    return glib::ControlFlow::Break;
                }
                glib::ControlFlow::Continue
            });
        }
    });
}

#[cfg(test)]
mod tests {
    use super::common_prefix;

    #[test]
    fn gemeinsamer_anfang() {
        let v = |a: &[&str]| a.iter().map(|s| s.to_string()).collect::<Vec<_>>();
        assert_eq!(common_prefix(&v(&["IMG_4801.jpg", "IMG_4802.jpg"])), "IMG_");
        assert_eq!(common_prefix(&v(&["Scan 1.pdf", "Scan 2.pdf"])), "Scan ");
        assert_eq!(common_prefix(&v(&["abc", "abd"])), "");
        assert_eq!(common_prefix(&v(&["Bild.png", "Notiz.txt"])), "");
    }
}
