//! Shows the theme named in `config.toml` in the background, and follows changes of the files.

#![windows_subsystem = "windows"]

use std::process::ExitCode;
use std::sync::{Arc, Mutex, PoisonError};

use lil_rusty_screen::monitor::Monitor;
use lil_rusty_screen::show::{Inbox, Show};
use lil_rusty_screen::{RECONNECT, log, session, setup, stop, watch};
use lrs_control::Paths;
use lrs_sensors::Sensors;
use windows::Win32::Foundation::{ERROR_ALREADY_EXISTS, GetLastError};
use windows::Win32::System::Threading::CreateMutexW;
use windows::core::w;

const USAGE: &str = "\
Usage: lil-rusty-screen-monitor [--data <folder>] [--fake]

  --data <folder>  use this folder instead of %APPDATA%\\lil-rusty-screen
  --fake           use simulated sensors instead of real hardware";

fn main() -> ExitCode {
    let (paths, fake) = match parse(std::env::args().skip(1)) {
        Ok(parsed) => parsed,
        Err(message) => {
            log::line(&format!("error: {message}\n\n{USAGE}"));
            return ExitCode::from(2);
        }
    };
    if is_running() {
        return ExitCode::SUCCESS;
    }
    run(paths, fake);
    ExitCode::SUCCESS
}

fn run(paths: Paths, fake: bool) {
    let monitor = Monitor::new(paths.clone(), fake);
    if let Err(error) = log::to_file(&paths.log()) {
        log::line(&format!("warning: no log file: {error}"));
    }
    std::panic::set_hook(Box::new(|panic| log::line(&format!("error: {panic}"))));

    let sensors = Sensors::start(Vec::new());
    let stop = stop::install(sensors.waker());
    let dark = session::watch(monitor.off_when());
    let inbox = Arc::new(Inbox::default());
    let monitor = Arc::new(Mutex::new(monitor));
    let reload = {
        let (inbox, waker) = (Arc::clone(&inbox), sensors.waker());
        move || {
            let mut monitor = monitor.lock().unwrap_or_else(PoisonError::into_inner);
            if let Some(wanted) = monitor.reload() {
                inbox.put(wanted);
            }
            dark.follow(monitor.off_when());
            waker.wake();
        }
    };
    // Watching starts first, so that no change is missed.
    if let Err(error) = watch::start(&paths, reload.clone()) {
        log::line(&format!("warning: changed files need a restart: {error}"));
    }
    reload();
    Show {
        sensors: &sensors,
        inbox: &inbox,
        connect: &mut setup::connect,
        stop,
        dark,
        log: &mut log::line,
        report: &mut |_| {},
        retry: RECONNECT,
    }
    .run();
    stop::finished();
}

fn parse(mut args: impl Iterator<Item = String>) -> Result<(Paths, bool), String> {
    let mut data = None;
    let mut fake = false;
    while let Some(arg) = args.next() {
        match &*arg {
            "--data" => data = Some(args.next().ok_or("--data needs a folder")?),
            "--fake" => fake = true,
            _ => return Err(format!("unknown argument: {arg}")),
        }
    }
    let paths = match data {
        Some(folder) => Paths::at(folder),
        None => Paths::user().map_err(|err| err.to_string())?,
    };
    Ok((paths, fake))
}

/// Whether another monitor runs in this Windows session. The mutex lives as long as the process.
fn is_running() -> bool {
    // SAFETY: the name is valid, and nothing comes between the two calls.
    unsafe {
        CreateMutexW(None, false, w!("Local\\lil-rusty-screen-monitor")).is_ok()
            && GetLastError() == ERROR_ALREADY_EXISTS
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn arguments() {
        let parse = |args: &[&str]| parse(args.iter().map(|&arg| arg.to_owned()));
        let (paths, fake) = parse(&["--data", "x", "--fake"]).unwrap();
        assert_eq!((paths.root(), fake), (std::path::Path::new("x"), true));
        assert_eq!(parse(&["--data"]).unwrap_err(), "--data needs a folder");
        assert_eq!(parse(&["x"]).unwrap_err(), "unknown argument: x");
    }
}
