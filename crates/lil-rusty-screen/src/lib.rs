//! What the console tool and the monitor share.

use std::time::Duration;

pub mod control;
pub mod dark;
pub mod end;
pub mod errand;
pub mod log;
pub mod monitor;
pub mod session;
pub mod setup;
pub mod show;
pub mod stop;
pub mod tray;
pub mod updates;
pub mod watch;

/// Rates need two samples, and the slowest such collector (`processes`) samples every 2 s.
pub const WARM_UP: Duration = Duration::from_secs(3);
/// The pause between two attempts to open the display.
pub const RECONNECT: Duration = Duration::from_secs(2);

#[cfg(test)]
pub(crate) mod testing {
    use std::path::PathBuf;

    /// An empty folder, removed at the end.
    pub struct Folder(pub PathBuf);

    impl Folder {
        pub fn new(name: &str) -> Self {
            let name = format!("lrs-{}-{name}", std::process::id());
            let path = std::env::temp_dir().join(name);
            let _ = std::fs::remove_dir_all(&path);
            std::fs::create_dir_all(&path).unwrap();
            Self(path)
        }
    }

    impl Drop for Folder {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }
}
