//! Inhalt eines Archivs in der Schnellansicht (Schritt 5.4): Ordnerbaum mit Datum und Größe, ohne zu entpacken.

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use adw::prelude::*;
use dm_core::Category;
use dm_core::contents::{Contents, Node, tree};
use dm_i18n::tr;
use gtk::{gdk, gio, glib};

use crate::{format, icons};

/// Bis zu dieser Zahl von Einträgen sind gleich alle Ordner aufgeklappt.
const EXPAND: usize = 200;

/// Knoten für die Liste; die Kinder werden beim Aufklappen gebraucht.
struct Row {
    name: String,
    size: Option<u64>,
    mtime: Option<i64>,
    category: Category,
    children: Vec<Rc<Row>>,
}

fn rows(nodes: Vec<Node>) -> Vec<Rc<Row>> {
    let row = |n: Node| {
        let category = if n.dir {
            Category::Folder
        } else {
            Category::from_mime(&gio::content_type_guess(Some(std::path::Path::new(&n.name)), None).0)
        };
        Rc::new(Row { name: n.name, size: n.size, mtime: n.mtime, category, children: rows(n.children) })
    };
    nodes.into_iter().map(row).collect()
}

fn store(rows: &[Rc<Row>]) -> gio::ListStore {
    let mut s = gio::ListStore::new::<glib::BoxedAnyObject>();
    s.extend(rows.iter().map(|r| glib::BoxedAnyObject::new(r.clone())));
    s
}

pub struct ArchivePage {
    pub root: gtk::Box,
    scroll: gtk::ScrolledWindow,
    list: gtk::ListView,
    note: gtk::Label,
    rows: RefCell<Vec<Rc<Row>>>,
    has_dirs: Cell<bool>,
}

/// Für die Zeile unter dem Namen
pub struct Summary {
    pub files: usize,
    pub dirs: usize,
    pub size: u64,
    pub cut: bool,
}

impl ArchivePage {
    pub fn new() -> Rc<Self> {
        let factory = gtk::SignalListItemFactory::new();
        factory.connect_setup(|_, item| {
            let Some(item) = item.downcast_ref::<gtk::ListItem>() else { return };
            let icon = gtk::Image::builder().pixel_size(18).build();
            let name = gtk::Label::builder().xalign(0.0).hexpand(true).ellipsize(gtk::pango::EllipsizeMode::Middle).build();
            let inner = gtk::Box::new(gtk::Orientation::Horizontal, 8);
            inner.append(&icon);
            inner.append(&name);
            let expander = gtk::TreeExpander::builder().child(&inner).hexpand(true).build();
            let row = gtk::Box::new(gtk::Orientation::Horizontal, 16);
            row.append(&expander);
            row.append(&column(crate::format::modified_width(), 0.0));
            row.append(&column(90, 1.0));
            item.set_child(Some(&row));
        });
        factory.connect_bind(|_, item| {
            let Some(item) = item.downcast_ref::<gtk::ListItem>() else { return };
            let (Some(tree), Some(line)) = (item.item().and_downcast::<gtk::TreeListRow>(), item.child().and_downcast::<gtk::Box>()) else { return };
            let Some(object) = tree.item().and_downcast::<glib::BoxedAnyObject>() else { return };
            let data = object.borrow::<Rc<Row>>().clone();
            let Some(expander) = line.first_child().and_downcast::<gtk::TreeExpander>() else { return };
            expander.set_list_row(Some(&tree));
            let Some(icon) = expander.child().and_then(|c| c.first_child()).and_downcast::<gtk::Image>() else { return };
            let dark = adw::StyleManager::default().is_dark();
            icon.set_paintable(icons::file_sized(data.category, dark, 36).as_ref());
            if let Some(name) = icon.next_sibling().and_downcast::<gtk::Label>() {
                name.set_text(&data.name);
            }
            let Some(date) = expander.next_sibling().and_downcast::<gtk::Label>() else { return };
            date.set_text(&data.mtime.map(format::modified).unwrap_or_default());
            if let Some(size) = date.next_sibling().and_downcast::<gtk::Label>() {
                size.set_text(&data.size.map(|s| glib::format_size(s).to_string()).unwrap_or_default());
            }
        });
        let list = gtk::ListView::builder().factory(&factory).single_click_activate(true).build();
        list.add_css_class("dm-archive-list");
        list.update_property(&[gtk::accessible::Property::Label(&tr!("quick-archive-name"))]);
        // Klick auf einen Ordner klappt ihn auf und zu
        list.connect_activate(|l, at| {
            if let Some(r) = l.model().and_then(|m| m.item(at)).and_downcast::<gtk::TreeListRow>()
                && r.is_expandable()
            {
                r.set_expanded(!r.is_expanded());
            }
        });
        let head = gtk::Box::new(gtk::Orientation::Horizontal, 16);
        head.add_css_class("dm-archive-head");
        let name = gtk::Label::builder().label(tr!("field-name")).xalign(0.0).hexpand(true).build();
        head.append(&name);
        for (text, width, align) in [(tr!("field-modified"), crate::format::modified_width(), 0.0), (tr!("field-size"), 90, 1.0)] {
            let l = column(width, align);
            l.set_text(&text);
            head.append(&l);
        }
        let scroll = gtk::ScrolledWindow::builder().child(&list).hexpand(true).vexpand(true).hscrollbar_policy(gtk::PolicyType::Never).build();
        let note = gtk::Label::builder().xalign(0.0).wrap(true).visible(false).build();
        note.add_css_class("dm-text-note");
        let root = gtk::Box::new(gtk::Orientation::Vertical, 0);
        root.add_css_class("dm-text-sheet");
        root.set_overflow(gtk::Overflow::Hidden);
        root.append(&head);
        root.append(&scroll);
        root.append(&note);
        Rc::new(Self { root, scroll, list, note, rows: RefCell::default(), has_dirs: Cell::new(false) })
    }

    pub fn show(&self, contents: Contents) -> Summary {
        let Contents { items, cut, locked } = contents;
        let tree = tree(items);
        let summary = Summary { files: tree.files, dirs: tree.dirs, size: tree.size, cut };
        self.has_dirs.set(tree.dirs > 0);
        self.rows.replace(rows(tree.roots));
        let mut notes = Vec::new();
        if cut {
            notes.push(tr!("quick-archive-cut"));
        }
        if locked {
            notes.push(tr!("quick-archive-locked"));
        }
        self.note.set_text(&notes.join(" "));
        self.note.set_visible(!notes.is_empty());
        self.expand(summary.files + summary.dirs <= EXPAND);
        summary
    }

    pub fn clear(&self) {
        self.list.set_model(None::<&gtk::NoSelection>);
        self.rows.take();
        self.has_dirs.set(false);
    }

    pub fn is_shown(&self) -> bool {
        self.list.model().is_some()
    }

    pub fn has_dirs(&self) -> bool {
        self.has_dirs.get()
    }

    /// Alle Ordner auf- oder zuklappen.
    pub fn expand(&self, all: bool) {
        let rows = self.rows.borrow();
        let model = gtk::TreeListModel::new(store(&rows), false, all, |o| {
            let o = o.downcast_ref::<glib::BoxedAnyObject>()?;
            let row = o.borrow::<Rc<Row>>();
            (!row.children.is_empty()).then(|| store(&row.children).upcast())
        });
        // Ein einziger Ordner ganz oben: gleich hineinsehen
        if !all
            && rows.len() == 1
            && let Some(r) = model.row(0)
        {
            r.set_expanded(true);
        }
        self.list.set_model(Some(&gtk::NoSelection::new(Some(model))));
        self.scroll.vadjustment().set_value(0.0);
    }

    /// Blättern per Taste; `false`: keine Taste dafür.
    pub fn scroll_key(&self, key: gdk::Key) -> bool {
        crate::textpage::scroll_key(&self.scroll.vadjustment(), key)
    }
}

fn column(width: i32, align: f32) -> gtk::Label {
    let l = gtk::Label::builder().xalign(align).width_request(width).build();
    l.add_css_class("dm-pv-dim");
    l.add_css_class("numeric");
    l
}
