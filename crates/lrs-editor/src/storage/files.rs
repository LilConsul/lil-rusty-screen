//! The files of the user, which other programs may change too.

use std::io;

use crate::theme::editing::Editing;

/// The text of a file that another program wrote, or why it has none.
pub type Theirs = Result<String, String>;

/// What happened to the file of the open theme.
#[derive(Debug, PartialEq, Eq)]
pub enum Outside {
    Unchanged,
    /// There is nothing to lose.
    Reload(String),
    /// Both the file and the open theme changed.
    Ask(Theirs),
    Gone,
}

pub fn outside(editing: &Editing, on_disk: io::Result<String>) -> Outside {
    match on_disk {
        Ok(text) if text == editing.on_disk() => Outside::Unchanged,
        Ok(text) if editing.is_saved() || text == editing.document().text() => {
            Outside::Reload(text)
        }
        Ok(text) => Outside::Ask(Ok(text)),
        Err(error) if error.kind() == io::ErrorKind::NotFound && !editing.on_disk().is_empty() => {
            Outside::Gone
        }
        // In another encoding.
        Err(error) if error.kind() == io::ErrorKind::InvalidData && !editing.is_saved() => {
            Outside::Ask(Err(error.to_string()))
        }
        // Gone before, or being written at this moment.
        Err(_) => Outside::Unchanged,
    }
}

#[cfg(test)]
mod tests {
    use lrs_theme::element_kinds;

    use super::*;
    use crate::tests::theme_text;
    use crate::theme::document::Document;

    #[test]
    fn an_outside_change_asks_only_with_unsaved_changes() {
        let text = theme_text("");
        let other = text.replace("Test", "Other");
        let mut editing = Editing::open(".".into(), &text, element_kinds()).unwrap();
        let gone = || Err(io::ErrorKind::NotFound.into());
        assert_eq!(outside(&editing, Ok(text.clone())), Outside::Unchanged);
        assert_eq!(
            outside(&editing, Ok(other.clone())),
            Outside::Reload(other.clone())
        );
        let is_locked = Err(io::ErrorKind::PermissionDenied.into());
        assert_eq!(outside(&editing, is_locked), Outside::Unchanged);

        let rename = |name: &'static str| move |d: &mut Document| d.set_head("name", name.into());
        editing.change(None, rename("Mine")).unwrap();
        assert_eq!(outside(&editing, Ok(text.clone())), Outside::Unchanged);
        assert_eq!(
            outside(&editing, Ok(other.clone())),
            Outside::Ask(Ok(other.clone()))
        );
        // Someone wrote just what the editor has.
        editing.change(None, rename("Other")).unwrap();
        assert_eq!(outside(&editing, Ok(other.clone())), Outside::Reload(other));
        assert_eq!(outside(&editing, gone()), Outside::Gone);
        editing.set_saved(String::new());
        assert_eq!(outside(&editing, gone()), Outside::Unchanged);
        // The document has only one kind of line end.
        let mixed = text.replacen('\n', "\r\n", 1);
        let editing = Editing::open(".".into(), &mixed, element_kinds()).unwrap();
        assert!(editing.is_saved());
        assert_eq!(outside(&editing, Ok(mixed)), Outside::Unchanged);
    }
}
