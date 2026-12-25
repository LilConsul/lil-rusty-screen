//! Names of things that come from the core, such as element kinds and sensors.

use gpui_kit::SharedString;
use rust_i18n::t;

/// The translation of `key`, or `english` if there is none: new things need no change here.
pub fn name(key: &str, english: &str) -> SharedString {
    let text = t!(key);
    if text == key {
        english.to_owned().into()
    } else {
        text.into_owned().into()
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use std::path::Path;

    use super::*;

    #[test]
    fn unknown_things_keep_their_english_name() {
        assert_eq!(name("kind.not-invented-yet", "Gauge"), "Gauge");
        assert_eq!(name("window.title", "x"), "lil-rusty-screen editor");
    }

    /// The text of every source file of this crate.
    pub fn sources() -> Vec<String> {
        fn read(folder: &Path, found: &mut Vec<String>) {
            for entry in std::fs::read_dir(folder).unwrap() {
                let path = entry.unwrap().path();
                if path.is_dir() {
                    read(&path, found);
                } else {
                    found.push(std::fs::read_to_string(path).unwrap());
                }
            }
        }
        let mut found = Vec::new();
        let folder = Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
        read(&folder, &mut found);
        found
    }

    /// The keys in `t!("…")` of all sources.
    fn keys() -> Vec<String> {
        let mut found = Vec::new();
        for source in sources() {
            for (at, start) in source.match_indices(concat!("t", "!(")) {
                let is_macro = !source[..at].ends_with(|c: char| c.is_alphanumeric() || c == '_');
                let argument = source[at + start.len()..].trim_start();
                if let (true, Some(rest)) = (is_macro, argument.strip_prefix('"')) {
                    found.push(rest.split('"').next().unwrap().to_owned());
                }
            }
        }
        found
    }

    #[test]
    fn every_key_is_in_the_english_file() {
        let mut found = keys();
        found.retain(|key| key != "…");
        assert!(!found.is_empty(), "{found:?}");
        for key in found {
            assert_ne!(t!(&*key), key, "missing in en.yml");
        }
    }
}
