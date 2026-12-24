mod args;
mod console;
mod format;
mod refresh;

use std::io::{self, Write};
use std::path::Path;
use std::process::ExitCode;
use std::thread;
use std::time::{Duration, Instant};

use lil_rusty_screen::setup::Link;
use lil_rusty_screen::show::{Inbox, Shift, Show, Wanted};
use lil_rusty_screen::{RECONNECT, WARM_UP, log, session, setup, show, stop};
use lrs_control::{Config, Loaded, OffWhen, Paths};
use lrs_sensors::collectors::fake::Fake;
use lrs_sensors::{Collector, Options, Sensors, default_collectors};
use lrs_theme::{ANIMATION, Scene};

use args::{Args, DisplayArgs, Mode, Task};

const REFRESH: Duration = Duration::from_secs(1);
const TRIM_EVERY: u32 = 30;

fn main() -> ExitCode {
    let args = match args::parse(std::env::args().skip(1)) {
        Ok(args) => args,
        Err(message) => {
            eprintln!("error: {message}\n\n{}", args::USAGE);
            return ExitCode::from(2);
        }
    };

    let result = match &args.display {
        Some(display) => match &display.task {
            Task::Theme {
                folder, preview, ..
            } => show_theme(&args, folder, preview.as_deref()),
            Task::Refresh(duration) => refresh_display(display, *duration),
        },
        None => match run(&Sensors::start(all_collectors(&args)), args.mode) {
            // A closed pipe (`| head`) is a normal way to stop.
            Err(err) if err.kind() != io::ErrorKind::BrokenPipe => Err(err.to_string()),
            _ => Ok(()),
        },
    };
    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(message) => {
            eprintln!("error: {message}");
            ExitCode::FAILURE
        }
    }
}

fn show_theme(args: &Args, folder: &Path, preview_file: Option<&Path>) -> Result<(), String> {
    let config = with_flags(user_config(), args);
    let (link, scene) = setup::load(folder, &config).map_err(|err| err.to_string())?;
    let collectors = setup::collectors(&config, &scene, args.fake, args.gpu_power);
    if let Some(file) = preview_file {
        let sensors = Sensors::start(collectors);
        return preview(&sensors, scene, file).map_err(|err| format!("{}: {err}", file.display()));
    }

    let inbox = Inbox::default();
    inbox.put(Wanted {
        number: 1,
        scene,
        link,
        brightness: config.brightness,
        shift: config.pixel_shift.then(Shift::now),
        collectors,
    });
    let sensors = Sensors::start(Vec::new());
    let stop = stop::install(sensors.waker());
    Show {
        sensors: &sensors,
        inbox: &inbox,
        connect: &mut setup::connect,
        stop,
        dark: session::watch(config.off_when),
        log: &mut log::line,
        report: &mut |_| {},
        retry: RECONNECT,
    }
    .run();
    stop::finished();
    Ok(())
}

/// The defaults, if the file has mistakes.
fn user_config() -> Config {
    let loaded = Paths::user()
        .map_err(|err| err.to_string())
        .and_then(|paths| {
            Config::load(&paths.config(), &setup::model_names()).map_err(|err| err.to_string())
        });
    match loaded {
        Ok(Loaded { config, warnings }) => {
            for warning in warnings {
                log::line(&format!("warning: config.toml: {warning}"));
            }
            config
        }
        Err(message) => {
            log::line(&format!("warning: {message}; using the default settings"));
            Config::default()
        }
    }
}

fn with_flags(mut config: Config, args: &Args) -> Config {
    if args.ping.is_some() {
        config.ping.clone_from(&args.ping);
    }
    let Some(display) = &args.display else {
        return config;
    };
    if display.port.is_some() {
        config.port.clone_from(&display.port);
    }
    config.brightness = display.brightness.unwrap_or(config.brightness);
    if let Task::Theme {
        keep_on, no_shift, ..
    } = display.task
    {
        if keep_on {
            config.off_when = OffWhen {
                sleep: false,
                locked: false,
                monitors_off: false,
            };
        }
        config.pixel_shift &= !no_shift;
    }
    config
}

fn refresh_display(args: &DisplayArgs, duration: Duration) -> Result<(), String> {
    let models = lrs_lcd::models();
    let model = models
        .iter()
        .find(|model| matches!(model.find(), Ok(Some(_))))
        .unwrap_or(&models[0]);
    let link = Link {
        model,
        port: args.port.clone(),
        landscape: false,
    };
    let brightness = args.brightness.unwrap_or(Config::default().brightness);
    let display = setup::connect(&link, brightness).map_err(|err| match err.kind() {
        io::ErrorKind::NotFound => "display not found: is it plugged in?".into(),
        _ => show::describe(&err).to_string(),
    })?;
    // Without collectors, only a stop ends a wait early.
    let sensors = Sensors::start(Vec::new());
    let stop = stop::install(sensors.waker());
    log::line(&format!(
        "cycling colors for {} min, press Ctrl+C to stop",
        duration.as_secs() / 60
    ));
    refresh::run(
        display.display,
        &mut || setup::connect(&link, brightness).map(|connected| connected.display),
        duration,
        stop,
        &mut log::line,
        |time| {
            let _ = sensors.wait(0, Some(time));
        },
    );
    stop::finished();
    Ok(())
}

fn all_collectors(args: &Args) -> Vec<Box<dyn Collector>> {
    if args.fake {
        return vec![Box::new(Fake::new())];
    }
    let mut options = Options::default();
    options.gpu_power_watts = args.gpu_power;
    options.ping_target = args.ping.clone();
    default_collectors(&options)
}

fn preview(sensors: &Sensors, mut scene: Scene, file: &Path) -> io::Result<()> {
    thread::sleep(WARM_UP);
    let now = Instant::now();
    let snapshot = sensors.snapshot();
    if let Some(warning) = setup::missing_warning(&scene.missing(&snapshot)) {
        log::line(&warning);
    }
    scene.set_values(&snapshot, now);
    scene.render(now + ANIMATION);
    scene.frame().write_png(file)
}

fn run(sensors: &Sensors, mode: Mode) -> io::Result<()> {
    match mode {
        Mode::Live => {
            console::enable_ansi();
            let _screen = console::AltScreen::enter()?;
            let mut frames = 0u32;
            loop {
                thread::sleep(REFRESH);
                // After warm-up (hardware is open by then), then now and again.
                if frames % TRIM_EVERY == 2 {
                    console::trim_working_set();
                }
                frames = frames.wrapping_add(1);
                let table = format::table(&sensors.snapshot());
                let lines = match console::size() {
                    // One column spare: writing into the last one makes the console wrap.
                    Some((columns, rows)) => format::fit(&table, columns.saturating_sub(1), rows),
                    None => table,
                };
                draw(&lines)?;
            }
        }
        Mode::List => {
            thread::sleep(WARM_UP);
            let mut out = io::stdout().lock();
            for line in format::list(&sensors.snapshot()) {
                writeln!(out, "{line}")?;
            }
            out.flush()
        }
        Mode::Json => {
            thread::sleep(WARM_UP);
            let mut out = io::stdout().lock();
            serde_json::to_writer_pretty(&mut out, &sensors.snapshot())?;
            writeln!(out)?;
            out.flush()
        }
    }
}

/// No full clear, which flickers: `ESC[K` erases line leftovers, `ESC[J` what is below.
fn draw(lines: &[String]) -> io::Result<()> {
    let mut out = io::stdout().lock();
    write!(out, "\x1b[H")?;
    for (index, line) in lines.iter().enumerate() {
        // No newline after the last line: on a full screen it would scroll by one row.
        let end = if index + 1 < lines.len() { "\n" } else { "" };
        write!(out, "{line}\x1b[K{end}")?;
    }
    write!(out, "\x1b[J")?;
    out.flush()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn flags_win_over_the_config() {
        let config = Config {
            port: Some("COM9".into()),
            brightness: 50,
            ping: Some("a".into()),
            ..Config::default()
        };
        let with = |flags: &[&str]| {
            let flags = ["--theme", "x"].iter().chain(flags);
            let args = args::parse(flags.map(|&flag| flag.to_owned())).unwrap();
            with_flags(config.clone(), &args)
        };
        assert_eq!(with(&[]), config);
        let flags = ["--port", "COM3", "--brightness", "5", "--ping", "b"];
        let expected = Config {
            port: Some("COM3".into()),
            brightness: 5,
            ping: Some("b".into()),
            ..config.clone()
        };
        assert_eq!(with(&flags), expected);
        let expected = Config {
            off_when: OffWhen {
                sleep: false,
                locked: false,
                monitors_off: false,
            },
            pixel_shift: false,
            ..config.clone()
        };
        assert_eq!(with(&["--keep-on", "--no-shift"]), expected);
    }

    #[test]
    fn the_table_has_every_collector() {
        let names = |flags: &[&str]| -> Vec<&'static str> {
            let args = args::parse(flags.iter().map(|&flag| flag.to_owned())).unwrap();
            all_collectors(&args).iter().map(|c| c.name()).collect()
        };
        let everything = default_collectors(&Options::default());
        let everything: Vec<_> = everything.iter().map(|c| c.name()).collect();
        assert_eq!(names(&[]), everything);
        assert_eq!(names(&["--fake"]), ["fake"]);
    }
}
