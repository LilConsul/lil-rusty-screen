//! Commands for releases. `just` starts them, see the justfile.

mod package;
mod pictures;
mod process;
mod publish;
mod version;

use std::env;
use std::error::Error;
use std::path::Path;
use std::process::ExitCode;

type Result<T = ()> = std::result::Result<T, Box<dyn Error>>;

const USAGE: &str = "\
Usage: cargo run -p xtask -- <command>

  package                       make the installer and the portable zip in target/installer
  pictures                      draw the pictures and the icon of the installer again
  bump <version> [--notes <file>] [--dry-run]
                                open a pull request with a new version: patch, minor, major or a
                                number such as 0.2.0. The file has the text for CHANGELOG.md
  release                       release the version that main has now
  publish                       send the packages to crates.io; only for release.yml";

fn main() -> ExitCode {
    let args: Vec<_> = env::args().skip(1).collect();
    let args: Vec<_> = args.iter().map(String::as_str).collect();
    let result = match args[..] {
        ["package"] => package::package(root()),
        ["pictures"] => pictures::draw(root()),
        ["bump", wanted] => version::bump(root(), wanted, None, false),
        ["bump", wanted, "--dry-run"] => version::bump(root(), wanted, None, true),
        ["bump", wanted, "--notes", file] => {
            version::bump(root(), wanted, Some(file.as_ref()), false)
        }
        ["bump", wanted, "--notes", file, "--dry-run"] => {
            version::bump(root(), wanted, Some(file.as_ref()), true)
        }
        ["release"] => version::release(root()),
        ["publish"] => publish::publish(root()),
        _ => {
            eprintln!("{USAGE}");
            return ExitCode::from(2);
        }
    };
    if let Err(error) = result {
        eprintln!("error: {error}");
        return ExitCode::FAILURE;
    }
    ExitCode::SUCCESS
}

/// The folder of the repository.
fn root() -> &'static Path {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .expect("xtask is in the repository")
}
