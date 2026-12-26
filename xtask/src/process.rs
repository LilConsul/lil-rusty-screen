//! Other programs: `git`, `cargo`, `gh`.

use std::path::Path;
use std::process::{Command, Stdio};

use crate::Result;

pub fn command(folder: &Path, program: &str, args: &[&str]) -> Command {
    let mut command = Command::new(program);
    command.current_dir(folder).args(args);
    command
}

/// Runs it to the end. What it prints is shown.
pub fn run(command: &mut Command) -> Result {
    let status = command
        .status()
        .map_err(|error| format!("{}: {error}", name(command)))?;
    if !status.success() {
        return Err(format!("{} failed: {status}", name(command)).into());
    }
    Ok(())
}

/// Runs it to the end and returns what it printed. Its errors are shown.
pub fn read(command: &mut Command) -> Result<String> {
    let output = command
        .stderr(Stdio::inherit())
        .output()
        .map_err(|error| format!("{}: {error}", name(command)))?;
    if !output.status.success() {
        return Err(format!("{} failed: {}", name(command), output.status).into());
    }
    Ok(String::from_utf8(output.stdout)?)
}

/// The program and its first argument, such as `git push`.
fn name(command: &Command) -> String {
    let program = Path::new(command.get_program()).display().to_string();
    match command.get_args().next() {
        Some(first) => format!("{program} {}", first.display()),
        None => program,
    }
}
