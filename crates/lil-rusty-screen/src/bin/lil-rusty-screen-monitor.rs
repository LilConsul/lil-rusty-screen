//! Shows the theme named in `config.toml` in the background, and follows changes of the files.

#![windows_subsystem = "windows"]

use std::process::ExitCode;
use std::sync::Arc;

use lil_rusty_screen::control::Control;
use lil_rusty_screen::end::{self, Ended};
use lil_rusty_screen::errand::Errand;
use lil_rusty_screen::monitor::Monitor;
use lil_rusty_screen::show::Show;
use lil_rusty_screen::{RECONNECT, log, session, setup, stop, tray, updates, watch};
use lrs_control::{MONITOR_MUTEX, Paths, Server};
use lrs_sensors::Sensors;
use lrs_update::ADDRESS;
use windows::Win32::Foundation::{ERROR_ALREADY_EXISTS, GetLastError};
use windows::Win32::System::Threading::CreateMutexW;
use windows::Win32::UI::HiDpi::{
    DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2, SetProcessDpiAwarenessContext,
};
use windows::core::HSTRING;

const USAGE: &str = "\
Usage: lil-rusty-screen-monitor [--data <folder>] [--fake] [--stop | --check-updates | --install-update]

  --data <folder>  use this folder instead of %APPDATA%\\lil-rusty-screen
  --fake           use simulated sensors instead of real hardware
  --stop           end the monitor that runs. The exit code is 0 if it has ended, 3 if none ran,
                   and 4 if it still runs
  --check-updates  ask GitHub for the newest version and remember it
  --install-update start the installer of the newest version

The monitor starts itself with the last two. Their exit code is 0 if it worked, 1 with a reason if
not, and 5 if the editor is open.";

/// What `--stop` found. `installer/setup.iss` knows these numbers.
const NOT_RUNNING: u8 = 3;
const STILL_RUNS: u8 = 4;

struct Options {
    paths: Paths,
    fake: bool,
    stop: bool,
    errand: Option<Errand>,
    /// Where to ask for the newest version.
    address: String,
}

fn main() -> ExitCode {
    let Options {
        paths,
        fake,
        stop,
        errand,
        address,
    } = match parse(std::env::args().skip(1)) {
        Ok(parsed) => parsed,
        Err(message) => {
            log::line(&format!("error: {message}\n\n{USAGE}"));
            return ExitCode::from(2);
        }
    };
    if stop {
        return match end::monitor(&paths, MONITOR_MUTEX, end::LIMIT) {
            Ended::Stopped => ExitCode::SUCCESS,
            Ended::NotRunning => ExitCode::from(NOT_RUNNING),
            Ended::StillRuns => ExitCode::from(STILL_RUNS),
        };
    }
    if let Some(errand) = errand {
        return errand.run(&paths, &address);
    }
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

    updates::start(&paths);
    let sensors = Sensors::start(Vec::new());
    let stop = stop::install(sensors.waker());
    let dark = session::watch(monitor.off_when());
    let request_stop = Box::new(stop::request);
    let control = Arc::new(Control::new(monitor, dark, sensors.waker(), request_stop));
    if let Some(window) = session::window()
        && let Err(error) = tray::show(window)
    {
        log::line(&format!("warning: no tray icon: {error}"));
    }
    // Watching starts first, so that no change is missed.
    let reload = {
        let control = Arc::clone(&control);
        move || control.reload()
    };
    if let Err(error) = watch::start(&paths, reload) {
        log::line(&format!("warning: changed files need a restart: {error}"));
    }
    control.reload();
    let server = serve(&paths, &control);
    if let Err(error) = &server {
        log::line(&format!("warning: the editor cannot connect: {error}"));
    }
    Show {
        sensors: &sensors,
        inbox: control.inbox(),
        connect: &mut setup::connect,
        stop,
        dark,
        log: &mut log::line,
        report: &mut |report| control.report(report),
        retry: RECONNECT,
    }
    .run();
    stop::finished();
    tray::hide();
    drop(server);
    sensors.abandon();
}

fn serve(paths: &Paths, control: &Arc<Control>) -> std::io::Result<Server> {
    let handler = Arc::clone(control);
    Server::start(&paths.pipe()?, control.publisher().clone(), handler)
}

fn parse(mut args: impl Iterator<Item = String>) -> Result<Options, String> {
    let mut data = None;
    let mut fake = false;
    let mut stop = false;
    let mut errand = None;
    let mut address = ADDRESS.to_owned();
    while let Some(arg) = args.next() {
        match &*arg {
            "--data" => data = Some(args.next().ok_or("--data needs a folder")?),
            "--fake" => fake = true,
            "--stop" => stop = true,
            "--check-updates" | "--install-update" if errand.is_some() => {
                return Err("only one of --check-updates and --install-update".into());
            }
            "--check-updates" => errand = Some(Errand::Check),
            "--install-update" => errand = Some(Errand::Install),
            // To try an update before it is public.
            "--updates" if cfg!(debug_assertions) => {
                address = args.next().ok_or("--updates needs an address")?;
            }
            _ => return Err(format!("unknown argument: {arg}")),
        }
    }
    if stop && errand.is_some() {
        return Err("--stop goes with neither --check-updates nor --install-update".into());
    }
    let paths = match data {
        Some(folder) => Paths::at(folder),
        None => Paths::user().map_err(|err| err.to_string())?,
    };
    Ok(Options {
        paths,
        fake,
        stop,
        errand,
        address,
    })
}

/// Whether another monitor runs in this Windows session. The mutex lives as long as the process.
fn is_running() -> bool {
    // SAFETY: the name is valid, and nothing comes between the two calls.
    unsafe {
        CreateMutexW(None, false, &HSTRING::from(MONITOR_MUTEX)).is_ok()
            && GetLastError() == ERROR_ALREADY_EXISTS
    }
}

#[cfg(test)]
mod tests {
    use windows::Win32::UI::WindowsAndMessaging::DestroyIcon;

    use super::*;

    #[test]
    fn the_icon_loads() {
        let icon = tray::load_icon().unwrap();
        // SAFETY: nobody else uses the icon.
        unsafe { DestroyIcon(icon) }.unwrap();
    }

    #[test]
    fn arguments() {
        let parse = |args: &[&str]| parse(args.iter().map(|&arg| arg.to_owned()));
        let options = parse(&["--data", "x", "--fake"]).unwrap();
        assert_eq!(options.paths.root(), std::path::Path::new("x"));
        assert!(options.fake && !options.stop);
        assert!(parse(&["--stop"]).unwrap().stop);
        let error = |args| parse(args).err().unwrap();
        assert_eq!(error(&["--data"]), "--data needs a folder");
        assert_eq!(error(&["x"]), "unknown argument: x");

        assert!(options.errand.is_none() && options.address == ADDRESS);
        let options = parse(&["--check-updates", "--data", "x"]).unwrap();
        assert_eq!(options.errand, Some(Errand::Check));
        let options = parse(&["--install-update"]).unwrap();
        assert_eq!(options.errand, Some(Errand::Install));
        error(&["--check-updates", "--install-update"]);
        error(&["--check-updates", "--stop"]);
        error(&["--updates"]);
    }
}
