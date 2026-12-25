//! Changes in `config.toml`.

use std::path::PathBuf;
use std::{fs, io};

use lrs_control::{Config, Paths};
use toml_edit::{DocumentMut, Item, Table, TableLike, Value};

use crate::storage::files;
use crate::theme::document::Form;

pub struct Settings {
    file: PathBuf,
    config: Config,
}

impl Settings {
    /// With an unreadable file, the defaults and the reason.
    pub fn load(paths: &Paths) -> (Self, Option<String>) {
        let mut settings = Self {
            file: paths.config(),
            config: Config::default(),
        };
        let problem = settings.reload().err();
        (settings, problem)
    }

    pub fn config(&self) -> &Config {
        &self.config
    }

    pub fn reload(&mut self) -> Result<(), String> {
        let text = self.read()?;
        self.config = self.parse(&text)?;
        Ok(())
    }

    /// Changes one key such as `display.off_when.sleep`; `None` removes it. Reads the file again
    /// first, and leaves a broken one as it is.
    pub fn set(&mut self, key: &str, value: Option<Value>) -> Result<(), String> {
        let text = self.read()?;
        self.parse(&text)?;
        let (form, unmarked) = Form::split(&text);
        let mut document: DocumentMut = unmarked.parse().map_err(|error| format!("{error}"))?;
        put(document.as_table_mut(), key, value);
        let text = form.apply(document.to_string());
        let config = self.parse(&text)?;
        files::replace(&self.file, text.as_bytes())
            .map_err(|error| format!("{}: {error}", self.file.display()))?;
        self.config = config;
        Ok(())
    }

    fn read(&self) -> Result<String, String> {
        match fs::read_to_string(&self.file) {
            Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(String::new()),
            Err(error) => Err(format!("{}: {error}", self.file.display())),
            Ok(text) => Ok(text),
        }
    }

    fn parse(&self, text: &str) -> Result<Config, String> {
        let models: Vec<_> = lrs_lcd::models().iter().map(|model| model.name).collect();
        let loaded = Config::parse(text, &self.file, &models);
        Ok(loaded.map_err(|error| error.to_string())?.config)
    }
}

fn put(mut table: &mut dyn TableLike, key: &str, value: Option<Value>) {
    let mut path: Vec<_> = key.split('.').collect();
    let last = path.pop().expect("`split` gives at least one part");
    for part in path {
        let next = table
            .entry(part)
            .or_insert_with(|| Item::Table(Table::new()));
        table = next.as_table_like_mut().expect("the settings were read");
    }
    match (table.get_mut(last).and_then(Item::as_value_mut), value) {
        (_, None) => {
            table.remove(last);
        }
        (Some(old), Some(mut value)) => {
            *value.decor_mut() = old.decor().clone();
            *old = value;
        }
        (None, Some(value)) => {
            table.insert(last, Item::Value(value));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tests::Folder;

    fn settings(folder: &Folder, text: &str) -> Settings {
        let paths = Paths::at(folder.path());
        fs::write(paths.config(), text).unwrap();
        let (settings, problem) = Settings::load(&paths);
        assert_eq!(problem, None);
        settings
    }

    fn text(folder: &Folder) -> String {
        fs::read_to_string(folder.path().join("config.toml")).unwrap()
    }

    #[test]
    fn settings_keep_comments_and_unknown_keys() {
        let folder = Folder::new("settings");
        let start = "\u{feff}# mine\r\ntheme = \"a\" # why\r\nnew = 1\r\n\r\n[display]\r\n# hot\r\nbrightness = 20\r\n";
        let mut settings = settings(&folder, start);
        settings.set("theme", Some("b".into())).unwrap();
        settings.set("display.brightness", Some(30.into())).unwrap();
        assert_eq!(
            text(&folder),
            start.replace("\"a\"", "\"b\"").replace("20", "30")
        );
        assert_eq!(settings.config().theme, "b");
        assert_eq!(settings.config().brightness, 30);
        settings.set("display.brightness", None).unwrap();
        assert_eq!(settings.config().brightness, Config::default().brightness);
    }

    #[test]
    fn a_setting_in_a_new_table() {
        let folder = Folder::new("new-table");
        let paths = Paths::at(folder.path());
        let (mut settings, problem) = Settings::load(&paths);
        assert_eq!(problem, None);
        settings.set("theme", Some("b".into())).unwrap();
        settings
            .set("display.off_when.sleep", Some(false.into()))
            .unwrap();
        settings.set("display.brightness", Some(7.into())).unwrap();
        let text = text(&folder);
        assert!(text.contains("[display.off_when]\nsleep = false"), "{text}");
        let config = settings.config();
        assert!(!config.off_when.sleep && config.off_when.locked);
        assert_eq!((config.brightness, &*config.theme), (7, "b"));
        let (again, _) = Settings::load(&paths);
        assert_eq!(again.config(), config);
    }

    #[test]
    fn a_broken_config_is_not_overwritten() {
        let folder = Folder::new("broken-config");
        let mut settings = settings(&folder, "theme = \"a\"\n");
        let broken = "theme = \"a\"\nbright = = 1\n";
        fs::write(folder.path().join("config.toml"), broken).unwrap();
        let error = settings.set("theme", Some("b".into())).unwrap_err();
        assert!(error.contains("config.toml:2"), "{error}");
        assert_eq!(text(&folder), broken);
        assert_eq!(settings.config().theme, "a");
    }

    #[test]
    fn a_bad_value_is_not_written() {
        let folder = Folder::new("bad-value");
        let start = "theme = \"a\"\n";
        let mut settings = settings(&folder, start);
        assert!(
            settings
                .set("display.brightness", Some(200.into()))
                .is_err()
        );
        assert_eq!(text(&folder), start);
    }

    #[test]
    fn changes_from_outside_stay() {
        let folder = Folder::new("outside");
        let mut settings = settings(&folder, "theme = \"a\"\n");
        fs::write(folder.path().join("config.toml"), "theme = \"c\"\n").unwrap();
        settings.set("display.brightness", Some(9.into())).unwrap();
        assert_eq!(settings.config().theme, "c");
    }
}
