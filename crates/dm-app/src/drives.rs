//! Laufwerksbezeichnung ändern (7.7) über den Systemdienst UDisks2, denselben, der Laufwerke einhängt. Nur für
//! Wechseldatenträger: für die Platten des Rechners verlangte der Dienst das Systempasswort, und dort soll sich nichts
//! versehentlich ändern lassen.

use gtk::glib::variant::{ObjectPath, ToVariant};
use gtk::{gio, glib};

const NAME: &str = "org.freedesktop.UDisks2";
const MANAGER: &str = "/org/freedesktop/UDisks2/Manager";
const BLOCK: &str = "org.freedesktop.UDisks2.Block";
const FILESYSTEM: &str = "org.freedesktop.UDisks2.Filesystem";
const DRIVE: &str = "org.freedesktop.UDisks2.Drive";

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
        return "keine Berechtigung".into();
    }
    if m.contains("DeviceBusy") {
        return "es wird noch benutzt".into();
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

/// Lohnt der Menüeintrag? Schnelle Vorauswahl, genau prüft [`inspect`] nach dem Klick.
pub fn may_rename(v: &gio::Volume) -> bool {
    use gio::prelude::*;
    v.identifier("unix-device").is_some()
        && match v.drive() {
            Some(d) => d.is_removable() || d.is_media_removable(),
            None => crate::fileops::test_env("DM_ABBILD").is_some(),
        }
}

/// Laufwerk zu einem Gerät wie `/dev/sdb1` ansehen, ohne etwas zu ändern.
pub async fn inspect(device: &str) -> Result<Disk, Refusal> {
    let fail = |e: glib::Error| Refusal::Text(format!("Umbenennen geht hier nicht: {}", text(&e)));
    let bus = gio::bus_get_future(gio::BusType::System).await.map_err(fail)?;
    let spec = glib::VariantDict::new(None);
    spec.insert_value("path", &device.to_variant());
    let args = glib::Variant::tuple_from_iter([spec.end(), no_options()]);
    let r = call(&bus, MANAGER, "org.freedesktop.UDisks2.Manager", "ResolveDevice", args).await.map_err(fail)?;
    let paths = r.child_value(0);
    if paths.n_children() != 1 {
        return Err(Refusal::Text("Umbenennen geht hier nicht: Laufwerk nicht gefunden".into()));
    }
    let path = paths.child_value(0).get::<ObjectPath>().map(|p| p.as_str().to_string()).unwrap_or_default();
    let block = properties(&bus, &path, BLOCK).await.map_err(fail)?;
    if !removable(&bus, &block).await {
        return Err(Refusal::Text("Umbenennen geht nur bei Wechseldatenträgern.".into()));
    }
    if flag(&block, "ReadOnly") {
        return Err(Refusal::Text("Das Laufwerk ist schreibgeschützt.".into()));
    }
    let (fs, label) = (string(&block, "IdType"), string(&block, "IdLabel"));
    if string(&block, "IdUsage") != "filesystem" {
        return Err(Refusal::Text("Auf diesem Laufwerk ist kein Dateisystem, das sich umbenennen lässt.".into()));
    }
    // Das Werkzeug zum Umbenennen steckt im selben Paket wie das zum Anlegen
    let r = call(&bus, MANAGER, "org.freedesktop.UDisks2.Manager", "CanFormat", (fs.as_str(),).to_variant()).await;
    match r.ok().and_then(|r| r.get::<((bool, String),)>()) {
        Some(((true, _),)) => Ok(Disk { bus, path, fs, label }),
        Some(((false, _),)) => {
            let package = match fs.as_str() {
                "vfat" => "dosfstools",
                "exfat" => "exfatprogs",
                "ntfs" => "ntfs-3g",
                "btrfs" => "btrfs-progs",
                "xfs" => "xfsprogs",
                "f2fs" => "f2fs-tools",
                "udf" => "udftools",
                _ => "e2fsprogs",
            };
            Err(Refusal::Package(dm_core::label::fs_name(&fs).to_string(), package))
        }
        None => {
            let name = dm_core::label::fs_name(&fs);
            Err(Refusal::Text(format!("Bei Laufwerken mit {name} lässt sich die Bezeichnung nicht ändern.")))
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
        let args = glib::Variant::tuple_from_iter([no_options()]);
        match call(&self.bus, &self.path, FILESYSTEM, "Mount", args).await {
            Ok(r) => Ok(gio::File::for_path(r.child_value(0).str().unwrap_or_default())),
            // Die Arbeitsoberfläche war schneller
            Err(e) => self.mounted_at().await.ok_or_else(|| text(&e)),
        }
    }

    async fn mounted_at(&self) -> Option<gio::File> {
        let d = properties(&self.bus, &self.path, FILESYSTEM).await.ok()?;
        let points = d.lookup_value("MountPoints", None)?;
        let first = (points.n_children() > 0).then(|| points.child_value(0))?;
        let mut bytes = first.fixed_array::<u8>().ok()?.to_vec();
        bytes.retain(|b| *b != 0);
        use std::os::unix::ffi::OsStringExt;
        Some(gio::File::for_path(std::ffi::OsString::from_vec(bytes)))
    }
}
