//! The connection to the monitor, which alone draws on the display.

use std::collections::VecDeque;
use std::io;
use std::path::PathBuf;
use std::process::{Command as Process, Stdio};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError};
use std::thread;
use std::time::{Duration, Instant};

use lrs_control::{Client, Command, Event, MONITOR_MUTEX, Paths, Problem, RequestError, Status};
use rust_i18n::t;

pub const MONITOR: &str = "lil-rusty-screen-monitor.exe";
/// How often to look for a monitor that something else started.
const LOOK: Duration = Duration::from_secs(1);

#[derive(Debug, Clone, PartialEq)]
pub enum Order {
    /// Starts the monitor if none runs.
    Show(Draft),
    /// Ends the draft.
    ShowSaved,
    Redraw,
    Start,
    Stop,
    Restart,
}

/// A `theme.toml` and the folder of its files.
#[derive(Debug, Clone, PartialEq)]
pub struct Draft {
    pub text: String,
    pub folder: PathBuf,
}

#[derive(Debug, Clone, Default, PartialEq)]
pub enum Connection {
    Connected(Status),
    #[default]
    NotRunning,
    /// The monitor is being started or stopped.
    Changing,
    /// A monitor runs, but not with these settings.
    OtherFolder,
    /// It can only be stopped.
    OtherVersion(String),
    Failed(String),
}

/// The draft that the display is to show.
#[derive(Debug, Clone, PartialEq)]
pub struct Sent {
    pub text: String,
    pub answer: Answer,
}

#[derive(Debug, Clone, PartialEq)]
pub enum Answer {
    Waiting,
    /// The number of the state with the draft.
    Number(u64),
    Refused(Problem),
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct News {
    pub connection: Connection,
    pub sent: Option<Sent>,
}

/// The monitor to connect to or to start.
pub struct Target {
    pub paths: Paths,
    pub program: PathBuf,
    /// Its sensors are simulated.
    pub fake: bool,
    /// What a running monitor holds, whatever its folder.
    pub mutex: String,
    pub limits: Limits,
}

/// How long the monitor may take.
#[derive(Clone, Copy)]
pub struct Limits {
    pub start: Duration,
    pub end: Duration,
}

impl Default for Limits {
    fn default() -> Self {
        Self {
            start: Duration::from_secs(5),
            end: Duration::from_secs(10),
        }
    }
}

impl Target {
    /// The monitor beside this program.
    pub fn of(paths: Paths, fake: bool) -> Self {
        let this = std::env::current_exe().unwrap_or_default();
        Self {
            paths,
            program: this.with_file_name(MONITOR),
            fake,
            mutex: MONITOR_MUTEX.to_owned(),
            limits: Limits::default(),
        }
    }
}

type OnNews = Arc<dyn Fn(News) + Send + Sync>;

/// A thread that carries out orders. Dropping it closes the connection, which ends the draft.
pub struct Link(Arc<Shared>);

struct Shared {
    state: Mutex<State>,
    woken: Condvar,
    on_news: OnNews,
}

struct State {
    orders: VecDeque<Order>,
    news: News,
    is_lost: bool,
    is_dropped: bool,
}

impl Link {
    /// `on_news` runs on other threads and must not wait for them.
    pub fn start(target: Target, on_news: impl Fn(News) + Send + Sync + 'static) -> Self {
        let shared = Arc::new(Shared {
            state: Mutex::new(State {
                orders: VecDeque::new(),
                news: News::default(),
                is_lost: false,
                is_dropped: false,
            }),
            woken: Condvar::new(),
            on_news: Arc::new(on_news),
        });
        let worker = Worker {
            shared: Arc::clone(&shared),
            target,
            client: None,
            draft: None,
            is_elsewhere: false,
        };
        thread::spawn(move || worker.run());
        Self(shared)
    }

    /// Never waits. Of several drafts, only the last one is sent.
    pub fn send(&self, order: Order) {
        let mut state = self.0.lock();
        let is_draft = |order: &Order| matches!(order, Order::Show(_) | Order::ShowSaved);
        if is_draft(&order) {
            state.orders.retain(|old| !is_draft(old));
        }
        state.orders.push_back(order);
        self.0.woken.notify_all();
    }
}

impl Drop for Link {
    fn drop(&mut self) {
        self.0.lock().is_dropped = true;
        self.0.woken.notify_all();
    }
}

impl Shared {
    fn lock(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn change(&self, change: impl FnOnce(&mut News)) {
        let mut state = self.lock();
        let old = state.news.clone();
        change(&mut state.news);
        if state.news != old && !state.is_dropped {
            // Under the lock, so that no older news comes after newer ones.
            (self.on_news)(state.news.clone());
        }
    }

    fn connection(&self, connection: Connection) {
        self.change(|news| news.connection = connection);
    }
}

struct Worker {
    shared: Arc<Shared>,
    target: Target,
    client: Option<Client>,
    /// Shown again after a new connection.
    draft: Option<Draft>,
    /// The monitor was not found although one runs. Twice in a row, because its pipe comes a
    /// moment after its mutex.
    is_elsewhere: bool,
}

impl Worker {
    fn run(mut self) {
        loop {
            if self.client.is_none() {
                self.look();
            }
            let order = {
                let mut state = self.shared.lock();
                let limit = self.client.is_none().then(|| Instant::now() + LOOK);
                loop {
                    if state.is_dropped {
                        return;
                    }
                    if std::mem::take(&mut state.is_lost) {
                        break None;
                    }
                    if let Some(order) = state.orders.pop_front() {
                        break Some(order);
                    }
                    let left = limit.map(|limit| limit.saturating_duration_since(Instant::now()));
                    if left == Some(Duration::ZERO) {
                        break None;
                    }
                    let woken = &self.shared.woken;
                    state = woken
                        .wait_timeout(state, left.unwrap_or(LOOK))
                        .unwrap_or_else(PoisonError::into_inner)
                        .0;
                }
            };
            match order {
                Some(order) => self.carry_out(order),
                // With a client, only a lost connection comes here.
                None if self.client.is_some() => self.disconnect(),
                None => {}
            }
        }
    }

    fn disconnect(&mut self) {
        self.client = None;
        self.shared.lock().is_lost = false;
        self.shared.change(|news| {
            news.connection = Connection::NotRunning;
            if let Some(sent) = &mut news.sent {
                sent.answer = Answer::Waiting;
            }
        });
    }

    /// Connects if a monitor runs.
    fn look(&mut self) {
        match self.connect() {
            Ok(()) => self.is_elsewhere = false,
            Err(error) if error.kind() == io::ErrorKind::NotFound => {
                let is_running = crate::system::has_mutex(&self.target.mutex);
                let was_elsewhere = std::mem::replace(&mut self.is_elsewhere, is_running);
                if is_running && was_elsewhere {
                    self.shared.connection(Connection::OtherFolder);
                } else if !is_running {
                    self.shared.change(|news| {
                        // A message about a failed start stays until something changes.
                        if !matches!(news.connection, Connection::Failed(_)) {
                            news.connection = Connection::NotRunning;
                        }
                    });
                }
            }
            Err(error) => self
                .shared
                .connection(Connection::Failed(error.to_string())),
        }
    }

    fn connect(&mut self) -> io::Result<()> {
        let shared = Arc::clone(&self.shared);
        let latest = Arc::new(Mutex::new(None));
        let received = Arc::clone(&latest);
        let (client, welcome) =
            Client::connect(&self.target.paths.pipe()?, move |event| match event {
                Event::Status(status) => {
                    let mut latest = received.lock().unwrap_or_else(PoisonError::into_inner);
                    *latest = Some(status.clone());
                    shared.change(|news| {
                        if matches!(news.connection, Connection::Connected(_)) {
                            news.connection = Connection::Connected(status);
                        }
                    });
                }
                Event::Closed => {
                    shared.lock().is_lost = true;
                    shared.woken.notify_all();
                }
            })?;
        self.client = Some(client);
        let Some(status) = welcome.status else {
            self.shared
                .connection(Connection::OtherVersion(welcome.version));
            return Ok(());
        };
        {
            // A later status may already be here.
            let latest = latest.lock().unwrap_or_else(PoisonError::into_inner);
            let status = latest.clone().unwrap_or(status);
            self.shared.connection(Connection::Connected(status));
        }
        if self.draft.is_some() {
            self.show();
        }
        Ok(())
    }

    fn carry_out(&mut self, order: Order) {
        match order {
            Order::Show(draft) => {
                self.shared.change(|news| {
                    news.sent = Some(Sent {
                        text: draft.text.clone(),
                        answer: Answer::Waiting,
                    });
                });
                self.draft = Some(draft);
                if self.client.is_some() {
                    self.show();
                } else {
                    // Connecting shows the draft.
                    self.start();
                }
            }
            Order::ShowSaved => {
                self.draft = None;
                self.request(&Command::ShowSaved);
                self.shared.change(|news| news.sent = None);
            }
            Order::Redraw => {
                self.request(&Command::Redraw);
            }
            Order::Start if self.client.is_none() => self.start(),
            Order::Start => {}
            Order::Stop => {
                self.draft = None;
                self.stop();
                self.shared.change(|news| news.sent = None);
            }
            Order::Restart => {
                if self.stop() {
                    self.start();
                }
            }
        }
    }

    fn show(&mut self) {
        let Some(Draft { text, folder }) = self.draft.clone() else {
            return;
        };
        let sent = |answer| {
            Some(Sent {
                text: text.clone(),
                answer,
            })
        };
        if !self.is_connected() {
            return;
        }
        self.shared.change(|news| news.sent = sent(Answer::Waiting));
        let command = Command::ShowDraft {
            text: text.clone(),
            folder,
        };
        let answer = match self.request(&command) {
            Some(Ok(number)) => Answer::Number(number),
            Some(Err(problem)) => Answer::Refused(problem),
            None => return,
        };
        self.shared.change(|news| news.sent = sent(answer));
    }

    /// Not to a monitor of another version, which understands nothing but `stop`.
    fn is_connected(&self) -> bool {
        matches!(self.shared.lock().news.connection, Connection::Connected(_))
    }

    /// `None` without a monitor of this version, or if the connection was lost.
    fn request(&mut self, command: &Command) -> Option<Result<u64, Problem>> {
        if !self.is_connected() {
            return None;
        }
        match self.client.as_ref()?.request(command) {
            Ok(number) => Some(Ok(number)),
            Err(RequestError::Refused(problem)) => Some(Err(problem)),
            Err(RequestError::Lost(_)) => {
                self.disconnect();
                None
            }
        }
    }

    fn start(&mut self) {
        // One may have been started meanwhile.
        if self.connect().is_ok() {
            return;
        }
        self.shared.connection(Connection::Changing);
        // One that was started a moment ago has no pipe yet.
        let is_running = crate::system::has_mutex(&self.target.mutex);
        if !is_running && let Err(message) = self.spawn() {
            self.shared.connection(Connection::Failed(message));
            return;
        }
        let limit = Instant::now() + self.target.limits.start;
        while Instant::now() < limit && !self.shared.lock().is_dropped {
            if self.connect().is_ok() {
                return;
            }
            thread::sleep(Duration::from_millis(50));
        }
        self.shared.connection(match is_running {
            true => Connection::OtherFolder,
            false => Connection::Failed(t!("display.no-start").into_owned()),
        });
    }

    fn spawn(&self) -> Result<(), String> {
        let program = &self.target.program;
        let mut command = Process::new(program);
        command.arg("--data").arg(self.target.paths.root());
        if self.target.fake {
            command.arg("--fake");
        }
        let started = command
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn();
        started
            .map(drop)
            .map_err(|error| format!("{}: {error}", program.display()))
    }

    /// Whether no monitor runs any more.
    fn stop(&mut self) -> bool {
        let Some(client) = self.client.take() else {
            return true;
        };
        self.shared.connection(Connection::Changing);
        // Without an answer it may still have understood.
        let _ = client.request(&Command::Stop);
        let has_ended = client.wait_for_exit(self.target.limits.end);
        drop(client);
        self.disconnect();
        if !has_ended {
            let message = t!("display.no-end").into_owned();
            self.shared.connection(Connection::Failed(message));
        }
        has_ended
    }
}

#[cfg(test)]
mod tests {
    use std::fs::File;
    use std::io::{BufRead, BufReader, Write};
    use std::os::windows::io::{AsRawHandle, FromRawHandle};
    use std::sync::mpsc::{self, Receiver, Sender};

    use lrs_control::{ClientId, DisplayStatus, Handler, Publisher, Server, Source};
    use windows::Win32::Foundation::HANDLE;
    use windows::Win32::Storage::FileSystem::PIPE_ACCESS_DUPLEX;
    use windows::Win32::System::Pipes::{ConnectNamedPipe, CreateNamedPipeW, PIPE_TYPE_BYTE};
    use windows::core::HSTRING;

    use super::*;
    use crate::tests::Folder;

    const SOON: Duration = Duration::from_secs(10);

    fn status(wanted: u64, source: Source) -> Status {
        Status {
            display: DisplayStatus::NotFound,
            source,
            wanted,
            shown: None,
            problems: Vec::new(),
        }
    }

    /// Counts the states. A draft called "bad" is refused, one called "slow" takes its time.
    struct Monitor {
        calls: Mutex<Sender<Command>>,
        wanted: Mutex<u64>,
    }

    impl Handler for Monitor {
        fn run(&self, _: ClientId, command: Command) -> Result<u64, Problem> {
            let is_draft =
                |name: &str| matches!(&command, Command::ShowDraft { text, .. } if text == name);
            let (is_bad, is_slow) = (is_draft("bad"), is_draft("slow"));
            let _ = self.calls.lock().unwrap().send(command);
            if is_slow {
                thread::sleep(Duration::from_millis(400));
            }
            if is_bad {
                return Err("a mistake".to_owned().into());
            }
            let mut wanted = self.wanted.lock().unwrap();
            *wanted += 1;
            Ok(*wanted)
        }

        fn gone(&self, _: ClientId) {}
    }

    struct Rig {
        folder: Folder,
        mutex: String,
        link: Option<Link>,
        news: Receiver<News>,
        latest: Option<News>,
    }

    impl Rig {
        fn new(test: &str) -> Self {
            let folder = Folder::new(test);
            let mutex = format!("Local\\lrs-editor-{}-{test}", std::process::id());
            let (sender, news) = mpsc::channel();
            let target = Target {
                paths: Paths::at(folder.path()),
                program: folder.path().join("no-monitor.exe"),
                fake: true,
                mutex: mutex.clone(),
                limits: Limits {
                    start: Duration::from_millis(300),
                    end: Duration::from_millis(300),
                },
            };
            let link = Link::start(target, move |news| {
                let _ = sender.send(news);
            });
            Self {
                folder,
                mutex,
                link: Some(link),
                news,
                latest: None,
            }
        }

        fn serve(&self) -> (Server, Publisher, Receiver<Command>) {
            let (sender, calls) = mpsc::channel();
            let publisher = Publisher::new(status(0, Source::Draft));
            let monitor = Monitor {
                calls: Mutex::new(sender),
                wanted: Mutex::new(0),
            };
            let name = Paths::at(self.folder.path()).pipe().unwrap();
            let server = Server::start(&name, publisher.clone(), Arc::new(monitor));
            (server.unwrap(), publisher, calls)
        }

        fn send(&self, order: Order) {
            self.link.as_ref().unwrap().send(order);
        }

        fn show(&self, text: &str) {
            self.send(Order::Show(self.draft(text)));
        }

        fn draft(&self, text: &str) -> Draft {
            Draft {
                text: text.into(),
                folder: self.folder.path().to_owned(),
            }
        }

        fn wait(&mut self, what: &str, is_it: impl Fn(&News) -> bool) -> News {
            let limit = Instant::now() + SOON;
            loop {
                if let Some(news) = self.latest.as_ref().filter(|news| is_it(news)) {
                    return news.clone();
                }
                let left = limit.saturating_duration_since(Instant::now());
                match self.news.recv_timeout(left) {
                    Ok(news) => self.latest = Some(news),
                    Err(_) => panic!("no {what}, but {:?}", self.latest),
                }
            }
        }

        fn wait_connected(&mut self) {
            self.wait("connection", |news| {
                matches!(news.connection, Connection::Connected(_))
            });
        }
    }

    fn has_answer(news: &News, expected: &Answer) -> bool {
        news.sent
            .as_ref()
            .is_some_and(|sent| sent.answer == *expected)
    }

    fn text_of(call: &Command) -> &str {
        match call {
            Command::ShowDraft { text, .. } => text,
            other => panic!("{other:?}"),
        }
    }

    #[test]
    fn showing_sends_text_and_folder() {
        let mut rig = Rig::new("showing");
        let (_server, _, calls) = rig.serve();
        rig.wait_connected();
        rig.show("one");
        let Draft { text, folder } = rig.draft("one");
        assert_eq!(
            calls.recv_timeout(SOON).unwrap(),
            Command::ShowDraft { text, folder }
        );
        let news = rig.wait("number", |news| has_answer(news, &Answer::Number(1)));
        assert_eq!(news.sent.unwrap().text, "one");
        rig.show("bad");
        let refused = Answer::Refused("a mistake".to_owned().into());
        rig.wait("refusal", |news| has_answer(news, &refused));
        rig.send(Order::Redraw);
        assert_eq!(calls.iter().nth(1), Some(Command::Redraw));
    }

    #[test]
    fn a_later_status_arrives() {
        let mut rig = Rig::new("status");
        let (_server, publisher, _calls) = rig.serve();
        rig.wait_connected();
        let new = status(9, Source::Saved { theme: "a".into() });
        publisher.set(new.clone());
        rig.wait("status", |news| {
            news.connection == Connection::Connected(new.clone())
        });
    }

    #[test]
    fn the_draft_returns_after_a_new_connection() {
        let mut rig = Rig::new("returns");
        let (server, _, calls) = rig.serve();
        rig.wait_connected();
        rig.show("one");
        assert_eq!(text_of(&calls.recv_timeout(SOON).unwrap()), "one");
        rig.wait("number", |news| has_answer(news, &Answer::Number(1)));
        drop(server);
        rig.wait("loss", |news| {
            news.connection == Connection::NotRunning && has_answer(news, &Answer::Waiting)
        });
        let (_server, _, calls) = rig.serve();
        assert_eq!(text_of(&calls.recv_timeout(SOON).unwrap()), "one");
    }

    #[test]
    fn an_older_draft_is_not_sent_again() {
        let mut rig = Rig::new("older");
        let (server, _, calls) = rig.serve();
        rig.wait_connected();
        rig.show("one");
        rig.send(Order::Redraw);
        rig.send(Order::ShowSaved);
        let is_saved = |call: &Command| *call == Command::ShowSaved;
        assert!(calls.iter().take(3).any(|call| is_saved(&call)));
        rig.wait("end of the draft", |news| news.sent.is_none());
        drop(server);
        rig.wait("loss", |news| news.connection == Connection::NotRunning);
        let (_server, _, calls) = rig.serve();
        rig.wait_connected();
        assert!(calls.recv_timeout(Duration::from_millis(200)).is_err());
    }

    #[test]
    fn a_draft_that_nobody_got_ends_too() {
        let mut rig = Rig::new("never-sent");
        let _mutex = crate::system::tests::hold_mutex(&rig.mutex);
        rig.show("one");
        rig.wait("draft", |news| has_answer(news, &Answer::Waiting));
        rig.send(Order::ShowSaved);
        rig.wait("end of the draft", |news| news.sent.is_none());
        let (_server, _, calls) = rig.serve();
        rig.wait_connected();
        assert!(calls.recv_timeout(Duration::from_millis(200)).is_err());
    }

    #[test]
    fn another_folder_is_told_apart() {
        let mut rig = Rig::new("elsewhere");
        let mutex = crate::system::tests::hold_mutex(&rig.mutex);
        rig.wait("other folder", |news| {
            news.connection == Connection::OtherFolder
        });
        rig.show("one");
        rig.wait("still", |news| news.connection == Connection::Changing);
        rig.wait("other folder", |news| {
            news.connection == Connection::OtherFolder
        });
        drop(mutex);
        rig.wait("end", |news| news.connection == Connection::NotRunning);
    }

    #[test]
    fn another_version_can_only_be_restarted() {
        let mut rig = Rig::new("version");
        let requests = serve_as_another_version(&rig.folder);
        rig.wait("version", |news| {
            news.connection == Connection::OtherVersion("9.0".into())
        });
        rig.show("one");
        rig.send(Order::Redraw);
        rig.send(Order::Restart);
        // It is asked for nothing that it may not understand.
        let request = |requests: &Receiver<String>| requests.recv_timeout(SOON).unwrap();
        assert!(request(&requests).contains("\"hello\""));
        assert!(request(&requests).contains("\"stop\""));
        let news = rig.wait("message", |news| {
            matches!(news.connection, Connection::Failed(_))
        });
        assert!(has_answer(&news, &Answer::Waiting));
    }

    /// Answers one client as a monitor with another protocol does.
    fn serve_as_another_version(folder: &Folder) -> Receiver<String> {
        let name = HSTRING::from(Paths::at(folder.path()).pipe().unwrap());
        let (sender, requests) = mpsc::channel();
        // SAFETY: the name outlives the call.
        let pipe = unsafe {
            CreateNamedPipeW(
                &name,
                PIPE_ACCESS_DUPLEX,
                PIPE_TYPE_BYTE,
                1,
                512,
                512,
                0,
                None,
            )
        };
        assert!(!pipe.is_invalid());
        // SAFETY: the pipe was opened above, and nothing else closes it.
        let mut pipe = unsafe { File::from_raw_handle(pipe.0) };
        thread::spawn(move || {
            // SAFETY: the pipe is open. A client that was faster is no mistake.
            let _ = unsafe { ConnectNamedPipe(HANDLE(pipe.as_raw_handle()), None) };
            let mut lines = BufReader::new(pipe.try_clone().unwrap()).lines();
            let hello = lines.next().unwrap().unwrap();
            pipe.write_all(b"{\"id\":1,\"ok\":{\"protocol\":9,\"version\":\"9.0\"}}\n")
                .unwrap();
            for line in [hello, lines.next().unwrap().unwrap()] {
                sender.send(line).unwrap();
            }
        });
        requests
    }

    #[test]
    fn a_missing_program_names_its_path() {
        let mut rig = Rig::new("missing");
        rig.show("one");
        rig.wait("message", |news| {
            matches!(&news.connection, Connection::Failed(text) if text.contains("no-monitor.exe"))
        });
    }

    #[test]
    fn restarting_waits_for_the_old_process() {
        let mut rig = Rig::new("restart");
        let (_server, _, calls) = rig.serve();
        rig.wait_connected();
        rig.send(Order::Restart);
        assert_eq!(calls.recv_timeout(SOON).unwrap(), Command::Stop);
        // The server's process is this one, which does not end. No new one is started.
        let news = rig.wait("message", |news| {
            matches!(news.connection, Connection::Failed(_))
        });
        let message = t!("display.no-end").into_owned();
        assert_eq!(news.connection, Connection::Failed(message));
    }

    #[test]
    fn orders_never_block_the_window() {
        let mut rig = Rig::new("blocking");
        let (_server, _, calls) = rig.serve();
        rig.wait_connected();
        rig.show("slow");
        assert_eq!(text_of(&calls.recv_timeout(SOON).unwrap()), "slow");
        let start = Instant::now();
        for number in 0..100 {
            rig.show(&format!("draft {number}"));
        }
        assert!(start.elapsed() < Duration::from_millis(200));
        // Only the last one follows.
        assert_eq!(text_of(&calls.recv_timeout(SOON).unwrap()), "draft 99");
        rig.show("slow");
        assert_eq!(text_of(&calls.recv_timeout(SOON).unwrap()), "slow");
        let start = Instant::now();
        rig.link = None;
        assert!(start.elapsed() < Duration::from_millis(200));
    }
}
