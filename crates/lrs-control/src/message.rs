//! What the monitor and its clients say to each other: one JSON object per line.

use std::fmt;
use std::path::PathBuf;

use serde::{Deserialize, Serialize, Serializer};

use crate::config::ConfigError;

/// Raised when an older program could not read the messages any more. `hello`, `stop` and their
/// answers keep their form for ever, so that programs of different versions can part.
pub const PROTOCOL: u32 = 1;

/// The longest message in bytes, with the line end.
pub const MAX_MESSAGE: usize = 1 << 20;

/// What a client asks for.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "request", rename_all = "snake_case")]
pub enum Command {
    /// `text` is a `theme.toml`, `folder` the absolute path of its images and fonts.
    ShowDraft { text: String, folder: PathBuf },
    /// Ends the draft.
    ShowSaved,
    /// Sends every pixel again.
    Redraw,
    /// Turns the display off and ends the monitor.
    Stop,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Problem {
    #[serde(serialize_with = "lossy")]
    pub file: Option<PathBuf>,
    pub line: Option<usize>,
    pub message: String,
}

/// A name that is no valid text must not keep the message from being sent.
fn lossy<S: Serializer>(file: &Option<PathBuf>, serializer: S) -> Result<S::Ok, S::Error> {
    file.as_ref()
        .map(|file| file.to_string_lossy())
        .serialize(serializer)
}

impl From<ConfigError> for Problem {
    fn from(error: ConfigError) -> Self {
        Self {
            file: Some(error.file),
            line: error.line,
            message: error.reason,
        }
    }
}

impl From<String> for Problem {
    fn from(message: String) -> Self {
        Self {
            file: None,
            line: None,
            message,
        }
    }
}

impl fmt::Display for Problem {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        if let Some(file) = &self.file {
            write!(f, "{}:", file.display())?;
            if let Some(line) = self.line {
                write!(f, "{line}:")?;
            }
            f.write_str(" ")?;
        }
        f.write_str(&self.message)
    }
}

/// The display is up to date when `shown` equals `wanted`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Status {
    pub display: DisplayStatus,
    pub source: Source,
    /// The number of the latest state that somebody asked for.
    pub wanted: u64,
    /// The last one whose pixels are all on the display.
    pub shown: Option<u64>,
    /// Mistakes in the files.
    pub problems: Vec<Problem>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Source {
    Saved { theme: String },
    Draft,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "state", rename_all = "snake_case")]
pub enum DisplayStatus {
    /// Nothing was connected yet.
    Waiting,
    Connected {
        model: String,
        port: String,
    },
    NotFound,
    /// Another program uses the port.
    Busy {
        message: String,
    },
    NotResponding,
    Failed {
        message: String,
    },
    /// Off on purpose.
    Dark {
        reasons: Vec<DarkReason>,
    },
}

impl fmt::Display for DisplayStatus {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::Waiting => "waiting",
            Self::Connected { model, port } => return write!(f, "{model} on {port}"),
            Self::NotFound => "display not found, waiting for it",
            Self::Busy { message } | Self::Failed { message } => message,
            Self::NotResponding => "the display stopped responding: unplug it and plug it in again",
            Self::Dark { .. } => "display off",
        })
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DarkReason {
    Sleep,
    MonitorsOff,
    Locked,
    /// By the user, in the tray menu.
    TurnedOff,
}

/// The answer to `hello`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Welcome {
    pub protocol: u32,
    pub version: String,
    /// `None` if the client has another protocol, and may not understand it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub status: Option<Status>,
}

#[derive(Debug, PartialEq, Serialize)]
pub(crate) struct ToMonitor {
    pub id: u64,
    #[serde(flatten)]
    pub request: Request,
}

/// Why a line is no message, with its id if it has one.
#[derive(Debug)]
pub(crate) struct BadRequest {
    pub id: Option<u64>,
    pub reason: String,
}

impl ToMonitor {
    pub fn read(line: &str) -> Result<Self, BadRequest> {
        #[derive(Deserialize)]
        struct Head {
            id: u64,
            #[serde(default)]
            request: String,
            protocol: Option<u32>,
        }
        let bad = |id| {
            move |error: serde_json::Error| BadRequest {
                id,
                reason: error.to_string(),
            }
        };
        let head: Head = serde_json::from_str(line).map_err(bad(None))?;
        // One enum for all requests would be read without telling what is wrong.
        let request = match (&*head.request, head.protocol) {
            ("hello", Some(protocol)) => Request::Hello { protocol },
            _ => Request::Command(serde_json::from_str(line).map_err(bad(Some(head.id)))?),
        };
        Ok(Self {
            id: head.id,
            request,
        })
    }
}

#[derive(Debug, PartialEq, Serialize)]
#[serde(tag = "request", rename_all = "snake_case")]
pub(crate) enum Request {
    Hello {
        protocol: u32,
    },
    #[serde(untagged)]
    Command(Command),
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(untagged)]
pub(crate) enum FromMonitor {
    Reply {
        id: u64,
        #[serde(flatten)]
        outcome: Outcome,
    },
    Status {
        status: Status,
    },
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum Outcome {
    Ok(Answer),
    Error(Problem),
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(untagged)]
pub(crate) enum Answer {
    Welcome(Welcome),
    /// Of the state that is wanted now.
    Number {
        number: u64,
    },
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    use super::*;

    fn status(display: DisplayStatus, source: Source, shown: Option<u64>) -> Status {
        Status {
            display,
            source,
            wanted: 8,
            shown,
            problems: Vec::new(),
        }
    }

    #[test]
    fn the_json_is_stable() {
        let to_monitor = |id, request| ToMonitor { id, request };
        for (message, json) in [
            (
                to_monitor(1, Request::Hello { protocol: 1 }),
                r#"{"id":1,"request":"hello","protocol":1}"#,
            ),
            (
                to_monitor(
                    2,
                    Request::Command(Command::ShowDraft {
                        text: "name = \"a\"\n".into(),
                        folder: PathBuf::from("C:\\t"),
                    }),
                ),
                r#"{"id":2,"request":"show_draft","text":"name = \"a\"\n","folder":"C:\\t"}"#,
            ),
            (
                to_monitor(3, Request::Command(Command::ShowSaved)),
                r#"{"id":3,"request":"show_saved"}"#,
            ),
            (
                to_monitor(4, Request::Command(Command::Redraw)),
                r#"{"id":4,"request":"redraw"}"#,
            ),
            (
                to_monitor(5, Request::Command(Command::Stop)),
                r#"{"id":5,"request":"stop"}"#,
            ),
        ] {
            assert_eq!(serde_json::to_string(&message).unwrap(), json);
            assert_eq!(ToMonitor::read(json).unwrap(), message);
        }

        let first = Status {
            display: DisplayStatus::Waiting,
            source: Source::Draft,
            wanted: 3,
            shown: None,
            problems: Vec::new(),
        };
        let connected = DisplayStatus::Connected {
            model: "M".into(),
            port: "COM4".into(),
        };
        let saved = Source::Saved {
            theme: "default".into(),
        };
        let dark = DisplayStatus::Dark {
            reasons: vec![DarkReason::Sleep, DarkReason::Locked],
        };
        let problem = Problem {
            file: Some(PathBuf::from("C:\\t\\theme.toml")),
            line: Some(3),
            message: "unknown key".into(),
        };
        let welcome = |status| Welcome {
            protocol: 1,
            version: "0.1.0".into(),
            status,
        };
        let reply = |id, outcome| FromMonitor::Reply { id, outcome };
        for (message, json) in [
            (
                reply(1, Outcome::Ok(Answer::Welcome(welcome(Some(first))))),
                r#"{"id":1,"ok":{"protocol":1,"version":"0.1.0","status":{"display":{"state":"waiting"},"source":{"kind":"draft"},"wanted":3,"shown":null,"problems":[]}}}"#,
            ),
            (
                reply(1, Outcome::Ok(Answer::Welcome(welcome(None)))),
                r#"{"id":1,"ok":{"protocol":1,"version":"0.1.0"}}"#,
            ),
            (
                reply(2, Outcome::Ok(Answer::Number { number: 8 })),
                r#"{"id":2,"ok":{"number":8}}"#,
            ),
            (
                reply(2, Outcome::Error(problem)),
                r#"{"id":2,"error":{"file":"C:\\t\\theme.toml","line":3,"message":"unknown key"}}"#,
            ),
            (
                FromMonitor::Status {
                    status: status(connected, saved, Some(8)),
                },
                r#"{"status":{"display":{"state":"connected","model":"M","port":"COM4"},"source":{"kind":"saved","theme":"default"},"wanted":8,"shown":8,"problems":[]}}"#,
            ),
            (
                FromMonitor::Status {
                    status: status(dark, Source::Draft, None),
                },
                r#"{"status":{"display":{"state":"dark","reasons":["sleep","locked"]},"source":{"kind":"draft"},"wanted":8,"shown":null,"problems":[]}}"#,
            ),
        ] {
            assert_eq!(serde_json::to_string(&message).unwrap(), json);
            assert_eq!(serde_json::from_str::<FromMonitor>(json).unwrap(), message);
        }
    }

    #[test]
    fn unknown_fields_are_ignored() {
        let json = r#"{"status":{"display":{"state":"waiting","since":1},"source":{"kind":"draft"},"wanted":1,"shown":null,"problems":[],"new":[1]}}"#;
        let FromMonitor::Status { status } = serde_json::from_str(json).unwrap() else {
            panic!("not a status");
        };
        assert_eq!(status.display, DisplayStatus::Waiting);
    }

    #[test]
    fn an_unknown_request_is_named() {
        let error = ToMonitor::read(r#"{"id":7,"request":"dance"}"#).unwrap_err();
        assert_eq!(error.id, Some(7));
        assert!(error.reason.contains("`dance`"), "{error:?}");
        let error = ToMonitor::read(r#"{"id":8}"#).unwrap_err();
        assert_eq!(error.id, Some(8));
        for line in ["dance", r#"{"request":"stop"}"#, "[1]"] {
            assert_eq!(ToMonitor::read(line).unwrap_err().id, None);
        }
    }

    #[test]
    fn display_problems_have_the_texts_of_the_log() {
        let message = || "x".to_owned();
        for (display, text) in [
            (DisplayStatus::NotFound, "display not found, waiting for it"),
            (
                DisplayStatus::NotResponding,
                "the display stopped responding: unplug it and plug it in again",
            ),
            (DisplayStatus::Busy { message: message() }, "x"),
            (DisplayStatus::Failed { message: message() }, "x"),
        ] {
            assert_eq!(display.to_string(), text);
        }
    }

    #[test]
    fn a_file_whose_name_is_no_text_can_be_reported() {
        use std::os::windows::ffi::OsStringExt;
        let name = std::ffi::OsString::from_wide(&[0x61, 0xd800]);
        let problem = Problem {
            file: Some(name.into()),
            line: None,
            message: "m".into(),
        };
        let json = serde_json::to_string(&problem).unwrap();
        assert_eq!(
            json,
            "{\"file\":\"a\u{fffd}\",\"line\":null,\"message\":\"m\"}"
        );
    }

    #[test]
    fn a_problem_names_its_place() {
        let problem = |file: Option<&str>, line| Problem {
            file: file.map(PathBuf::from),
            line,
            message: "m".into(),
        };
        assert_eq!(problem(Some("a"), Some(3)).to_string(), "a:3: m");
        assert_eq!(problem(Some("a"), None).to_string(), "a: m");
        assert_eq!(problem(None, None).to_string(), "m");
    }
}
