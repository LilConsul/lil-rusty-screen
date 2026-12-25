//! The files of the user, which other programs may change too.

use std::path::Path;
use std::time::Duration;
use std::{fs, io, thread};

use crate::theme::editing::Editing;

/// Another program may read the file at this moment.
const TRIES: u32 = 20;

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

/// Replaces the file in one step: nobody sees half of it, and a full disk loses nothing.
pub fn replace(file: &Path, content: &[u8]) -> io::Result<()> {
    if fs::metadata(file).is_ok_and(|data| data.permissions().readonly()) {
        return Err(io::ErrorKind::PermissionDenied.into());
    }
    let mut draft = file.as_os_str().to_owned();
    draft.push(format!(".{}.tmp", std::process::id()));
    let result = fs::write(&draft, content).and_then(|()| rename(draft.as_ref(), file));
    if result.is_err() {
        let _ = fs::remove_file(&draft);
    }
    result
}

fn rename(from: &Path, to: &Path) -> io::Result<()> {
    let mut tries = 0;
    loop {
        tries += 1;
        match fs::rename(from, to) {
            Err(error) if error.kind() == io::ErrorKind::PermissionDenied && tries < TRIES => {
                thread::sleep(Duration::from_millis(10));
            }
            result => return result,
        }
    }
}

#[cfg(test)]
mod tests {
    use std::sync::atomic::{AtomicBool, Ordering};

    use lrs_theme::element_kinds;

    use super::*;
    use crate::tests::{Folder, theme_text};
    use crate::theme::document::Document;

    #[test]
    fn a_reader_never_sees_half_a_file() {
        let folder = Folder::new("replace");
        let file = folder.path().join("theme.toml");
        let texts = ["a".repeat(50_000), "b".repeat(90_000)];
        replace(&file, texts[0].as_bytes()).unwrap();
        let is_done = AtomicBool::new(false);
        thread::scope(|scope| {
            let reader = scope.spawn(|| {
                let mut reads = 0;
                while !is_done.load(Ordering::Relaxed) {
                    // Windows may hide or lock the file for a moment.
                    let Ok(text) = fs::read_to_string(&file) else {
                        continue;
                    };
                    assert!(texts.contains(&text), "{} bytes", text.len());
                    reads += 1;
                }
                reads
            });
            for step in 0..500 {
                replace(&file, texts[step % 2].as_bytes()).unwrap();
            }
            is_done.store(true, Ordering::Relaxed);
            assert!(reader.join().unwrap() > 0);
        });
        assert_eq!(fs::read_dir(folder.path()).unwrap().count(), 1);
    }

    #[test]
    fn a_read_only_file_stays() {
        let folder = Folder::new("read-only");
        let file = folder.path().join("theme.toml");
        fs::write(&file, "old").unwrap();
        let mut permissions = fs::metadata(&file).unwrap().permissions();
        permissions.set_readonly(true);
        fs::set_permissions(&file, permissions.clone()).unwrap();
        assert!(replace(&file, b"new").is_err());
        assert_eq!(fs::read_to_string(&file).unwrap(), "old");
        assert_eq!(fs::read_dir(folder.path()).unwrap().count(), 1);
        #[expect(clippy::permissions_set_readonly_false, reason = "on Windows")]
        permissions.set_readonly(false);
        fs::set_permissions(&file, permissions).unwrap();
    }

    #[test]
    fn a_missing_folder_is_an_error() {
        assert!(replace(Path::new("no such folder/theme.toml"), b"").is_err());
    }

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
