//! Shows the theme named in `config.toml` in the background, and follows changes of the files.

#![windows_subsystem = "windows"]

use std::path::PathBuf;
use std::process::ExitCode;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use lil_rusty_screen::monitor::Monitor;
use lil_rusty_screen::show::{Inbox, Report, Show};
use lil_rusty_screen::{RECONNECT, log, session, setup, stop, tray, watch};
use lrs_control::{DisplayStatus, Paths, Status};
use lrs_sensors::Sensors;
use windows::Win32::Foundation::{ERROR_ALREADY_EXISTS, GetLastError};
use windows::Win32::System::Threading::CreateMutexW;
use windows::Win32::UI::HiDpi::{
    DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2, SetProcessDpiAwarenessContext,
};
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
    // Otherwise Windows scales the menu up, and it is blurred. Best effort.
    // SAFETY: no preconditions.
    let _ = unsafe { SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2) };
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
    let state = Arc::new(Mutex::new(State {
        monitor,
        display: DisplayStatus::Waiting,
        root: paths.root().to_owned(),
    }));
    let reload = {
        let (state, inbox, waker) = (Arc::clone(&state), Arc::clone(&inbox), sensors.waker());
        move || {
            let mut state = lock(&state);
            if let Some(wanted) = state.monitor.reload() {
                inbox.put(wanted);
            }
            dark.follow(state.monitor.off_when());
            waker.wake();
            state.show_in_tray();
        }
    };
    if let Some(window) = session::window()
        && let Err(error) = tray::show(window)
    {
        log::line(&format!("warning: no tray icon: {error}"));
    }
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
        report: &mut |Report { display, .. }| {
            let mut state = lock(&state);
            state.display = display;
            state.show_in_tray();
        },
        retry: RECONNECT,
    }
    .run();
    stop::finished();
    tray::hide();
}

struct State {
    monitor: Monitor,
    display: DisplayStatus,
    root: PathBuf,
}

impl State {
    fn show_in_tray(&self) {
        let status = Status {
            display: self.display.clone(),
            source: self.monitor.source(),
            wanted: self.monitor.number(),
            shown: None,
            problems: self.monitor.problems().to_vec(),
        };
        tray::set_tooltip(&tray::tooltip(&status, &self.root));
    }
}

fn lock(state: &Mutex<State>) -> MutexGuard<'_, State> {
    state.lock().unwrap_or_else(PoisonError::into_inner)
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
