//! Takes the screenshots of the editor in `docs/`, for `just screenshots`.
//!
//! The window is never shown. It works on copies of `themes/` with made-up sensors, away from the user's
//! settings, the monitor and GitHub.

#[path = "../../lrs-theme/tests/sample/mod.rs"]
mod sample;

use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::time::Duration;
use std::{fs, io, thread};

use gpui_kit::component::TitleBar;
use gpui_kit::prelude::*;
use gpui_kit::test::{TestEventExt, TestWindowExt};
use gpui_kit::{
    AnyWindowHandle, AsyncApp, Bounds, Pixels, Size, WindowBounds, WindowOptions, point, px, size,
};
use image::RgbaImage;
use lrs_control::{DisplayStatus, Paths, Source, Status};
use lrs_editor::monitor::link::{Connection, News};
use lrs_editor::ui::window::EditorWindow;
use lrs_editor::ui::{self, state};
use lrs_sensors::Snapshot;

/// That of a new window.
const SIZE: Size<Pixels> = size(px(1180.0), px(860.0));
const THEME: &str = "crimson-hour";
const PAUSE: Duration = Duration::from_millis(300);
/// So many equal pictures in a row mean that nothing is loading or moving any more.
const EQUAL: usize = 4;
const LONGEST: Duration = Duration::from_secs(60);

fn main() -> ExitCode {
    let data = std::env::temp_dir().join(format!("lrs-screenshots-{}", std::process::id()));
    let paths = Paths::at(&data);
    if let Err(error) = prepare(&paths) {
        return finish(&data, Err(format!("{}: {error}", data.display())));
    }
    let late = data.clone();
    thread::spawn(move || {
        thread::sleep(LONGEST);
        let _ = finish(&late, Err("the window did not come to rest".into()));
        std::process::exit(1);
    });
    gpui_kit::application()
        .with_assets(ui::icons::Icons)
        .run(move |cx| {
            cx.spawn(async move |cx| {
                let is_done = finish(&data, take(paths, cx).await) == ExitCode::SUCCESS;
                std::process::exit(i32::from(!is_done));
            })
            .detach();
        });
    ExitCode::SUCCESS
}

fn root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
}

fn prepare(paths: &Paths) -> io::Result<()> {
    copy(&root().join("themes"), &paths.themes())?;
    fs::write(paths.config(), format!("theme = \"{THEME}\"\n"))
}

fn copy(from: &Path, to: &Path) -> io::Result<()> {
    fs::create_dir_all(to)?;
    for entry in fs::read_dir(from)? {
        let entry = entry?;
        let target = to.join(entry.file_name());
        if entry.file_type()?.is_dir() {
            copy(&entry.path(), &target)?;
        } else {
            fs::copy(entry.path(), target)?;
        }
    }
    Ok(())
}

fn finish(data: &Path, result: Result<(), String>) -> ExitCode {
    let _ = fs::remove_dir_all(data);
    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("error: {error}");
            ExitCode::FAILURE
        }
    }
}

async fn take(paths: Paths, cx: &mut AsyncApp) -> Result<(), String> {
    let opened = cx.update(|cx| {
        ui::init(cx);
        rust_i18n::set_locale("en");
        let bounds = Bounds::new(point(px(0.0), px(0.0)), SIZE);
        let options = WindowOptions {
            window_bounds: Some(WindowBounds::Windowed(bounds)),
            focus: false,
            show: false,
            ..TitleBar::window_options()
        };
        let theme = state::open_active(&paths);
        gpui_kit::open_window(options, cx, move |window, cx| {
            let view = cx.new(|cx| EditorWindow::new(theme, window, cx));
            let state = view.read(cx).state().clone();
            state.update(cx, |state, cx| {
                state.use_files(paths);
                state.set_values(named(sample::sample()), Vec::new(), cx);
                state.set_news(up_to_date(), cx);
            });
            view
        })
    });
    let (window, _) = opened
        .await
        .map_err(|error| format!("no window: {error:#}"))?;
    let scale = cx
        .update_window(window, |_, window, _| window.scale_factor())
        .map_err(|error| error.to_string())?;
    if scale != 1.0 {
        return Err("set the scale of the display to 100 %".into());
    }
    // Windows chooses the size of a window that was never shown.
    cx.update_window(window, |_, window, _| window.resize(SIZE))
        .map_err(|error| error.to_string())?;
    save(window, "editor.png", cx).await?;
    cx.update_window(window, |_, window, cx| window.click("page-themes", cx))
        .map_err(|error| error.to_string())?;
    save(window, "editor-themes.png", cx).await
}

/// From a monitor whose display shows the open theme.
fn up_to_date() -> News {
    News {
        connection: Connection::Connected(Status {
            display: DisplayStatus::Connected {
                model: lrs_lcd::models()[0].name.into(),
                port: "COM3".into(),
            },
            source: Source::Saved {
                theme: THEME.into(),
            },
            wanted: 1,
            shown: Some(1),
            problems: Vec::new(),
        }),
        sent: None,
    }
}

/// With names for people instead of ids.
fn named(mut snapshot: Snapshot) -> Snapshot {
    for group in &mut snapshot.groups {
        let name = match &*group.id {
            "cpu" => "Processor",
            "gpu0" => "Graphics card",
            "memory" => "Memory",
            "disk:system" => "System disk",
            "disk:data" => "Second disk",
            "vol:c" => "Local disk (C:)",
            "vol:d" => "Local disk (D:)",
            "net:adapter" => "Network",
            "system" => "System",
            "processes" => "Processes",
            _ => continue,
        };
        group.name = name.into();
    }
    snapshot
}

async fn save(window: AnyWindowHandle, name: &str, cx: &mut AsyncApp) -> Result<(), String> {
    let mut last = RgbaImage::new(0, 0);
    let mut equal = 1;
    while equal < EQUAL {
        cx.background_executor().timer(PAUSE).await;
        let picture = cx
            .update_window(window, |_, window, cx| {
                // The mouse of the user may be over the hidden window.
                window.pointer_move(point(px(-1.0), px(-1.0)), None, cx);
                window.render_frame(cx);
                window.render_to_image()
            })
            .flatten()
            .map_err(|error| format!("no picture: {error:#}"))?;
        equal = if picture == last { equal + 1 } else { 1 };
        last = picture;
    }
    let taken = [last.width(), last.height()].map(|side| px(side as f32));
    if taken != [SIZE.width, SIZE.height] {
        return Err(format!("the window is {} x {}", taken[0], taken[1]));
    }
    let file = root().join("docs").join(name);
    last.save(&file)
        .map_err(|error| format!("{}: {error}", file.display()))?;
    println!("docs/{name}: {} x {}", last.width(), last.height());
    Ok(())
}
