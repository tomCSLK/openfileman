//! Laufwerksbezeichnung ändern und Formatieren (7.7) über den Systemdienst UDisks2, denselben, der Laufwerke einhängt.
//! Nur für Wechseldatenträger: für die Platten des Rechners verlangte der Dienst das Systempasswort, und dort soll sich
//! nichts versehentlich ändern lassen. Was sich formatieren lässt, entscheidet `dm_core::disks`.

use std::collections::HashMap;
use std::path::PathBuf;
use std::time::Duration;

use dm_core::disks::{self, Plan};
use dm_i18n::tr;
use gtk::glib::variant::{ObjectPath, ToVariant};
use gtk::{gio, glib};

const NAME: &str = "org.freedesktop.UDisks2";
const MANAGER: &str = "/org/freedesktop/UDisks2/Manager";
const BLOCK: &str = "org.freedesktop.UDisks2.Block";
const FILESYSTEM: &str = "org.freedesktop.UDisks2.Filesystem";
const DRIVE: &str = "org.freedesktop.UDisks2.Drive";
const PARTITION: &str = "org.freedesktop.UDisks2.Partition";
const TABLE: &str = "org.freedesktop.UDisks2.PartitionTable";
const ENCRYPTED: &str = "org.freedesktop.UDisks2.Encrypted";

/// Ein Laufwerk, dessen Bezeichnung sich ändern lässt.
pub struct Disk {
    bus: gio::DBusConnection,
    path: String,
    /// Dateisystem wie bei blkid, z. B. `vfat`
    pub fs: String,
    /// Bezeichnung auf dem Datenträger, leer: keine
    pub label: String,
}

/// Warum es nicht geht.
pub enum Refusal {
    /// Satz für den Hinweis am unteren Rand
    Text(String),
    /// Das Programm für dieses Dateisystem fehlt: Dateisystem und Paket
    Package(String, &'static str),
}

fn no_options() -> glib::Variant {
    glib::VariantDict::new(None).end()
}

/// Meldung des Dienstes ohne den technischen Vorspann.
fn text(e: &glib::Error) -> String {
    let m = e.message();
    if m.contains("NotAuthorized") {
        return tr!("drive-not-permitted");
    }
    if m.contains("DeviceBusy") {
        return tr!("drive-in-use");
    }
    match m.strip_prefix("GDBus.Error:").and_then(|r| r.split_once(": ")) {
        Some((_, rest)) => rest.trim().to_string(),
        None => m.to_string(),
    }
}

async fn call(
    bus: &gio::DBusConnection,
    path: &str,
    interface: &str,
    method: &str,
    args: glib::Variant,
) -> Result<glib::Variant, glib::Error> {
    // Ohne Zeitlimit: langsame Sticks brauchen schon einmal länger als die üblichen 25 s
    bus.call_future(
        Some(NAME),
        path,
        interface,
        method,
        Some(&args),
        None,
        gio::DBusCallFlags::ALLOW_INTERACTIVE_AUTHORIZATION,
        i32::MAX,
    )
    .await
}

async fn properties(bus: &gio::DBusConnection, path: &str, interface: &str) -> Result<glib::VariantDict, glib::Error> {
    let r = call(bus, path, "org.freedesktop.DBus.Properties", "GetAll", (interface,).to_variant()).await?;
    Ok(glib::VariantDict::new(Some(&r.child_value(0))))
}

fn flag(d: &glib::VariantDict, key: &str) -> bool {
    d.lookup::<bool>(key).ok().flatten().unwrap_or(false)
}

fn string(d: &glib::VariantDict, key: &str) -> String {
    d.lookup_value(key, None).and_then(|v| v.str().map(str::to_string)).unwrap_or_default()
}

/// Wechseldatenträger? USB-Platten melden sich selbst nicht als „removable“, deshalb zählt auch der Anschluss.
async fn removable(bus: &gio::DBusConnection, block: &glib::VariantDict) -> bool {
    let drive = string(block, "Drive");
    if drive.len() <= 1 {
        // Abbild einer Datei statt eines Geräts: nur im Prüfmodus
        return crate::fileops::test_env("DM_ABBILD").is_some();
    }
    if flag(block, "HintSystem") {
        return false;
    }
    let Ok(d) = properties(bus, &drive, DRIVE).await else { return false };
    let plugged = matches!(string(&d, "ConnectionBus").as_str(), "usb" | "sdio" | "ieee1394");
    !flag(&d, "Optical") && (flag(&d, "Removable") || flag(&d, "MediaRemovable") || plugged)
}

/// Lohnen die Menüeinträge? Schnelle Vorauswahl, genau prüfen [`inspect`] und [`plan`] nach dem Klick.
pub fn may_change(v: &gio::Volume) -> bool {
    use gio::prelude::*;
    v.identifier("unix-device").is_some()
        && match v.drive() {
            Some(d) => d.is_removable() || d.is_media_removable(),
            None => crate::fileops::test_env("DM_ABBILD").is_some(),
        }
}

/// Laufwerk zu einem Gerät wie `/dev/sdb1` ansehen, ohne etwas zu ändern.
pub async fn inspect(device: &str) -> Result<Disk, Refusal> {
    let fail = |e: glib::Error| Refusal::Text(tr!("drive-not-here", error = text(&e)));
    let bus = gio::bus_get_future(gio::BusType::System).await.map_err(fail)?;
    let spec = glib::VariantDict::new(None);
    spec.insert_value("path", &device.to_variant());
    let args = glib::Variant::tuple_from_iter([spec.end(), no_options()]);
    let r = call(&bus, MANAGER, "org.freedesktop.UDisks2.Manager", "ResolveDevice", args).await.map_err(fail)?;
    let paths = r.child_value(0);
    if paths.n_children() != 1 {
        return Err(Refusal::Text(tr!("drive-not-here", error = tr!("drive-not-found"))));
    }
    let path = paths.child_value(0).get::<ObjectPath>().map(|p| p.as_str().to_string()).unwrap_or_default();
    let block = properties(&bus, &path, BLOCK).await.map_err(fail)?;
    if !removable(&bus, &block).await {
        return Err(Refusal::Text(tr!("drive-only-removable")));
    }
    if flag(&block, "ReadOnly") {
        return Err(Refusal::Text(tr!("drive-read-only")));
    }
    let (fs, label) = (string(&block, "IdType"), string(&block, "IdLabel"));
    if string(&block, "IdUsage") != "filesystem" {
        return Err(Refusal::Text(tr!("drive-no-filesystem")));
    }
    // Das Werkzeug zum Umbenennen steckt im selben Paket wie das zum Anlegen
    let r = call(&bus, MANAGER, "org.freedesktop.UDisks2.Manager", "CanFormat", (fs.as_str(),).to_variant()).await;
    match r.ok().and_then(|r| r.get::<((bool, String),)>()) {
        Some(((true, _),)) => Ok(Disk { bus, path, fs, label }),
        Some(((false, _),)) => {
            Err(Refusal::Package(dm_core::label::fs_name(&fs), disks::package(&fs)))
        }
        None => {
            Err(Refusal::Text(tr!("drive-fs-unsupported", fs = dm_core::label::fs_name(&fs))))
        }
    }
}

impl Disk {
    /// Bezeichnung schreiben; das Laufwerk muss ausgehängt sein.
    pub async fn set_label(&self, label: &str) -> Result<(), String> {
        let args = glib::Variant::tuple_from_iter([label.to_variant(), no_options()]);
        call(&self.bus, &self.path, FILESYSTEM, "SetLabel", args).await.map(|_| ()).map_err(|e| text(&e))
    }

    /// Wieder einhängen; liefert den neuen Ort (er heißt meist wie die Bezeichnung).
    pub async fn mount(&self) -> Result<gio::File, String> {
        mount_once(&self.bus, &self.path).await.map_err(|e| text(&e))
    }
}

async fn mount_once(bus: &gio::DBusConnection, path: &str) -> Result<gio::File, glib::Error> {
    let args = glib::Variant::tuple_from_iter([no_options()]);
    match call(bus, path, FILESYSTEM, "Mount", args).await {
        Ok(r) => Ok(gio::File::for_path(r.child_value(0).str().unwrap_or_default())),
        // Die Arbeitsoberfläche war schneller
        Err(e) => mounted_at(bus, path).await.ok_or(e),
    }
}

async fn mounted_at(bus: &gio::DBusConnection, path: &str) -> Option<gio::File> {
    let d = properties(bus, path, FILESYSTEM).await.ok()?;
    mount_points(&d).into_iter().next().map(gio::File::for_path)
}

/// Text als Bytefolge mit Nullzeichen am Ende (so gibt UDisks2 Pfade aus).
fn bytes(v: &glib::Variant) -> Option<std::ffi::OsString> {
    use std::os::unix::ffi::OsStringExt;
    let mut b = v.fixed_array::<u8>().ok()?.to_vec();
    b.retain(|b| *b != 0);
    Some(std::ffi::OsString::from_vec(b))
}

fn mount_points(d: &glib::VariantDict) -> Vec<PathBuf> {
    let Some(points) = d.lookup_value("MountPoints", None) else { return Vec::new() };
    points.iter().filter_map(|p| bytes(&p)).map(PathBuf::from).collect()
}

// ─── Formatieren ────────────────────────────────────────────────────────────

fn number(d: &glib::VariantDict, key: &str) -> u64 {
    d.lookup::<u64>(key).ok().flatten().unwrap_or(0)
}

/// Alle Geräte und Laufwerke, wie der Dienst sie gerade kennt.
async fn snapshot(bus: &gio::DBusConnection) -> Result<(Vec<disks::Block>, Vec<disks::Drive>), glib::Error> {
    let none = glib::Variant::tuple_from_iter(std::iter::empty::<glib::Variant>());
    let r = call(bus, "/org/freedesktop/UDisks2", "org.freedesktop.DBus.ObjectManager", "GetManagedObjects", none).await?;
    let (mut blocks, mut drives) = (Vec::new(), Vec::new());
    for object in r.child_value(0).iter() {
        let path = object.child_value(0).str().unwrap_or_default().to_string();
        let has: HashMap<String, glib::VariantDict> = object
            .child_value(1)
            .iter()
            .map(|i| (i.child_value(0).str().unwrap_or_default().to_string(), glib::VariantDict::new(Some(&i.child_value(1)))))
            .collect();
        // „/“ heißt: gibt es nicht
        let link = |d: &glib::VariantDict, key: &str| Some(string(d, key)).filter(|p| p.len() > 1);
        if let Some(d) = has.get(DRIVE) {
            let plugged = matches!(string(d, "ConnectionBus").as_str(), "usb" | "sdio" | "ieee1394");
            drives.push(disks::Drive {
                path: path.clone(),
                name: disks::drive_name(&string(d, "Vendor"), &string(d, "Model")),
                removable: flag(d, "Removable") || flag(d, "MediaRemovable") || plugged,
                optical: flag(d, "Optical"),
                detected: (number(d, "TimeDetected"), number(d, "TimeMediaDetected")),
            });
        }
        let Some(b) = has.get(BLOCK) else { continue };
        let part = has.get(PARTITION);
        blocks.push(disks::Block {
            device: b.lookup_value("Device", None).and_then(|v| bytes(&v)).unwrap_or_default().to_string_lossy().into_owned(),
            drive: link(b, "Drive").unwrap_or_default(),
            number: number(b, "DeviceNumber"),
            size: number(b, "Size"),
            fs: string(b, "IdType"),
            label: string(b, "IdLabel"),
            uuid: string(b, "IdUUID"),
            read_only: flag(b, "ReadOnly"),
            system: flag(b, "HintSystem"),
            fstab: in_fstab(b),
            partitionable: flag(b, "HintPartitionable"),
            table: part.and_then(|p| link(p, "Table")),
            container: part.is_some_and(|p| flag(p, "IsContainer")),
            backing: link(b, "CryptoBackingDevice"),
            mounts: has.get(FILESYSTEM).map(mount_points).unwrap_or_default(),
            path,
        });
    }
    Ok((blocks, drives))
}

/// `Configuration` nennt je Eintrag die Datei, aus der er stammt: `fstab` oder `crypttab`.
fn in_fstab(block: &glib::VariantDict) -> bool {
    block.lookup_value("Configuration", None).is_some_and(|c| c.iter().any(|e| e.child_value(0).str() == Some("fstab")))
}

async fn system_bus() -> Result<gio::DBusConnection, String> {
    gio::bus_get_future(gio::BusType::System).await.map_err(|e| text(&e))
}

/// Wo fest eingebaute Laufwerke aus `/etc/fstab` eingehängt sind; liest nur. Antwortet der Dienst nicht, ist die Liste leer.
pub async fn permanent_mounts() -> Vec<PathBuf> {
    let ask = async { snapshot(&system_bus().await.ok()?).await.ok() };
    let answer = glib::future_with_timeout(Duration::from_secs(3), ask).await.ok().flatten();
    answer.map(|(blocks, _)| disks::permanent_mounts(&blocks)).unwrap_or_default()
}

/// Was sich an diesem Gerät formatieren lässt; liest nur.
pub async fn plan(device: &str) -> Result<Plan, String> {
    let (blocks, drives) = snapshot(&system_bus().await?).await.map_err(|e| text(&e))?;
    let images = crate::fileops::test_env("DM_ABBILD").is_some();
    disks::plan(&blocks, &drives, device, images).map_err(|e| match e {
        disks::Refusal::NotFound => tr!("drive-not-found"),
        disks::Refusal::NotRemovable => tr!("format-only-removable"),
        disks::Refusal::ReadOnly => tr!("format-read-only"),
        disks::Refusal::InUse => tr!("format-system"),
    })
}

/// Ist das Werkzeug für dieses Dateisystem da?
pub async fn can_format(fs: &str) -> bool {
    let Ok(bus) = system_bus().await else { return false };
    let r = call(&bus, MANAGER, "org.freedesktop.UDisks2.Manager", "CanFormat", (fs,).to_variant()).await;
    r.ok().and_then(|r| r.get::<((bool, String),)>()).is_some_and(|((ok, _),)| ok)
}

/// Noch eingehängte Teile aushängen (die kein Eintrag der Seitenleiste sind) und Verschlüsseltes sperren.
pub async fn release(plan: &Plan, whole: bool) -> Result<(), String> {
    let bus = system_bus().await?;
    for b in plan.touched(whole) {
        for _ in &b.mounts {
            let args = glib::Variant::tuple_from_iter([no_options()]);
            call(&bus, &b.path, FILESYSTEM, "Unmount", args).await.map_err(|e| text(&e))?;
        }
        if let Some(locked) = &b.backing {
            let args = glib::Variant::tuple_from_iter([no_options()]);
            call(&bus, locked, ENCRYPTED, "Lock", args).await.map_err(|e| text(&e))?;
        }
    }
    Ok(())
}

/// Formatieren. Alles darauf muss ausgehängt sein; der Dienst lehnt sonst ab, ohne etwas zu ändern. Liefert das
/// Objekt mit dem neuen Dateisystem.
pub async fn format(plan: &Plan, whole: bool, fs: &str, label: &str) -> Result<String, String> {
    // Im Prüfmodus niemals ein echtes Laufwerk, auch nicht aus Versehen: nur Abbilder oder der nachgebildete Dienst
    if crate::fileops::test_env("DM_SCHNAPPSCHUSS").is_some()
        && plan.drive.is_some()
        && std::env::var_os("DBUS_SYSTEM_BUS_ADDRESS").is_none()
    {
        return Err("Prüfmodus: echtes Laufwerk".into());
    }
    let bus = system_bus().await?;
    let options = glib::VariantDict::new(None);
    if !label.is_empty() {
        options.insert("label", label);
    }
    if fs == "ext4" {
        // sonst gehörte das Laufwerk root und niemand sonst könnte etwas darauf ablegen
        options.insert("take-ownership", true);
    }
    let target = plan.target(whole);
    let table = if plan.part.is_some() && !whole { None } else { plan.new_table() };
    let Some(table) = table else {
        if target.table.is_some() {
            options.insert("update-partition-type", true);
        }
        let args = glib::Variant::tuple_from_iter([fs.to_variant(), options.end()]);
        return call(&bus, &target.path, BLOCK, "Format", args).await.map(|_| target.path.clone()).map_err(|e| text(&e));
    };
    let args = glib::Variant::tuple_from_iter([table.to_variant(), no_options()]);
    call(&bus, &target.path, BLOCK, "Format", args).await.map_err(|e| text(&e))?;
    // Die neue Tabelle meldet der Dienst manchmal erst kurz danach
    for _ in 0..20 {
        if properties(&bus, &target.path, TABLE).await.is_ok_and(|d| string(&d, "Type") == table) {
            break;
        }
        glib::timeout_future(Duration::from_millis(250)).await;
    }
    options.insert("update-partition-type", true);
    let (at, size) = disks::extent(target.size);
    let args = glib::Variant::tuple_from_iter([
        at.to_variant(),
        size.to_variant(),
        "".to_variant(),
        "".to_variant(),
        no_options(),
        fs.to_variant(),
        options.end(),
    ]);
    let r = call(&bus, &target.path, TABLE, "CreatePartitionAndFormat", args).await.map_err(|e| text(&e))?;
    Ok(r.child_value(0).str().unwrap_or_default().to_string())
}

/// Frisch Formatiertes einhängen. Das Dateisystem kennt der Dienst manchmal erst kurz nach dem Anlegen.
pub async fn mount(path: &str) -> Result<gio::File, String> {
    let bus = system_bus().await?;
    let mut tries = 0;
    loop {
        match mount_once(&bus, path).await {
            Ok(f) => return Ok(f),
            Err(e) if tries == 10 => return Err(text(&e)),
            Err(_) => tries += 1,
        }
        glib::timeout_future(Duration::from_millis(300)).await;
    }
}
