//! GObject-Hülle um einen [`dm_core::Entry`], damit er in GTK-Listenmodellen liegen kann.

use std::cell::Ref;

use gtk::glib;
use gtk::prelude::*;
use gtk::subclass::prelude::*;

mod imp {
    use std::cell::RefCell;

    use super::*;

    #[derive(Default)]
    pub struct Item {
        pub entry: RefCell<Option<dm_core::Entry>>,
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
}

/// Für Sortier- und Filter-Rückrufe, die nur `glib::Object` bekommen.
pub fn entry_of(obj: &glib::Object) -> Ref<'_, dm_core::Entry> {
    obj.downcast_ref::<Item>().expect("nur Item im Modell").entry()
}
