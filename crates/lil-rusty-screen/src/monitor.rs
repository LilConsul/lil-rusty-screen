//! Turns the user's files into what the display should show.

use std::fs;
use std::path::{Path, PathBuf};
use std::time::SystemTime;

use lrs_control::{Config, Loaded, OffWhen, Paths};

use crate::show::{Shift, Wanted};
use crate::{log, setup};

pub struct Monitor {
    paths: Paths,
    fake: bool,
    /// The last one without mistakes.
    config: Config,
    /// Of the last wanted state.
    number: u64,
    /// What the last wanted state was made from.
    applied: Option<(Config, Vec<Stamp>)>,
    problem: Option<String>,
    /// The messages of the last read.
    messages: Vec<String>,
}

#[derive(PartialEq)]
struct Stamp {
    file: PathBuf,
    length: u64,
    modified: Option<SystemTime>,
}

impl Monitor {
    /// Creates the default theme if there are no themes.
    pub fn new(paths: Paths, fake: bool) -> Self {
        if let Err(error) = paths.create() {
            let root = paths.root().display();
            log::line(&format!("warning: cannot create {root}: {error}"));
        }
        Self {
            paths,
            fake,
            config: Config::default(),
            number: 0,
            applied: None,
            problem: None,
            messages: Vec::new(),
        }
    }

    /// Reads the files again. `None` if they have nothing new or the theme has a mistake.
    pub fn reload(&mut self) -> Option<Wanted> {
        let (wanted, messages) = self.read();
        for message in messages {
            log::line(&message);
        }
        wanted
    }

    pub fn off_when(&self) -> OffWhen {
        self.config.off_when
    }

    /// The name of the wanted theme.
    pub fn theme(&self) -> &str {
        &self.config.theme
    }

    /// What was wrong at the last reload, with files relative to the data folder.
    pub fn problem(&self) -> Option<&str> {
        self.problem.as_deref()
    }

    /// The messages are those that the last read did not have.
    fn read(&mut self) -> (Option<Wanted>, Vec<String>) {
        let mut messages = Vec::new();
        let mut problems = Vec::new();
        match Config::load(&self.paths.config(), &setup::model_names()) {
            Ok(Loaded { config, warnings }) => {
                self.config = config;
                messages.extend(
                    warnings
                        .iter()
                        .map(|warning| format!("warning: config.toml: {warning}")),
                );
            }
            Err(error) => problems.push(error.to_string()),
        }

        let folder = self.paths.theme(&self.config.theme);
        // Taken before the files are read, so that a later change is not missed.
        let mut stamps = Vec::new();
        add_stamps(&folder, &mut stamps);
        let source = (self.config.clone(), stamps);
        let mut wanted = None;
        if self.applied.as_ref() != Some(&source) {
            match self.load(&folder) {
                Ok(loaded) => {
                    self.number += 1;
                    wanted = Some(Wanted {
                        number: self.number,
                        ..loaded
                    });
                    self.applied = Some(source);
                }
                Err(message) => {
                    problems.push(message);
                    self.applied = None;
                }
            }
        }

        let root = format!("{}\\", self.paths.root().display());
        self.problem = (!problems.is_empty()).then(|| problems.join("; ").replace(&root, ""));
        messages.extend(problems);
        let is_new = |message: &&String| !self.messages.contains(message);
        let new = messages.iter().filter(is_new).cloned().collect();
        self.messages = messages;
        (wanted, new)
    }

    fn load(&self, folder: &Path) -> Result<Wanted, String> {
        let config = &self.config;
        let (link, scene) = setup::load(folder, config)?;
        Ok(Wanted {
            number: self.number,
            collectors: setup::collectors(config, &scene, self.fake, false),
            scene,
            link,
            brightness: config.brightness,
            shift: config.pixel_shift.then(Shift::now),
        })
    }
}

/// Missing or unreadable files have no stamp; loading the theme tells what is wrong.
fn add_stamps(folder: &Path, stamps: &mut Vec<Stamp>) {
    for entry in fs::read_dir(folder).into_iter().flatten().flatten() {
        let Ok(metadata) = entry.metadata() else {
            continue;
        };
        if metadata.is_dir() {
            add_stamps(&entry.path(), stamps);
        } else {
            stamps.push(Stamp {
                file: entry.path(),
                length: metadata.len(),
                modified: metadata.modified().ok(),
            });
        }
    }
}

#[cfg(test)]
mod tests {
    use std::fs;

    use super::*;
    use crate::testing::Folder;

    const THEME: &str = "name = \"T\"\nsize = [480, 320]\nbackground = \"#000000\"\n\
        [[element]]\ntype = \"bar\"\nsensor = \"ping/latency\"\nat = [0, 0]\n\
        size = [9, 9]\ncolor = \"#ffffff\"\n";

    fn monitor(folder: &Folder) -> (Paths, Monitor) {
        let paths = Paths::at(&folder.0);
        (paths.clone(), Monitor::new(paths, true))
    }

    #[test]
    fn the_first_start_shows_the_default_theme() {
        let folder = Folder::new("first-start");
        let (_, mut monitor) = monitor(&folder);
        let wanted = monitor.reload().unwrap();
        assert!(wanted.scene.sensors().any(|id| id == "cpu/load/total"));
        assert_eq!((wanted.brightness, wanted.link.port), (20, None));
        assert!(wanted.shift.is_some());
        assert_eq!((monitor.problem(), monitor.theme()), (None, "default"));
    }

    #[test]
    fn unchanged_files_give_nothing_new() {
        let folder = Folder::new("unchanged");
        let (paths, mut monitor) = monitor(&folder);
        fs::write(paths.config(), "brightnes = 5").unwrap();
        let (wanted, messages) = monitor.read();
        assert!(wanted.is_some());
        assert_eq!(messages, ["warning: config.toml: unknown key `brightnes`"]);
        fs::write(paths.log(), "x").unwrap();
        let (wanted, messages) = monitor.read();
        assert!(wanted.is_none() && messages.is_empty());

        fs::write(paths.config(), "theme = 5").unwrap();
        assert_eq!(monitor.read().1.len(), 1);
        fs::write(paths.log(), "xx").unwrap();
        assert!(monitor.read().1.is_empty());
    }

    #[test]
    fn a_broken_theme_keeps_the_old_one() {
        let folder = Folder::new("broken-theme");
        let (paths, mut monitor) = monitor(&folder);
        monitor.reload().unwrap();
        let file = paths.theme("default").join("theme.toml");
        let good = fs::read_to_string(&file).unwrap();
        for broken in ["name = \"T\"\nsize = 5\n", ""] {
            fs::write(&file, broken).unwrap();
            assert!(monitor.reload().is_none());
            let problem = monitor.problem().unwrap();
            assert!(problem.starts_with("themes\\default"), "{problem}");
            assert!(problem.contains("theme.toml"), "{problem}");
            assert!(broken.is_empty() || problem.contains(":2"), "{problem}");
        }
        fs::write(&file, good).unwrap();
        assert!(monitor.reload().is_some());
        assert_eq!(monitor.problem(), None);
    }

    #[test]
    fn a_broken_config_keeps_the_last_settings() {
        let folder = Folder::new("broken-config");
        let (paths, mut monitor) = monitor(&folder);
        let good = "[display]\nbrightness = 60\noff_when.sleep = false\n";
        fs::write(paths.config(), good).unwrap();
        assert_eq!(monitor.reload().unwrap().brightness, 60);
        fs::write(paths.config(), "[display]\nbrightness = 600\n").unwrap();
        assert!(
            monitor
                .reload()
                .is_none_or(|wanted| wanted.brightness == 60)
        );
        assert!(!monitor.off_when().sleep);
        let problem = monitor.problem().unwrap();
        assert!(problem.contains("config.toml:2: `brightness`"), "{problem}");
        fs::write(paths.config(), "[display]\nbrightness = 61\n").unwrap();
        assert_eq!(monitor.reload().unwrap().brightness, 61);
        assert!(monitor.off_when().sleep && monitor.problem().is_none());
    }

    #[test]
    fn a_broken_config_at_start_means_defaults() {
        let folder = Folder::new("broken-start");
        let (paths, mut monitor) = monitor(&folder);
        fs::write(paths.config(), "\nbrightness =").unwrap();
        assert_eq!(monitor.reload().unwrap().brightness, 20);
        assert!(monitor.problem().unwrap().contains("config.toml:2:"));
        assert_eq!(monitor.off_when(), OffWhen::default());
    }

    #[test]
    fn a_theme_that_returns_is_applied() {
        let folder = Folder::new("returning-theme");
        let (paths, mut monitor) = monitor(&folder);
        monitor.reload().unwrap();
        fs::rename(paths.theme("default"), paths.theme("other")).unwrap();
        assert!(monitor.reload().is_none());
        assert!(monitor.problem().is_some());
        fs::rename(paths.theme("other"), paths.theme("default")).unwrap();
        assert!(monitor.reload().is_some());
        assert!(monitor.problem().is_none());
    }

    #[test]
    fn changed_settings_reach_the_wanted_state() {
        let folder = Folder::new("changed-settings");
        let paths = Paths::at(&folder.0);
        let mut monitor = Monitor::new(paths.clone(), false);
        monitor.reload().unwrap();
        fs::create_dir(paths.theme("mine")).unwrap();
        fs::write(paths.theme("mine").join("theme.toml"), THEME).unwrap();
        let config = "theme = \"mine\"\n[display]\nbrightness = 70\nport = \"COM9\"\n\
                      pixel_shift = false\n[sensors]\nping = \"example.org\"\n";
        fs::write(paths.config(), config).unwrap();
        let wanted = monitor.reload().unwrap();
        assert_eq!(wanted.brightness, 70);
        assert_eq!(wanted.link.port.as_deref(), Some("COM9"));
        assert!(wanted.link.landscape && wanted.shift.is_none());
        let collectors: Vec<_> = wanted
            .collectors
            .iter()
            .map(|collector| (collector.name(), collector.variant()))
            .collect();
        assert_eq!(collectors, [("ping", "example.org")]);
        assert_eq!(monitor.theme(), "mine");

        let picture = paths.theme("mine").join("pictures");
        fs::create_dir(&picture).unwrap();
        fs::write(picture.join("a.png"), "x").unwrap();
        assert!(monitor.reload().is_some());
    }
}
