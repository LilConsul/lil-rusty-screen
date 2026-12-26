//! Ends the monitor that runs in this Windows session, for the installer.

use std::thread;
use std::time::{Duration, Instant};

use lrs_control::{Client, Command, Paths, has_mutex};

/// To turn the display off, and for a monitor that has just started to listen.
pub const LIMIT: Duration = Duration::from_secs(15);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Ended {
    Stopped,
    NotRunning,
    /// It does not answer, or it uses another folder.
    StillRuns,
}

/// Asks the monitor of `paths` to stop, and waits until the display is off. The monitor holds
/// `mutex` as long as it runs, whatever its folder.
pub fn monitor(paths: &Paths, mutex: &str, limit: Duration) -> Ended {
    if !has_mutex(mutex) {
        return Ended::NotRunning;
    }
    let deadline = Instant::now() + limit;
    let mut is_asked = false;
    while has_mutex(mutex) {
        if Instant::now() >= deadline {
            return Ended::StillRuns;
        }
        is_asked = is_asked || ask(paths);
        thread::sleep(Duration::from_millis(50));
    }
    Ended::Stopped
}

fn ask(paths: &Paths) -> bool {
    let client = paths.pipe().and_then(|pipe| Client::connect(&pipe, |_| {}));
    client.is_ok_and(|(client, _)| client.request(&Command::Stop).is_ok())
}

#[cfg(test)]
mod tests {
    use std::sync::{Arc, Mutex};

    use lrs_control::{
        ClientId, DisplayStatus, Handler, Problem, Publisher, Server, Source, Status,
    };
    use windows::Win32::Foundation::HANDLE;
    use windows::Win32::System::Threading::CreateMutexW;
    use windows::core::{HSTRING, Owned};

    use super::*;
    use crate::testing::Folder;

    struct Held(#[expect(dead_code, reason = "closed when dropped")] Owned<HANDLE>);

    // SAFETY: a handle belongs to the process, not to a thread.
    unsafe impl Send for Held {}

    fn hold(name: &str) -> Held {
        // SAFETY: the name is valid, and only `Owned` closes the handle.
        Held(unsafe { Owned::new(CreateMutexW(None, false, &HSTRING::from(name)).unwrap()) })
    }

    struct Monitor(Mutex<Option<Held>>);

    impl Handler for Monitor {
        fn run(&self, _: ClientId, command: Command) -> Result<u64, Problem> {
            assert_eq!(command, Command::Stop);
            self.0.lock().unwrap().take();
            Ok(1)
        }

        fn gone(&self, _: ClientId) {}
    }

    fn mutex(test: &str) -> String {
        format!(r"Local\lrs-end-{}-{test}", std::process::id())
    }

    #[test]
    fn a_monitor_is_asked_to_stop() {
        let folder = Folder::new("end");
        let paths = Paths::at(&folder.0);
        let mutex = mutex("asked");
        let limit = Duration::from_secs(10);
        assert_eq!(monitor(&paths, &mutex, limit), Ended::NotRunning);

        let handler = Arc::new(Monitor(Mutex::new(Some(hold(&mutex)))));
        let status = Status {
            display: DisplayStatus::Waiting,
            source: Source::Draft,
            wanted: 0,
            shown: None,
            problems: Vec::new(),
        };
        let publisher = Publisher::new(status);
        let _server = Server::start(&paths.pipe().unwrap(), publisher, handler).unwrap();
        assert_eq!(monitor(&paths, &mutex, limit), Ended::Stopped);
    }

    #[test]
    fn a_monitor_of_another_folder_goes_on() {
        let folder = Folder::new("end-other");
        let mutex = mutex("other");
        let _held = hold(&mutex);
        let limit = Duration::from_millis(100);
        assert_eq!(
            monitor(&Paths::at(&folder.0), &mutex, limit),
            Ended::StillRuns
        );
    }
}
