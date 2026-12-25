//! What the user sees beside *Show on display*.

use gpui_kit::SharedString;
use lrs_control::{DisplayStatus, Source};
use rust_i18n::t;

use crate::monitor::link::{Answer, Connection, News};

#[derive(Debug, Clone, PartialEq)]
pub enum Label {
    UpToDate,
    /// The display shows an earlier draft.
    Older,
    /// It shows another theme, or the saved one without the changes.
    NotShown,
    Sending,
    /// Off on purpose.
    Dark,
    Problem(SharedString),
    NotRunning,
    Changing,
    OtherFolder,
    OtherVersion(String),
}

/// `is_active_and_saved`: the open theme is the one in the settings, without unsaved changes.
pub fn label(news: &News, document: &str, is_active_and_saved: bool) -> Label {
    let status = match &news.connection {
        Connection::Connected(status) => status,
        Connection::NotRunning => return Label::NotRunning,
        Connection::Changing => return Label::Changing,
        Connection::OtherFolder => return Label::OtherFolder,
        Connection::OtherVersion(version) => return Label::OtherVersion(version.clone()),
        Connection::Failed(message) => return Label::Problem(message.clone().into()),
    };
    if let Some(Answer::Refused(problem)) = news.sent.as_ref().map(|sent| &sent.answer) {
        return Label::Problem(problem.to_string().into());
    }
    match &status.display {
        DisplayStatus::Connected { .. } => {}
        DisplayStatus::Waiting => return Label::Sending,
        DisplayStatus::Dark { .. } => return Label::Dark,
        // In the monitor's words, also for a state that is newer than the editor.
        other => return Label::Problem(other.to_string().into()),
    }
    let is_shown = |number: u64| status.shown.is_some_and(|shown| shown >= number);
    let draft = news.sent.as_ref().and_then(|sent| match sent.answer {
        Answer::Waiting => Some((sent, None)),
        // Another program may have ended the draft since.
        Answer::Number(number) if status.source == Source::Draft || status.wanted < number => {
            Some((sent, Some(number)))
        }
        _ => None,
    });
    match draft {
        Some((_, None)) => Label::Sending,
        Some((_, Some(number))) if !is_shown(number) => Label::Sending,
        Some((sent, _)) if sent.text == document => Label::UpToDate,
        Some(_) => Label::Older,
        None if !is_active_and_saved || status.source == Source::Draft => Label::NotShown,
        None if is_shown(status.wanted) => Label::UpToDate,
        None => Label::Sending,
    }
}

impl Label {
    pub fn text(&self) -> SharedString {
        let text = match self {
            Self::UpToDate => t!("display.up-to-date"),
            Self::Older => t!("display.older"),
            Self::NotShown => t!("display.not-shown"),
            Self::Sending => t!("display.sending"),
            Self::Dark => t!("display.dark"),
            Self::Problem(problem) => return problem.clone(),
            Self::NotRunning => t!("display.not-running"),
            Self::Changing => t!("display.changing"),
            Self::OtherFolder => t!("display.other-folder"),
            Self::OtherVersion(version) => t!("display.other-version", version = version),
        };
        text.into_owned().into()
    }
}

#[cfg(test)]
mod tests {
    use lrs_control::{DarkReason, Status};

    use super::*;
    use crate::monitor::link::Sent;

    fn connected() -> DisplayStatus {
        DisplayStatus::Connected {
            model: "M".into(),
            port: "COM250".into(),
        }
    }

    fn news(display: DisplayStatus, source: Source, wanted: u64, shown: Option<u64>) -> News {
        News {
            connection: Connection::Connected(Status {
                display,
                source,
                wanted,
                shown,
                problems: Vec::new(),
            }),
            sent: None,
        }
    }

    fn sent(news: News, text: &str, answer: Answer) -> News {
        News {
            sent: Some(Sent {
                text: text.into(),
                answer,
            }),
            ..news
        }
    }

    fn saved() -> Source {
        Source::Saved { theme: "a".into() }
    }

    #[test]
    fn the_label_follows_the_monitor() {
        let draft = |wanted, shown| news(connected(), Source::Draft, wanted, shown);
        let number = Answer::Number;
        for (news, is_active_and_saved, expected) in [
            // The saved theme.
            (
                news(connected(), saved(), 3, Some(3)),
                true,
                Label::UpToDate,
            ),
            (news(connected(), saved(), 3, Some(2)), true, Label::Sending),
            (news(connected(), saved(), 3, None), true, Label::Sending),
            (
                news(connected(), saved(), 3, Some(3)),
                false,
                Label::NotShown,
            ),
            // The draft on its way.
            (
                sent(draft(3, Some(3)), "now", Answer::Waiting),
                false,
                Label::Sending,
            ),
            (
                sent(draft(4, Some(3)), "now", number(4)),
                false,
                Label::Sending,
            ),
            (
                sent(news(connected(), saved(), 3, Some(3)), "now", number(4)),
                false,
                Label::Sending,
            ),
            (
                sent(draft(4, Some(4)), "now", number(4)),
                false,
                Label::UpToDate,
            ),
            (
                sent(draft(4, Some(4)), "before", number(4)),
                false,
                Label::Older,
            ),
            // Redrawn later.
            (
                sent(draft(5, Some(5)), "now", number(4)),
                false,
                Label::UpToDate,
            ),
            // Ended by another program, and shown by one.
            (
                sent(news(connected(), saved(), 6, Some(6)), "now", number(4)),
                false,
                Label::NotShown,
            ),
            (
                sent(news(connected(), saved(), 6, Some(6)), "now", number(4)),
                true,
                Label::UpToDate,
            ),
            (draft(4, Some(4)), true, Label::NotShown),
            // The display.
            (
                news(DisplayStatus::Waiting, saved(), 1, None),
                true,
                Label::Sending,
            ),
            (
                news(
                    DisplayStatus::Dark {
                        reasons: vec![DarkReason::Locked],
                    },
                    saved(),
                    1,
                    Some(1),
                ),
                true,
                Label::Dark,
            ),
            (
                news(DisplayStatus::NotFound, saved(), 1, None),
                true,
                Label::Problem("display not found, waiting for it".into()),
            ),
            (
                news(
                    DisplayStatus::Busy {
                        message: "COM250 is in use".into(),
                    },
                    saved(),
                    1,
                    None,
                ),
                true,
                Label::Problem("COM250 is in use".into()),
            ),
            (
                news(DisplayStatus::NotResponding, saved(), 1, None),
                true,
                Label::Problem(DisplayStatus::NotResponding.to_string().into()),
            ),
            // The draft has a mistake.
            (
                sent(
                    draft(4, Some(4)),
                    "now",
                    Answer::Refused("bad".to_owned().into()),
                ),
                false,
                Label::Problem("bad".into()),
            ),
        ] {
            assert_eq!(
                label(&news, "now", is_active_and_saved),
                expected,
                "{news:?}"
            );
        }
        for (connection, expected) in [
            (Connection::NotRunning, Label::NotRunning),
            (Connection::Changing, Label::Changing),
            (Connection::OtherFolder, Label::OtherFolder),
            (
                Connection::OtherVersion("9".into()),
                Label::OtherVersion("9".into()),
            ),
            (Connection::Failed("no".into()), Label::Problem("no".into())),
        ] {
            let sent = None;
            assert_eq!(label(&News { connection, sent }, "now", true), expected);
        }
    }
}
