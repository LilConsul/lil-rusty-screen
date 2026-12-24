//! The theme editor. This is the only crate that knows GPUI.

pub mod i18n;
pub mod system;
pub mod ui;

use lrs_control::Paths;

rust_i18n::i18n!("locales", fallback = "en");

pub struct Options {
    pub paths: Paths,
    /// Simulated sensors instead of real hardware.
    pub fake: bool,
}

impl Options {
    pub fn parse(mut args: impl Iterator<Item = String>) -> Result<Self, String> {
        let mut data = None;
        let mut fake = false;
        while let Some(arg) = args.next() {
            match &*arg {
                "--data" => data = Some(args.next().ok_or("--data needs a folder")?),
                "--fake" => fake = true,
                _ => return Err(format!("unknown argument: {arg}")),
            }
        }
        let paths = match data {
            Some(folder) => Paths::at(folder),
            None => Paths::user().map_err(|error| error.to_string())?,
        };
        Ok(Self { paths, fake })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn arguments() {
        let parse = |args: &[&str]| Options::parse(args.iter().map(|&arg| arg.to_owned()));
        let options = parse(&["--data", "x", "--fake"]).unwrap();
        assert_eq!(options.paths.root(), std::path::Path::new("x"));
        assert!(options.fake);
        assert_eq!(parse(&["--data"]).err().unwrap(), "--data needs a folder");
        assert_eq!(parse(&["x"]).err().unwrap(), "unknown argument: x");
    }
}
