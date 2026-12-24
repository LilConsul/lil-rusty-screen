use std::path::{Path, PathBuf};
use std::{fs, io};

const DEFAULT_THEME: &str = include_str!("../../../themes/default/theme.toml");

/// Where the user's settings, themes and log are.
#[derive(Debug, Clone)]
pub struct Paths {
    root: PathBuf,
}

impl Paths {
    /// `%APPDATA%\lil-rusty-screen`
    pub fn user() -> io::Result<Self> {
        let data = std::env::var_os("APPDATA")
            .ok_or_else(|| io::Error::new(io::ErrorKind::NotFound, "APPDATA is not set"))?;
        Ok(Self::at(Path::new(&data).join("lil-rusty-screen")))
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

    pub fn themes(&self) -> PathBuf {
        self.root.join("themes")
    }

    pub fn theme(&self, name: &str) -> PathBuf {
        self.themes().join(name)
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tests::Folder;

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
    fn files_are_in_the_root() {
        let paths = Paths::at("root");
        assert_eq!(paths.config(), Path::new("root/config.toml"));
        assert_eq!(paths.log(), Path::new("root/monitor.log"));
        assert_eq!(paths.theme("a"), Path::new("root/themes/a"));
    }
}
