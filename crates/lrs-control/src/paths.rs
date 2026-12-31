use std::path::{Path, PathBuf};
use std::{fs, io};

use windows::Win32::System::RemoteDesktop::ProcessIdToSessionId;

const DEFAULT_THEME: &str = include_str!("../default-theme.toml");

/// Beside the programs, it makes them portable. The zip of a release has it.
const PORTABLE: &str = "portable.txt";

/// Where the user's settings, themes and log are.
#[derive(Debug, Clone)]
pub struct Paths {
    root: PathBuf,
}

impl Paths {
    /// `%APPDATA%\lil-rusty-screen`, or `data` beside a portable program.
    pub fn user() -> io::Result<Self> {
        if let Some(paths) = std::env::current_exe()
            .ok()
            .and_then(|program| Self::portable(program.parent()?))
        {
            return Ok(paths);
        }
        let data = std::env::var_os("APPDATA")
            .ok_or_else(|| io::Error::new(io::ErrorKind::NotFound, "APPDATA is not set"))?;
        Ok(Self::at(Path::new(&data).join("lil-rusty-screen")))
    }

    fn portable(programs: &Path) -> Option<Self> {
        let is_portable = programs.join(PORTABLE).exists();
        is_portable.then(|| Self::at(programs.join("data")))
    }

    pub fn at(root: impl Into<PathBuf>) -> Self {
        Self { root: root.into() }
    }

    pub fn root(&self) -> &Path {
        &self.root
    }

    pub fn config(&self) -> PathBuf {
        self.root.join("config.toml")
    }

    pub fn log(&self) -> PathBuf {
        self.root.join("monitor.log")
    }

    /// What both programs know about new versions.
    pub fn updates(&self) -> PathBuf {
        self.root.join("updates.json")
    }

    pub fn themes(&self) -> PathBuf {
        self.root.join("themes")
    }

    pub fn theme(&self, name: &str) -> PathBuf {
        self.themes().join(name)
    }

    /// The full name of the pipe of a monitor that uses this folder in this Windows session.
    pub fn pipe(&self) -> io::Result<String> {
        // Without a separator at the end.
        let root: PathBuf = std::path::absolute(&self.root)?.components().collect();
        let mut session = 0;
        // SAFETY: `session` is writable.
        unsafe { ProcessIdToSessionId(std::process::id(), &mut session) }?;
        let hash = hash(&root.to_string_lossy().to_lowercase());
        Ok(format!(r"\\.\pipe\lil-rusty-screen-{session}-{hash:016x}"))
    }

    /// Creates the folders, with the default theme if there is no `themes` folder yet.
    pub fn create(&self) -> io::Result<()> {
        fs::create_dir_all(&self.root)?;
        if self.themes().exists() {
            return Ok(());
        }
        // Moved into place whole: a `themes` folder without the theme would stay like that.
        let draft = self.root.join(format!("themes.{}.tmp", std::process::id()));
        fs::create_dir_all(draft.join("default"))?;
        fs::write(draft.join("default").join("theme.toml"), DEFAULT_THEME)?;
        fs::rename(&draft, self.themes()).or_else(|error| {
            let _ = fs::remove_dir_all(&draft);
            // Another program may have been faster.
            if self.themes().exists() {
                Ok(())
            } else {
                Err(error)
            }
        })
    }
}

/// FNV-1a. The hash of the standard library may differ between two compilers.
fn hash(text: &str) -> u64 {
    text.bytes().fold(0xcbf2_9ce4_8422_2325, |hash, byte| {
        (hash ^ u64::from(byte)).wrapping_mul(0x0100_0000_01b3)
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tests::Folder;

    /// A package for crates.io cannot have files from outside its folder.
    #[test]
    fn the_default_theme_is_a_copy() {
        let original =
            Path::new(env!("CARGO_MANIFEST_DIR")).join("../../themes/default/theme.toml");
        assert!(
            fs::read_to_string(original).unwrap() == DEFAULT_THEME,
            "copy themes/default/theme.toml to crates/lrs-control/default-theme.toml"
        );
    }

    #[test]
    fn create_never_overwrites() {
        let folder = Folder::new("create");
        let paths = Paths::at(folder.0.join("new"));
        paths.create().unwrap();
        let theme = paths.theme("default").join("theme.toml");
        assert!(fs::read_to_string(&theme).unwrap().contains("[[element]]"));

        fs::write(&theme, "mine").unwrap();
        paths.create().unwrap();
        assert_eq!(fs::read_to_string(&theme).unwrap(), "mine");

        fs::remove_dir_all(paths.theme("default")).unwrap();
        paths.create().unwrap();
        assert_eq!(fs::read_dir(paths.themes()).unwrap().count(), 0);
    }

    #[test]
    fn a_portable_program_keeps_its_files_beside_it() {
        let folder = Folder::new("portable");
        assert!(Paths::portable(&folder.0).is_none());
        fs::write(folder.0.join(PORTABLE), "").unwrap();
        let paths = Paths::portable(&folder.0).unwrap();
        assert_eq!(paths.root(), folder.0.join("data"));
    }

    #[test]
    fn files_are_in_the_root() {
        let paths = Paths::at("root");
        assert_eq!(paths.config(), Path::new("root/config.toml"));
        assert_eq!(paths.log(), Path::new("root/monitor.log"));
        assert_eq!(paths.theme("a"), Path::new("root/themes/a"));
    }

    #[test]
    fn the_pipe_belongs_to_the_folder() {
        let pipe = |root: &str| Paths::at(root).pipe().unwrap();
        let capitals = std::path::absolute("a").unwrap();
        let capitals = capitals.to_str().unwrap().to_uppercase();
        assert_eq!(pipe("a"), pipe(&capitals));
        assert_eq!(pipe("a"), pipe("a\\"));
        assert_ne!(pipe("a"), pipe("b"));

        let name = pipe("a");
        let name = name.strip_prefix(r"\\.\pipe\lil-rusty-screen-").unwrap();
        assert!(!name.contains('\\'), "{name}");
    }
}
