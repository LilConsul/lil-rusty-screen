//! The installer and the portable zip.

use std::path::{Path, PathBuf};
use std::{env, fs};

use crate::Result;
use crate::process::{command, run};

const TARGET: &str = "x86_64-pc-windows-msvc";
const MONITOR: &str = "lil-rusty-screen-monitor";
const EDITOR: &str = "lil-rusty-screen-editor";
/// It is the version of all packages.
const VERSION: &str = env!("CARGO_PKG_VERSION");

pub fn package(root: &Path) -> Result {
    if !cfg!(windows) {
        return Err("the installer can only be made on Windows".into());
    }
    let compiler = inno_setup().ok_or("install Inno Setup: winget install JRSoftware.InnoSetup")?;

    let mut build = command(
        root,
        "cargo",
        &["build", "--release", "--locked", "--target", TARGET],
    );
    build.args([
        "-p",
        "lil-rusty-screen",
        "-p",
        "lrs-editor",
        "--bin",
        MONITOR,
        "--bin",
        EDITOR,
    ]);
    // With the C++ runtime inside: a new Windows does not have it. With --target, the flag leaves out
    // the programs that only the build runs.
    run(build.env("RUSTFLAGS", "-C target-feature=+crt-static"))?;
    let built = root.join("target").join(TARGET).join("release");

    let output = root.join("target/installer");
    if output.exists() {
        fs::remove_dir_all(&output)?;
    }
    zip(root, &built, &output)?;

    let mut installer = command(root, &compiler.display().to_string(), &["/Q"]);
    installer
        .arg(format!("/DVersion={VERSION}"))
        .arg(format!("/DPrograms={}", built.display()))
        .arg(format!("/DOutput={}", output.display()))
        .arg("installer/setup.iss");
    run(&mut installer)?;

    for file in fs::read_dir(&output)? {
        let file = file?;
        println!(
            "{} ({} bytes)",
            file.path().display(),
            file.metadata()?.len()
        );
    }
    Ok(())
}

fn zip(root: &Path, built: &Path, output: &Path) -> Result {
    const NAME: &str = "lil-rusty-screen";
    let folder = output.join(NAME);
    fs::create_dir_all(&folder)?;
    for program in [MONITOR, EDITOR].map(|name| format!("{name}.exe")) {
        fs::copy(built.join(&program), folder.join(&program))?;
    }
    fs::copy(root.join("LICENSE"), folder.join("LICENSE.txt"))?;
    fs::copy(
        root.join("installer/portable.txt"),
        folder.join("portable.txt"),
    )?;

    // The one of Windows can write zip files. Another `tar` in PATH, such as Git's, cannot.
    let tar = Path::new(&env::var("SystemRoot")?).join(r"System32\tar.exe");
    let file = format!("{NAME}-{VERSION}-portable.zip");
    run(&mut command(
        output,
        &tar.display().to_string(),
        &["-a", "-cf", &file, NAME],
    ))?;
    Ok(fs::remove_dir_all(folder)?)
}

fn inno_setup() -> Option<PathBuf> {
    let user = env::var_os("LOCALAPPDATA").map(|folder| Path::new(&folder).join("Programs"));
    let all =
        ["ProgramFiles", "ProgramFiles(x86)"].map(|name| env::var_os(name).map(PathBuf::from));
    all.into_iter()
        .chain([user])
        .flatten()
        .flat_map(|folder| ["Inno Setup 6", "Inno Setup 7"].map(|name| folder.join(name)))
        .map(|folder| folder.join("ISCC.exe"))
        .find(|compiler| compiler.is_file())
}
