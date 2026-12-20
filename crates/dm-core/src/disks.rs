//! Formatieren (7.7c): was sich formatieren lässt und was dabei verloren geht. Nur die Entscheidungen, aus einer
//! Momentaufnahme der Geräte; gelesen und geschrieben wird über UDisks2 in der Oberfläche (`drives.rs`).

use std::path::{Path, PathBuf};

const MIB: u64 = 1 << 20;
const TIB: u64 = 1 << 40;

/// Dateisysteme zur Auswahl (Typ wie bei UDisks und blkid).
const SYSTEMS: [&str; 4] = ["vfat", "exfat", "ntfs", "ext4"];

/// Ein Blockgerät: ganzer Datenträger, Partition oder entsperrter Inhalt eines verschlüsselten.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Block {
    /// Objekt bei UDisks2
    pub path: String,
    /// `/dev/sdb1`
    pub device: String,
    /// Objekt des Laufwerks, leer: keines (Abbild einer Datei)
    pub drive: String,
    pub number: u64,
    pub size: u64,
    pub fs: String,
    pub label: String,
    pub uuid: String,
    pub read_only: bool,
    /// Gehört zum Rechner (feste Platte)
    pub system: bool,
    /// Steht in `/etc/fstab`
    pub fstab: bool,
    pub partitionable: bool,
    /// Datenträger, auf dem diese Partition liegt
    pub table: Option<String>,
    /// Erweiterte Partition: enthält nur andere
    pub container: bool,
    /// Verschlüsseltes Gerät, dessen Inhalt das hier ist
    pub backing: Option<String>,
    pub mounts: Vec<PathBuf>,
}

/// Wo fest eingebaute Laufwerke aus `/etc/fstab` eingehängt sind. Sie gehören zum System wie dessen Platte und werden
/// nicht ausgehängt; ein von Hand eingehängtes internes Laufwerk schon.
pub fn permanent_mounts(blocks: &[Block]) -> Vec<PathBuf> {
    blocks.iter().filter(|b| b.system && b.fstab).flat_map(|b| b.mounts.iter().cloned()).collect()
}

/// Das Laufwerk, in dem ein Datenträger steckt.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Drive {
    pub path: String,
    /// „SanDisk Ultra“
    pub name: String,
    pub removable: bool,
    pub optical: bool,
    /// Wann Laufwerk und Datenträger erkannt wurden: bei jedem Einstecken anders
    pub detected: (u64, u64),
}

/// Warum sich etwas nicht formatieren lässt.
#[derive(Debug, PartialEq)]
pub enum Refusal {
    NotFound,
    NotRemovable,
    ReadOnly,
    /// Das laufende System liegt darauf
    InUse,
}

/// Was sich formatieren lässt: eine Partition, der ganze Datenträger oder wahlweise beides.
#[derive(Clone, Debug)]
pub struct Plan {
    /// Gewählte Partition; `None`: es geht nur der ganze Datenträger
    pub part: Option<Block>,
    pub disk: Block,
    /// Alle Partitionen des Datenträgers
    pub parts: Vec<Block>,
    /// Entsperrte Inhalte verschlüsselter Partitionen
    pub inner: Vec<Block>,
    pub drive: Option<Drive>,
    /// Auch der ganze Datenträger steht zur Wahl
    pub whole: bool,
}

/// Orte, an denen Wechseldatenträger eingehängt werden. Alles andere gehört zum laufenden System.
fn ordinary(mount: &Path) -> bool {
    ["/media", "/run/media", "/mnt"].iter().any(|p| mount.starts_with(p))
}

/// `images`: auch Abbilder ohne Laufwerk zulassen (nur zum Prüfen).
pub fn plan(blocks: &[Block], drives: &[Drive], device: &str, images: bool) -> Result<Plan, Refusal> {
    let by_path = |p: &str| blocks.iter().find(|b| b.path == p);
    let mut chosen = blocks.iter().find(|b| b.device == device).ok_or(Refusal::NotFound)?;
    if let Some(b) = chosen.backing.as_deref() {
        chosen = by_path(b).ok_or(Refusal::NotFound)?;
    }
    let disk = match chosen.table.as_deref() {
        Some(t) => by_path(t).ok_or(Refusal::NotFound)?,
        None => chosen,
    };
    let drive = drives.iter().find(|d| d.path == disk.drive).cloned();
    let allowed = match &drive {
        Some(d) => d.removable && !d.optical && !disk.system && !chosen.system,
        None => images && disk.drive.is_empty(),
    };
    if !allowed {
        return Err(Refusal::NotRemovable);
    }
    if disk.read_only || chosen.read_only {
        return Err(Refusal::ReadOnly);
    }
    let parts: Vec<Block> = blocks.iter().filter(|b| b.table.as_deref() == Some(&disk.path)).cloned().collect();
    let inner: Vec<Block> = blocks
        .iter()
        .filter(|b| b.backing.as_deref().is_some_and(|p| p == disk.path || parts.iter().any(|x| x.path == p)))
        .cloned()
        .collect();
    // Bei einem aufgespielten Abbild („ISO auf Stick“) überlagern sich die Partitionen: nur alles oder nichts
    let part = (chosen.path != disk.path && disk.fs != "iso9660").then(|| chosen.clone());
    let used: u64 = parts.iter().filter(|p| !p.container).map(|p| p.size).sum();
    let gap = disk.size.saturating_sub(used) > (disk.size / 50).max(64 * MIB);
    let mut p = Plan { whole: true, part, disk: disk.clone(), parts, inner, drive };
    let busy = |p: &Plan, whole| p.touched(whole).iter().any(|b| b.mounts.iter().any(|m| !ordinary(m)));
    if p.part.is_some() {
        if busy(&p, false) {
            return Err(Refusal::InUse);
        }
        p.whole = (p.lost_parts().len() > 1 || gap) && !busy(&p, true);
    } else if busy(&p, true) {
        return Err(Refusal::InUse);
    }
    Ok(p)
}

impl Plan {
    /// Was formatiert wird.
    pub fn target(&self, whole: bool) -> &Block {
        match &self.part {
            Some(p) if !whole => p,
            _ => &self.disk,
        }
    }

    /// Alle Geräte, die dafür ausgehängt sein müssen; entsperrte Inhalte zuerst.
    pub fn touched(&self, whole: bool) -> Vec<&Block> {
        let outer: Vec<&Block> = match &self.part {
            Some(p) if !whole => vec![p],
            _ => self.parts.iter().chain([&self.disk]).collect(),
        };
        let inner = self.inner.iter().filter(|i| outer.iter().any(|o| i.backing.as_deref() == Some(&o.path)));
        inner.chain(outer.iter().copied()).collect()
    }

    /// Partitionen, die beim Neueinrichten des ganzen Datenträgers verloren gehen.
    pub fn lost_parts(&self) -> Vec<&Block> {
        self.parts.iter().filter(|p| !p.container).collect()
    }

    /// Partitionstabelle für den ganzen Datenträger; `None`: kennt keine (Diskette), Dateisystem direkt anlegen.
    pub fn new_table(&self) -> Option<&'static str> {
        // MBR versteht fast jedes Gerät, reicht aber nur bis 2 TiB
        self.disk.partitionable.then_some(if self.disk.size < 2 * TIB { "dos" } else { "gpt" })
    }

    /// Steckt noch derselbe, unveränderte Datenträger wie bei `other`? UDisks2 vergibt die Namen neu, sobald ein
    /// anderer in derselben Buchse steckt.
    pub fn same(&self, other: &Plan) -> bool {
        let id = |b: &Block| (b.path.clone(), b.number, b.size, b.fs.clone(), b.uuid.clone(), b.label.clone());
        let all = |p: &Plan| {
            let mut v: Vec<_> = p.parts.iter().map(id).collect();
            v.sort();
            (id(&p.disk), p.part.as_ref().map(id), v)
        };
        self.drive == other.drive && all(self) == all(other)
    }
}

/// Anfang und Größe der einen Partition auf einem neu eingerichteten Datenträger. Am Ende bleibt Platz für die
/// zweite Tabelle von GPT.
pub fn extent(size: u64) -> (u64, u64) {
    (MIB, size.saturating_sub(2 * MIB) / MIB * MIB)
}

/// Dateisysteme, die bei dieser Größe in Frage kommen.
pub fn systems(size: u64) -> Vec<&'static str> {
    SYSTEMS.into_iter().filter(|s| *s != "vfat" || size < 2 * TIB).collect()
}

/// Vorschlag: das bisherige, sonst FAT bis 32 GB (wie Windows), darüber exFAT.
pub fn preselect(current: &str, size: u64) -> &'static str {
    match systems(size).into_iter().find(|s| *s == current) {
        Some(s) => s,
        None if size <= 32 << 30 => "vfat",
        None => "exfat",
    }
}

/// Paket, in dem das Werkzeug für ein Dateisystem steckt.
pub fn package(fs: &str) -> &'static str {
    match fs {
        "vfat" => "dosfstools",
        "exfat" => "exfatprogs",
        "ntfs" => "ntfs-3g",
        "btrfs" => "btrfs-progs",
        "xfs" => "xfsprogs",
        "f2fs" => "f2fs-tools",
        "udf" => "udftools",
        _ => "e2fsprogs",
    }
}

/// „SanDisk Ultra“ aus Hersteller und Modell; manche nennen den Hersteller in beiden Feldern.
pub fn drive_name(vendor: &str, model: &str) -> String {
    let (vendor, model) = (vendor.trim(), model.trim());
    if vendor.is_empty() || model.to_lowercase().starts_with(&vendor.to_lowercase()) {
        model.to_string()
    } else {
        format!("{vendor} {model}").trim().to_string()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const GB: u64 = 1_000_000_000;

    fn disk(name: &str, size: u64) -> Block {
        Block { path: name.into(), device: format!("/dev/{name}"), drive: "stick".into(), size, partitionable: true, ..Default::default() }
    }

    fn part(table: &str, n: u64, size: u64, label: &str) -> Block {
        let name = format!("{table}{n}");
        Block { number: n, fs: "vfat".into(), label: label.into(), table: Some(table.into()), ..disk(&name, size) }
    }

    fn stick() -> Vec<Drive> {
        vec![Drive { path: "stick".into(), name: "Stick".into(), removable: true, detected: (1, 1), ..Default::default() }]
    }

    #[test]
    fn eine_partition() {
        let b = [disk("sdb", 16 * GB), part("sdb", 1, 16 * GB - MIB, "A")];
        let p = plan(&b, &stick(), "/dev/sdb1", false).unwrap();
        assert!(!p.whole);
        assert_eq!(p.target(false).path, "sdb1");
        // Auch über den Datenträger selbst (leere Sticks)
        let p = plan(&b[..1], &stick(), "/dev/sdb", false).unwrap();
        assert!(p.part.is_none() && p.whole);
        assert_eq!(p.new_table(), Some("dos"));
    }

    #[test]
    fn mehrere_oder_luecke() {
        let b = [disk("sdb", 16 * GB), part("sdb", 1, 8 * GB, "A"), part("sdb", 2, 8 * GB - MIB, "B")];
        let p = plan(&b, &stick(), "/dev/sdb2", false).unwrap();
        assert!(p.whole);
        assert_eq!(p.touched(false).len(), 1);
        assert_eq!(p.touched(true).len(), 3);
        assert_eq!(p.lost_parts().len(), 2);
        assert!(plan(&b[..2], &stick(), "/dev/sdb1", false).unwrap().whole);
    }

    #[test]
    fn aufgespieltes_abbild() {
        let mut b = [disk("sdb", 16 * GB), part("sdb", 1, 3 * GB, "ZORIN")];
        b[0].fs = "iso9660".into();
        let p = plan(&b, &stick(), "/dev/sdb1", false).unwrap();
        assert!(p.part.is_none());
        assert_eq!(p.target(false).path, "sdb");
    }

    #[test]
    fn fest_eingehaengt() {
        let at = |name: &str, system, fstab, mount: &str| Block { system, fstab, mounts: vec![mount.into()], ..disk(name, GB) };
        let b = [
            at("sda1", true, true, "/mnt/Daten"),
            // intern, aber von Hand eingehängt
            at("sdb1", true, false, "/media/alex/Alt"),
            // USB-Platte mit Eintrag in fstab
            at("sdc1", false, true, "/mnt/Sicherung"),
            at("sdd1", false, false, "/media/alex/Stick"),
            // eingetragen, aber nicht eingehängt
            Block { system: true, fstab: true, ..disk("sde1", GB) },
        ];
        assert_eq!(permanent_mounts(&b), [PathBuf::from("/mnt/Daten")]);
    }

    #[test]
    fn feste_platten_nie() {
        let b = [disk("sda", 500 * GB), part("sda", 1, 500 * GB, "")];
        let mut d = stick();
        d[0].removable = false;
        assert_eq!(plan(&b, &d, "/dev/sda1", true).unwrap_err(), Refusal::NotRemovable);
        let mut b = b.clone();
        b[0].system = true;
        assert_eq!(plan(&b, &stick(), "/dev/sda1", true).unwrap_err(), Refusal::NotRemovable);
        // Laufwerk nicht gelesen oder Abbild: nie ohne den Prüfmodus, mit unbekanntem Laufwerk auch dort nicht
        assert_eq!(plan(&b, &[], "/dev/sda1", true).unwrap_err(), Refusal::NotRemovable);
        b[0].drive.clear();
        assert_eq!(plan(&b, &[], "/dev/sda1", false).unwrap_err(), Refusal::NotRemovable);
        assert!(plan(&b, &[], "/dev/sda1", true).is_ok());
        assert_eq!(plan(&b, &[], "/dev/sdz", true).unwrap_err(), Refusal::NotFound);
    }

    #[test]
    fn laufendes_system_auf_usb() {
        let mut b = [disk("sdb", 64 * GB), part("sdb", 1, 32 * GB, "root"), part("sdb", 2, 32 * GB - MIB, "Daten")];
        b[1].mounts = vec!["/".into()];
        b[2].mounts = vec!["/media/alex/Daten".into()];
        assert_eq!(plan(&b, &stick(), "/dev/sdb1", false).unwrap_err(), Refusal::InUse);
        // Die zweite Partition geht, aber nicht der ganze Datenträger
        assert!(!plan(&b, &stick(), "/dev/sdb2", false).unwrap().whole);
        assert_eq!(plan(&b, &stick(), "/dev/sdb", false).unwrap_err(), Refusal::InUse);
        b[1].mounts = vec!["/mediathek".into()];
        assert_eq!(plan(&b, &stick(), "/dev/sdb1", false).unwrap_err(), Refusal::InUse);
    }

    #[test]
    fn verschluesselt() {
        let mut open = disk("dm0", 8 * GB);
        open.drive.clear();
        open.backing = Some("sdb1".into());
        open.mounts = vec!["/media/alex/Geheim".into()];
        let b = [disk("sdb", 16 * GB), part("sdb", 1, 16 * GB - MIB, ""), open];
        for device in ["/dev/sdb1", "/dev/dm0"] {
            let p = plan(&b, &stick(), device, false).unwrap();
            assert_eq!(p.target(false).path, "sdb1");
            assert_eq!(p.touched(false).iter().map(|b| b.path.as_str()).collect::<Vec<_>>(), ["dm0", "sdb1"]);
        }
    }

    #[test]
    fn gewechselt() {
        let b = [disk("sdb", 16 * GB), part("sdb", 1, 16 * GB - MIB, "A")];
        let p = plan(&b, &stick(), "/dev/sdb1", false).unwrap();
        let mut unmounted = b.clone();
        unmounted[1].mounts = vec!["/media/alex/A".into()];
        assert!(p.same(&plan(&unmounted, &stick(), "/dev/sdb1", false).unwrap()));
        // Gleicher Stick neu eingesteckt: lieber noch einmal fragen
        let mut again = stick();
        again[0].detected = (1, 2);
        assert!(!p.same(&plan(&b, &again, "/dev/sdb1", false).unwrap()));
        let mut other = b.clone();
        other[1].uuid = "x".into();
        assert!(!p.same(&plan(&other, &stick(), "/dev/sdb1", false).unwrap()));
    }

    #[test]
    fn vorschlag() {
        assert_eq!(preselect("ntfs", 16 * GB), "ntfs");
        assert_eq!(preselect("iso9660", 16 * GB), "vfat");
        assert_eq!(preselect("", 64 * GB), "exfat");
        assert_eq!(preselect("vfat", 3 * TIB), "exfat");
        assert!(!systems(3 * TIB).contains(&"vfat"));
        let (at, size) = extent(16 * GB);
        assert!(at == MIB && at + size <= 16 * GB - MIB && size % MIB == 0);
        assert_eq!(drive_name("SanDisk", "SanDisk Ultra"), "SanDisk Ultra");
        assert_eq!(drive_name("Kingston", "DataTraveler"), "Kingston DataTraveler");
        assert_eq!(drive_name("", "USB Flash"), "USB Flash");
    }
}
