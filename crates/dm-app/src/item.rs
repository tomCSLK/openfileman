//! GObject-Hülle um einen [`dm_core::Entry`], damit er in GTK-Listenmodellen liegen kann.

use gtk::glib;
use gtk::prelude::*;
use gtk::subclass::prelude::*;

mod imp {
    use std::cell::OnceCell;

    use super::*;

    #[derive(Default)]
    pub struct Item {
        pub entry: OnceCell<dm_core::Entry>,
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
        let _ = obj.imp().entry.set(entry);
        obj
    }

    pub fn entry(&self) -> &dm_core::Entry {
        self.imp().entry.get().expect("beim Anlegen gesetzt")
    }
}

/// Für Sortier- und Filter-Rückrufe, die nur `glib::Object` bekommen.
pub fn entry_of(obj: &glib::Object) -> &dm_core::Entry {
    obj.downcast_ref::<Item>().expect("nur Item im Modell").entry()
}
