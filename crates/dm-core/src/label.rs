//! Regeln für Laufwerksbezeichnungen je Dateisystem (7.7). Die Werkzeuge dahinter kürzen oder scheitern sonst mit
//! englischen Meldungen; hier steht vorher, was geht.

/// In FAT-Bezeichnungen verboten (wie `fatlabel`).
const FAT_FORBIDDEN: &str = "*?.,;:/\\|+=<>[]\"";
/// Unter Windows in Bezeichnungen für exFAT und NTFS verboten.
const WINDOWS_FORBIDDEN: &str = "*?/\\|<>:\"";

/// Anzeigename eines Dateisystems (Typ wie bei UDisks und blkid).
pub fn fs_name(fs: &str) -> &str {
    match fs {
        "vfat" => "FAT",
        "exfat" => "exFAT",
        "ntfs" => "NTFS",
        "" => "unbekannt",
        other => other,
    }
}

/// Hinweis unter dem Eingabefeld.
pub fn hint(fs: &str) -> String {
    match fs {
        "vfat" => "FAT: höchstens 11 Zeichen, ohne Umlaute, immer in Großbuchstaben".into(),
        "exfat" => "exFAT: höchstens 11 Zeichen".into(),
        "ntfs" => "NTFS: höchstens 32 Zeichen".into(),
        _ => format!("{}: höchstens {} Zeichen, Umlaute zählen doppelt", fs_name(fs), max_bytes(fs)),
    }
}

/// Grenze in Bytes für Dateisysteme, die in Bytes zählen.
fn max_bytes(fs: &str) -> usize {
    match fs {
        "ext2" | "ext3" | "ext4" => 16,
        "xfs" => 12,
        "btrfs" => 255,
        _ => 126,
    }
}

/// Eingabe prüfen; liefert die Bezeichnung, wie sie gespeichert wird. Leer entfernt die Bezeichnung.
pub fn check(fs: &str, text: &str) -> Result<String, String> {
    let text = text.trim();
    if text.chars().any(char::is_control) {
        return Err("Steuerzeichen sind nicht erlaubt.".into());
    }
    let forbidden = match fs {
        "vfat" => FAT_FORBIDDEN,
        "exfat" | "ntfs" => WINDOWS_FORBIDDEN,
        _ => "/",
    };
    if let Some(c) = text.chars().find(|c| forbidden.contains(*c)) {
        return Err(format!("Das Zeichen „{c}“ ist nicht erlaubt."));
    }
    let too_long = |n: usize| Err(format!("Höchstens {n} Zeichen."));
    match fs {
        "vfat" => {
            if let Some(c) = text.chars().find(|c| !c.is_ascii()) {
                return Err(format!("Das Zeichen „{c}“ geht bei FAT nicht."));
            }
            if text.len() > 11 { too_long(11) } else { Ok(text.to_ascii_uppercase()) }
        }
        // Beide speichern UTF-16 und zählen auch so
        "exfat" if text.encode_utf16().count() > 11 => too_long(11),
        "ntfs" if text.encode_utf16().count() > 32 => too_long(32),
        "exfat" | "ntfs" => Ok(text.to_string()),
        _ if text.len() > max_bytes(fs) => {
            Err(format!("Höchstens {} Zeichen, Umlaute zählen doppelt.", max_bytes(fs)))
        }
        _ => Ok(text.to_string()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fat() {
        assert_eq!(check("vfat", " Mein Stick ").unwrap(), "MEIN STICK");
        assert_eq!(check("vfat", "").unwrap(), "");
        assert!(check("vfat", "ABCDEFGHIJK").is_ok());
        assert!(check("vfat", "ABCDEFGHIJKL").is_err());
        assert!(check("vfat", "Grün").is_err());
        assert!(check("vfat", "a.b").is_err());
        assert!(check("vfat", "a\tb").is_err());
    }

    #[test]
    fn andere() {
        assert_eq!(check("exfat", "Grün 2026").unwrap(), "Grün 2026");
        assert!(check("exfat", "zwölf Zeiche").is_err());
        assert!(check("ntfs", &"ä".repeat(32)).is_ok());
        assert!(check("ntfs", &"ä".repeat(33)).is_err());
        assert!(check("ntfs", "a:b").is_err());
        assert!(check("ext4", &"a".repeat(16)).is_ok());
        assert!(check("ext4", &"ä".repeat(9)).is_err());
    }
}
