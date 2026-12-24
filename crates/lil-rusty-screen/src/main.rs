mod args;
mod console;
mod dark;
mod format;
mod refresh;
mod session;
mod show;
mod stop;

use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::thread;
use std::time::{Duration, Instant, SystemTime};

use lrs_lcd::{Display, Model, Size};
use lrs_sensors::collectors::fake::Fake;
use lrs_sensors::{Collector, Options, Sensors, Snapshot, default_collectors, only_for};
use lrs_theme::{ANIMATION, Scene, Theme};

use args::{Args, DisplayArgs, Mode, Task};
use show::{Shift, Show};

/// Rates need two samples, and the slowest such collector (`processes`) samples every 2 s.
const WARM_UP: Duration = Duration::from_secs(3);
const REFRESH: Duration = Duration::from_secs(1);
const RECONNECT: Duration = Duration::from_secs(2);
const SHIFT_EVERY: Duration = Duration::from_secs(3 * 60);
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
                folder,
                preview,
                keep_on,
                no_shift,
            } => {
                let shift = (!no_shift).then(first_shift);
                show_theme(&args, display, folder, preview.as_deref(), *keep_on, shift)
            }
            Task::Refresh(duration) => refresh_display(display, *duration),
        },
        None => match run(&Sensors::start(collectors(&args, None)), args.mode) {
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

fn show_theme(
    args: &Args,
    display: &DisplayArgs,
    folder: &Path,
    preview_file: Option<&Path>,
    keep_on: bool,
    shift: Option<Shift>,
) -> Result<(), String> {
    let (model, scene) = load_scene(folder)?;
    let sensors = Sensors::start(collectors(args, Some(&scene)));
    if let Some(file) = preview_file {
        return preview(&sensors, scene, file).map_err(|err| format!("{}: {err}", file.display()));
    }

    let landscape = scene.landscape();
    let stop = stop::install(sensors.waker());
    Show {
        sensors: &sensors,
        scene,
        connect: &mut || connect(model, display, landscape),
        stop,
        dark: session::watch(keep_on),
        shift,
        log: &mut log,
        retry: RECONNECT,
    }
    .run();
    stop::finished();
    Ok(())
}

/// Starts by the clock: a fixed start would favor the same few places on a PC restarted daily.
fn first_shift() -> Shift {
    let now = SystemTime::now()
        .duration_since(SystemTime::UNIX_EPOCH)
        .unwrap_or_default();
    Shift {
        every: SHIFT_EVERY,
        step: now.as_secs() / SHIFT_EVERY.as_secs(),
    }
}

fn refresh_display(args: &DisplayArgs, duration: Duration) -> Result<(), String> {
    let models = lrs_lcd::models();
    let model = models
        .iter()
        .find(|model| matches!(model.find(), Ok(Some(_))))
        .unwrap_or(&models[0]);
    let display = connect(model, args, false).map_err(|err| match err.kind() {
        io::ErrorKind::NotFound => "display not found: is it plugged in?".into(),
        _ => show::describe(&err),
    })?;
    // Without collectors, only a stop ends a wait early.
    let sensors = Sensors::start(Vec::new());
    let stop = stop::install(sensors.waker());
    log(&format!(
        "cycling colors for {} min, press Ctrl+C to stop",
        duration.as_secs() / 60
    ));
    refresh::run(
        display,
        &mut || connect(model, args, false),
        duration,
        stop,
        &mut log,
        |time| {
            let _ = sensors.wait(0, Some(time));
        },
    );
    stop::finished();
    Ok(())
}

/// Unlike `eprintln!`, does not panic when stderr is closed.
fn log(message: &str) {
    let _ = writeln!(io::stderr(), "{message}");
}

fn connect(model: &Model, args: &DisplayArgs, landscape: bool) -> io::Result<Box<dyn Display>> {
    let port = match &args.port {
        Some(port) => port.clone(),
        None => model.find()?.ok_or(io::ErrorKind::NotFound)?,
    };
    let mut display = model
        .open(&port, landscape)
        .map_err(|err| explain_busy(err, &port))?;
    display.set_brightness(args.brightness)?;
    display.set_screen(true)?;
    Ok(display)
}

fn explain_busy(error: io::Error, port: &str) -> io::Error {
    match error.kind() {
        kind @ io::ErrorKind::PermissionDenied => io::Error::new(
            kind,
            format!("{port} is used by another program; another monitor may be running"),
        ),
        _ => error,
    }
}

fn collectors(args: &Args, scene: Option<&Scene>) -> Vec<Box<dyn Collector>> {
    if args.fake {
        return vec![Box::new(Fake::new())];
    }
    let mut options = Options::default();
    options.gpu_power_watts = args.gpu_power;
    options.ping_target = args.ping.clone();
    let all = default_collectors(&options);
    match scene {
        Some(scene) => only_for(all, scene.sensors()),
        None => all,
    }
}

fn load_scene(folder: &Path) -> Result<(&'static Model, Scene), String> {
    let theme = Theme::load(folder, &system_fonts()).map_err(|err| err.to_string())?;
    let model = choose(
        lrs_lcd::models(),
        theme.size,
        |model| model.info.size,
        |model| matches!(model.find(), Ok(Some(_))),
    )?;
    let scene = Scene::new(theme, model.info).map_err(|err| err.to_string())?;
    Ok((model, scene))
}

fn system_fonts() -> PathBuf {
    let windows = std::env::var_os("WINDIR").unwrap_or_else(|| "C:\\Windows".into());
    Path::new(&windows).join("Fonts")
}

/// The first connected model that the theme fits, else the first that it fits.
fn choose<T>(
    models: &[T],
    theme: Size,
    size: impl Fn(&T) -> Size,
    connected: impl Fn(&T) -> bool,
) -> Result<&T, String> {
    let turned = Size {
        width: theme.height,
        height: theme.width,
    };
    let mut fitting = models
        .iter()
        .filter(|model| [theme, turned].contains(&size(model)));
    let first = fitting.clone().next();
    fitting
        .find(|model| connected(model))
        .or(first)
        .ok_or_else(|| {
            let name = |size: Size| format!("{}x{}", size.width, size.height);
            let mut supported: Vec<_> = models.iter().map(|model| name(size(model))).collect();
            supported.dedup();
            format!(
                "the theme is {}, but the supported displays are {}",
                name(theme),
                supported.join(", ")
            )
        })
}

fn preview(sensors: &Sensors, mut scene: Scene, file: &Path) -> io::Result<()> {
    thread::sleep(WARM_UP);
    let now = Instant::now();
    let snapshot = sensors.snapshot();
    warn_missing(&scene, &snapshot, &mut log);
    scene.set_values(&snapshot, now);
    scene.render(now + ANIMATION);
    scene.frame().write_png(file)
}

fn warn_missing(scene: &Scene, snapshot: &Snapshot, log: &mut dyn FnMut(&str)) {
    let missing = scene.missing(snapshot);
    if !missing.is_empty() {
        log(&format!("warning: no such sensor: {}", missing.join(", ")));
    }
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

    fn default_theme() -> Scene {
        let theme = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../themes/default");
        let theme = Theme::load(&theme, &system_fonts()).unwrap();
        Scene::new(theme, lrs_lcd::models()[0].info).unwrap()
    }

    #[test]
    fn default_theme_loads() {
        assert!(!default_theme().landscape());
    }

    #[test]
    fn default_theme_needs_three_collectors() {
        let names = |flags: &[&str], scene: Option<&Scene>| -> Vec<&'static str> {
            let args = args::parse(flags.iter().map(|&flag| flag.to_owned())).unwrap();
            collectors(&args, scene).iter().map(|c| c.name()).collect()
        };
        let scene = default_theme();
        assert_eq!(names(&["--fake"], Some(&scene)), ["fake"]);
        let everything = default_collectors(&Options::default());
        let everything: Vec<_> = everything.iter().map(|c| c.name()).collect();
        assert_eq!(names(&[], None), everything);
        assert_eq!(names(&[], Some(&scene)), ["cpu", "memory", "gpu"]);
    }

    #[test]
    fn missing_sensors_are_one_warning() {
        let mut messages = Vec::new();
        warn_missing(&default_theme(), &Snapshot::default(), &mut |message| {
            messages.push(message.to_owned());
        });
        let [message] = &messages[..] else {
            panic!("{messages:?}");
        };
        assert!(message.contains("cpu/load/total") && message.contains("memory/total"));
    }

    #[test]
    fn busy_port_is_named() {
        let error = explain_busy(io::ErrorKind::PermissionDenied.into(), "COM7");
        assert_eq!(
            error.to_string(),
            "COM7 is used by another program; another monitor may be running"
        );
        let other = explain_busy(io::ErrorKind::TimedOut.into(), "COM7");
        assert_eq!(other.kind(), io::ErrorKind::TimedOut);
    }

    #[test]
    fn model_choice() {
        let size = |width, height| Size { width, height };
        let models = [
            (size(100, 200), true),
            (size(320, 480), false),
            (size(320, 480), true),
        ];
        let chosen = |models: &[(Size, bool)], theme| {
            choose(models, theme, |model| model.0, |model| model.1).copied()
        };
        assert_eq!(chosen(&models, size(320, 480)), Ok(models[2]));
        assert_eq!(chosen(&models, size(480, 320)), Ok(models[2]));
        assert_eq!(chosen(&models[..2], size(320, 480)), Ok(models[1]));
        assert_eq!(
            chosen(&models, size(10, 20)).unwrap_err(),
            "the theme is 10x20, but the supported displays are 100x200, 320x480"
        );
    }
}
