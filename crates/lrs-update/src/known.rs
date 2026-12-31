//! `updates.json`: what both programs know about new versions.

use std::path::Path;
use std::time::{Duration, SystemTime, UNIX_EPOCH};
use std::{fs, io};

use lrs_control::replace_file;
use serde::{Deserialize, Serialize};

use crate::{Release, Version};

const DAY: Duration = Duration::from_secs(24 * 60 * 60);

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Known {
    /// When GitHub last answered, in seconds since 1970.
    pub answered: Option<u64>,
    /// The newest one, which may be ours.
    pub release: Option<Release>,
    /// The version that the user was told about.
    pub announced: Option<Version>,
    /// An update that has not arrived yet.
    pub started: Option<Started>,
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct Started {
    pub version: Version,
    /// Otherwise the monitor started it. That program tells if it failed.
    pub by_editor: bool,
}

impl Known {
    /// Nothing, if the file cannot be read.
    pub fn load(file: &Path) -> Self {
        let text = fs::read(file).unwrap_or_default();
        serde_json::from_slice(&text).unwrap_or_default()
    }

    /// Reads the file again first: the other program may have changed it.
    pub fn change(file: &Path, change: impl FnOnce(&mut Self)) -> io::Result<()> {
        let mut known = Self::load(file);
        change(&mut known);
        replace_file(file, &serde_json::to_vec_pretty(&known)?)
    }

    /// Whether to ask GitHub again.
    pub fn is_due(&self, now: SystemTime) -> bool {
        let answered = self.answered.map(|seconds| Duration::from_secs(seconds));
        let now = now.duration_since(UNIX_EPOCH).unwrap_or_default();
        // An answer from the future is from a clock that was wrong.
        let age = answered.and_then(|answered| now.checked_sub(answered));
        age.is_none_or(|age| age >= DAY)
    }

    pub fn newer(&self, than: Version) -> Option<&Release> {
        self.release
            .as_ref()
            .filter(|release| release.version > than)
    }

    /// Forgets the update that this program started, and returns its version if it did not arrive.
    pub fn take_failed(file: &Path, ours: Version, is_editor: bool) -> Option<Version> {
        let started = Self::load(file).started?;
        let has_arrived = started.version <= ours;
        if !has_arrived && started.by_editor != is_editor {
            return None;
        }
        // Otherwise the user would be told again and again.
        Self::change(file, |known| known.started = None).ok()?;
        (!has_arrived).then_some(started.version)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tests::Folder;

    #[test]
    fn a_check_is_due_after_a_day() {
        let now = UNIX_EPOCH + 100 * DAY;
        let known = |answered: SystemTime| Known {
            answered: Some(answered.duration_since(UNIX_EPOCH).unwrap().as_secs()),
            ..Known::default()
        };
        let hour = DAY / 24;
        assert!(Known::default().is_due(now));
        assert!(known(now - DAY).is_due(now));
        assert!(!known(now - 23 * hour).is_due(now));
        assert!(!known(now).is_due(now));
        // The clock was wrong.
        assert!(known(now + hour).is_due(now));
    }

    #[test]
    fn a_broken_file_means_nothing_is_known() {
        let folder = Folder::new("broken");
        let file = folder.0.join("updates.json");
        assert_eq!(Known::load(&file), Known::default());
        for text in ["", "{", "3", "{\"release\": 3}"] {
            fs::write(&file, text).unwrap();
            assert_eq!(Known::load(&file), Known::default(), "{text}");
        }
        Known::change(&file, |known| known.announced = Some(Version([1, 2, 3]))).unwrap();
        Known::change(&file, |known| known.answered = Some(5)).unwrap();
        let known = Known::load(&file);
        assert_eq!(
            (known.announced, known.answered),
            (Some(Version([1, 2, 3])), Some(5))
        );
    }

    #[test]
    fn only_a_higher_version_is_newer() {
        let release = Release {
            version: Version([0, 2, 0]),
            page: String::new(),
            installer: None,
        };
        let known = Known {
            release: Some(release),
            ..Known::default()
        };
        assert!(known.newer(Version([0, 1, 9])).is_some());
        assert!(known.newer(Version([0, 2, 0])).is_none());
        assert!(known.newer(Version([0, 3, 0])).is_none());
        assert!(Known::default().newer(Version([0, 0, 0])).is_none());
    }

    #[test]
    fn a_failed_update_is_told_once() {
        let folder = Folder::new("failed");
        let file = folder.0.join("updates.json");
        let (old, new) = (Version([0, 1, 0]), Version([0, 2, 0]));
        let start = |by_editor| {
            let started = Started {
                version: new,
                by_editor,
            };
            Known::change(&file, |known| known.started = Some(started)).unwrap();
        };
        assert_eq!(Known::take_failed(&file, old, true), None);
        for is_editor in [true, false] {
            start(is_editor);
            assert_eq!(Known::take_failed(&file, old, !is_editor), None);
            assert_eq!(Known::take_failed(&file, old, is_editor), Some(new));
            assert_eq!(Known::take_failed(&file, old, is_editor), None);
        }
        // It has arrived.
        start(true);
        assert_eq!(Known::take_failed(&file, new, false), None);
        assert_eq!(Known::load(&file).started, None);
    }
}
