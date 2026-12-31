//! The user's files: where they are, `config.toml`, and the channel to the monitor.

mod client;
mod config;
mod message;
mod paths;
mod pipe;
mod replace;
mod server;

/// Held by the monitor while it runs: one in each Windows session.
pub const MONITOR_MUTEX: &str = r"Local\lil-rusty-screen-monitor";
/// Held by the editor while it is open. `installer/setup.iss` waits for it too.
pub const EDITOR_MUTEX: &str = r"Local\lil-rusty-screen-editor-open";

use windows::Win32::Foundation::CloseHandle;
use windows::Win32::System::Threading::{OpenMutexW, SYNCHRONIZATION_SYNCHRONIZE};
use windows::core::HSTRING;

pub use client::{Client, Event, RequestError};
pub use config::{Config, ConfigError, Loaded, OffWhen};
pub use message::{
    Command, DarkReason, DisplayStatus, MAX_MESSAGE, PROTOCOL, Problem, Source, Status, Welcome,
};
pub use paths::Paths;
pub use replace::replace_file;
pub use server::{ClientId, Handler, Publisher, Server};

/// Whether some program holds the mutex.
pub fn has_mutex(name: &str) -> bool {
    let name = HSTRING::from(name);
    // SAFETY: `name` is valid, and the handle is closed once.
    unsafe {
        let mutex = OpenMutexW(SYNCHRONIZATION_SYNCHRONIZE, false, &name);
        mutex.map(|mutex| CloseHandle(mutex)).is_ok()
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use std::path::PathBuf;

    /// An empty folder, removed at the end.
    pub struct Folder(pub PathBuf);

    impl Folder {
        pub fn new(name: &str) -> Self {
            let name = format!("lrs-control-{}-{name}", std::process::id());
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
