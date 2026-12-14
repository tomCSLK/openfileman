//! Übersicht der Tastenkürzel (Strg+?, Hauptmenü „Tastenkürzel“), Schritt 1.10. Eigener Dialog statt
//! `GtkShortcutsWindow`: dieses ist ab GTK 4.18 veraltet, und unter Zorin fehlen ihm die deutschen Tastennamen
//! (es zeigt „Ctrl“, „Page_Down“). Tasten als Kappen wie die Hinweise in der Statuszeile (`.dm-kbd`).
//! Nur, was es schon gibt; mit jedem Schritt von Phase 2 kommt hier etwas dazu. Die Belegung selbst steht in `main.rs`.

use adw::prelude::*;
use dm_i18n::tr;

/// (Gruppe, [(Tasten, Alternativen durch „ / “, Tasten einer Kombination durch „+“, siehe [`spell`]; Beschreibung)])
type Group = (String, Vec<(&'static str, String)>);

fn left() -> Vec<Group> {
    vec![
        (
            tr!("keys-navigation"),
            vec![
                ("Enter", tr!("action-open")),
                ("Space", tr!("keys-quick-look")),
                ("Alt+← / Alt+→", tr!("keys-back-forward")),
                ("Alt+↑ / Backspace", tr!("keys-up")),
                ("Alt+Home", tr!("place-home")),
                ("Ctrl+L / Alt+D / F6", tr!("keys-path")),
                ("F5 / Ctrl+R", tr!("keys-reload")),
            ],
        ),
        (
            tr!("keys-view"),
            vec![
                ("Ctrl+1", tr!("keys-details")),
                ("Ctrl+2", tr!("keys-list")),
                ("Ctrl+3", tr!("keys-icons")),
                ("Ctrl+H", tr!("keys-hidden")),
                ("Ctrl+F", tr!("keys-filter")),
                ("Ctrl+Shift+F", tr!("keys-search")),
                ("Ctrl+I", tr!("keys-search-mode")),
                ("↓ / Space", tr!("keys-search-results")),
                ("F9", tr!("keys-sidebar")),
                ("Alt+P", tr!("keys-preview")),
                ("Ctrl+Comma", tr!("settings-title")),
            ],
        ),
        (
            tr!("keys-files"),
            vec![
                ("Ctrl+Shift+N", tr!("keys-new-folder")),
                ("F2", tr!("keys-rename")),
                ("Alt+Enter", tr!("action-properties")),
                ("Ctrl+C / Ctrl+X", tr!("keys-copy-cut")),
                ("Ctrl+V", tr!("action-paste")),
                ("Ctrl+D", tr!("action-duplicate")),
                ("Ctrl+M", tr!("action-link")),
                ("AltDrop", tr!("keys-alt-drop")),
                ("Ctrl+Shift+C", tr!("action-copy-path")),
                ("Menu / Shift+F10", tr!("keys-context")),
                ("Del", tr!("keys-trash")),
                ("Shift+Del", tr!("keys-delete")),
                ("Ctrl+Z / Ctrl+Shift+Z", tr!("keys-undo")),
            ],
        ),
    ]
}

fn right() -> Vec<Group> {
    vec![
        (
            tr!("keys-tabs"),
            vec![
                ("Ctrl+T", tr!("action-new-tab")),
                ("Ctrl+W", tr!("keys-close-tab")),
                ("Ctrl+Tab / Ctrl+PgDn", tr!("keys-next-tab")),
                ("Ctrl+Shift+Tab / Ctrl+PgUp", tr!("keys-previous-tab")),
                ("Alt+1 … Alt+9", tr!("keys-tab-number")),
                ("Ctrl+Shift+T", tr!("action-restore-tab")),
                ("Ctrl+Shift+PgUp / PgDn", tr!("keys-move-tab")),
                ("MiddleClick", tr!("keys-folder-tab")),
            ],
        ),
        (
            tr!("keys-split"),
            vec![
                ("F3", tr!("keys-split-toggle")),
                ("Ctrl+F3", tr!("action-compare")),
                ("Tab", tr!("keys-other-pane")),
                ("Shift+F5", tr!("keys-copy-over")),
                ("Shift+F6", tr!("keys-move-over")),
            ],
        ),
        (tr!("keys-selection"), vec![("Ctrl+A", tr!("keys-select-all")), ("Shift+↑ / Shift+↓", tr!("keys-extend"))]),
        (
            tr!("keys-window"),
            vec![
                ("Ctrl+N", tr!("action-new-window")),
                ("Ctrl+Shift+W", tr!("keys-close-window")),
                ("Ctrl+Q", tr!("keys-quit")),
                ("F10", tr!("head-menu")),
                ("Ctrl+?", tr!("keys-overview")),
            ],
        ),
    ]
}

/// Tasten in der Sprache der Oberfläche: „Ctrl+Shift+C“ → „Strg+Umschalt+C“. Unbekanntes bleibt stehen (F5, Tab, ↑).
pub(crate) fn spell(spec: &str) -> String {
    spec.split_inclusive(['+', ' '])
        .map(|part| {
            let key = part.trim_end_matches(['+', ' ']);
            let name = match key {
                "Ctrl" => tr!("key-ctrl"),
                "Shift" => tr!("key-shift"),
                "Space" => tr!("key-space"),
                "Backspace" => tr!("key-backspace"),
                "Home" => tr!("key-home"),
                "PgUp" => tr!("key-page-up"),
                "PgDn" => tr!("key-page-down"),
                "Del" => tr!("key-delete"),
                "Menu" => tr!("key-menu"),
                "Comma" => tr!("key-comma"),
                "MiddleClick" => tr!("key-middle-click"),
                "AltDrop" => tr!("key-alt-drop"),
                other => other.to_string(),
            };
            name + &part[key.len()..]
        })
        .collect()
}

/// Tasten als Kappen: „Strg+Tab / Strg+Bild↓“ → [Strg]+[Tab] / [Strg]+[Bild↓]
fn keys(spec: &str) -> gtk::Box {
    let row = gtk::Box::new(gtk::Orientation::Horizontal, 3);
    row.set_valign(gtk::Align::Center);
    let sep = |text: &str| {
        let l = gtk::Label::new(Some(text));
        l.add_css_class("dim-label");
        l
    };
    for (i, alt) in spell(spec).split(" / ").enumerate() {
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

fn column(groups: Vec<Group>) -> gtk::Box {
    let col = gtk::Box::new(gtk::Orientation::Vertical, 18);
    col.set_hexpand(true);
    for (title, items) in groups {
        let head = gtk::Label::builder().label(title).xalign(0.0).build();
        head.add_css_class("heading");
        let list = gtk::ListBox::builder().selection_mode(gtk::SelectionMode::None).build();
        list.add_css_class("boxed-list");
        for (spec, text) in items {
            let row = adw::ActionRow::builder().title(text).activatable(false).build();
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
    cols.append(&column(left()));
    cols.append(&column(right()));
    let scroller = gtk::ScrolledWindow::builder()
        .hscrollbar_policy(gtk::PolicyType::Never)
        .propagate_natural_height(true)
        .child(&cols)
        .build();
    let view = adw::ToolbarView::new();
    view.add_top_bar(&adw::HeaderBar::new());
    view.set_content(Some(&scroller));
    let dialog = adw::Dialog::builder().title(tr!("action-shortcuts")).content_width(920).child(&view).build();
    dialog.add_css_class("dm-shortcuts");
    // Schmal: alles untereinander, sonst bleibt neben langen Kürzeln kein Platz für die Beschreibung
    dialog.set_size_request(360, 200);
    let narrow = adw::Breakpoint::new(adw::BreakpointCondition::new_length(
        adw::BreakpointConditionLengthType::MaxWidth,
        800.0,
        adw::LengthUnit::Sp,
    ));
    narrow.add_setter(&cols, "orientation", Some(&gtk::Orientation::Vertical.to_value()));
    narrow.add_setter(&cols, "homogeneous", Some(&false.to_value()));
    dialog.add_breakpoint(narrow);
    dialog.present(Some(parent));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tasten_benennen() {
        assert_eq!(spell("Ctrl+Shift+C"), "Strg+Umschalt+C");
        assert_eq!(spell("Ctrl+Shift+PgUp / PgDn"), "Strg+Umschalt+Bild↑ / Bild↓");
        assert_eq!(spell("Alt+1 … Alt+9"), "Alt+1 … Alt+9");
        assert_eq!((spell(""), spell("›"), spell("AltDrop")), (String::new(), "›".into(), "Alt beim Ablegen".into()));
    }
}
