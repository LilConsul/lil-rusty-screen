//! Messages to stderr, or to a file for a program without a console.

use std::fs::File;
use std::io::{self, Seek, Write};
use std::path::Path;
use std::sync::{Mutex, PoisonError};

use windows::Win32::System::SystemInformation::GetLocalTime;

const LIMIT: usize = 256 * 1024;
const DROPPED: &str = "the log was full: earlier messages were dropped";

static FILE: Mutex<Option<LogFile>> = Mutex::new(None);

/// Unlike `eprintln!`, does not panic when stderr is closed.
pub fn line(message: &str) {
    // Nobody is left to hear about a failure here.
    let _ = match &mut *FILE.lock().unwrap_or_else(PoisonError::into_inner) {
        Some(file) => file.add(message),
        None => writeln!(io::stderr(), "{message}"),
    };
}

/// From now on, messages go to a new file at `path`.
pub fn to_file(path: &Path) -> io::Result<()> {
    let file = LogFile::create(path)?;
    *FILE.lock().unwrap_or_else(PoisonError::into_inner) = Some(file);
    Ok(())
}

struct LogFile {
    file: File,
    length: usize,
}

impl LogFile {
    fn create(path: &Path) -> io::Result<Self> {
        Ok(Self {
            file: File::create(path)?,
            length: 0,
        })
    }

    fn add(&mut self, message: &str) -> io::Result<()> {
        // SAFETY: no preconditions.
        let now = unsafe { GetLocalTime() };
        let time = format!(
            "{}-{:02}-{:02} {:02}:{:02}:{:02}",
            now.wYear, now.wMonth, now.wDay, now.wHour, now.wMinute, now.wSecond
        );
        let mut text = format!("{time} {message}\n");
        if self.length + text.len() > LIMIT {
            self.file.set_len(0)?;
            self.file.rewind()?;
            self.length = 0;
            text.insert_str(0, &format!("{time} {DROPPED}\n"));
        }
        self.file.write_all(text.as_bytes())?;
        self.length += text.len();
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use std::fs;

    use super::*;

    #[test]
    fn the_log_starts_again_when_full() {
        let name = format!("lrs-log-{}.log", std::process::id());
        let path = std::env::temp_dir().join(name);
        fs::write(&path, "from the last start").unwrap();
        let mut log = LogFile::create(&path).unwrap();
        log.add("first").unwrap();
        let text = fs::read_to_string(&path).unwrap();
        assert!(
            text.ends_with(" first\n") && !text.contains("last start"),
            "{text}"
        );

        for number in 0..3000 {
            log.add(&format!("{number} {}", "x".repeat(100))).unwrap();
        }
        log.add("the end").unwrap();
        let text = fs::read_to_string(&path).unwrap();
        fs::remove_file(&path).unwrap();
        assert!(text.len() < 256 * 1024, "{}", text.len());
        assert!(text.ends_with(" the end\n"));
        assert!(text.lines().next().unwrap().ends_with(DROPPED));
    }
}
