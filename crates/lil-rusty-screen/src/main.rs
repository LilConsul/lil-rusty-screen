mod args;
mod console;
mod format;

use std::io::{self, Write};
use std::process::ExitCode;
use std::thread;
use std::time::Duration;

use lrs_sensors::collectors::fake::Fake;
use lrs_sensors::{Collector, Options, Sensors, default_collectors};

use args::Mode;

/// Rates need two samples, and the slowest such collector (`processes`) samples every 2 s.
const WARM_UP: Duration = Duration::from_secs(3);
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

    let collectors: Vec<Box<dyn Collector>> = if args.fake {
        vec![Box::new(Fake::new())]
    } else {
        let mut options = Options::default();
        options.gpu_power_watts = args.gpu_power;
        options.ping_target = args.ping.clone();
        default_collectors(&options)
    };
    let sensors = Sensors::start(collectors);

    match run(&sensors, args.mode) {
        Ok(()) => ExitCode::SUCCESS,
        // A closed pipe (`| head`) is a normal way to stop.
        Err(err) if err.kind() == io::ErrorKind::BrokenPipe => ExitCode::SUCCESS,
        Err(err) => {
            eprintln!("error: {err}");
            ExitCode::FAILURE
        }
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
