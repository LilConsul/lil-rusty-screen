//! Sends one command to the running monitor, to try the channel by hand.

use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::sync::mpsc::{self, Receiver};
use std::time::{Duration, Instant};
use std::{fs, io};

use lrs_control::{Client, Command, Event, Paths};

const USAGE: &str = "\
Usage: channel [--data <folder>] <command>

  status                print every status until Enter
  draft <theme folder>  show this theme until Enter
  redraw                send every pixel again
  stop                  end the monitor";

type Result<T> = std::result::Result<T, Box<dyn std::error::Error>>;

fn main() -> ExitCode {
    match run() {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("{error}");
            ExitCode::FAILURE
        }
    }
}

fn run() -> Result<()> {
    let mut args: Vec<_> = std::env::args().skip(1).collect();
    let paths = match args.first().map(String::as_str) {
        Some("--data") if args.len() > 1 => Paths::at(args.drain(..2).nth(1).unwrap_or_default()),
        _ => Paths::user()?,
    };
    match &args.iter().map(String::as_str).collect::<Vec<_>>()[..] {
        ["status"] => status(&paths),
        ["draft", folder] => draft(&paths, Path::new(folder)),
        ["redraw"] => redraw(&paths),
        ["stop"] => stop(&paths),
        _ => Err(USAGE.into()),
    }
}

fn status(paths: &Paths) -> Result<()> {
    let (_client, _) = Client::connect(&paths.pipe()?, |event| match event {
        Event::Status(status) => match serde_json::to_string(&status) {
            Ok(line) => println!("{line}"),
            Err(error) => println!("{error}"),
        },
        Event::Closed => println!("the monitor is gone"),
    })?;
    wait_for_enter()
}

fn draft(paths: &Paths, folder: &Path) -> Result<()> {
    let folder: PathBuf = std::path::absolute(folder)?;
    let text = fs::read_to_string(folder.join("theme.toml"))?;
    show(paths, &Command::ShowDraft { text, folder }, wait_for_enter)
}

fn redraw(paths: &Paths) -> Result<()> {
    show(paths, &Command::Redraw, || Ok(()))
}

/// Tells how long the command took until all its pixels were on the display.
fn show(paths: &Paths, command: &Command, then: impl FnOnce() -> Result<()>) -> Result<()> {
    let (sender, events) = mpsc::channel();
    let on_event = move |event| {
        let _ = sender.send(event);
    };
    let (client, _) = Client::connect(&paths.pipe()?, on_event)?;
    let started = Instant::now();
    let number = client.request(command)?;
    wait_until_shown(&events, number)?;
    println!("on the display after {} ms", started.elapsed().as_millis());
    then()
}

fn wait_until_shown(events: &Receiver<Event>, number: u64) -> Result<()> {
    loop {
        match events.recv_timeout(Duration::from_secs(10))? {
            Event::Status(status) if status.shown >= Some(number) => return Ok(()),
            Event::Status(_) => {}
            Event::Closed => return Err("the monitor is gone".into()),
        }
    }
}

fn stop(paths: &Paths) -> Result<()> {
    let (client, _) = Client::connect(&paths.pipe()?, |_| {})?;
    client.request(&Command::Stop)?;
    match client.wait_for_exit(Duration::from_secs(10)) {
        true => Ok(()),
        false => Err("the monitor still runs".into()),
    }
}

fn wait_for_enter() -> Result<()> {
    io::stdin().read_line(&mut String::new())?;
    Ok(())
}
