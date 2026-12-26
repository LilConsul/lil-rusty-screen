//! Other programs: `git`, `cargo`, `gh`.

use std::io;
use std::path::Path;
use std::process::{Command, ExitStatus, Stdio};

use crate::Result;

pub fn command(folder: &Path, program: &str, args: &[&str]) -> Command {
    let mut command = Command::new(program);
    command.current_dir(folder).args(args);
    command
}

/// Runs it to the end. What it prints is shown.
pub fn run(command: &mut Command) -> Result {
    let ended = command.status();
    check(command, ended)
}

/// Runs all of them at the same time, each to the end.
pub fn run_together(commands: &mut [Command]) -> Result {
    let mut running = Vec::new();
    for command in &mut *commands {
        running.push(command.spawn());
    }
    let mut result = Ok(());
    for (command, child) in commands.iter().zip(running) {
        let ended = child.and_then(|mut child| child.wait());
        result = result.and(check(command, ended));
    }
    result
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

fn check(command: &Command, ended: io::Result<ExitStatus>) -> Result {
    let status = ended.map_err(|error| format!("{}: {error}", name(command)))?;
    if !status.success() {
        return Err(format!("{} failed: {status}", name(command)).into());
    }
    Ok(())
}

/// The program and its first argument, such as `git push`.
fn name(command: &Command) -> String {
    let program = Path::new(command.get_program()).display().to_string();
    match command.get_args().next() {
        Some(first) => format!("{program} {}", first.display()),
        None => program,
    }
}
