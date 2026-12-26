// What Windows shows about a program: its icon, name and version. Included by the build scripts.

use std::path::PathBuf;
use std::{env, fs};

/// `title` is the name in the Task Manager.
fn describe(program: &str, title: &str) {
    const ICON: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/../../assets/icon/icon.ico");
    println!("cargo:rerun-if-changed={ICON}");
    let icon = ICON.replace('\\', "/");
    let version = env!("CARGO_PKG_VERSION");
    let part = |name| env::var(format!("CARGO_PKG_VERSION_{name}")).unwrap();
    let numbers = [part("MAJOR"), part("MINOR"), part("PATCH")].join(",");
    // GPUI and the tray load the icon by its number, 1.
    let resources = format!(
        r#"1 ICON "{icon}"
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
    let file = PathBuf::from(env::var_os("OUT_DIR").unwrap()).join(format!("{program}.rc"));
    fs::write(&file, resources).unwrap();
    embed_resource::compile_for(file, [program], embed_resource::NONE)
        .manifest_required()
        .unwrap();
}
