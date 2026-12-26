//! Whether Windows starts the monitor when the user signs in.

use std::io;

use lrs_control::Paths;
use windows::Win32::Foundation::{
    ERROR_FILE_NOT_FOUND, ERROR_MORE_DATA, ERROR_SUCCESS, WIN32_ERROR,
};
use windows::Win32::System::Registry::{
    HKEY_CURRENT_USER, REG_ROUTINE_FLAGS, REG_SZ, REG_VALUE_TYPE, RRF_RT_REG_BINARY, RRF_RT_REG_SZ,
    RegDeleteKeyValueW, RegGetValueW, RegSetKeyValueW,
};
use windows::core::HSTRING;

use crate::monitor::link::MONITOR;

const RUN: &str = "Run";
const APPROVED: &str = r"Explorer\StartupApproved\Run";
const NAME: &str = "lil-rusty-screen";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AutostartState {
    On,
    Off,
    /// Only the user can turn it on again, in Task Manager.
    OffInTaskManager,
}

pub struct Autostart {
    /// Under the current user, with what Windows starts and what Task Manager turned off.
    key: String,
    command: String,
}

impl Autostart {
    /// For the monitor beside this program.
    pub fn of(paths: &Paths) -> Self {
        let program = std::env::current_exe().unwrap_or_default();
        let mut command = format!("\"{}\"", program.with_file_name(MONITOR).display());
        if Paths::user().is_ok_and(|user| user.root() != paths.root()) {
            let root = paths.root().display().to_string();
            // Before a quote, two of them stand for one.
            let end = root.len() - root.trim_end_matches('\\').len();
            command += &format!(" --data \"{root}{}\"", "\\".repeat(end));
        }
        Self {
            key: r"Software\Microsoft\Windows\CurrentVersion".into(),
            command,
        }
    }

    pub fn state(&self) -> AutostartState {
        let run = read(&self.path(RUN), RRF_RT_REG_SZ).map(|bytes| {
            let units: Vec<_> = bytes
                .as_chunks()
                .0
                .iter()
                .map(|&two| u16::from_le_bytes(two))
                .collect();
            String::from_utf16_lossy(&units)
                .trim_end_matches('\0')
                .to_lowercase()
        });
        if run != Some(self.command.to_lowercase()) {
            return AutostartState::Off;
        }
        // Odd means off; the rest is the time of it.
        let approved = read(&self.path(APPROVED), RRF_RT_REG_BINARY);
        match approved.as_deref() {
            Some([first, ..]) if first % 2 == 1 => AutostartState::OffInTaskManager,
            _ => AutostartState::On,
        }
    }

    /// Leaves alone what Task Manager wrote.
    pub fn set(&self, on: bool) -> io::Result<()> {
        let path = self.path(RUN);
        if on {
            let text = self.command.encode_utf16().chain([0]);
            let bytes: Vec<_> = text.flat_map(u16::to_le_bytes).collect();
            return write(&path, REG_SZ, &bytes);
        }
        // SAFETY: both names are valid.
        let result = unsafe { RegDeleteKeyValueW(HKEY_CURRENT_USER, &path, &HSTRING::from(NAME)) };
        match result {
            ERROR_FILE_NOT_FOUND => Ok(()),
            result => check(result),
        }
    }

    fn path(&self, key: &str) -> HSTRING {
        HSTRING::from(format!(r"{}\{key}", self.key))
    }
}

fn read(path: &HSTRING, kind: REG_ROUTINE_FLAGS) -> Option<Vec<u8>> {
    let name = HSTRING::from(NAME);
    let mut bytes = vec![0; 1024];
    loop {
        let mut size = bytes.len() as u32;
        // SAFETY: `bytes` has room for `size` bytes, and both names are valid.
        let result = unsafe {
            let bytes = Some(bytes.as_mut_ptr().cast());
            RegGetValueW(
                HKEY_CURRENT_USER,
                path,
                &name,
                kind,
                None,
                bytes,
                Some(&mut size),
            )
        };
        match result {
            ERROR_SUCCESS => {
                bytes.truncate(size as usize);
                return Some(bytes);
            }
            ERROR_MORE_DATA => bytes.resize(bytes.len() * 2, 0),
            _ => return None,
        }
    }
}

/// Also creates the key.
fn write(path: &HSTRING, kind: REG_VALUE_TYPE, bytes: &[u8]) -> io::Result<()> {
    let name = HSTRING::from(NAME);
    // SAFETY: `bytes` is readable, and both names are valid.
    check(unsafe {
        let data = Some(bytes.as_ptr().cast());
        RegSetKeyValueW(
            HKEY_CURRENT_USER,
            path,
            &name,
            kind.0,
            data,
            bytes.len() as u32,
        )
    })
}

fn check(result: WIN32_ERROR) -> io::Result<()> {
    match result {
        ERROR_SUCCESS => Ok(()),
        error => Err(io::Error::from_raw_os_error(error.0 as i32)),
    }
}

#[cfg(test)]
mod tests {
    use windows::Win32::System::Registry::{REG_BINARY, RegDeleteTreeW};

    use super::*;

    struct Key(String);

    impl Drop for Key {
        fn drop(&mut self) {
            // SAFETY: the name is valid.
            let _ = unsafe { RegDeleteTreeW(HKEY_CURRENT_USER, &HSTRING::from(&*self.0)) };
        }
    }

    fn autostart(key: &Key, command: &str) -> Autostart {
        Autostart {
            key: key.0.clone(),
            command: command.into(),
        }
    }

    /// As Task Manager does it.
    fn turn(key: &Key, first: u8) {
        let mut bytes = [0; 12];
        bytes[0] = first;
        let path = HSTRING::from(format!(r"{}\{APPROVED}", key.0));
        write(&path, REG_BINARY, &bytes).unwrap();
    }

    #[test]
    fn autostart_shows_what_windows_has() {
        let name = format!(r"Software\lrs-editor-test-{}", std::process::id());
        let key = Key(name);
        let here = autostart(&key, r#""C:\Мои программы\monitor.exe""#);
        assert_eq!(here.state(), AutostartState::Off);
        here.set(false).unwrap();
        here.set(true).unwrap();
        assert_eq!(here.state(), AutostartState::On);
        for (first, state) in [
            (2, AutostartState::On),
            (3, AutostartState::OffInTaskManager),
            (6, AutostartState::On),
            (7, AutostartState::OffInTaskManager),
        ] {
            turn(&key, first);
            assert_eq!(here.state(), state, "{first}");
        }
        // It stays off until the user changes it there.
        here.set(true).unwrap();
        assert_eq!(here.state(), AutostartState::OffInTaskManager);
        turn(&key, 2);

        // The program was moved: Windows starts one that is not there any more.
        let moved = autostart(&key, r#""D:\monitor.exe""#);
        assert_eq!(moved.state(), AutostartState::Off);
        moved.set(true).unwrap();
        assert_eq!(moved.state(), AutostartState::On);
        assert_eq!(
            autostart(&key, r#""d:\Monitor.exe""#).state(),
            AutostartState::On
        );
        moved.set(false).unwrap();
        assert_eq!(moved.state(), AutostartState::Off);
    }

    #[test]
    fn the_command_has_quotes_and_the_folder_of_the_settings() {
        let command = Autostart::of(&Paths::at(r"C:\my data")).command;
        assert!(command.starts_with('"'), "{command}");
        assert!(
            command.ends_with(&format!("{MONITOR}\" --data \"C:\\my data\"")),
            "{command}"
        );
        // A single one before the quote would be read as a part of the name.
        for (folder, written) in [(r"C:\data\", r"C:\data\\"), (r"D:\", r"D:\\")] {
            let command = Autostart::of(&Paths::at(folder)).command;
            assert!(command.ends_with(&format!(" \"{written}\"")), "{command}");
        }
        if let Ok(user) = Paths::user() {
            let command = Autostart::of(&user).command;
            assert!(command.ends_with(&format!("{MONITOR}\"")), "{command}");
        }
    }
}
