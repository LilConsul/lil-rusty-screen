//! Where the files, the clients and the drawing loop of the monitor meet.

use std::path::PathBuf;
use std::sync::{Mutex, MutexGuard, PoisonError};

use lrs_control::{ClientId, Command, DisplayStatus, Handler, Problem, Publisher, Status};
use lrs_sensors::Waker;
use windows::Win32::System::Memory::{HeapOptimizeResources, HeapSetInformation};
use windows::Win32::System::SystemServices::HEAP_OPTIMIZE_RESOURCES_INFORMATION;

use crate::dark::Dark;
use crate::monitor::Monitor;
use crate::show::{Inbox, Report, Wanted};
use crate::{tray, updates};

/// The only one that fills the inbox of the drawing loop.
pub struct Control {
    state: Mutex<State>,
    inbox: Inbox,
    publisher: Publisher,
    root: PathBuf,
    dark: &'static Dark,
    waker: Waker,
    stop: Box<dyn Fn() + Send + Sync>,
}

struct State {
    monitor: Monitor,
    report: Report,
}

impl State {
    fn status(&self) -> Status {
        Status {
            display: self.report.display.clone(),
            source: self.monitor.source(),
            wanted: self.monitor.number(),
            shown: self.report.shown,
            problems: self.monitor.problems().to_vec(),
        }
    }
}

impl Control {
    /// `stop` ends the drawing loop.
    pub fn new(
        monitor: Monitor,
        dark: &'static Dark,
        waker: Waker,
        stop: Box<dyn Fn() + Send + Sync>,
    ) -> Self {
        let root = monitor.root().to_owned();
        let state = State {
            monitor,
            report: Report {
                display: DisplayStatus::Waiting,
                shown: None,
            },
        };
        Self {
            publisher: Publisher::new(state.status()),
            state: Mutex::new(state),
            inbox: Inbox::default(),
            root,
            dark,
            waker,
            stop,
        }
    }

    pub fn inbox(&self) -> &Inbox {
        &self.inbox
    }

    pub fn publisher(&self) -> &Publisher {
        &self.publisher
    }

    /// Reads the user's files again.
    pub fn reload(&self) {
        self.want(Monitor::reload);
    }

    /// Takes what the drawing loop reports.
    pub fn report(&self, report: Report) {
        let mut state = self.lock();
        state.report = report;
        self.publish(&state);
    }

    /// Returns the number that is wanted afterwards.
    fn want(&self, change: impl FnOnce(&mut Monitor) -> Option<Wanted>) -> u64 {
        self.change(|monitor| {
            if let Some(wanted) = change(monitor) {
                self.inbox.put(wanted);
            }
            monitor.number()
        })
    }

    fn change<T>(&self, change: impl FnOnce(&mut Monitor) -> T) -> T {
        let result = {
            let mut state = self.lock();
            let result = change(&mut state.monitor);
            self.dark.follow(state.monitor.off_when());
            if let Some(updates) = updates::get() {
                updates.follow(state.monitor.checks_updates());
            }
            self.publish(&state);
            result
        };
        self.waker.wake();
        result
    }

    /// Under the lock of the state, so that no older status comes last.
    fn publish(&self, state: &State) {
        let status = state.status();
        tray::set_tooltip(&tray::tooltip(&status, &self.root));
        self.publisher.set(status);
    }

    fn lock(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

impl Handler for Control {
    fn run(&self, client: ClientId, command: Command) -> Result<u64, Problem> {
        match command {
            Command::ShowDraft { text, folder } => self.change(|monitor| {
                let wanted = monitor.show_draft(client, text, folder)?;
                let number = wanted.number;
                self.inbox.put(wanted);
                Ok(number)
            }),
            Command::ShowSaved => Ok(self.want(Monitor::show_saved)),
            Command::Redraw => Ok(self.change(|monitor| {
                let number = monitor.redraw();
                self.inbox.redraw(number);
                number
            })),
            Command::Stop => {
                (self.stop)();
                Ok(self.lock().monitor.number())
            }
        }
    }

    fn gone(&self, client: ClientId) {
        self.want(|monitor| monitor.gone(client));
        give_memory_back();
    }
}

/// Drafts leave free memory behind that Windows would keep for this process.
fn give_memory_back() {
    let options = HEAP_OPTIMIZE_RESOURCES_INFORMATION {
        Version: 1,
        Flags: 0,
    };
    // SAFETY: the pointer and the size are those of `options`. Without a heap it means all heaps.
    let _ = unsafe {
        HeapSetInformation(
            None,
            HeapOptimizeResources,
            Some((&raw const options).cast()),
            size_of_val(&options),
        )
    };
}

#[cfg(test)]
mod tests {
    use std::fs;
    use std::sync::Arc;
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::sync::mpsc::{self, Receiver};
    use std::time::{Duration, Instant};

    use lrs_control::{Client, Event, Paths, RequestError, Server, Source};
    use lrs_sensors::Sensors;

    use super::*;
    use crate::testing::Folder;

    const SOON: Duration = Duration::from_secs(5);

    struct Rig {
        folder: Folder,
        control: Arc<Control>,
        stops: Arc<AtomicUsize>,
        name: String,
        _server: Server,
    }

    impl Rig {
        /// The default theme is on the display.
        fn new(test: &str) -> Self {
            let folder = Folder::new(test);
            let paths = Paths::at(&folder.0);
            let stops = Arc::<AtomicUsize>::default();
            let stop = {
                let stops = Arc::clone(&stops);
                Box::new(move || {
                    stops.fetch_add(1, Ordering::Relaxed);
                })
            };
            let control = Arc::new(Control::new(
                Monitor::new(paths.clone(), true),
                Box::leak(Box::new(Dark::new())),
                Sensors::start(Vec::new()).waker(),
                stop,
            ));
            let name = paths.pipe().unwrap();
            let handler = Arc::clone(&control);
            let server = Server::start(&name, control.publisher().clone(), handler).unwrap();
            let rig = Self {
                folder,
                control,
                stops,
                name,
                _server: server,
            };
            rig.control.reload();
            assert!(rig.taken().unwrap().contains(&"cpu/load/total".to_owned()));
            rig.shows(1);
            rig
        }

        fn client(&self) -> (Client, Receiver<Event>) {
            let (sender, events) = mpsc::channel();
            let on_event = move |event| {
                let _ = sender.send(event);
            };
            (Client::connect(&self.name, on_event).unwrap().0, events)
        }

        /// The sensors of the scene that waits for the drawing loop.
        fn taken(&self) -> Option<Vec<String>> {
            let wanted = self.control.inbox().take().wanted?;
            Some(wanted.scene.sensors().map(str::to_owned).collect())
        }

        /// In the place of the drawing loop.
        fn shows(&self, number: u64) {
            self.control.report(Report {
                display: DisplayStatus::Connected {
                    model: "M".into(),
                    port: "COM1".into(),
                },
                shown: Some(number),
            });
        }

        fn draft(&self, sensor: &str) -> Command {
            Command::ShowDraft {
                text: format!(
                    "name = \"T\"\nsize = [480, 320]\nbackground = \"#000000\"\n\
                     [[element]]\ntype = \"bar\"\nsensor = \"{sensor}\"\nat = [0, 0]\n\
                     size = [9, 9]\ncolor = \"#ffffff\"\n"
                ),
                folder: self.folder.0.clone(),
            }
        }
    }

    fn wait_for(events: &Receiver<Event>, condition: impl Fn(&Status) -> bool) -> Status {
        let until = Instant::now() + SOON;
        loop {
            match events.recv_timeout(until.saturating_duration_since(Instant::now())) {
                Ok(Event::Status(status)) if condition(&status) => return status,
                Ok(Event::Status(_)) => {}
                end => panic!("{end:?}"),
            }
        }
    }

    #[test]
    fn a_draft_goes_all_the_way() {
        let rig = Rig::new("all-the-way");
        let (client, events) = rig.client();
        let number = client.request(&rig.draft("a/b")).unwrap();
        let status = wait_for(&events, |status| status.wanted == number);
        assert_eq!((status.source, status.shown), (Source::Draft, Some(1)));
        assert_eq!(rig.taken().unwrap(), ["a/b"]);
        rig.shows(number);
        wait_for(&events, |status| status.shown == Some(number));

        let number = client.request(&Command::ShowSaved).unwrap();
        let status = wait_for(&events, |status| status.wanted == number);
        assert!(matches!(status.source, Source::Saved { .. }));
        assert!(rig.taken().is_some());
    }

    #[test]
    fn a_lost_client_takes_its_draft_with_it() {
        let rig = Rig::new("lost-client");
        let (watching, events) = rig.client();
        for draft_is_mine in [true, false] {
            let (client, _events) = rig.client();
            client.request(&rig.draft("a/b")).unwrap();
            if !draft_is_mine {
                watching.request(&rig.draft("c/d")).unwrap();
            }
            wait_for(&events, |status| status.source == Source::Draft);
            rig.taken().unwrap();
            drop(client);
            if draft_is_mine {
                wait_for(&events, |status| status.source != Source::Draft);
                assert!(rig.taken().unwrap().len() > 1);
            } else {
                std::thread::sleep(Duration::from_millis(100));
                assert!(rig.taken().is_none());
                assert_eq!(rig.control.publisher().latest().source, Source::Draft);
            }
        }
    }

    #[test]
    fn a_bad_draft_is_refused_with_its_line() {
        let rig = Rig::new("refused");
        let (client, _events) = rig.client();
        let Command::ShowDraft { text, folder } = rig.draft("a/b") else {
            unreachable!()
        };
        let text = text.replace("[480, 320]", "5");
        match client.request(&Command::ShowDraft { text, folder }) {
            Err(RequestError::Refused(problem)) => assert_eq!(problem.line, Some(2)),
            other => panic!("{other:?}"),
        }
        assert!(rig.taken().is_none());
    }

    #[test]
    fn many_drafts_in_a_row_end_with_the_last() {
        let rig = Rig::new("many-drafts");
        let (client, events) = rig.client();
        let mut number = 0;
        for index in 0..200 {
            let next = client.request(&rig.draft(&format!("a/{index}"))).unwrap();
            assert!(next > number);
            number = next;
        }
        assert_eq!(rig.taken().unwrap(), ["a/199"]);
        assert!(rig.taken().is_none());
        wait_for(&events, |status| status.wanted == number);
    }

    #[test]
    fn a_file_with_a_mistake_reaches_the_client() {
        let rig = Rig::new("mistake");
        let (_client, events) = rig.client();
        let file = rig.folder.0.join("config.toml");
        fs::write(&file, "\ntheme = 5").unwrap();
        rig.control.reload();
        let status = wait_for(&events, |status| !status.problems.is_empty());
        let [problem] = &status.problems[..] else {
            panic!("{status:?}");
        };
        assert_eq!(
            (problem.file.as_ref(), problem.line),
            (Some(&file), Some(2))
        );
        assert_eq!(status.shown, Some(status.wanted));
    }

    #[test]
    fn redraw_and_stop() {
        let rig = Rig::new("redraw");
        let (client, events) = rig.client();
        let number = client.request(&Command::Redraw).unwrap();
        assert_eq!(number, 2);
        wait_for(&events, |status| status.wanted == number);
        assert_eq!(rig.control.inbox().take().redraw, Some(number));

        assert_eq!(client.request(&Command::Stop).unwrap(), number);
        assert_eq!(rig.stops.load(Ordering::Relaxed), 1);
    }

    #[test]
    fn settings_reach_the_display_switch() {
        let rig = Rig::new("off-when");
        rig.control.dark.set(lrs_control::DarkReason::Locked, true);
        assert!(rig.control.dark.is_wanted());
        let file = rig.folder.0.join("config.toml");
        fs::write(file, "[display.off_when]\nlocked = false\n").unwrap();
        rig.control.reload();
        assert!(!rig.control.dark.is_wanted());
    }
}
