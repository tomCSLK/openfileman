//! Übersicht der Tastenkürzel (Strg+?, Hauptmenü „Tastenkürzel“), Schritt 1.10. Eigener Dialog statt
//! `GtkShortcutsWindow`: dieses ist ab GTK 4.18 veraltet, und unter Zorin fehlen ihm die deutschen Tastennamen
//! (es zeigt „Ctrl“, „Page_Down“). Tasten als Kappen wie die Hinweise in der Statuszeile (`.dm-kbd`).
//! Nur, was es schon gibt; mit jedem Schritt von Phase 2 kommt hier etwas dazu. Die Belegung selbst steht in `main.rs`.

use adw::prelude::*;

/// (Gruppe, [(Tasten, Alternativen durch „ / “, Tasten einer Kombination durch „+“; Beschreibung)])
type Group = (&'static str, &'static [(&'static str, &'static str)]);

const LEFT: &[Group] = &[
    (
        "Navigation",
        &[
            ("Enter", "Öffnen"),
            ("Leertaste", "Schnellansicht ein/aus"),
            ("Alt+← / Alt+→", "Zurück / Vor"),
            ("Alt+↑ / Rücktaste", "Übergeordneter Ordner"),
            ("Alt+Pos1", "Persönlicher Ordner"),
            ("Strg+L / Alt+D / F6", "Pfad eingeben"),
            ("F5 / Strg+R", "Neu laden"),
        ],
    ),
    (
        "Ansicht",
        &[
            ("Strg+1", "Details"),
            ("Strg+2", "Liste"),
            ("Strg+3", "Symbole"),
            ("Strg+H", "Versteckte Dateien ein/aus"),
            ("Strg+F", "Im Ordner suchen (filtern)"),
            ("Strg+Umschalt+F", "Überall suchen (Sofortsuche)"),
            ("Strg+I", "In der Sofortsuche: Name / Inhalt"),
            ("↓ / Leertaste", "In der Sofortsuche: Treffer / Schnellansicht"),
            ("F9", "Seitenleiste ein/aus"),
            ("Alt+P", "Vorschau ein/aus"),
            ("Strg+Komma", "Einstellungen"),
        ],
    ),
    (
        "Dateien",
        &[
            ("Strg+Umschalt+N", "Neuer Ordner"),
            ("F2", "Umbenennen (mehrere: alle auf einmal)"),
            ("Alt+Enter", "Eigenschaften"),
            ("Strg+C / Strg+X", "Kopieren / Ausschneiden"),
            ("Strg+V", "Einfügen"),
            ("Strg+D", "Duplizieren"),
            ("Strg+M", "Verknüpfung erstellen"),
            ("Alt beim Ablegen", "Kopieren, verschieben oder verknüpfen"),
            ("Strg+Umschalt+C", "Pfad kopieren"),
            ("Menü / Umschalt+F10", "Kontextmenü"),
            ("Entf", "In den Papierkorb"),
            ("Umschalt+Entf", "Endgültig löschen (im Papierkorb: Entf)"),
            ("Strg+Z / Strg+Umschalt+Z", "Rückgängig / Wiederholen"),
        ],
    ),
];

const RIGHT: &[Group] = &[
    (
        "Tabs",
        &[
            ("Strg+T", "Neuer Tab"),
            ("Strg+W", "Tab schließen"),
            ("Strg+Tab / Strg+Bild↓", "Nächster Tab"),
            ("Strg+Umschalt+Tab / Strg+Bild↑", "Vorheriger Tab"),
            ("Alt+1 … Alt+9", "Tab 1 bis 9"),
            ("Strg+Umschalt+T", "Geschlossenen Tab wiederherstellen"),
            ("Strg+Umschalt+Bild↑ / Bild↓", "Tab nach links / rechts"),
            ("Mittelklick", "Ordner in neuem Tab"),
        ],
    ),
    (
        "Geteilte Ansicht",
        &[
            ("F3", "Geteilt an/aus"),
            ("Strg+F3", "Ordner vergleichen"),
            ("Tab", "Anderer Bereich"),
            ("Umschalt+F5", "Nach drüben kopieren"),
            ("Umschalt+F6", "Nach drüben verschieben"),
        ],
    ),
    ("Auswahl", &[("Strg+A", "Alles auswählen"), ("Umschalt+↑ / Umschalt+↓", "Auswahl erweitern")]),
    (
        "Fenster",
        &[
            ("Strg+N", "Neues Fenster"),
            ("Strg+Umschalt+W", "Fenster schließen"),
            ("Strg+Q", "Beenden"),
            ("F10", "Hauptmenü"),
            ("Strg+?", "Diese Übersicht"),
        ],
    ),
];

/// Tasten als Kappen: „Strg+Tab / Strg+Bild↓“ → [Strg]+[Tab] / [Strg]+[Bild↓]
fn keys(spec: &str) -> gtk::Box {
    let row = gtk::Box::new(gtk::Orientation::Horizontal, 3);
    row.set_valign(gtk::Align::Center);
    let sep = |text: &str| {
        let l = gtk::Label::new(Some(text));
        l.add_css_class("dim-label");
        l
    };
    for (i, alt) in spec.split(" / ").enumerate() {
        if i > 0 {
            row.append(&sep("/"));
        }
        for part in alt.split(' ') {
            if part == "…" {
                row.append(&sep("…"));
                continue;
            }
            for (k, key) in part.split('+').enumerate() {
                if k > 0 {
                    row.append(&sep("+"));
                }
                let cap = gtk::Label::new(Some(key));
                cap.add_css_class("dm-kbd");
                row.append(&cap);
            }
        }
    }
    row
}

fn column(groups: &[Group]) -> gtk::Box {
    let col = gtk::Box::new(gtk::Orientation::Vertical, 18);
    col.set_hexpand(true);
    for (title, items) in groups {
        let head = gtk::Label::builder().label(*title).xalign(0.0).build();
        head.add_css_class("heading");
        let list = gtk::ListBox::builder().selection_mode(gtk::SelectionMode::None).build();
        list.add_css_class("boxed-list");
        for (spec, text) in *items {
            let row = adw::ActionRow::builder().title(*text).activatable(false).build();
            row.add_suffix(&keys(spec));
            list.append(&row);
        }
        let group = gtk::Box::new(gtk::Orientation::Vertical, 8);
        group.append(&head);
        group.append(&list);
        col.append(&group);
    }
    col
}

pub fn show(parent: &impl IsA<gtk::Widget>) {
    let cols = gtk::Box::new(gtk::Orientation::Horizontal, 24);
    cols.set_homogeneous(true);
    cols.set_margin_top(6);
    cols.set_margin_bottom(24);
    cols.set_margin_start(24);
    cols.set_margin_end(24);
    cols.append(&column(LEFT));
    cols.append(&column(RIGHT));
    let scroller = gtk::ScrolledWindow::builder()
        .hscrollbar_policy(gtk::PolicyType::Never)
        .propagate_natural_height(true)
        .child(&cols)
        .build();
    let view = adw::ToolbarView::new();
    view.add_top_bar(&adw::HeaderBar::new());
    view.set_content(Some(&scroller));
    let dialog = adw::Dialog::builder().title("Tastenkürzel").content_width(920).child(&view).build();
    dialog.add_css_class("dm-shortcuts");
    dialog.present(Some(parent));
}
