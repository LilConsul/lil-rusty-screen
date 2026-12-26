//! What Windows shows about a program: its icon, name and version. For the build scripts.

use std::path::PathBuf;
use std::{env, fs};

const ICON: &[u8] = include_bytes!("../icon.ico");

/// Call it from the build script of the package that has `program`. `title` is the name in the
/// Task Manager.
///
/// # Panics
///
/// If the resources cannot be compiled.
pub fn describe(program: &str, title: &str) {
    // The icon and the texts are in the build script itself.
    println!("cargo:rerun-if-changed=build.rs");
    let folder = PathBuf::from(env::var_os("OUT_DIR").unwrap());
    let icon = folder.join("icon.ico");
    fs::write(&icon, ICON).unwrap();
    let icon = icon.display().to_string().replace('\\', "/");
    let version = env::var("CARGO_PKG_VERSION").unwrap();
    let part = |name| env::var(format!("CARGO_PKG_VERSION_{name}")).unwrap();
    let numbers = [part("MAJOR"), part("MINOR"), part("PATCH")].join(",");
    // GPUI and the tray load the icon by its number, 1. The first line is for paths that are not
    // in English.
    let resources = format!(
        r#"#pragma code_page(65001)
1 ICON "{icon}"
1 VERSIONINFO
FILEVERSION {numbers},0
PRODUCTVERSION {numbers},0
FILEOS 0x40004
FILETYPE 1
BEGIN
    BLOCK "StringFileInfo"
    BEGIN
        BLOCK "040904b0"
        BEGIN
            VALUE "CompanyName", "LilConsul"
            VALUE "FileDescription", "{title}"
            VALUE "FileVersion", "{version}"
            VALUE "InternalName", "{program}"
            VALUE "LegalCopyright", "GPL-3.0-or-later"
            VALUE "OriginalFilename", "{program}.exe"
            VALUE "ProductName", "lil-rusty-screen"
            VALUE "ProductVersion", "{version}"
        END
    END
    BLOCK "VarFileInfo"
    BEGIN
        VALUE "Translation", 0x0409, 1200
    END
END
"#
    );
    // The compiled file is named after this one, so every program needs its own.
    let file = folder.join(format!("{program}.rc"));
    fs::write(&file, resources).unwrap();
    embed_resource::compile_for(file, [program], embed_resource::NONE)
        .manifest_required()
        .unwrap();
}
