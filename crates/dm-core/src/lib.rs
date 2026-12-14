//! Kern von openfileman: was die Oberfläche über Dateien weiß und wie sie geladen und sortiert werden.
//! Kein GTK; GIO nur für MIME-Typen und Orte, die keine lokalen Pfade sind.

pub mod archive;
pub mod category;
pub mod choose;
pub mod compare;
pub mod content;
pub mod contents;
pub mod discover;
pub mod disks;
pub mod entry;
pub mod extract;
pub mod index;
pub mod label;
pub mod listing;
pub mod markdown;
pub mod net;
pub mod office;
pub mod ops;
pub mod pdf;
pub mod plain;
pub mod portals;
pub mod query;
pub mod region;
pub mod rename;
pub mod sandbox;
pub mod sort;
pub mod templates;
pub mod tempo;
pub mod thumbs;
pub mod transfer;
pub mod trash;
pub mod tree;
pub mod unpack;
pub mod usage;

pub use category::{Category, KindFilter};
pub use entry::{Entry, Kind};
pub use listing::{Cancel, Event, Source};
pub use sort::SortColumn;
pub use tree::DirNode;
