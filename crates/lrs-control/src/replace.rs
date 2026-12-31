//! Writing a file that another program may read at the same time.

use std::path::Path;
use std::time::Duration;
use std::{fs, io, thread};

/// Another program may read the file at this moment.
const TRIES: u32 = 20;

/// Replaces the file in one step: nobody sees half of it, and a full disk loses nothing.
pub fn replace_file(file: &Path, content: &[u8]) -> io::Result<()> {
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

    use super::*;
    use crate::tests::Folder;

    #[test]
    fn a_reader_never_sees_half_a_file() {
        let folder = Folder::new("replace");
        let file = folder.0.join("theme.toml");
        let texts = ["a".repeat(50_000), "b".repeat(90_000)];
        replace_file(&file, texts[0].as_bytes()).unwrap();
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
                replace_file(&file, texts[step % 2].as_bytes()).unwrap();
            }
            is_done.store(true, Ordering::Relaxed);
            assert!(reader.join().unwrap() > 0);
        });
        assert_eq!(fs::read_dir(&folder.0).unwrap().count(), 1);
    }

    #[test]
    fn a_read_only_file_stays() {
        let folder = Folder::new("read-only");
        let file = folder.0.join("theme.toml");
        fs::write(&file, "old").unwrap();
        let mut permissions = fs::metadata(&file).unwrap().permissions();
        permissions.set_readonly(true);
        fs::set_permissions(&file, permissions.clone()).unwrap();
        assert!(replace_file(&file, b"new").is_err());
        assert_eq!(fs::read_to_string(&file).unwrap(), "old");
        assert_eq!(fs::read_dir(&folder.0).unwrap().count(), 1);
        #[expect(clippy::permissions_set_readonly_false, reason = "on Windows")]
        permissions.set_readonly(false);
        fs::set_permissions(&file, permissions).unwrap();
    }

    #[test]
    fn a_missing_folder_is_an_error() {
        assert!(replace_file(Path::new("no such folder/theme.toml"), b"").is_err());
    }
}
