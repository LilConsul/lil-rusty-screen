//! Changes in `config.toml`.

use std::path::PathBuf;
use std::{fmt, fs, io};

use lrs_control::{Config, ConfigError, Paths};
use toml_edit::{DocumentMut, Item, Table, TableLike, Value};

use crate::i18n;
use crate::storage::files;
use crate::storage::gallery::Repository;
use crate::theme::document::Form;

/// The user's own themes; no repository is called so, because it has no slash.
const MINE: &str = "mine";

/// A part of the page *Themes*.
#[derive(Debug, Clone, PartialEq)]
pub enum Part {
    /// The themes of the user.
    Mine,
    Of(Repository),
}

impl Part {
    pub fn parse(text: &str) -> Option<Self> {
        match text {
            MINE => Some(Self::Mine),
            _ => Repository::parse(text).map(Self::Of),
        }
    }

    pub fn is(&self, other: &Self) -> bool {
        match (self, other) {
            (Self::Mine, Self::Mine) => true,
            (Self::Of(ours), Self::Of(theirs)) => ours.is(theirs),
            _ => false,
        }
    }
}

impl fmt::Display for Part {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Mine => f.write_str(MINE),
            Self::Of(repository) => repository.fmt(f),
        }
    }
}

pub struct Settings {
    file: PathBuf,
    content: Content,
    problem: Option<String>,
}

#[derive(Clone, PartialEq)]
struct Content {
    config: Config,
    language: Option<String>,
    repositories: Vec<Repository>,
    collapsed: Vec<Part>,
}

impl Settings {
    /// With an unreadable file, the defaults.
    pub fn load(paths: &Paths) -> Self {
        let mut settings = Self {
            file: paths.config(),
            content: Content {
                config: Config::default(),
                language: None,
                repositories: Vec::new(),
                collapsed: Vec::new(),
            },
            problem: None,
        };
        settings.reload();
        settings
    }

    pub fn config(&self) -> &Config {
        &self.content.config
    }

    /// Of the interface; one of `i18n::languages`.
    pub fn language(&self) -> String {
        let mut languages = i18n::languages().into_iter().map(|(language, _)| language);
        let wanted = self.content.language.as_ref();
        let language = languages.find(|language| Some(language) == wanted);
        language.unwrap_or_else(|| i18n::ENGLISH.to_owned())
    }

    /// Where the user gets themes besides our own ones.
    pub fn repositories(&self) -> &[Repository] {
        &self.content.repositories
    }

    /// What the user has collapsed on the page *Themes*.
    pub fn collapsed(&self) -> &[Part] {
        &self.content.collapsed
    }

    /// Why the file could not be read the last time.
    pub fn problem(&self) -> Option<&str> {
        self.problem.as_deref()
    }

    /// Whether anything is different now. A broken file keeps the last settings.
    pub fn reload(&mut self) -> bool {
        let read = self.read_all().map(|(_, content)| content);
        let old = (self.content.clone(), self.problem.take());
        match read {
            Ok(content) => self.content = content,
            Err(problem) => self.problem = Some(problem),
        }
        (&self.content, &self.problem) != (&old.0, &old.1)
    }

    /// Changes one key such as `display.off_when.sleep`; `None` removes it. Reads the file again
    /// first, and leaves a broken one as it is. What changes nothing is not written, so that a file
    /// without a key still follows the default of a later version.
    pub fn set(&mut self, key: &str, value: Option<Value>) -> Result<(), String> {
        let (text, content) = self.read_all()?;
        self.content = content;
        let (form, unmarked) = Form::split(&text);
        let mut document: DocumentMut = unmarked.parse().map_err(|error| format!("{error}"))?;
        put(document.as_table_mut(), key, value)?;
        let text = form.apply(document.to_string());
        // Only the new value can be wrong now, so nobody needs the file and the line.
        let content = self.parse(&text).map_err(|error| error.reason)?;
        if content == self.content {
            return Ok(());
        }
        files::replace(&self.file, text.as_bytes())
            .map_err(|error| format!("{}: {error}", self.file.display()))?;
        self.content = content;
        Ok(())
    }

    fn read_all(&self) -> Result<(String, Content), String> {
        let text = self.read()?;
        let content = self.parse(&text).map_err(|error| error.to_string())?;
        Ok((text, content))
    }

    fn read(&self) -> Result<String, String> {
        match fs::read_to_string(&self.file) {
            Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(String::new()),
            Err(error) => Err(format!("{}: {error}", self.file.display())),
            Ok(text) => Ok(text),
        }
    }

    fn parse(&self, text: &str) -> Result<Content, ConfigError> {
        let models: Vec<_> = lrs_lcd::models().iter().map(|model| model.name).collect();
        let config = Config::parse(text, &self.file, &models)?.config;
        let (_, unmarked) = Form::split(text);
        // It is TOML, or there would be no config.
        let document: DocumentMut = unmarked.parse().unwrap_or_default();
        let editor = |key| document.get("editor").and_then(|editor| editor.get(key));
        let language = editor("language").and_then(Item::as_str).map(str::to_owned);
        // What names no repository is left alone.
        let names = |key| {
            let names = editor(key).and_then(Item::as_array);
            names.into_iter().flatten().filter_map(Value::as_str)
        };
        Ok(Content {
            config,
            language,
            repositories: names("repositories")
                .filter_map(Repository::parse)
                .collect(),
            collapsed: names("collapsed").filter_map(Part::parse).collect(),
        })
    }
}

fn put(mut table: &mut dyn TableLike, key: &str, value: Option<Value>) -> Result<(), String> {
    let mut path: Vec<_> = key.split('.').collect();
    let last = path.pop().expect("`split` gives at least one part");
    for part in path {
        let next = table
            .entry(part)
            .or_insert_with(|| Item::Table(Table::new()));
        // Only `editor` may be something else: nobody checked it.
        let next = next.as_table_like_mut();
        table = next.ok_or_else(|| format!("`{part}` must be a table"))?;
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
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tests::Folder;

    fn settings(folder: &Folder, text: &str) -> Settings {
        let paths = Paths::at(folder.path());
        fs::write(paths.config(), text).unwrap();
        let settings = Settings::load(&paths);
        assert_eq!(settings.problem(), None);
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
        let mut settings = Settings::load(&paths);
        assert_eq!(settings.problem(), None);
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
        let again = Settings::load(&paths);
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
        let error = settings.set("display.brightness", Some(200.into()));
        assert_eq!(error.unwrap_err(), "`brightness` must be from 0 to 100");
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

    #[test]
    fn a_default_is_not_written() {
        let folder = Folder::new("default-value");
        let start = "[display]\nbrightness = 55 # dim\nport = \"COM250\"\n";
        let mut settings = settings(&folder, start);
        settings
            .set("display.off_when.sleep", Some(true.into()))
            .unwrap();
        settings.set("display.model", Some("auto".into())).unwrap();
        assert_eq!(text(&folder), start);
        // A key that is there keeps its line, with the comment.
        settings.set("display.brightness", Some(20.into())).unwrap();
        settings.set("display.port", Some("auto".into())).unwrap();
        let expected = start.replace("55", "20").replace("COM250", "auto");
        assert_eq!(text(&folder), expected);
    }

    #[test]
    fn an_unknown_language_falls_back_to_english() {
        let folder = Folder::new("language");
        for text in [
            "",
            "[editor]\nlanguage = \"xx\"\n",
            "[editor]\nlanguage = 1\n",
        ] {
            assert_eq!(settings(&folder, text).language(), "en");
        }
        let mut settings = settings(&folder, "editor = 1\n");
        assert_eq!(settings.language(), "en");
        let error = settings.set("editor.language", Some("en".into()));
        assert_eq!(error.unwrap_err(), "`editor` must be a table");
    }

    #[test]
    fn what_is_collapsed_is_read_from_the_config() {
        let folder = Folder::new("collapsed");
        let text = "[editor]\ncollapsed = [\"mine\", \"A/b\", \"no name\", 3]\n";
        let some = settings(&folder, text);
        let theirs = Part::Of(Repository::parse("a/B").unwrap());
        assert_eq!(some.collapsed().len(), 2);
        assert_eq!(some.collapsed()[0], Part::Mine);
        assert!(some.collapsed()[1].is(&theirs) && !Part::Mine.is(&theirs));
        for text in ["", "[editor]\ncollapsed = 1\n"] {
            assert_eq!(settings(&folder, text).collapsed(), []);
        }
    }

    #[test]
    fn a_change_or_a_mistake_is_noticed() {
        let folder = Folder::new("noticed");
        let mut settings = settings(&folder, "theme = \"a\"\n");
        assert!(!settings.reload());
        let file = folder.path().join("config.toml");
        fs::write(&file, "theme = 1\n").unwrap();
        assert!(settings.reload() && !settings.reload());
        assert!(settings.problem().unwrap().contains("config.toml:1"));
        assert_eq!(settings.config().theme, "a");
        fs::write(&file, "theme = \"b\"\n").unwrap();
        assert!(settings.reload());
        assert_eq!((settings.problem(), &*settings.config().theme), (None, "b"));
    }
}
