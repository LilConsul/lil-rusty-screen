//! The folders of the themes.

use std::path::{Path, PathBuf};
use std::time::{Instant, SystemTime};
use std::{fs, io};

use lrs_control::Paths;
use lrs_lcd::Size;
use lrs_sensors::Snapshot;
use lrs_theme::{ANIMATION, About, Frame, Scene, Theme, ThemeError, system_fonts};
use toml_edit::{Array, DocumentMut, TomlError};

use crate::storage::files;
use crate::storage::gallery::ORIGIN;
use crate::theme::document::{Form, put};

pub const FILE: &str = "theme.toml";
const BACKGROUND: &str = "#000000";
/// Enough for a name, and short enough for a path.
const LONGEST: usize = 60;

/// Changes when a file of the theme does.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Stamp(Vec<(PathBuf, u64, Option<SystemTime>)>);

pub struct Drawn {
    pub name: String,
    pub size: Size,
    pub about: About,
    /// `None` if no known display has this size.
    pub frame: Option<Frame>,
}

/// The names of all folders with a theme.
pub fn scan(paths: &Paths) -> Vec<(String, Stamp)> {
    let folders = fs::read_dir(paths.themes()).into_iter().flatten().flatten();
    let mut themes: Vec<_> = folders
        .filter(|entry| entry.path().join(FILE).is_file())
        .filter_map(|entry| {
            let name = entry.file_name().into_string().ok()?;
            Some((name, stamp(&entry.path())))
        })
        .collect();
    themes.sort_by_cached_key(|(name, _)| name.to_lowercase());
    themes
}

/// The folder and the name of each theme, sorted by name. Nothing is loaded, so one that is broken
/// is there too.
pub fn names(paths: &Paths) -> Vec<(String, String)> {
    let name = |folder: &str| {
        let text = fs::read_to_string(paths.theme(folder).join(FILE)).ok()?;
        let theme: DocumentMut = Form::split(&text).1.parse().ok()?;
        theme.get("name")?.as_str().map(str::to_owned)
    };
    let mut names: Vec<_> = scan(paths)
        .into_iter()
        .map(|(folder, _)| {
            let name = name(&folder).unwrap_or_else(|| folder.clone());
            (folder, name)
        })
        .collect();
    names.sort_by_cached_key(|(_, name)| name.to_lowercase());
    names
}

fn stamp(folder: &Path) -> Stamp {
    let mut files = Vec::new();
    // What cannot be read now is seen later.
    let _ = visit(folder, &mut |file, data| {
        files.push((file.to_owned(), data.len(), data.modified().ok()));
        Ok(())
    });
    files.sort();
    Stamp(files)
}

/// Calls `then` with every file in `folder` and the folders in it, but does not follow links.
pub(super) fn visit(
    folder: &Path,
    then: &mut impl FnMut(&Path, fs::Metadata) -> io::Result<()>,
) -> io::Result<()> {
    for entry in fs::read_dir(folder)? {
        let entry = entry?;
        let data = entry.metadata()?;
        if data.is_dir() {
            visit(&entry.path(), then)?;
        } else {
            then(&entry.path(), data)?;
        }
    }
    Ok(())
}

/// The theme at rest, with these values; or the file in `folder`, the line and the reason.
pub fn draw(folder: &Path, snapshot: &Snapshot) -> Result<Drawn, String> {
    let problem = |error: ThemeError| {
        let file = error.file().strip_prefix(folder).unwrap_or(error.file());
        let line = error.line().map(|line| format!(":{line}"));
        let line = line.unwrap_or_default();
        format!("{}{line}: {}", file.display(), error.reason())
    };
    let theme = Theme::load(folder, &system_fonts()).map_err(problem)?;
    let (name, size, about) = (theme.name.clone(), theme.size, theme.about.clone());
    let mut models = lrs_lcd::models().iter();
    let frame = match models.find(|model| model.info.fits(size)) {
        Some(model) => {
            let mut scene = Scene::new(theme, model.info).map_err(problem)?;
            let now = Instant::now();
            scene.set_values(snapshot, now);
            scene.render(now + ANIMATION);
            Some(scene.frame().clone())
        }
        None => None,
    };
    Ok(Drawn {
        name,
        size,
        about,
        frame,
    })
}

/// Returns the name of the new folder.
pub fn create(paths: &Paths, name: &str, size: Size) -> Result<String, String> {
    let mut theme = DocumentMut::new();
    let size: Array = [size.width, size.height]
        .map(i64::from)
        .into_iter()
        .collect();
    theme["name"] = toml_edit::value(name);
    theme["size"] = toml_edit::value(size);
    theme["background"] = toml_edit::value(BACKGROUND);
    new_folder(paths, name, |folder| {
        fs::write(folder.join(FILE), theme.to_string())
    })
}

/// Copies all files of the theme in `folder`, but not where it is from, and returns the name of the new folder.
pub fn duplicate(paths: &Paths, folder: &str, name: &str) -> Result<String, String> {
    let from = paths.theme(folder);
    let text = renamed(&from, name)?;
    new_folder(paths, name, |to| {
        visit(&from, &mut |file, _| {
            let inside = file.strip_prefix(&from).expect("the file is in the folder");
            if inside == Path::new(ORIGIN) {
                return Ok(());
            }
            let copy = to.join(inside);
            if let Some(parent) = copy.parent() {
                fs::create_dir_all(parent)?;
            }
            fs::copy(file, copy).map(|_| ())
        })?;
        files::replace(&to.join(FILE), text.as_bytes())
    })
}

/// Changes only the name inside the theme and returns its new text.
pub fn rename(folder: &Path, name: &str) -> Result<String, String> {
    let text = renamed(folder, name)?;
    let file = folder.join(FILE);
    files::replace(&file, text.as_bytes())
        .map_err(|error| format!("{}: {error}", file.display()))?;
    Ok(text)
}

/// The text of the theme with another name.
fn renamed(folder: &Path, name: &str) -> Result<String, String> {
    let file = folder.join(FILE);
    let problem = |error: String| format!("{}: {error}", file.display());
    let text = fs::read_to_string(&file).map_err(|error| problem(error.to_string()))?;
    let (form, unmarked) = Form::split(&text);
    let mut theme: DocumentMut = unmarked
        .parse()
        .map_err(|error: TomlError| problem(error.to_string()))?;
    put(theme.as_table_mut(), "name", name.into());
    Ok(form.apply(theme.to_string()))
}

/// Makes a folder for `name` and fills it, or leaves nothing.
pub(super) fn new_folder(
    paths: &Paths,
    name: &str,
    fill: impl FnOnce(&Path) -> io::Result<()>,
) -> Result<String, String> {
    let start = folder_name(name);
    let mut folder = start.clone();
    let mut number = 1;
    let problem = |folder: &str, error| format!("{}: {error}", paths.theme(folder).display());
    // Another program may take the name at this moment, so no `exists` before.
    while let Err(error) = fs::create_dir(paths.theme(&folder)) {
        if error.kind() != io::ErrorKind::AlreadyExists {
            return Err(problem(&folder, error));
        }
        number += 1;
        folder = format!("{start}-{number}");
    }
    let path = paths.theme(&folder);
    match fill(&path) {
        Ok(()) => Ok(folder),
        Err(error) => {
            let _ = fs::remove_dir_all(&path);
            Err(problem(&folder, error))
        }
    }
}

/// `name` as a folder that Windows accepts.
fn folder_name(name: &str) -> String {
    let name = name.to_lowercase();
    let words = name.split(|c: char| !c.is_alphanumeric());
    let words: Vec<_> = words.filter(|word| !word.is_empty()).collect();
    let folder: String = words.join("-").chars().take(LONGEST).collect();
    let folder = folder.trim_end_matches('-');
    // Devices, also with these digits.
    let is_port = ["com", "lpt"].iter().any(|port| {
        let number = folder.strip_prefix(port).unwrap_or_default();
        number.chars().count() == 1 && number.contains(|c: char| c.is_numeric())
    });
    if folder.is_empty() {
        "theme".to_owned()
    } else if is_port || ["con", "prn", "aux", "nul"].contains(&folder) {
        format!("{folder}-theme")
    } else {
        folder.to_owned()
    }
}

#[cfg(test)]
mod tests {
    use lrs_theme::element_kinds;

    use super::*;
    use crate::tests::{Folder, snapshot, theme_text};
    use crate::theme::editing::Editing;

    const SIZE: Size = Size {
        width: 480,
        height: 320,
    };

    fn paths(folder: &Folder) -> Paths {
        let paths = Paths::at(folder.path());
        fs::create_dir_all(paths.themes()).unwrap();
        paths
    }

    fn write(paths: &Paths, folder: &str, text: &str) {
        fs::create_dir_all(paths.theme(folder)).unwrap();
        fs::write(paths.theme(folder).join(FILE), text).unwrap();
    }

    #[test]
    fn names_come_from_the_themes() {
        let folder = Folder::new("theme-names");
        let paths = paths(&folder);
        write(&paths, "z", "name = \"Alpha\"");
        write(&paths, "a", "name = \"beta\"");
        write(&paths, "m", "name = ");
        fs::create_dir(paths.theme("empty")).unwrap();
        let names = names(&paths);
        let names: Vec<_> = names
            .iter()
            .map(|(a, b)| (a.as_str(), b.as_str()))
            .collect();
        assert_eq!(names, [("z", "Alpha"), ("a", "beta"), ("m", "m")]);
    }

    fn read(paths: &Paths, folder: &str) -> String {
        fs::read_to_string(paths.theme(folder).join(FILE)).unwrap()
    }

    #[test]
    fn a_new_theme_loads_and_is_empty() {
        let folder = Folder::new("new-theme");
        let paths = paths(&folder);
        let name = "My \"best\" one\\";
        let created = create(&paths, name, SIZE).unwrap();
        assert_eq!(created, "my-best-one");
        let theme = Theme::load(&paths.theme(&created), &system_fonts()).unwrap();
        assert_eq!((&*theme.name, theme.size), (name, SIZE));
        assert!(theme.elements.is_empty());
        let editing = Editing::open(
            paths.theme(&created),
            &read(&paths, &created),
            element_kinds(),
        );
        assert!(editing.unwrap().is_saved());
    }

    #[test]
    fn a_name_becomes_a_valid_folder() {
        for (name, expected) in [
            ("CPU: 50%?", "cpu-50"),
            ("con", "con-theme"),
            ("LPT1.txt", "lpt1-txt"),
            ("COM¹", "com¹-theme"),
            (" . ", "theme"),
            ("..\\..\\x", "x"),
            ("Мой экран", "мой-экран"),
            ("a--b__c", "a-b-c"),
        ] {
            assert_eq!(folder_name(name), expected, "{name}");
        }
        let long = folder_name(&"я".repeat(300));
        assert_eq!(long.chars().count(), LONGEST);

        let folder = Folder::new("folder-names");
        let paths = paths(&folder);
        let names = ["Clock", "clock", "CLOCK!"].map(|name| create(&paths, name, SIZE).unwrap());
        assert_eq!(names, ["clock", "clock-2", "clock-3"]);
        for name in ["CPU: 50%?", "con", "nul", " . ", "Мой экран"] {
            let created = create(&paths, name, SIZE).unwrap();
            assert!(paths.theme(&created).join(FILE).is_file(), "{name}");
        }
    }

    #[test]
    fn renaming_keeps_the_folder_and_the_comments() {
        let folder = Folder::new("rename-theme");
        let paths = paths(&folder);
        let start = "\u{feff}# mine\r\nname = \"Old\" # why\r\nnew = 1\r\nsize = [320, 480]\r\nbackground = \"#000000\"\r\n";
        write(&paths, "a", start);
        let expected = start.replace("Old", "New");
        assert_eq!(rename(&paths.theme("a"), "New").unwrap(), expected);
        assert_eq!(read(&paths, "a"), expected);
        assert!(rename(&paths.theme("no"), "New").is_err());
        assert!(!paths.theme("no").exists());
    }

    #[test]
    fn a_copy_has_all_files() {
        let folder = Folder::new("copy-theme");
        let paths = paths(&folder);
        write(&paths, "a", &theme_text("# a comment\n"));
        fs::create_dir(paths.theme("a").join("fonts")).unwrap();
        fs::write(paths.theme("a").join("fonts/x.ttf"), "font").unwrap();
        fs::write(paths.theme("a").join("b.png"), "picture").unwrap();
        fs::write(paths.theme("a").join(ORIGIN), "{}").unwrap();
        let copy = duplicate(&paths, "a", "Test copy").unwrap();
        assert_eq!(copy, "test-copy");
        assert_eq!(
            read(&paths, &copy),
            theme_text("# a comment\n").replace("Test", "Test copy")
        );
        let file = |name| fs::read_to_string(paths.theme(&copy).join(name)).unwrap();
        assert_eq!([file("fonts/x.ttf"), file("b.png")], ["font", "picture"]);
        assert!(!paths.theme(&copy).join(ORIGIN).exists());

        assert!(duplicate(&paths, "no", "Other").is_err());
        assert_eq!(fs::read_dir(paths.themes()).unwrap().count(), 2);
    }

    #[test]
    fn themes_are_found_and_changes_are_seen() {
        let folder = Folder::new("scan-themes");
        let paths = paths(&folder);
        assert_eq!(scan(&paths), []);
        write(&paths, "b", "x");
        write(&paths, "a", "x");
        fs::create_dir(paths.theme("no-theme")).unwrap();
        fs::write(paths.themes().join("file.txt"), "").unwrap();
        let before = scan(&paths);
        let names: Vec<_> = before.iter().map(|(name, _)| name.as_str()).collect();
        assert_eq!(names, ["a", "b"]);
        assert_eq!(scan(&paths), before);
        fs::write(paths.theme("a").join("p.png"), "").unwrap();
        let after = scan(&paths);
        assert_ne!(after[0], before[0]);
        assert_eq!(after[1], before[1]);
    }

    #[test]
    fn a_theme_is_drawn_with_the_values() {
        let folder = Folder::new("draw-theme");
        let paths = paths(&folder);
        let bar = "[[element]]\ntype = \"bar\"\nsensor = \"cpu/load/total\"\nat = [0, 0]\nsize = [100, 10]\ncolor = \"#ffffff\"\n";
        write(&paths, "a", &theme_text(bar));
        let drawn = draw(&paths.theme("a"), &snapshot("cpu/load/total", 50.0)).unwrap();
        assert_eq!(drawn.name, "Test");
        let frame = drawn.frame.unwrap();
        let pixel = |x| {
            frame.copy_rect(lrs_lcd::Rect {
                x,
                y: 5,
                width: 1,
                height: 1,
            })
        };
        assert_eq!((pixel(25), pixel(75)[0] < 255), (vec![255; 3], true));
    }

    #[test]
    fn a_broken_theme_says_its_mistake() {
        let folder = Folder::new("broken-theme");
        let paths = paths(&folder);
        write(&paths, "a", "name = \"A\"\nsize = = 3\n");
        let error = draw(&paths.theme("a"), &Snapshot::default()).err().unwrap();
        assert!(error.starts_with("theme.toml:2: "), "{error}");
    }

    #[test]
    fn a_theme_for_an_unknown_display_has_no_picture() {
        let folder = Folder::new("other-display");
        let paths = paths(&folder);
        write(&paths, "a", &theme_text("").replace("[320, 480]", "[7, 9]"));
        let drawn = draw(&paths.theme("a"), &Snapshot::default()).unwrap();
        assert!(drawn.frame.is_none());
        assert_eq!((drawn.size.width, drawn.size.height), (7, 9));
    }
}
