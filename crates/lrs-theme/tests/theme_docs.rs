//! Keeps the galleries in `docs/themes` and the README true to the folder `themes`. `just docs` writes their tables and
//! takes the screenshots, with the same made-up values on every computer.

use std::collections::BTreeSet;
use std::fs;
use std::path::{Path, PathBuf};
use std::time::Instant;

use lrs_sensors::{Group, GroupKind, Kind, Snapshot};
use lrs_theme::{ANIMATION, Scene, Theme, system_fonts};

const GIB: f64 = 1024.0 * 1024.0 * 1024.0;
const MIB: f64 = 1024.0 * 1024.0;
const COLUMNS: usize = 3;

fn root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
}

fn docs() -> PathBuf {
    root().join("docs/themes")
}

/// A page with a table of all themes under a heading.
struct Gallery {
    file: &'static str,
    heading: &'static str,
    /// Where the folders `themes` and `images` are for this page.
    themes: &'static str,
    images: &'static str,
}

const GALLERIES: [Gallery; 2] = [
    Gallery {
        file: "docs/themes/README.md",
        heading: "\n## Gallery\n\n",
        themes: "../../themes",
        images: "images",
    },
    // crates.io shows it too, and there only whole addresses work.
    Gallery {
        file: "README.md",
        heading: "\n## Themes\n\n",
        themes: "https://github.com/LilConsul/lil-rusty-screen/blob/main/themes",
        images: "https://raw.githubusercontent.com/LilConsul/lil-rusty-screen/main/docs/themes/images",
    },
];

/// The themes by the names of their folders, the default one first.
fn themes() -> Vec<(String, Theme)> {
    let entries = fs::read_dir(root().join("themes")).unwrap();
    let mut themes: Vec<_> = entries
        .map(|entry| entry.unwrap().path())
        .filter(|path| path.is_dir())
        .map(|path| {
            let folder = path.file_name().unwrap().to_str().unwrap().to_owned();
            let theme =
                Theme::load(&path, &system_fonts()).unwrap_or_else(|err| panic!("{folder}: {err}"));
            (folder, theme)
        })
        .collect();
    themes.sort_by_key(|(folder, _)| (folder != "default", folder.clone()));
    themes
}

fn group(id: &str, kind: GroupKind, sensors: &[(&str, Kind, f64)]) -> Group {
    let mut group = Group::new(id, kind, id);
    for &(id, kind, value) in sensors {
        group.number(id, id, kind, Some(value));
    }
    group
}

/// A made-up computer. The ids of real disks and adapters are unique to one computer, so a theme of the
/// repository has these instead.
fn sample() -> Snapshot {
    let mut cpu = group(
        "cpu",
        GroupKind::Cpu,
        &[
            ("load/total", Kind::Load, 42.0),
            ("clock/effective", Kind::Clock, 4350.0),
        ],
    );
    for thread in 0..16 {
        let id = format!("load/thread{thread}");
        let load = f64::from(thread * 37 % 80 + 12);
        cpu.number(&id, &id, Kind::Load, Some(load));
    }
    let gpu = group(
        "gpu0",
        GroupKind::Gpu,
        &[
            ("load/total", Kind::Load, 67.0),
            ("temp/core", Kind::Temperature, 61.0),
            ("fan", Kind::Fan, 1450.0),
            ("power/limit_percent", Kind::Ratio, 58.0),
            ("clock/core", Kind::Clock, 2475.0),
            ("clock/memory", Kind::Clock, 10_500.0),
            ("memory/dedicated_used", Kind::Data, 5.4 * GIB),
            ("memory/dedicated_total", Kind::Data, 12.0 * GIB),
            ("memory/shared_used", Kind::Data, 182.0 * MIB),
        ],
    );
    let memory = group(
        "memory",
        GroupKind::Memory,
        &[
            ("load", Kind::Load, 62.0),
            ("used", Kind::Data, 9.9 * GIB),
            ("cache", Kind::Data, 3.2 * GIB),
            ("total", Kind::Data, 16.0 * GIB),
            ("commit/used", Kind::Data, 18.0 * GIB),
            ("commit/limit", Kind::Data, 32.0 * GIB),
        ],
    );
    let disk = |id, temperature, read, write| {
        let sensors = [
            ("active", Kind::Load, 12.0),
            ("temp", Kind::Temperature, temperature),
            ("read", Kind::Throughput, read * MIB),
            ("write", Kind::Throughput, write * MIB),
        ];
        group(id, GroupKind::Disk, &sensors)
    };
    let volume = |id, free, usage| {
        let sensors = [
            ("free", Kind::Data, free * GIB),
            ("usage", Kind::Ratio, usage),
        ];
        group(id, GroupKind::Volume, &sensors)
    };
    let mut network = group(
        "net:adapter",
        GroupKind::Network,
        &[
            ("down", Kind::Throughput, 8.4 * MIB),
            ("up", Kind::Throughput, 2.1 * MIB),
            ("received", Kind::Data, 32.5 * GIB),
            ("sent", Kind::Data, 4.8 * GIB),
        ],
    );
    // An address that is reserved for documentation.
    network.text("ip/v4", "IPv4", Some("192.0.2.10".into()));
    let system = group(
        "system",
        GroupKind::System,
        &[
            ("uptime", Kind::Duration, 93_784.0),
            ("processes", Kind::Count, 248.0),
            ("threads", Kind::Count, 3920.0),
        ],
    );
    let mut processes = Group::new("processes", GroupKind::Processes, "Processes");
    for (place, name, load, used) in [
        (1, "game.exe", 24.0, 4.2),
        (2, "browser.exe", 6.5, 1.8),
        (3, "music.exe", 1.2, 0.4),
    ] {
        for top in ["top_cpu", "top_ram"] {
            processes.text(&format!("{top}/{place}/name"), "Name", Some(name.into()));
        }
        let id = format!("top_cpu/{place}/load");
        processes.number(&id, "Load", Kind::Load, Some(load));
        let id = format!("top_ram/{place}/used");
        processes.number(&id, "Memory", Kind::Data, Some(used * GIB));
    }
    Snapshot {
        groups: vec![
            cpu,
            gpu,
            memory,
            disk("disk:system", 42.0, 35.0, 12.0),
            disk("disk:data", 38.0, 4.0, 0.5),
            volume("vol:c", 174.0, 63.0),
            volume("vol:d", 796.0, 57.0),
            network,
            system,
            processes,
        ],
        diagnostics: vec![],
    }
}

impl Gallery {
    fn text(&self) -> String {
        let text = fs::read_to_string(root().join(self.file)).unwrap();
        text.replace("\r\n", "\n")
    }

    /// The page with a table of the themes there are now. The text after the table stays.
    fn updated(&self) -> String {
        let text = self.text();
        let (before, after) = text.split_once(self.heading).expect("a gallery");
        let rest = after.find("\n\n").map_or("", |at| &after[at + 1..]);
        let themes = themes();
        let mut table = String::new();
        for (index, row) in themes.chunks(COLUMNS).enumerate() {
            let line = |cell: &dyn Fn(&(String, Theme)) -> String| {
                let cells: String = row.iter().map(|theme| cell(theme) + " |").collect();
                let empty = "  |".repeat(COLUMNS.min(themes.len()) - row.len());
                format!("|{cells}{empty}\n")
            };
            table += &line(&|(folder, theme)| {
                format!(" [{}]({}/{folder}/theme.toml)", theme.name, self.themes)
            });
            if index == 0 {
                table += &format!("|{}\n", "---|".repeat(row.len()));
            }
            table += &line(&|(folder, theme)| {
                format!(" ![{}]({}/{folder}.png)", theme.name, self.images)
            });
        }
        format!("{before}{}{table}{rest}", self.heading)
    }
}

#[test]
fn galleries_are_up_to_date() {
    for gallery in &GALLERIES {
        assert!(gallery.updated() == gallery.text(), "run `just docs`");
    }
    let folders: BTreeSet<_> = themes()
        .into_iter()
        .map(|(folder, _)| format!("{folder}.png"))
        .collect();
    let images = fs::read_dir(docs().join("images")).unwrap();
    let images: BTreeSet<_> = images
        .map(|entry| entry.unwrap().file_name().into_string().unwrap())
        .collect();
    assert_eq!(images, folders, "run `just docs`");
}

/// Also keeps ids of somebody's own disks and adapters out of the repository.
#[test]
fn themes_use_only_sensors_of_the_sample() {
    for (folder, theme) in themes() {
        let scene = Scene::new(theme, lrs_lcd::models()[0].info).unwrap();
        let missing = scene.missing(&sample());
        assert!(
            missing.is_empty(),
            "{folder}: the sample has no {missing:?}"
        );
    }
}

#[test]
#[ignore = "writes the galleries, see `just docs`"]
fn write_galleries() {
    for gallery in &GALLERIES {
        fs::write(root().join(gallery.file), gallery.updated()).unwrap();
    }
}

#[test]
#[ignore = "writes the screenshots, see `just docs`"]
fn take_screenshots() {
    let images = docs().join("images");
    // Without the pictures of themes that are gone.
    if images.exists() {
        fs::remove_dir_all(&images).unwrap();
    }
    fs::create_dir_all(&images).unwrap();
    for (folder, theme) in themes() {
        let mut scene = Scene::new(theme, lrs_lcd::models()[0].info).unwrap();
        let now = Instant::now();
        scene.set_values(&sample(), now);
        scene.render(now);
        scene.render(now + ANIMATION);
        let file = images.join(format!("{folder}.png"));
        scene.frame().write_png(&file).unwrap();
    }
}
