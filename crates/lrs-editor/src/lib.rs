//! The theme editor. This is the only crate that knows GPUI.
//!
//! [`ui`] is all that the user sees. It shows and changes the open [`theme`], turns the pointer into
//! changes with [`screen`], reads and writes the disk through [`storage`], and talks to the
//! [`monitor`], which draws on the display.

pub mod i18n;
pub mod monitor;
pub mod screen;
pub mod search;
pub mod storage;
pub mod system;
pub mod theme;
pub mod ui;
pub mod updating;

use lrs_control::Paths;

rust_i18n::i18n!("locales", fallback = "en");

pub struct Options {
    pub paths: Paths,
    /// Simulated sensors instead of real hardware.
    pub fake: bool,
    /// Where to ask for the newest version.
    pub address: String,
}

impl Options {
    pub fn parse(mut args: impl Iterator<Item = String>) -> Result<Self, String> {
        let mut data = None;
        let mut fake = false;
        let mut address = lrs_update::ADDRESS.to_owned();
        while let Some(arg) = args.next() {
            match &*arg {
                "--data" => data = Some(args.next().ok_or("--data needs a folder")?),
                "--fake" => fake = true,
                // To try an update before it is public.
                "--updates" if cfg!(debug_assertions) => {
                    address = args.next().ok_or("--updates needs an address")?;
                }
                _ => return Err(format!("unknown argument: {arg}")),
            }
        }
        let paths = match data {
            // The monitor has another working folder.
            Some(folder) => {
                Paths::at(std::path::absolute(folder).map_err(|error| error.to_string())?)
            }
            None => Paths::user().map_err(|error| error.to_string())?,
        };
        Ok(Self {
            paths,
            fake,
            address,
        })
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use lrs_sensors::{Group, GroupKind, Kind, Sensor, Snapshot, Value};
    use lrs_theme::ElementKind;

    use super::*;

    /// An empty folder, removed at the end.
    pub struct Folder(std::path::PathBuf);

    impl Folder {
        pub fn new(name: &str) -> Self {
            let name = format!("lrs-editor-{}-{name}", std::process::id());
            let path = std::env::temp_dir().join(name);
            let _ = std::fs::remove_dir_all(&path);
            std::fs::create_dir_all(&path).unwrap();
            Self(path)
        }

        pub fn path(&self) -> &std::path::Path {
            &self.0
        }
    }

    impl Drop for Folder {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    pub fn kind(kinds: &'static [ElementKind], key: &str) -> &'static ElementKind {
        kinds.iter().find(|kind| kind.key == key).unwrap()
    }

    /// An upright black theme with `elements` as TOML.
    pub fn theme_text(elements: &str) -> String {
        format!("name = \"Test\"\nsize = [320, 480]\nbackground = \"#000000\"\n{elements}")
    }

    /// Of one sensor with the full id `id`.
    pub fn snapshot(id: &str, value: f64) -> Snapshot {
        let (group, sensor) = id.split_once('/').unwrap();
        let sensor = Sensor {
            id: sensor.into(),
            name: sensor.into(),
            kind: Kind::Load,
            value: Some(Value::Number(value)),
        };
        let group = Group {
            id: group.into(),
            kind: GroupKind::Cpu,
            name: group.into(),
            sensors: vec![sensor],
        };
        Snapshot {
            groups: vec![group],
            diagnostics: Vec::new(),
        }
    }

    #[test]
    fn arguments() {
        let parse = |args: &[&str]| Options::parse(args.iter().map(|&arg| arg.to_owned()));
        let options = parse(&["--data", "x", "--fake"]).unwrap();
        // The monitor, which has another working folder, gets this path.
        let folder = std::env::current_dir().unwrap().join("x");
        assert_eq!(options.paths.root(), folder);
        assert!(options.fake);
        assert_eq!(parse(&["--data"]).err().unwrap(), "--data needs a folder");
        assert_eq!(parse(&["x"]).err().unwrap(), "unknown argument: x");
    }
}
