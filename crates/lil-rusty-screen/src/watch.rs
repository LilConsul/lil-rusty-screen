//! Waits for changes of the user's files, without polling.

use std::path::Path;
use std::sync::mpsc;
use std::time::{Duration, Instant};
use std::{io, thread};

use lrs_control::Paths;
use windows::Win32::Foundation::{HANDLE, WAIT_FAILED, WAIT_OBJECT_0, WAIT_TIMEOUT};
use windows::Win32::Storage::FileSystem::{
    FILE_NOTIFY_CHANGE_DIR_NAME, FILE_NOTIFY_CHANGE_FILE_NAME, FILE_NOTIFY_CHANGE_LAST_WRITE,
    FILE_NOTIFY_CHANGE_SIZE, FindCloseChangeNotification, FindFirstChangeNotificationW,
    FindNextChangeNotification,
};
use windows::Win32::System::Threading::{INFINITE, WaitForMultipleObjects};
use windows::core::HSTRING;

use crate::log;

/// A pause this long means that writing is over.
const SETTLE: Duration = Duration::from_millis(200);
/// Endless changes are reported this often.
const LONGEST: Duration = Duration::from_secs(2);

/// Calls `changed` on its own thread after changes in the folders of `paths`.
pub fn start(paths: &Paths, mut changed: impl FnMut() + Send + 'static) -> io::Result<()> {
    let paths = paths.clone();
    let (sender, receiver) = mpsc::channel();
    thread::Builder::new().name("watch".into()).spawn(move || {
        let mut watcher = match Watcher::new(&paths) {
            Ok(watcher) => watcher,
            Err(error) => {
                let _ = sender.send(Err(error));
                return;
            }
        };
        let _ = sender.send(Ok(()));
        loop {
            if let Err(error) = watcher.wait_for_change() {
                log::line(&format!(
                    "warning: changed files need a restart from now on: {error}"
                ));
                // Tells what is wrong now: the log may be gone with the folder.
                changed();
                return;
            }
            changed();
        }
    })?;
    receiver.recv().expect("the thread always answers")
}

struct Watcher<'a> {
    paths: &'a Paths,
    root: Folder,
    /// `None` while there is no such folder.
    themes: Option<Folder>,
}

impl<'a> Watcher<'a> {
    fn new(paths: &'a Paths) -> io::Result<Self> {
        Ok(Self {
            paths,
            root: Folder::open(paths.root(), false)?,
            themes: Folder::open(&paths.themes(), true).ok(),
        })
    }

    fn wait_for_change(&mut self) -> io::Result<()> {
        self.wait(None)?;
        let end = Instant::now() + LONGEST;
        loop {
            let rest = end.saturating_duration_since(Instant::now());
            if rest.is_zero() || !self.wait(Some(rest.min(SETTLE)))? {
                return Ok(());
            }
        }
    }

    /// Returns whether something changed within `limit`.
    fn wait(&mut self, limit: Option<Duration>) -> io::Result<bool> {
        let folders = [Some(&self.root), self.themes.as_ref()];
        let handles: Vec<HANDLE> = folders.into_iter().flatten().map(|f| f.0).collect();
        let limit = limit.map_or(INFINITE, |limit| limit.as_millis() as u32);
        // SAFETY: the handles are open.
        let event = unsafe { WaitForMultipleObjects(&handles, false, limit) };
        match event {
            WAIT_TIMEOUT => return Ok(false),
            WAIT_FAILED => return Err(io::Error::last_os_error()),
            WAIT_OBJECT_0 => {
                self.root.again()?;
                // The old handle follows a moved folder, and fails for a deleted one.
                self.themes = Folder::open(&self.paths.themes(), true).ok();
            }
            _ => {
                if self.themes.as_ref().is_some_and(|f| f.again().is_err()) {
                    self.themes = None;
                }
            }
        }
        Ok(true)
    }
}

struct Folder(HANDLE);

impl Folder {
    fn open(path: &Path, with_subfolders: bool) -> io::Result<Self> {
        let filter = FILE_NOTIFY_CHANGE_FILE_NAME
            | FILE_NOTIFY_CHANGE_DIR_NAME
            | FILE_NOTIFY_CHANGE_SIZE
            | FILE_NOTIFY_CHANGE_LAST_WRITE;
        // SAFETY: the path is a valid string during the call.
        let handle =
            unsafe { FindFirstChangeNotificationW(&HSTRING::from(path), with_subfolders, filter) }?;
        Ok(Self(handle))
    }

    fn again(&self) -> io::Result<()> {
        // SAFETY: the handle is open.
        Ok(unsafe { FindNextChangeNotification(self.0) }?)
    }
}

impl Drop for Folder {
    fn drop(&mut self) {
        // SAFETY: the handle is open, and nobody uses it later.
        let _ = unsafe { FindCloseChangeNotification(self.0) };
    }
}

#[cfg(test)]
mod tests {
    use std::fs;
    use std::sync::Arc;
    use std::sync::atomic::{AtomicUsize, Ordering};

    use super::*;
    use crate::testing;

    /// Only a broken watcher takes this long.
    const PATIENCE: Duration = Duration::from_secs(20);

    struct Rig {
        folder: testing::Folder,
        paths: Paths,
        calls: Arc<AtomicUsize>,
    }

    impl Rig {
        fn new(name: &str) -> Self {
            let folder = testing::Folder::new(name);
            let paths = Paths::at(&folder.0);
            paths.create().unwrap();
            let calls = Arc::new(AtomicUsize::new(0));
            let counter = Arc::clone(&calls);
            start(&paths, move || {
                counter.fetch_add(1, Ordering::AcqRel);
            })
            .unwrap();
            Self {
                folder,
                paths,
                calls,
            }
        }

        fn calls(&self) -> usize {
            self.calls.load(Ordering::Acquire)
        }

        /// Waits for another call, and for the silence after it.
        fn expect_call(&self, what: &str, action: impl FnOnce()) {
            let before = self.calls();
            action();
            let deadline = Instant::now() + PATIENCE;
            while self.calls() == before {
                assert!(Instant::now() < deadline, "no call after {what}");
                thread::sleep(Duration::from_millis(5));
            }
            thread::sleep(2 * SETTLE);
        }
    }

    #[test]
    fn writes_in_a_row_are_reported_once() {
        let rig = Rig::new("row");
        let theme = rig.paths.theme("default").join("theme.toml");
        for file in [rig.paths.config(), theme] {
            // On a busy machine a pause can be long enough to count as the end.
            let is_steady = || {
                let before = rig.calls();
                let mut longest = Duration::ZERO;
                rig.expect_call("20 writes", || {
                    for index in 0..20 {
                        let started = Instant::now();
                        fs::write(&file, index.to_string()).unwrap();
                        thread::sleep(Duration::from_millis(10));
                        longest = longest.max(started.elapsed());
                    }
                });
                if longest < SETTLE / 2 {
                    assert_eq!(rig.calls() - before, 1, "{}", file.display());
                }
                longest < SETTLE / 2
            };
            assert!((0..10).any(|_| is_steady()));
        }
    }

    #[test]
    fn a_replaced_file_is_reported() {
        let rig = Rig::new("replaced");
        let draft = rig.folder.0.join("draft");
        rig.expect_call("a new file", || fs::write(&draft, "x").unwrap());
        rig.expect_call("a replaced file", || {
            fs::rename(&draft, rig.paths.config()).unwrap();
        });
        rig.expect_call("a renamed theme", || {
            fs::rename(rig.paths.theme("default"), rig.paths.theme("a")).unwrap();
        });
    }

    #[test]
    fn a_recreated_themes_folder_is_watched_again() {
        let rig = Rig::new("recreated");
        rig.expect_call("the removal", || {
            fs::remove_dir_all(rig.paths.themes()).unwrap();
        });
        rig.expect_call("the return", || rig.paths.create().unwrap());
        let theme = |text: &str| {
            fs::write(rig.paths.theme("default").join("theme.toml"), text).unwrap();
        };
        rig.expect_call("a write", || theme("x"));

        // The old watch follows the moved folder.
        rig.expect_call("the move", || {
            fs::rename(rig.paths.themes(), rig.folder.0.join("old")).unwrap();
        });
        rig.expect_call("another return", || rig.paths.create().unwrap());
        rig.expect_call("another write", || theme("y"));
    }

    #[test]
    fn a_file_that_never_rests_is_still_reported() {
        let rig = Rig::new("restless");
        let end = Instant::now() + LONGEST + Duration::from_secs(1);
        while Instant::now() < end {
            fs::write(rig.paths.config(), "x").unwrap();
            thread::sleep(Duration::from_millis(50));
        }
        assert!(rig.calls() > 0);
    }

    #[test]
    fn a_deleted_data_folder_is_reported() {
        let rig = Rig::new("deleted");
        rig.expect_call("the removal", || {
            fs::remove_dir_all(&rig.folder.0).unwrap();
        });
    }
}
