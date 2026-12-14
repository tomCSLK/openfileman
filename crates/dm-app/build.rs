//! Packt die Symbole, die nur Stilregeln benutzen können (Pfeile von Menüknöpfen und Spalten), in das Programm.
//! `glib-compile-resources` gehört zu `libglib2.0-dev`, das schon für GTK gebraucht wird.

use std::path::Path;
use std::process::Command;

fn main() {
    println!("cargo:rerun-if-changed=icons");
    let target = Path::new(&std::env::var("OUT_DIR").expect("OUT_DIR")).join("icons.gresource");
    let done = Command::new("glib-compile-resources")
        .args(["--sourcedir=icons", "icons/icons.gresource.xml"])
        .arg(format!("--target={}", target.display()))
        .status()
        .expect("glib-compile-resources fehlt (Paket libglib2.0-dev-bin)");
    assert!(done.success(), "glib-compile-resources ist gescheitert");
}
