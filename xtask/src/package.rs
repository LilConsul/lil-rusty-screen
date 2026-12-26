//! The installer and the portable zip.

use std::path::{Path, PathBuf};
use std::process::Command;
use std::{env, fs};

use crate::Result;
use crate::process::{command, run, run_together};

const NAME: &str = "lil-rusty-screen";
const TARGET: &str = "x86_64-pc-windows-msvc";
const PROGRAMS: [Program; 2] = [
    Program {
        package: "lil-rusty-screen",
        name: "lil-rusty-screen-monitor",
        profile: "release",
    },
    Program {
        package: "lrs-editor",
        name: "lil-rusty-screen-editor",
        profile: "editor",
    },
];
/// It is the version of all packages.
const VERSION: &str = env!("CARGO_PKG_VERSION");

struct Program {
    package: &'static str,
    name: &'static str,
    /// In the root `Cargo.toml`.
    profile: &'static str,
}

pub fn package(root: &Path) -> Result {
    if !cfg!(windows) {
        return Err("the installer can only be made on Windows".into());
    }
    let compiler = inno_setup().ok_or("install Inno Setup: winget install JRSoftware.InnoSetup")?;

    // Each program has its own profile and so its own folder, so neither build waits for the other.
    run_together(&mut PROGRAMS.map(|program| build(root, &program)))?;

    let output = root.join("target/installer");
    if output.exists() {
        fs::remove_dir_all(&output)?;
    }
    let folder = output.join(NAME);
    fs::create_dir_all(&folder)?;
    for program in PROGRAMS {
        let file = format!("{}.exe", program.name);
        let built = root.join("target").join(TARGET).join(program.profile);
        fs::copy(built.join(&file), folder.join(&file))?;
    }

    let mut installer = command(root, &compiler.display().to_string(), &["/Q"]);
    installer
        .arg(format!("/DVersion={VERSION}"))
        .arg(format!("/DPrograms={}", folder.display()))
        .arg(format!("/DOutput={}", output.display()))
        .arg("installer/setup.iss");
    run(&mut installer)?;
    zip(root, &output)?;
    fs::remove_dir_all(folder)?;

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

fn build(root: &Path, program: &Program) -> Command {
    let mut build = command(root, "cargo", &["build", "--locked", "--target", TARGET]);
    build.args(["--profile", program.profile]);
    build.args(["-p", program.package, "--bin", program.name]);
    // With the C++ runtime inside: a new Windows does not have it. With --target, the flag leaves out
    // the programs that only the build runs.
    build.env("RUSTFLAGS", "-C target-feature=+crt-static");
    build
}

/// Of the folder with the programs, and what the installer does not need.
fn zip(root: &Path, output: &Path) -> Result {
    let folder = output.join(NAME);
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
    ))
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
