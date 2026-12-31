//! Keeps the galleries in `docs/themes` and the README true to the folder `themes`. `just docs` writes their tables and
//! takes the screenshots, with the same made-up values on every computer.

mod sample;

use std::collections::BTreeSet;
use std::fs;
use std::path::{Path, PathBuf};
use std::time::Instant;

use lrs_theme::{ANIMATION, Scene, Theme, system_fonts};
use sample::sample;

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
