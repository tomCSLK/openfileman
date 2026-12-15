//! GObject-Hülle um einen [`dm_core::Entry`], damit er in GTK-Listenmodellen liegen kann.

use std::cell::Ref;
use std::rc::Rc;

use gtk::glib;
use gtk::prelude::*;
use gtk::subclass::prelude::*;

mod imp {
    use std::cell::RefCell;

    use super::*;

    #[derive(Default)]
    pub struct Item {
        pub entry: RefCell<Option<dm_core::Entry>>,
        /// Die Zelle, die den Eintrag gerade zeigt (für das Umbenennen-Feld an Ort und Stelle)
        pub widget: RefCell<Option<glib::WeakRef<gtk::Widget>>>,
        /// Zellen, die den Eintrag gerade zeigen, mit ihrer Füll-Funktion (11.1)
        pub watchers: RefCell<Vec<(glib::WeakRef<gtk::ListItem>, super::Fill)>>,
    }

    #[glib::object_subclass]
    impl ObjectSubclass for Item {
        const NAME: &'static str = "DmItem";
        type Type = super::Item;
    }

    impl ObjectImpl for Item {}
}

glib::wrapper! {
    pub struct Item(ObjectSubclass<imp::Item>);
}

/// Füllt eine Zelle aus ihrem Eintrag; dieselbe Funktion für `bind` und für [`Item::refresh`].
pub type Fill = Rc<dyn Fn(&gtk::ListItem)>;

impl Item {
    pub fn new(entry: dm_core::Entry) -> Self {
        let obj: Self = glib::Object::new();
        obj.imp().entry.replace(Some(entry));
        obj
    }

    pub fn entry(&self) -> Ref<'_, dm_core::Entry> {
        Ref::map(self.imp().entry.borrow(), |e| e.as_ref().expect("beim Anlegen gesetzt"))
    }

    /// Eintrag ersetzen (Live-Aktualisierung). Dasselbe Objekt bleibt im Modell, damit die Markierung
    /// erhalten bleibt; das Modell muss danach `items_changed` melden.
    pub fn set_entry(&self, entry: dm_core::Entry) {
        self.imp().entry.replace(Some(entry));
    }

    /// Zelle anmelden (in `bind`): sie wird bei [`Item::refresh`] neu gefüllt.
    pub fn watch(&self, li: &gtk::ListItem, fill: &Fill) {
        let mut watchers = self.imp().watchers.borrow_mut();
        watchers.retain(|(l, _)| l.upgrade().is_some_and(|l| &l != li));
        watchers.push((li.downgrade(), fill.clone()));
    }

    /// Zelle abmelden (in `unbind`).
    pub fn unwatch(&self, li: &gtk::ListItem) {
        self.imp().watchers.borrow_mut().retain(|(l, _)| l.upgrade().is_some_and(|l| &l != li));
    }

    /// Nach [`Item::set_entry`]: alle Zellen neu füllen, die den Eintrag zeigen. GTK ruft `bind` für dasselbe
    /// Objekt an derselben Stelle nicht noch einmal auf, auch nicht nach `items_changed`.
    pub fn refresh(&self) {
        let me = self.upcast_ref::<glib::Object>();
        let cells: Vec<(gtk::ListItem, Fill)> = self
            .imp()
            .watchers
            .borrow()
            .iter()
            .filter_map(|(l, f)| l.upgrade().filter(|l| l.item().as_ref() == Some(me)).map(|l| (l, f.clone())))
            .collect();
        for (li, fill) in cells {
            fill(&li);
        }
    }

    pub fn set_widget(&self, widget: &impl IsA<gtk::Widget>) {
        self.imp().widget.replace(Some(widget.upcast_ref::<gtk::Widget>().downgrade()));
    }

    /// Nur lösen, wenn die Zelle inzwischen nicht schon einen anderen Eintrag zeigt.
    pub fn clear_widget(&self, widget: &impl IsA<gtk::Widget>) {
        let mine = self.widget().is_some_and(|w| &w == widget.upcast_ref::<gtk::Widget>());
        if mine {
            self.imp().widget.replace(None);
        }
    }

    pub fn widget(&self) -> Option<gtk::Widget> {
        self.imp().widget.borrow().as_ref().and_then(|w| w.upgrade())
    }
}

/// Für Sortier- und Filter-Rückrufe, die nur `glib::Object` bekommen.
pub fn entry_of(obj: &glib::Object) -> Ref<'_, dm_core::Entry> {
    obj.downcast_ref::<Item>().expect("nur Item im Modell").entry()
}
