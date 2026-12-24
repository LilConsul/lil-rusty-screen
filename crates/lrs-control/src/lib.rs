//! The user's files: where they are, `config.toml`, and the channel to the monitor.

mod config;
#[cfg_attr(
    not(test),
    expect(dead_code, reason = "the server and the client follow")
)]
mod message;
mod paths;
#[cfg_attr(
    not(test),
    expect(dead_code, reason = "the server and the client follow")
)]
mod pipe;

pub use config::{Config, ConfigError, Loaded, OffWhen};
pub use message::{
    Command, DarkReason, DisplayStatus, MAX_MESSAGE, PROTOCOL, Problem, Source, Status, Welcome,
};
pub use paths::Paths;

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
