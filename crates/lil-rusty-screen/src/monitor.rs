//! Turns the user's files into what the display should show.

use std::fs;
use std::path::{Path, PathBuf};
use std::time::SystemTime;

use lrs_control::{ClientId, Config, Loaded, OffWhen, Paths, Problem, Source};
use lrs_theme::Scene;

use crate::setup::Link;
use crate::show::{Shift, Wanted};
use crate::{log, setup};

pub struct Monitor {
    paths: Paths,
    fake: bool,
    /// The last one without mistakes.
    config: Config,
    draft: Option<Draft>,
    /// Of the last wanted state.
    number: u64,
    /// What the last wanted state was made from. `None` if a later one could not be loaded.
    applied: Option<(Config, Picture)>,
    problems: Vec<Problem>,
    /// The messages of the last read.
    messages: Vec<String>,
}

struct Draft {
    client: ClientId,
    text: String,
    folder: PathBuf,
}

#[derive(PartialEq)]
enum Picture {
    Draft,
    Saved(Vec<Stamp>),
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
            draft: None,
            number: 0,
            applied: None,
            problems: Vec::new(),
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

    /// Shows `text` instead of the saved theme until its client is gone.
    /// A draft with a mistake changes nothing.
    pub fn show_draft(
        &mut self,
        client: ClientId,
        text: String,
        folder: PathBuf,
    ) -> Result<Wanted, Problem> {
        if !folder.is_absolute() {
            return Err(format!("the folder {} is not absolute", folder.display()).into());
        }
        let loaded = setup::load_text(&text, &folder, &self.config)?;
        self.draft = Some(Draft {
            client,
            text,
            folder,
        });
        self.applied = Some((self.config.clone(), Picture::Draft));
        // The saved theme does not matter now, and its mistakes neither.
        self.problems.clear();
        if let Err(error) = Config::load(&self.paths.config(), &setup::model_names()) {
            self.problems.push(error.into());
        }
        Ok(self.want(loaded))
    }

    /// Ends the draft. `None` if there is none, or if the saved theme has a mistake.
    pub fn show_saved(&mut self) -> Option<Wanted> {
        self.draft.take()?;
        self.reload()
    }

    /// Like [`Self::show_saved`], if the draft is from this client.
    pub fn gone(&mut self, client: ClientId) -> Option<Wanted> {
        if self.draft.as_ref()?.client != client {
            return None;
        }
        self.show_saved()
    }

    /// Returns a new number for the picture that is on the display.
    pub fn redraw(&mut self) -> u64 {
        self.number += 1;
        let number = self.number;
        if self.applied.is_none() {
            // It is still not the wanted picture.
            self.number += 1;
        }
        number
    }

    pub fn root(&self) -> &Path {
        self.paths.root()
    }

    pub fn off_when(&self) -> OffWhen {
        self.config.off_when
    }

    pub fn checks_updates(&self) -> bool {
        self.config.check_updates
    }

    /// Of the state that is wanted now, also if it could not be loaded.
    pub fn number(&self) -> u64 {
        self.number
    }

    pub fn source(&self) -> Source {
        match self.draft {
            Some(_) => Source::Draft,
            None => Source::Saved {
                theme: self.config.theme.clone(),
            },
        }
    }

    /// What was wrong with the files at the last look.
    pub fn problems(&self) -> &[Problem] {
        &self.problems
    }

    /// The messages are those that the last read did not have.
    fn read(&mut self) -> (Option<Wanted>, Vec<String>) {
        let mut messages = Vec::new();
        self.problems.clear();
        match Config::load(&self.paths.config(), &setup::model_names()) {
            Ok(Loaded { config, warnings }) => {
                self.config = config;
                messages.extend(
                    warnings
                        .iter()
                        .map(|warning| format!("warning: config.toml: {warning}")),
                );
            }
            Err(error) => self.problems.push(error.into()),
        }

        let folder = self.paths.theme(&self.config.theme);
        self.draft.take_if(|draft| draft.is_saved_in(&folder));
        let picture = match self.draft {
            Some(_) => Picture::Draft,
            None => {
                // Taken before the files are read, so that a later change is not missed.
                let mut stamps = Vec::new();
                add_stamps(&folder, &mut stamps);
                Picture::Saved(stamps)
            }
        };
        let source = (self.config.clone(), picture);
        let mut wanted = None;
        if self.applied.as_ref() != Some(&source) {
            let loaded = match &self.draft {
                Some(draft) => setup::load_text(&draft.text, &draft.folder, &self.config),
                None => setup::load(&folder, &self.config),
            };
            match loaded {
                Ok(loaded) => {
                    wanted = Some(self.want(loaded));
                    self.applied = Some(source);
                }
                Err(problem) => {
                    self.problems.push(problem);
                    // From now on the display does not show what is wanted.
                    if self.applied.take().is_some() {
                        self.number += 1;
                    }
                }
            }
        }

        messages.extend(self.problems.iter().map(Problem::to_string));
        let is_new = |message: &&String| !self.messages.contains(message);
        let new = messages.iter().filter(is_new).cloned().collect();
        self.messages = messages;
        (wanted, new)
    }

    fn want(&mut self, (link, scene): (Link, Scene)) -> Wanted {
        self.number += 1;
        let config = &self.config;
        Wanted {
            number: self.number,
            collectors: setup::collectors(config, &scene, self.fake, false),
            scene,
            link,
            brightness: config.brightness,
            shift: config.pixel_shift.then(Shift::now),
        }
    }
}

impl Draft {
    fn is_saved_in(&self, folder: &Path) -> bool {
        let is_same = |a: &Path, b: &Path| {
            fs::canonicalize(a).is_ok_and(|a| fs::canonicalize(b).is_ok_and(|b| a == b))
        };
        fs::read(folder.join("theme.toml")).is_ok_and(|saved| saved == self.text.as_bytes())
            && is_same(folder, &self.folder)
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

    fn saved(theme: &str) -> Source {
        Source::Saved {
            theme: theme.into(),
        }
    }

    /// A theme whose only sensor tells which one it is.
    fn theme(sensor: &str) -> String {
        THEME.replace("ping/latency", sensor)
    }

    fn sensors(wanted: &Wanted) -> Vec<&str> {
        wanted.scene.sensors().collect()
    }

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
        assert!(monitor.problems().is_empty());
        assert_eq!(monitor.source(), saved("default"));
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
            let [problem] = monitor.problems() else {
                panic!("{:?}", monitor.problems());
            };
            assert_eq!(problem.file.as_ref(), Some(&file));
            assert!(broken.is_empty() || problem.line == Some(2), "{problem}");
        }
        fs::write(&file, good).unwrap();
        assert!(monitor.reload().is_some());
        assert!(monitor.problems().is_empty());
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
        let problem = monitor.problems()[0].to_string();
        assert!(problem.contains("config.toml:2: `brightness`"), "{problem}");
        fs::write(paths.config(), "[display]\nbrightness = 61\n").unwrap();
        assert_eq!(monitor.reload().unwrap().brightness, 61);
        assert!(monitor.off_when().sleep && monitor.problems().is_empty());
    }

    #[test]
    fn a_broken_config_at_start_means_defaults() {
        let folder = Folder::new("broken-start");
        let (paths, mut monitor) = monitor(&folder);
        fs::write(paths.config(), "\nbrightness =").unwrap();
        assert_eq!(monitor.reload().unwrap().brightness, 20);
        assert!(monitor.problems()[0].to_string().contains("config.toml:2:"));
        assert_eq!(monitor.off_when(), OffWhen::default());
    }

    #[test]
    fn a_theme_that_returns_is_applied() {
        let folder = Folder::new("returning-theme");
        let (paths, mut monitor) = monitor(&folder);
        monitor.reload().unwrap();
        fs::rename(paths.theme("default"), paths.theme("other")).unwrap();
        assert!(monitor.reload().is_none());
        assert_eq!(monitor.problems().len(), 1);
        fs::rename(paths.theme("other"), paths.theme("default")).unwrap();
        assert!(monitor.reload().is_some());
        assert!(monitor.problems().is_empty());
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
        assert_eq!(monitor.source(), saved("mine"));

        let picture = paths.theme("mine").join("pictures");
        fs::create_dir(&picture).unwrap();
        fs::write(picture.join("a.png"), "x").unwrap();
        assert!(monitor.reload().is_some());
    }

    #[test]
    fn a_draft_replaces_the_saved_theme() {
        let folder = Folder::new("draft");
        let (_, mut monitor) = monitor(&folder);
        let first = monitor.reload().unwrap();
        let draft = monitor.show_draft(1, theme("a/b"), folder.0.clone());
        let draft = draft.unwrap();
        assert_eq!(sensors(&draft), ["a/b"]);
        assert!(draft.number > first.number);
        assert_eq!(
            (monitor.number(), monitor.source()),
            (draft.number, Source::Draft)
        );

        let last = monitor.show_saved().unwrap();
        assert!(sensors(&last).contains(&"cpu/load/total"));
        assert!(last.number > draft.number);
        assert_eq!(monitor.source(), saved("default"));
        assert!(monitor.show_saved().is_none());
        assert_eq!(monitor.number(), last.number);
    }

    #[test]
    fn a_bad_draft_changes_nothing() {
        let folder = Folder::new("bad-draft");
        let (_, mut monitor) = monitor(&folder);
        monitor.reload().unwrap();
        monitor
            .show_draft(1, theme("a/b"), folder.0.clone())
            .unwrap();
        let number = monitor.number();

        let mistake = theme("a/b").replace("background = \"#000000\"", "background = 5");
        let problem = monitor.show_draft(1, mistake, folder.0.clone());
        let problem = problem.map(drop).unwrap_err();
        assert_eq!(problem.file, Some(folder.0.join("theme.toml")));
        assert_eq!(problem.line, Some(3));
        let odd = theme("a/b").replace("[480, 320]", "[5, 5]");
        let problem = monitor.show_draft(1, odd, folder.0.clone());
        let problem = problem.map(drop).unwrap_err();
        assert!(problem.message.starts_with("the theme is 5x5"), "{problem}");
        let problem = monitor.show_draft(1, theme("a/b"), "here".into());
        let problem = problem.map(drop).unwrap_err();
        assert!(problem.message.contains("not absolute"), "{problem}");

        assert_eq!(
            (monitor.number(), monitor.source()),
            (number, Source::Draft)
        );
        assert!(monitor.problems().is_empty() && monitor.reload().is_none());
    }

    #[test]
    fn the_latest_draft_wins_and_ends_with_its_client() {
        let folder = Folder::new("two-drafts");
        let (_, mut monitor) = monitor(&folder);
        monitor.reload().unwrap();
        for client in [1, 2] {
            let draft = monitor.show_draft(client, theme("a/b"), folder.0.clone());
            draft.unwrap();
        }
        assert!(monitor.gone(1).is_none());
        assert_eq!(monitor.source(), Source::Draft);
        let wanted = monitor.gone(2).unwrap();
        assert!(sensors(&wanted).contains(&"cpu/load/total"));
        assert!(monitor.gone(2).is_none());
    }

    #[test]
    fn saved_files_do_not_replace_a_draft() {
        let folder = Folder::new("saved-files");
        let (paths, mut monitor) = monitor(&folder);
        monitor.reload().unwrap();
        monitor
            .show_draft(1, theme("a/b"), folder.0.clone())
            .unwrap();
        let file = paths.theme("default").join("theme.toml");
        fs::write(file, theme("c/d")).unwrap();
        assert!(monitor.reload().is_none());
        assert_eq!(sensors(&monitor.gone(1).unwrap()), ["c/d"]);
    }

    #[test]
    fn a_saved_draft_becomes_the_saved_theme() {
        let folder = Folder::new("save-draft");
        let (paths, mut monitor) = monitor(&folder);
        monitor.reload().unwrap();
        let mine = paths.theme("mine");
        fs::create_dir(&mine).unwrap();
        monitor.show_draft(1, theme("a/b"), mine.clone()).unwrap();
        fs::write(mine.join("theme.toml"), theme("a/b")).unwrap();
        assert!(monitor.reload().is_none());
        assert_eq!(monitor.source(), Source::Draft);
        fs::write(paths.config(), "theme = \"mine\"").unwrap();
        assert_eq!(sensors(&monitor.reload().unwrap()), ["a/b"]);
        assert_eq!(monitor.source(), saved("mine"));
        assert!(monitor.gone(1).is_none() && monitor.reload().is_none());
    }

    #[test]
    fn settings_apply_to_a_draft() {
        let folder = Folder::new("draft-settings");
        let (paths, mut monitor) = monitor(&folder);
        monitor.reload().unwrap();
        monitor
            .show_draft(1, theme("a/b"), folder.0.clone())
            .unwrap();
        assert!(monitor.reload().is_none());
        fs::write(paths.config(), "[display]\nbrightness = 61\n").unwrap();
        let wanted = monitor.reload().unwrap();
        assert_eq!((wanted.brightness, sensors(&wanted)), (61, vec!["a/b"]));
        fs::write(paths.config(), "theme = 5").unwrap();
        assert!(monitor.reload().is_none());
        assert_eq!(monitor.problems().len(), 1);
        // Another draft does not hide the mistake.
        monitor
            .show_draft(1, theme("c/d"), folder.0.clone())
            .unwrap();
        assert_eq!(monitor.problems().len(), 1);
    }

    #[test]
    fn a_draft_that_ends_over_a_broken_theme() {
        let folder = Folder::new("draft-over-broken");
        let (paths, mut monitor) = monitor(&folder);
        monitor.reload().unwrap();
        let file = paths.theme("default").join("theme.toml");
        fs::write(&file, "name = \"T\"\nsize = 5\n").unwrap();
        assert!(monitor.reload().is_none());
        assert_eq!(monitor.problems().len(), 1);
        let draft = monitor
            .show_draft(1, theme("a/b"), folder.0.clone())
            .unwrap();
        assert!(monitor.problems().is_empty());

        assert!(monitor.show_saved().is_none());
        let number = monitor.number();
        assert!(number > draft.number);
        assert_eq!(monitor.source(), saved("default"));
        let [problem] = monitor.problems() else {
            panic!("{:?}", monitor.problems());
        };
        assert_eq!(
            (problem.file.as_ref(), problem.line),
            (Some(&file), Some(2))
        );
        assert!(monitor.reload().is_none());
        assert_eq!(monitor.number(), number);
    }

    #[test]
    fn a_draft_that_no_longer_fits() {
        let folder = Folder::new("draft-misfit");
        let (_, mut monitor) = monitor(&folder);
        monitor.reload().unwrap();
        monitor
            .show_draft(1, theme("a/b"), folder.0.clone())
            .unwrap();
        // All models have one size today, so the draft changes in the place of the model.
        let fitting = monitor.draft.as_ref().unwrap().text.clone();
        monitor.draft.as_mut().unwrap().text = fitting.replace("[480, 320]", "[5, 5]");
        // Settings that differ from those in the file.
        monitor.applied.as_mut().unwrap().0.brightness += 1;
        let number = monitor.number();
        assert!(monitor.reload().is_none());
        assert_eq!(
            (monitor.source(), monitor.problems().len()),
            (Source::Draft, 1)
        );
        assert!(monitor.number() > number);
        monitor.draft.as_mut().unwrap().text = fitting;
        assert_eq!(sensors(&monitor.reload().unwrap()), ["a/b"]);
    }

    #[test]
    fn a_mistake_in_the_saved_theme_takes_a_number() {
        let folder = Folder::new("mistake-number");
        let (paths, mut monitor) = monitor(&folder);
        let first = monitor.reload().unwrap().number;
        fs::write(paths.config(), "theme = 5").unwrap();
        monitor.reload();
        assert_eq!(monitor.number(), first);
        fs::write(paths.config(), "theme = \"nothing\"").unwrap();
        for _ in 0..3 {
            assert!(monitor.reload().is_none());
            assert_eq!(monitor.number(), first + 1);
        }
        fs::write(paths.config(), "").unwrap();
        assert!(monitor.reload().unwrap().number > first + 1);
    }

    #[test]
    fn a_redraw_does_not_hide_that_the_picture_is_old() {
        let folder = Folder::new("redraw-old");
        let (paths, mut monitor) = monitor(&folder);
        monitor.reload().unwrap();
        assert_eq!(monitor.redraw(), monitor.number());
        fs::write(paths.config(), "theme = \"nothing\"").unwrap();
        monitor.reload();
        let before = monitor.number();
        let redraw = monitor.redraw();
        assert!(redraw > before && monitor.number() > redraw);
    }

    #[test]
    fn numbers_only_grow() {
        let folder = Folder::new("numbers");
        let (paths, mut monitor) = monitor(&folder);
        let file = paths.theme("default").join("theme.toml");
        let mut last = 0;
        let mut random = 1_u32;
        for _ in 0..200 {
            random = random.wrapping_mul(1_103_515_245).wrapping_add(12345);
            let choice = random >> 16;
            let client = u64::from(choice >> 8 & 1);
            let before = monitor.number();
            let wanted = match choice % 8 {
                0 => monitor
                    .show_draft(client, theme("a/b"), folder.0.clone())
                    .ok(),
                1 => monitor
                    .show_draft(client, "x".into(), folder.0.clone())
                    .ok(),
                2 => monitor.show_saved(),
                3 => monitor.gone(client),
                4 => {
                    assert!(monitor.redraw() > before);
                    None
                }
                5 => {
                    fs::write(&file, "x").unwrap();
                    monitor.reload()
                }
                _ => {
                    fs::write(&file, theme(&format!("a/{random}"))).unwrap();
                    monitor.reload()
                }
            };
            if let Some(wanted) = wanted {
                assert_eq!(wanted.number, monitor.number());
                assert!(wanted.number > last, "{} after {last}", wanted.number);
                last = wanted.number;
            }
            assert!(monitor.number() >= before);
        }
    }
}
