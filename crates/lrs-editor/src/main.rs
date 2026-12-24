#![windows_subsystem = "windows"]

use std::process::ExitCode;

use lrs_editor::{Options, system, ui};

const USAGE: &str = "\
Usage: lil-rusty-screen-editor [--data <folder>] [--fake]

  --data <folder>  use this folder instead of %APPDATA%\\lil-rusty-screen
  --fake           use simulated sensors instead of real hardware";

fn main() -> ExitCode {
    let options = match Options::parse(std::env::args().skip(1)) {
        Ok(options) => options,
        Err(message) => {
            eprintln!("error: {message}\n\n{USAGE}");
            return ExitCode::from(2);
        }
    };
    let (sender, asked_to_show) = async_channel::unbounded();
    let is_first = system::first_instance(move || {
        let _ = sender.try_send(());
    });
    if is_first {
        gpui_kit::application()
            .with_assets(gpui_kit::assets::Assets)
            .run(move |cx| ui::open(options, asked_to_show, cx));
    }
    ExitCode::SUCCESS
}
