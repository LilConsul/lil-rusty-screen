//! Work for a process of its own that ends soon. What it needs, such as WinHTTP, would stay in the
//! memory of the monitor.

use std::io::{self, Read};
use std::os::windows::io::AsRawHandle;
use std::os::windows::process::CommandExt;
use std::process::{Command, ExitCode, Stdio};
use std::time::{Duration, SystemTime};

use lrs_control::{EDITOR_MUTEX, Paths, has_mutex};
use lrs_update::{Known, Started, Version, can_install, check, fetch, forget_old, start};
use windows::Win32::Foundation::{HANDLE, WAIT_OBJECT_0};
use windows::Win32::System::Threading::{CREATE_NO_WINDOW, WaitForSingleObject};

const FAILED: u8 = 1;
const EDITOR_IS_OPEN: u8 = 5;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Errand {
    /// Asks GitHub for the newest version.
    Check,
    /// Downloads the installer and starts it.
    Install,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Outcome {
    Done,
    /// Only the editor knows whether something is not saved.
    EditorIsOpen,
    Failed(String),
}

impl Errand {
    pub fn argument(self) -> &'static str {
        match self {
            Self::Check => "--check-updates",
            Self::Install => "--install-update",
        }
    }

    fn limit(self) -> Duration {
        match self {
            Self::Check => Duration::from_secs(60),
            Self::Install => Duration::from_secs(15 * 60),
        }
    }

    /// Starts this program again for the errand and waits for it.
    pub fn send(self) -> Outcome {
        let program = match std::env::current_exe() {
            Ok(program) => program,
            Err(error) => return Outcome::Failed(error.to_string()),
        };
        let mut command = Command::new(program);
        // Such as `--data`.
        command.args(std::env::args_os().skip(1));
        finish(command.arg(self.argument()), self.limit())
    }

    /// In the process of the errand.
    pub fn run(self, paths: &Paths, address: &str) -> ExitCode {
        let outcome = match self {
            Self::Check => {
                check(&paths.updates(), address, SystemTime::now()).map(|_| Outcome::Done)
            }
            Self::Install => install(paths),
        };
        match outcome.unwrap_or_else(Outcome::Failed) {
            Outcome::Done => ExitCode::SUCCESS,
            Outcome::EditorIsOpen => ExitCode::from(EDITOR_IS_OPEN),
            Outcome::Failed(reason) => {
                println!("{reason}");
                ExitCode::from(FAILED)
            }
        }
    }
}

fn install(paths: &Paths) -> Result<Outcome, String> {
    let file = paths.updates();
    let known = Known::load(&file);
    let release = known
        .newer(Version::ours())
        .ok_or("there is no newer version")?;
    let installer = release.installer.as_ref();
    let installer = installer.filter(|_| can_update(paths));
    let installer = installer.ok_or("this program cannot install it")?;
    if has_mutex(EDITOR_MUTEX) {
        return Ok(Outcome::EditorIsOpen);
    }
    let temp = std::env::temp_dir();
    forget_old(&temp, SystemTime::now());
    let setup = fetch(installer, &temp, &mut |_| {})?;
    // The download takes its time.
    if has_mutex(EDITOR_MUTEX) {
        return Ok(Outcome::EditorIsOpen);
    }
    let started = Started {
        version: release.version,
        by_editor: false,
    };
    Known::change(&file, |known| known.started = Some(started))
        .map_err(|error| error.to_string())?;
    start(&setup, None).map_err(|error| {
        let _ = Known::change(&file, |known| known.started = None);
        error.to_string()
    })?;
    Ok(Outcome::Done)
}

/// Whether the installer can replace this program.
pub fn can_update(paths: &Paths) -> bool {
    let is_users = Paths::user().is_ok_and(|user| user.root() == paths.root());
    std::env::current_exe().is_ok_and(|program| can_install(&program, is_users))
}

fn finish(command: &mut Command, limit: Duration) -> Outcome {
    wait(command, limit).unwrap_or_else(|error| Outcome::Failed(error.to_string()))
}

fn wait(command: &mut Command, limit: Duration) -> io::Result<Outcome> {
    let mut process = command
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .creation_flags(CREATE_NO_WINDOW.0)
        .spawn()?;
    let handle = HANDLE(process.as_raw_handle());
    // SAFETY: `process` keeps the handle open.
    if unsafe { WaitForSingleObject(handle, limit.as_millis() as u32) } != WAIT_OBJECT_0 {
        process.kill()?;
        process.wait()?;
        return Ok(Outcome::Failed("no answer".into()));
    }
    let code = process.wait()?.code();
    if code == Some(0) {
        // The installer may still hold the output, so nobody waits for its end.
        return Ok(Outcome::Done);
    }
    if code == Some(EDITOR_IS_OPEN.into()) {
        return Ok(Outcome::EditorIsOpen);
    }
    let mut reason = Vec::new();
    if let Some(mut output) = process.stdout.take() {
        output.read_to_end(&mut reason)?;
    }
    let reason = String::from_utf8_lossy(&reason).trim().to_owned();
    Ok(Outcome::Failed(match &*reason {
        "" => format!("the process ended with {code:?}"),
        _ => reason,
    }))
}

#[cfg(test)]
mod tests {
    use std::time::Instant;

    use super::*;

    fn cmd(line: &str) -> Command {
        let mut command = Command::new("cmd");
        command.args(["/c", line]);
        command
    }

    #[test]
    fn an_errand_reports_how_it_went() {
        let limit = Duration::from_secs(30);
        assert_eq!(finish(&mut cmd("exit 0"), limit), Outcome::Done);
        assert_eq!(finish(&mut cmd("exit 5"), limit), Outcome::EditorIsOpen);
        let failed = finish(&mut cmd("echo no connection& exit 1"), limit);
        assert_eq!(failed, Outcome::Failed("no connection".into()));
        // A crash says nothing.
        let Outcome::Failed(reason) = finish(&mut cmd("exit 101"), limit) else {
            panic!("it did not work");
        };
        assert!(reason.contains("101"), "{reason}");
        assert!(matches!(
            finish(&mut Command::new("no such program"), limit),
            Outcome::Failed(_)
        ));
    }

    #[test]
    fn an_errand_that_hangs_is_ended() {
        let start = Instant::now();
        let mut ping = Command::new("ping");
        let outcome = finish(
            ping.args(["-n", "30", "127.0.0.1"]),
            Duration::from_millis(200),
        );
        assert_eq!(outcome, Outcome::Failed("no answer".into()));
        assert!(start.elapsed() < Duration::from_secs(5));
    }
}
