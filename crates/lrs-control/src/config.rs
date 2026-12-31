use std::path::{Path, PathBuf};
use std::{fmt, fs, io};

use serde::Deserialize;
use toml::Spanned;

/// The settings in `config.toml`, checked.
#[derive(Debug, Clone, PartialEq)]
pub struct Config {
    /// A folder in `themes`.
    pub theme: String,
    /// `None` finds a connected one.
    pub model: Option<String>,
    /// `None` finds it.
    pub port: Option<String>,
    pub brightness: u8,
    /// Moves the picture a little now and then against image retention.
    pub pixel_shift: bool,
    pub off_when: OffWhen,
    pub ping: Option<String>,
    /// Whether the programs ask for a new version once a day.
    pub check_updates: bool,
}

/// When the display goes dark with the PC.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct OffWhen {
    pub sleep: bool,
    pub locked: bool,
    pub monitors_off: bool,
}

#[derive(Debug, Clone)]
pub struct Loaded {
    pub config: Config,
    /// Unknown keys.
    pub warnings: Vec<String>,
}

#[derive(Debug)]
pub struct ConfigError {
    pub file: PathBuf,
    pub line: Option<usize>,
    pub reason: String,
}

impl fmt::Display for ConfigError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}:", self.file.display())?;
        if let Some(line) = self.line {
            write!(f, "{line}:")?;
        }
        write!(f, " {}", self.reason)
    }
}

impl std::error::Error for ConfigError {}

impl Default for OffWhen {
    fn default() -> Self {
        Self {
            sleep: true,
            locked: true,
            monitors_off: true,
        }
    }
}

impl Default for Config {
    fn default() -> Self {
        Self {
            theme: "default".into(),
            model: None,
            port: None,
            brightness: 20,
            pixel_shift: true,
            off_when: OffWhen::default(),
            ping: None,
            check_updates: true,
        }
    }
}

/// A name that ends a path belongs to a table that is not checked further.
const KNOWN_KEYS: [&str; 11] = [
    "theme",
    "display.model",
    "display.port",
    "display.brightness",
    "display.pixel_shift",
    "display.off_when.sleep",
    "display.off_when.locked",
    "display.off_when.monitors_off",
    "sensors.ping",
    "updates.check",
    // Read by the editor alone.
    "editor",
];

#[derive(Default, Deserialize)]
#[serde(default)]
struct Raw {
    theme: Option<Spanned<String>>,
    display: RawDisplay,
    sensors: RawSensors,
    updates: RawUpdates,
}

#[derive(Default, Deserialize)]
#[serde(default)]
struct RawDisplay {
    model: Option<Spanned<String>>,
    port: Option<Spanned<String>>,
    brightness: Option<Spanned<i64>>,
    pixel_shift: Option<bool>,
    off_when: RawOffWhen,
}

#[derive(Default, Deserialize)]
#[serde(default)]
struct RawOffWhen {
    sleep: Option<bool>,
    locked: Option<bool>,
    monitors_off: Option<bool>,
}

#[derive(Default, Deserialize)]
#[serde(default)]
struct RawUpdates {
    check: Option<bool>,
}

#[derive(Default, Deserialize)]
#[serde(default)]
struct RawSensors {
    ping: Option<Spanned<String>>,
}

impl Config {
    /// A missing file means the defaults.
    pub fn load(file: &Path, models: &[&str]) -> Result<Loaded, ConfigError> {
        match fs::read_to_string(file) {
            Ok(text) => Self::parse(&text, file, models),
            Err(error) if error.kind() == io::ErrorKind::NotFound => Self::parse("", file, models),
            Err(error) => Err(ConfigError {
                file: file.to_owned(),
                line: None,
                reason: error.to_string(),
            }),
        }
    }

    /// `file` is only for messages, `models` are the names that `model` may have.
    pub fn parse(text: &str, file: &Path, models: &[&str]) -> Result<Loaded, ConfigError> {
        let text = text.strip_prefix('\u{feff}').unwrap_or(text);
        let error = |start: Option<usize>, reason: String| ConfigError {
            file: file.to_owned(),
            line: start.map(|start| 1 + text[..start].matches('\n').count()),
            reason,
        };
        let syntax =
            |err: toml::de::Error| error(err.span().map(|span| span.start), err.message().into());

        let raw: Raw = toml::from_str(text).map_err(syntax)?;
        let table: toml::Table = toml::from_str(text).map_err(syntax)?;
        let mut warnings = Vec::new();
        find_unknown("", &table, &mut warnings);

        let defaults = Self::default();
        let RawDisplay {
            model,
            port,
            brightness,
            pixel_shift,
            off_when,
        } = raw.display;
        let config = Self {
            theme: check(&error, raw.theme, |name| match is_folder_name(&name) {
                true => Ok(name),
                false => Err("`theme` must be the name of a folder in themes".into()),
            })?
            .unwrap_or(defaults.theme),
            model: check(&error, model, |name| known_model(name, models))?.flatten(),
            port: check(&error, port, port_name)?.flatten(),
            brightness: check(&error, brightness, |percent| match u8::try_from(percent) {
                Ok(percent @ 0..=100) => Ok(percent),
                _ => Err("`brightness` must be from 0 to 100".into()),
            })?
            .unwrap_or(defaults.brightness),
            pixel_shift: pixel_shift.unwrap_or(true),
            off_when: OffWhen {
                sleep: off_when.sleep.unwrap_or(true),
                locked: off_when.locked.unwrap_or(true),
                monitors_off: off_when.monitors_off.unwrap_or(true),
            },
            ping: check(&error, raw.sensors.ping, |host| match host.trim() {
                "" => Err("`ping` must be a host name or an address".into()),
                _ => Ok(host),
            })?,
            check_updates: raw.updates.check.unwrap_or(true),
        };
        Ok(Loaded { config, warnings })
    }
}

/// Applies `convert` to a given value; its message gets the line of the value.
fn check<T, U>(
    error: &impl Fn(Option<usize>, String) -> ConfigError,
    value: Option<Spanned<T>>,
    convert: impl FnOnce(T) -> Result<U, String>,
) -> Result<Option<U>, ConfigError> {
    let Some(value) = value else {
        return Ok(None);
    };
    let start = value.span().start;
    convert(value.into_inner())
        .map(Some)
        .map_err(|reason| error(Some(start), reason))
}

fn is_folder_name(name: &str) -> bool {
    let is_special = |c: char| c.is_control() || r#"\/:*?"<>|"#.contains(c);
    !name.contains(is_special) && !name.trim_matches(['.', ' ']).is_empty()
}

fn known_model(name: String, models: &[&str]) -> Result<Option<String>, String> {
    if name == "auto" {
        return Ok(None);
    }
    if models.contains(&&*name) {
        return Ok(Some(name));
    }
    let known: Vec<_> = ["auto"]
        .iter()
        .chain(models)
        .map(|m| format!("{m:?}"))
        .collect();
    let (last, first) = known.split_last().expect("`auto` is always there");
    let known = if first.is_empty() {
        last.clone()
    } else {
        format!("{} or {last}", first.join(", "))
    };
    Err(format!("unknown `model` {name:?}: expected {known}"))
}

fn port_name(name: String) -> Result<Option<String>, String> {
    if name == "auto" {
        return Ok(None);
    }
    let upper = name.to_ascii_uppercase();
    let number = upper
        .strip_prefix("COM")
        .and_then(|n| n.parse::<u16>().ok());
    match number {
        Some(1..) => Ok(Some(upper)),
        _ => Err("`port` must be \"auto\" or a name like \"COM3\"".into()),
    }
}

fn find_unknown(parent: &str, table: &toml::Table, warnings: &mut Vec<String>) {
    for (key, value) in table {
        let path = format!("{parent}{key}");
        if KNOWN_KEYS.contains(&&*path) {
            continue;
        }
        let inside = format!("{path}.");
        match value {
            toml::Value::Table(table) if KNOWN_KEYS.iter().any(|key| key.starts_with(&inside)) => {
                find_unknown(&inside, table, warnings);
            }
            _ => warnings.push(format!("unknown key `{path}`")),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tests::Folder;

    const MODELS: &[&str] = &["Turing Smart Screen 3.5\"", "Other"];

    fn parse(text: &str) -> Result<Loaded, ConfigError> {
        Config::parse(text, Path::new("config.toml"), MODELS)
    }

    #[test]
    fn the_documented_file_is_the_defaults() {
        let documented = r#"
theme = "default"            # a folder in themes/

[display]
model = "auto"               # or a model's name
port = "auto"                # or "COM3"
brightness = 20
pixel_shift = true           # moves the picture a little against image retention

[display.off_when]
sleep = true
locked = true
monitors_off = true

[sensors]
# ping = "1.1.1.1"

[updates]
check = true

[editor]
language = "en"
"#;
        for text in [documented, ""] {
            let loaded = parse(text).unwrap();
            assert_eq!(loaded.config, Config::default());
            assert!(loaded.warnings.is_empty(), "{:?}", loaded.warnings);
        }
        let folder = Folder::new("missing-config");
        let loaded = Config::load(&folder.0.join("config.toml"), MODELS).unwrap();
        assert_eq!(loaded.config, Config::default());

        let config = Config::default();
        assert_eq!((&*config.theme, config.brightness), ("default", 20));
        assert!(config.pixel_shift);
        let OffWhen {
            sleep,
            locked,
            monitors_off,
        } = config.off_when;
        assert!(sleep && locked && monitors_off);
    }

    #[test]
    fn updates_are_checked_by_default() {
        for (text, is_on) in [
            ("", true),
            ("[updates]", true),
            ("[updates]\ncheck = true", true),
            ("[updates]\ncheck = false", false),
        ] {
            let loaded = parse(text).unwrap();
            assert_eq!(loaded.config.check_updates, is_on, "{text}");
            assert!(loaded.warnings.is_empty(), "{:?}", loaded.warnings);
        }
        assert_eq!(parse("[updates]\ncheck = 1").unwrap_err().line, Some(2));
    }

    #[test]
    fn every_key_is_read() {
        let loaded = parse(
            r#"
theme = "Моя тема"
[display]
model = "Turing Smart Screen 3.5\""
port = "COM12"
brightness = 100
pixel_shift = false
off_when = { sleep = false, locked = false, monitors_off = false }
[sensors]
ping = "example.org"
[updates]
check = false
"#,
        );
        let expected = Config {
            theme: "Моя тема".into(),
            model: Some(MODELS[0].into()),
            port: Some("COM12".into()),
            brightness: 100,
            pixel_shift: false,
            off_when: OffWhen {
                sleep: false,
                locked: false,
                monitors_off: false,
            },
            ping: Some("example.org".into()),
            check_updates: false,
        };
        assert_eq!(loaded.unwrap().config, expected);
    }

    #[test]
    fn mistakes_name_the_line() {
        for (line, reason) in [
            ("brightness = 101", "`brightness` must be from 0 to 100"),
            ("brightness = -1", "`brightness` must be from 0 to 100"),
            (
                "brightness = \"x\"",
                "invalid type: string \"x\", expected i64",
            ),
            (
                "port = \"3\"",
                "`port` must be \"auto\" or a name like \"COM3\"",
            ),
            (
                "model = \"Nope\"",
                "unknown `model` \"Nope\": expected \"auto\", \"Turing Smart Screen 3.5\\\"\" \
                 or \"Other\"",
            ),
            (
                "off_when.sleep = 1",
                "invalid type: integer `1`, expected a boolean",
            ),
        ] {
            for text in [
                format!("# first\n[display]\n{line}\n"),
                format!("\u{feff}# first\r\n[display]\r\n{line}\r\n"),
            ] {
                let error = parse(&text).unwrap_err();
                assert_eq!((error.line, &*error.reason), (Some(3), reason));
                assert_eq!(error.to_string(), format!("config.toml:3: {reason}"));
            }
        }
        for name in ["../x", "a/b", "a\\\\b", "", ".", "..", "C:"] {
            let error = parse(&format!("\ntheme = \"{name}\"")).unwrap_err();
            let reason = "`theme` must be the name of a folder in themes";
            assert_eq!((error.line, &*error.reason), (Some(2), reason), "{name}");
        }
        assert_eq!(parse("theme = \"a\"\n[display").unwrap_err().line, Some(2));
        let blank = parse("[sensors]\nping = \" \"").unwrap_err();
        assert_eq!(blank.reason, "`ping` must be a host name or an address");
    }

    #[test]
    fn unknown_keys_are_warnings() {
        let loaded = parse(
            "them = 1\n[display]\nbrightnes = 5\nport = \"COM3\"\noff_when.lock = true\n\
             [editor]\nlanguage = 5\nnew = 1\n",
        )
        .unwrap();
        assert_eq!(loaded.config.port.as_deref(), Some("COM3"));
        let mut warnings = loaded.warnings;
        warnings.sort();
        assert_eq!(
            warnings,
            [
                "unknown key `display.brightnes`",
                "unknown key `display.off_when.lock`",
                "unknown key `them`"
            ]
        );
    }
}
