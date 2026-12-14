//! Dateiarten für Symbole und den Filter „Dateiart“ (aus dem MIME-Typ, ohne die Datei zu lesen).

use crate::Entry;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Category {
    Folder,
    Image,
    Audio,
    Video,
    Pdf,
    Document,
    Spreadsheet,
    Presentation,
    Markdown,
    Text,
    Archive,
    Other,
}

impl Category {
    pub fn of(entry: &Entry) -> Self {
        if entry.is_dir() {
            return Self::Folder;
        }
        Self::from_mime(&entry.content_type)
    }

    pub fn from_mime(mime: &str) -> Self {
        let m = mime.to_ascii_lowercase();
        let has = |s: &str| m.contains(s);
        if m == "inode/directory" {
            Self::Folder
        } else if m.starts_with("image/") {
            Self::Image
        } else if m.starts_with("audio/") {
            Self::Audio
        } else if m.starts_with("video/") {
            Self::Video
        } else if m == "application/pdf" {
            Self::Pdf
        } else if has("spreadsheet") || has("ms-excel") || m == "text/csv" {
            Self::Spreadsheet
        } else if has("presentation") || has("ms-powerpoint") {
            Self::Presentation
        } else if m == "text/markdown" || m == "text/x-markdown" {
            Self::Markdown
        } else if has("wordprocessing") || has("msword") || has("opendocument.text") || m == "application/rtf" {
            Self::Document
        } else if ["zip", "tar", "compressed", "rar", "7z", "bzip", "xz", "zstd", "lzma", "debian", "rpm"]
            .iter()
            .any(|s| has(s))
        {
            Self::Archive
        } else if m.starts_with("text/")
            || ["json", "xml", "javascript", "shellscript", "x-python", "toml", "yaml", "x-rust"].iter().any(|s| has(s))
        {
            Self::Text
        } else {
            Self::Other
        }
    }
}

/// Filter „Dateiart“ in der Befehlsleiste.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum KindFilter {
    #[default]
    All,
    Folders,
    Images,
    Documents,
    Audio,
    Video,
    Archives,
}

impl KindFilter {
    pub const ALL: [Self; 7] =
        [Self::All, Self::Folders, Self::Images, Self::Documents, Self::Audio, Self::Video, Self::Archives];

    pub fn id(self) -> &'static str {
        match self {
            Self::All => "alle",
            Self::Folders => "ordner",
            Self::Images => "bilder",
            Self::Documents => "dokumente",
            Self::Audio => "audio",
            Self::Video => "video",
            Self::Archives => "archive",
        }
    }

    pub fn label(self) -> String {
        match self {
            Self::All => dm_i18n::tr!("kind-all"),
            Self::Folders => dm_i18n::tr!("kind-folders"),
            Self::Images => dm_i18n::tr!("kind-images"),
            Self::Documents => dm_i18n::tr!("kind-documents"),
            Self::Audio => dm_i18n::tr!("kind-audio"),
            Self::Video => dm_i18n::tr!("kind-video"),
            Self::Archives => dm_i18n::tr!("kind-archives"),
        }
    }

    pub fn from_id(id: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|k| k.id() == id)
    }

    pub fn matches(self, entry: &Entry) -> bool {
        use Category as C;
        let c = Category::of(entry);
        match self {
            Self::All => true,
            Self::Folders => c == C::Folder,
            Self::Images => c == C::Image,
            Self::Documents => {
                matches!(c, C::Pdf | C::Document | C::Spreadsheet | C::Presentation | C::Markdown | C::Text)
            }
            Self::Audio => c == C::Audio,
            Self::Video => c == C::Video,
            Self::Archives => c == C::Archive,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Kind;

    #[test]
    fn arten_aus_mime() {
        use Category as C;
        let cases = [
            ("image/png", C::Image),
            ("audio/mpeg", C::Audio),
            ("video/mp4", C::Video),
            ("application/pdf", C::Pdf),
            ("application/vnd.oasis.opendocument.spreadsheet", C::Spreadsheet),
            ("application/vnd.openxmlformats-officedocument.spreadsheetml.sheet", C::Spreadsheet),
            ("application/vnd.openxmlformats-officedocument.wordprocessingml.document", C::Document),
            ("application/vnd.oasis.opendocument.text", C::Document),
            ("application/vnd.ms-powerpoint", C::Presentation),
            ("text/markdown", C::Markdown),
            ("text/plain", C::Text),
            ("application/json", C::Text),
            ("application/x-compressed-tar", C::Archive),
            ("application/zip", C::Archive),
            ("application/vnd.debian.binary-package", C::Archive),
            ("application/x-executable", C::Other),
        ];
        for (mime, want) in cases {
            assert_eq!(Category::from_mime(mime), want, "{mime}");
        }
    }

    #[test]
    fn filter_dateiart() {
        let f = |n: &str| Entry::new(n.into(), Kind::File, false, 1, 0, false, None);
        let d = Entry::new("Ordner".into(), Kind::Dir, false, 0, 0, false, None);
        assert!(KindFilter::Folders.matches(&d));
        assert!(!KindFilter::Folders.matches(&f("a.png")));
        assert!(KindFilter::Images.matches(&f("a.png")));
        assert!(KindFilter::Documents.matches(&f("brief.pdf")));
        assert!(KindFilter::Documents.matches(&f("notizen.txt")));
        assert!(KindFilter::All.matches(&d));
        assert_eq!(KindFilter::from_id("bilder"), Some(KindFilter::Images));
    }
}
