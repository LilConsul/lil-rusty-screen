//! What the editor offers about a new version, and what it needs from outside for that.

use std::io;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::SystemTime;

use lrs_control::Paths;
use lrs_update::{Installer, Known, Version};

use crate::system;

/// How far an update has come.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Stage {
    Idle,
    Downloading(u8),
    /// The installer starts, and the editor closes.
    Installing,
    /// Why it did not work.
    Failed(String),
}

/// What the button in the header is for.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Offer {
    Nothing,
    Update(Version),
    /// The page of the release, because this program cannot replace itself.
    Get(Version),
    Downloading(u8),
    Installing,
    Failed(String),
}

pub fn offer(known: &Known, stage: &Stage, ours: Version, can_install: bool) -> Offer {
    match stage {
        Stage::Downloading(percent) => Offer::Downloading(*percent),
        Stage::Installing => Offer::Installing,
        Stage::Failed(reason) => Offer::Failed(reason.clone()),
        Stage::Idle => match known.newer(ours) {
            Some(new) if can_install && new.installer.is_some() => Offer::Update(new.version),
            Some(new) => Offer::Get(new.version),
            None => Offer::Nothing,
        },
    }
}

pub fn percent(bytes: usize, size: usize) -> u8 {
    (bytes * 100).checked_div(size).unwrap_or(100).min(100) as u8
}

type Check = dyn Fn() -> Result<(), String> + Send + Sync;
type Fetch = dyn Fn(&Installer, &mut dyn FnMut(usize)) -> Result<PathBuf, String> + Send + Sync;
type Start = dyn Fn(&Path) -> io::Result<()>;

/// GitHub and the installer, or what stands for them in tests.
#[derive(Clone)]
pub struct Source {
    pub ours: Version,
    pub can_install: bool,
    pub check: Arc<Check>,
    pub fetch: Arc<Fetch>,
    pub start: Arc<Start>,
}

impl Source {
    pub fn of_github(paths: &Paths, address: String) -> Self {
        let file = paths.updates();
        let program = std::env::current_exe().unwrap_or_default();
        let is_users = Paths::user().is_ok_and(|user| user.root() == paths.root());
        Self {
            ours: Version::ours(),
            can_install: lrs_update::can_install(&program, is_users),
            check: Arc::new(move || {
                lrs_update::check(&file, &address, SystemTime::now()).map(|_| ())
            }),
            fetch: Arc::new(|installer, progress| {
                let temp = std::env::temp_dir();
                lrs_update::forget_old(&temp, SystemTime::now());
                lrs_update::fetch(installer, &temp, progress)
            }),
            start: Arc::new(move |setup| {
                // The installer refuses to start while the editor is open.
                system::show_open(false);
                lrs_update::start(setup, Some(&program)).inspect_err(|_| system::show_open(true))
            }),
        }
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use lrs_update::Release;

    use super::*;

    pub const OLD: Version = Version([0, 1, 0]);
    pub const NEW: Version = Version([0, 2, 0]);

    pub fn release(version: Version) -> Release {
        Release {
            version,
            page: "https://example.org".into(),
            installer: Some(Installer {
                url: "https://example.org/setup.exe".into(),
                size: 200,
                sha256: String::new(),
            }),
        }
    }

    #[test]
    fn the_offer_follows_what_is_known() {
        let known = |release| Known {
            release: Some(release),
            ..Known::default()
        };
        let new = known(release(NEW));
        let at = |known: &Known, stage: &Stage| offer(known, stage, OLD, true);
        assert_eq!(at(&Known::default(), &Stage::Idle), Offer::Nothing);
        assert_eq!(at(&known(release(OLD)), &Stage::Idle), Offer::Nothing);
        assert_eq!(at(&new, &Stage::Idle), Offer::Update(NEW));
        assert_eq!(at(&new, &Stage::Downloading(42)), Offer::Downloading(42));
        assert_eq!(at(&new, &Stage::Installing), Offer::Installing);
        let failed = Stage::Failed("no".into());
        assert_eq!(at(&new, &failed), Offer::Failed("no".into()));

        assert_eq!(offer(&new, &Stage::Idle, OLD, false), Offer::Get(NEW));
        let mut unchecked = release(NEW);
        unchecked.installer = None;
        assert_eq!(at(&known(unchecked), &Stage::Idle), Offer::Get(NEW));
    }

    #[test]
    fn percents_stay_in_their_range() {
        assert_eq!(
            [0, 1, 100, 200, 300].map(|bytes| percent(bytes, 200)),
            [0, 0, 50, 100, 100]
        );
        assert_eq!(percent(0, 0), 100);
    }
}
