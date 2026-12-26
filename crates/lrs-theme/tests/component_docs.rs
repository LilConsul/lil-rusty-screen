//! Keeps `docs/components` true to the code. `just docs` writes the examples and tables of its pages and takes
//! the screenshots; what a parameter means is written by hand.

use std::collections::BTreeSet;
use std::fs;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use lrs_lcd::{Rect, Size};
use lrs_sensors::{Group, GroupKind, Kind, Snapshot};
use lrs_theme::{
    ANIMATION, Control, ElementKind, Frame, Lowest, Property, Scene, Theme, element_kinds,
    system_fonts,
};

const HEAD: &str = "name = \"T\"\nsize = [320, 480]\nbackground = \"#0c0e14\"\n";
const GIB: f64 = 1024.0 * 1024.0 * 1024.0;
/// Around what is drawn, in a screenshot.
const MARGIN: u16 = 16;
/// More pictures of an example: its name, the picture's name and the time after the first one.
const LATER: [(&str, &str, Duration); 2] = [
    (
        "carousel",
        "carousel-wipe",
        Duration::from_millis(5000 + 200),
    ),
    ("carousel", "carousel-second", Duration::from_secs(8)),
];

fn docs() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../docs/components")
}

fn read(path: &Path) -> String {
    let text = fs::read_to_string(path).unwrap_or_else(|err| panic!("{}: {err}", path.display()));
    text.replace("\r\n", "\n")
}

/// The names in a folder, without their extensions.
fn names(folder: &str) -> BTreeSet<String> {
    let entries = fs::read_dir(docs().join(folder)).unwrap();
    let name = |entry: fs::DirEntry| entry.path().file_stem().unwrap().to_str().unwrap().into();
    entries.map(|entry| name(entry.unwrap())).collect()
}

fn pages() -> Vec<(String, String)> {
    let kinds = element_kinds().iter().map(|kind| kind.key);
    let files = ["README", "common"].into_iter().chain(kinds);
    files
        .map(|name| (name.into(), read(&docs().join(format!("{name}.md")))))
        .collect()
}

/// The loads are what a trail needs to show a rise and a fall.
fn sample([cpu_load, gpu_load]: [f64; 2]) -> Snapshot {
    let mut cpu = Group::new("cpu", GroupKind::Cpu, "CPU");
    cpu.text("model", "Model", Some("Example CPU".into()));
    cpu.number("load/total", "Load", Kind::Load, Some(cpu_load));
    cpu.number("clock/effective", "Clock", Kind::Clock, Some(4350.0));
    let mut gpu = Group::new("gpu0", GroupKind::Gpu, "GPU");
    gpu.number("load/total", "Load", Kind::Load, Some(gpu_load));
    gpu.number("temp/core", "Temperature", Kind::Temperature, Some(61.0));
    let mut memory = Group::new("memory", GroupKind::Memory, "Memory");
    memory.number("load", "Load", Kind::Load, Some(62.0));
    for (id, size) in [("used", 9.9), ("cache", 3.2), ("total", 16.0)] {
        memory.number(id, id, Kind::Data, Some(size * GIB));
    }
    let mut system = Group::new("system", GroupKind::System, "System");
    system.number("uptime", "Uptime", Kind::Duration, Some(93_784.0));
    Snapshot {
        groups: vec![cpu, gpu, memory, system],
        diagnostics: vec![],
    }
}

fn scene(theme: Theme) -> Result<Scene, String> {
    let scene = Scene::new(theme, lrs_lcd::models()[0].info).map_err(|err| err.to_string())?;
    let missing = scene.missing(&sample([0.0; 2]));
    if missing.is_empty() {
        Ok(scene)
    } else {
        Err(format!("the sample has no {missing:?}"))
    }
}

/// What a table says about the values of a parameter.
fn values(control: Control) -> String {
    match control {
        Control::Template => "text with `{sensor}`".into(),
        Control::Sensor => "sensor id".into(),
        Control::Range => "`[from, to]`, each a number or a sensor id".into(),
        Control::Limit => "number or sensor id".into(),
        Control::Parts { at_least, at_most } => format!("{at_least} to {at_most} parts"),
        Control::Number { lowest, at_most } => match lowest {
            Lowest::Above(limit) => format!("number above {limit}, up to {at_most}"),
            Lowest::AtLeast(limit) => format!("number from {limit} to {at_most}"),
        },
        Control::Count { at_most } => format!("whole number up to {at_most}"),
        Control::Corners { at_most } => format!("number from 0 to {at_most}, or four of them"),
        Control::Color => "color".into(),
        Control::Choice(choices) => {
            let keys: Vec<_> = choices
                .iter()
                .map(|(key, _)| format!("`\"{key}\"`"))
                .collect();
            keys.join(", ")
        }
        Control::Image => "PNG file".into(),
        Control::Font => "font file".into(),
        Control::Position => "`[x, y]`".into(),
        Control::Size => "`[width, height]`".into(),
        Control::ImageSize => "`\"auto\"` or `[width, height]`".into(),
        Control::Pages { at_most } => format!("1 to {at_most} pages"),
        other => panic!("say here how the docs describe {other:?}"),
    }
}

/// A row of a table. What the parameter means is kept from the old table.
fn row(property: &Property, old: &str) -> String {
    let start = format!("| `{}` |", property.key);
    let meaning = old
        .lines()
        .find(|line| line.starts_with(&start))
        .and_then(|line| line.splitn(5, '|').nth(4))
        .map_or("", |rest| rest.trim().trim_end_matches('|').trim_end());
    let values = values(property.control);
    let default = property
        .default
        .map_or("required".into(), |default| format!("`{default}`"));
    format!("{start} {values} | {default} | {meaning} |\n")
}

/// `page` with other text under `heading`, which is added at the end if it is missing.
fn with_section(page: &str, heading: &str, text: &str) -> String {
    let heading = format!("\n## {heading}\n");
    let (before, after) = page.split_once(&heading).unwrap_or((page, ""));
    let rest = after.find("\n## ").map_or("", |at| &after[at..]);
    format!("{before}{heading}\n{text}{rest}")
}

/// A page with the example and the parameters as they are now.
fn updated(kind: &ElementKind, page: &str) -> String {
    let example = read(&docs().join(format!("examples/{}/theme.toml", kind.key)));
    let at = example.find("[[element]]").expect("an element");
    let example = format!("```toml\n{}\n```\n", example[at..].trim_end());
    let table: String = kind.properties.iter().map(|p| row(p, page)).collect();
    let table = format!("| Parameter | Values | Default | Meaning |\n|---|---|---|---|\n{table}");
    let page = with_section(page, "Example", &example);
    with_section(&page, "Parameters", &table)
}

/// The `toml` blocks of a page.
fn blocks(page: &str) -> impl Iterator<Item = &str> {
    page.split("```toml\n")
        .skip(1)
        .map(|rest| rest.split_once("```").expect("a block ends").0)
}

/// The files that a page links to or shows.
fn links(page: &str) -> impl Iterator<Item = &str> {
    page.split("](")
        .skip(1)
        .map(|rest| rest.split_once(')').expect("a link ends").0)
        .filter(|link| !link.starts_with("http"))
        .map(|link| link.split_once('#').map_or(link, |(file, _)| file))
        .filter(|file| !file.is_empty())
}

#[test]
fn pages_are_up_to_date() {
    for kind in element_kinds() {
        let page = read(&docs().join(format!("{}.md", kind.key)));
        assert!(
            updated(kind, &page) == page,
            "{}.md is out of date: run `just docs`",
            kind.key
        );
        for line in page.lines() {
            assert!(
                !line.ends_with("|  |"),
                "{}.md does not explain: {line}",
                kind.key
            );
        }
    }
}

#[test]
#[ignore = "writes the pages, see `just docs`"]
fn write_pages() {
    for kind in element_kinds() {
        let path = docs().join(format!("{}.md", kind.key));
        let page = if path.exists() {
            read(&path)
        } else {
            let (key, name) = (kind.key, kind.name);
            format!("# {name}\n\n![{name}](images/{key}.png)\n")
        };
        fs::write(&path, updated(kind, &page)).unwrap();
    }
}

#[test]
fn blocks_load_or_fail_as_they_say() {
    // Its folder has the picture that the blocks name.
    let folder = docs().join("examples/image");
    for (name, page) in pages() {
        for block in blocks(&page) {
            let text = if block.contains("[[element]]") && !block.contains("background =") {
                format!("{HEAD}{block}")
            } else {
                block.to_owned()
            };
            let result = Theme::parse(&text, &folder, &system_fonts())
                .map_err(|err| err.reason().to_owned())
                .and_then(scene);
            let expected = block.lines().next().unwrap().strip_prefix("# Error: ");
            assert_eq!(
                result.err().as_deref(),
                expected,
                "{name}.md, this block:\n{block}"
            );
        }
    }
}

#[test]
fn every_kind_is_in_the_gallery() {
    let gallery = read(&docs().join("README.md"));
    for kind in element_kinds() {
        for link in [
            format!("]({}.md)", kind.key),
            format!("](images/{}.png)", kind.key),
        ] {
            assert!(gallery.contains(&link), "the gallery has no {link}");
        }
    }
}

#[test]
fn links_and_screenshots_are_complete() {
    let mut linked = BTreeSet::new();
    for (name, page) in pages() {
        for file in links(&page) {
            assert!(docs().join(file).exists(), "{name}.md links to {file}");
            linked.insert(file.to_owned());
        }
    }
    let mut pictures = names("examples");
    for name in &pictures {
        let folder = docs().join("examples").join(name);
        scene(Theme::load(&folder, &system_fonts()).unwrap()).unwrap();
    }
    pictures.extend(LATER.map(|(_, picture, _)| picture.to_owned()));
    assert_eq!(names("images"), pictures, "run `just docs`");
    for picture in pictures {
        let file = format!("images/{picture}.png");
        assert!(linked.contains(&file), "no page shows {file}");
    }
}

/// The part of the frame that differs from its background, with a margin.
fn cut(frame: &Frame) -> Frame {
    let Size { width, height } = frame.size();
    let background = frame.pixel(0, 0);
    let drawn = (0..height)
        .flat_map(|y| (0..width).map(move |x| (x, y)))
        .filter(|&(x, y)| frame.pixel(x, y) != background);
    let [left, top, right, bottom] = drawn.fold([width, height, 0, 0], |around, (x, y)| {
        let [left, top, right, bottom] = around;
        [left.min(x), top.min(y), right.max(x + 1), bottom.max(y + 1)]
    });
    assert!(left < right, "nothing is drawn");
    let [x, y] = [left, top].map(|edge| edge.saturating_sub(MARGIN));
    let part = Rect {
        x,
        y,
        width: (right + MARGIN).min(width) - x,
        height: (bottom + MARGIN).min(height) - y,
    };
    let size = Size {
        width: part.width,
        height: part.height,
    };
    let mut cut = Frame::new(size, background);
    for row in 0..part.height {
        for column in 0..part.width {
            let [r, g, b] = frame.pixel(x + column, y + row);
            cut.blend(column.into(), row.into(), [r, g, b, 255]);
        }
    }
    cut
}

#[test]
#[ignore = "writes the screenshots, see `just docs`"]
fn take_screenshots() {
    let images = docs().join("images");
    fs::create_dir_all(&images).unwrap();
    for name in names("examples") {
        let folder = docs().join("examples").join(&name);
        let theme =
            Theme::load(&folder, &system_fonts()).unwrap_or_else(|err| panic!("{name}: {err}"));
        let mut scene = scene(theme).unwrap_or_else(|err| panic!("{name}: {err}"));
        let write = |scene: &Scene, picture: &str| {
            let file = images.join(format!("{picture}.png"));
            cut(scene.frame()).write_png(&file).unwrap();
        };

        // The second change is a sharp one, so that trails show.
        let started = Instant::now();
        scene.set_values(&sample([30.0, 80.0]), started);
        scene.render(started);
        let changed = started + ANIMATION;
        scene.render(changed);
        scene.set_values(&sample([72.0, 45.0]), changed);
        let shown = changed + ANIMATION;
        scene.render(shown);
        write(&scene, &name);

        for (_, picture, after) in LATER.iter().filter(|(example, ..)| *example == name) {
            // Step by step, as the monitor does: a carousel starts a wipe only when it is drawn.
            let end = started + *after;
            let mut now = shown;
            while now < end {
                now = (now + Duration::from_millis(20)).min(end);
                scene.render(now);
            }
            write(&scene, picture);
        }
    }
}
