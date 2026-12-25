//! The monitor's end of the channel.

use std::collections::VecDeque;
use std::io;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError, Weak};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use crate::message::{
    Answer, BadRequest, Command, FromMonitor, Outcome, PROTOCOL, Problem, Request, Status,
    ToMonitor, Welcome,
};
use crate::pipe::{Listener, Pipe};

/// Never used twice.
pub type ClientId = u64;

/// Does what the clients ask for. Called on their threads, for each client in its order.
pub trait Handler: Send + Sync + 'static {
    /// Returns the number of the state that is wanted now.
    fn run(&self, client: ClientId, command: Command) -> Result<u64, Problem>;

    /// Called once for every client that said `hello` with this protocol.
    fn gone(&self, client: ClientId);
}

/// The latest status, which every client gets.
#[derive(Clone)]
pub struct Publisher(Arc<Mutex<Published>>);

struct Published {
    latest: Status,
    readers: Vec<(ClientId, Arc<Outbox>)>,
}

impl Publisher {
    pub fn new(status: Status) -> Self {
        Self(Arc::new(Mutex::new(Published {
            latest: status,
            readers: Vec::new(),
        })))
    }

    /// Never waits for a client.
    pub fn set(&self, status: Status) {
        let mut published = lock(&self.0);
        if published.latest != status {
            for (_, outbox) in &published.readers {
                outbox.put_status(status.clone());
            }
            published.latest = status;
        }
    }

    pub fn latest(&self) -> Status {
        lock(&self.0).latest.clone()
    }

    /// Answers `hello`, and gives `outbox` every later status if the client `is_new`.
    fn welcome(
        &self,
        client: ClientId,
        outbox: &Arc<Outbox>,
        is_new: bool,
        answer: impl FnOnce(Status) -> FromMonitor,
    ) {
        let mut published = lock(&self.0);
        if is_new {
            published.readers.push((client, Arc::clone(outbox)));
        }
        // Still under the lock, so that a newer status cannot be sent before this one.
        outbox.put_answer(answer(published.latest.clone()));
    }

    fn remove(&self, client: ClientId) {
        lock(&self.0).readers.retain(|(id, _)| *id != client);
    }
}

#[derive(Clone, Copy)]
struct Limits {
    /// For a client to take one message.
    write: Duration,
    /// For all clients to take their last answers.
    end: Duration,
}

impl Limits {
    const USUAL: Self = Self {
        write: Duration::from_secs(5),
        end: Duration::from_secs(1),
    };
}

/// Answers that wait for one client. More questions are not read meanwhile.
const MOST_ANSWERS: usize = 16;

/// Dropping it answers what was asked and closes every connection.
pub struct Server {
    shared: Arc<Shared>,
    acceptor: Option<JoinHandle<()>>,
}

struct Shared {
    listener: Listener,
    publisher: Publisher,
    handler: Arc<dyn Handler>,
    limits: Limits,
    connections: Mutex<Vec<Connection>>,
}

struct Connection {
    /// Its threads own it, so that it closes when they end.
    pipe: Weak<Pipe>,
    outbox: Arc<Outbox>,
    thread: JoinHandle<()>,
}

impl Server {
    /// Fails if another program listens at `name`.
    pub fn start(name: &str, publisher: Publisher, handler: Arc<dyn Handler>) -> io::Result<Self> {
        Self::start_with(name, publisher, handler, Limits::USUAL)
    }

    fn start_with(
        name: &str,
        publisher: Publisher,
        handler: Arc<dyn Handler>,
        limits: Limits,
    ) -> io::Result<Self> {
        let shared = Arc::new(Shared {
            listener: Listener::new(name)?,
            publisher,
            handler,
            limits,
            connections: Mutex::default(),
        });
        let acceptor = spawn("channel", {
            let shared = Arc::clone(&shared);
            move || shared.accept()
        })?;
        Ok(Self {
            shared,
            acceptor: Some(acceptor),
        })
    }
}

impl Drop for Server {
    fn drop(&mut self) {
        self.shared.listener.close();
        if let Some(acceptor) = self.acceptor.take() {
            let _ = acceptor.join();
        }
        let connections = std::mem::take(&mut *lock(&self.shared.connections));
        for connection in &connections {
            connection.outbox.finish();
        }
        let until = Instant::now() + self.shared.limits.end;
        for Connection {
            pipe,
            outbox,
            thread,
        } in connections
        {
            outbox.wait_empty(until.saturating_duration_since(Instant::now()));
            if let Some(pipe) = pipe.upgrade() {
                pipe.close();
            }
            let _ = thread.join();
        }
    }
}

impl Shared {
    fn accept(self: Arc<Self>) {
        for client in 1.. {
            let pipe = loop {
                match self.listener.accept() {
                    Ok(pipe) => break Arc::new(pipe),
                    Err(error) if error.kind() == io::ErrorKind::ConnectionAborted => return,
                    // Out of memory or handles; others may give some back.
                    Err(_) => thread::sleep(Duration::from_secs(1)),
                }
            };
            let outbox = Arc::new(Outbox::default());
            let thread = spawn("channel reader", {
                let (shared, pipe, outbox) =
                    (Arc::clone(&self), Arc::clone(&pipe), Arc::clone(&outbox));
                move || shared.serve(client, &pipe, &outbox)
            });
            let mut connections = lock(&self.connections);
            connections.retain(|connection| !connection.thread.is_finished());
            if let Ok(thread) = thread {
                connections.push(Connection {
                    pipe: Arc::downgrade(&pipe),
                    outbox,
                    thread,
                });
            }
        }
    }

    fn serve(&self, client: ClientId, pipe: &Arc<Pipe>, outbox: &Arc<Outbox>) {
        let writer = spawn("channel writer", {
            let (pipe, outbox, limit) = (Arc::clone(pipe), Arc::clone(outbox), self.limits.write);
            move || {
                while let Some(message) = outbox.next() {
                    let line = serde_json::to_string(&message).expect("the messages are plain");
                    if pipe.write_line(&line, limit).is_err() {
                        break;
                    }
                }
                outbox.end();
                pipe.close();
            }
        });
        let Ok(writer) = writer else { return };
        let mut protocol = None;
        self.answer(client, pipe, outbox, &mut protocol);
        // The last answers of an orderly end are still on their way.
        outbox.finish();
        let _ = writer.join();
        if protocol == Some(PROTOCOL) {
            self.publisher.remove(client);
            self.handler.gone(client);
        }
    }

    /// Returns when the connection is over.
    fn answer(
        &self,
        client: ClientId,
        pipe: &Pipe,
        outbox: &Arc<Outbox>,
        protocol: &mut Option<u32>,
    ) {
        let mut buffer = Vec::new();
        while let Ok(line) = pipe.read_line(&mut buffer) {
            let request = ToMonitor::read(&line);
            drop(line);
            if !outbox.expect_answer() {
                return;
            }
            let (id, outcome) = match request {
                Ok(ToMonitor {
                    id,
                    request: Request::Hello { protocol: theirs },
                }) => {
                    let is_new = protocol.is_none();
                    let theirs = *protocol.get_or_insert(theirs);
                    let answer = |status| FromMonitor::Reply {
                        id,
                        outcome: Outcome::Ok(Answer::Welcome(Welcome {
                            protocol: PROTOCOL,
                            version: env!("CARGO_PKG_VERSION").into(),
                            status,
                        })),
                    };
                    if theirs == PROTOCOL {
                        let answer = |status| answer(Some(status));
                        self.publisher.welcome(client, outbox, is_new, answer);
                    } else {
                        outbox.put_answer(answer(None));
                    }
                    continue;
                }
                Ok(ToMonitor {
                    id,
                    request: Request::Command(command),
                }) => {
                    let result = match (&command, *protocol) {
                        (Command::Stop, _) | (_, Some(PROTOCOL)) => {
                            // Else a theme that breaks the loader would stay on the display.
                            catch_unwind(AssertUnwindSafe(|| self.handler.run(client, command)))
                                .unwrap_or_else(|_| {
                                    Err("the monitor failed at this request".to_owned().into())
                                })
                        }
                        (_, None) => Err("say `hello` first".to_owned().into()),
                        (_, Some(theirs)) => Err(format!(
                            "the monitor speaks protocol {PROTOCOL}, but the client speaks \
                             protocol {theirs}"
                        )
                        .into()),
                    };
                    let outcome = match result {
                        Ok(number) => Outcome::Ok(Answer::Number { number }),
                        Err(problem) => Outcome::Error(problem),
                    };
                    (id, outcome)
                }
                Err(BadRequest {
                    id: Some(id),
                    reason,
                }) => (id, Outcome::Error(reason.into())),
                Err(BadRequest { id: None, .. }) => {
                    outbox.end();
                    return;
                }
            };
            outbox.put_answer(FromMonitor::Reply { id, outcome });
        }
        // Nobody reads the rest.
        outbox.end();
    }
}

/// What one client did not get yet.
#[derive(Default)]
struct Outbox {
    state: Mutex<Waiting>,
    changed: Condvar,
}

#[derive(Default)]
struct Waiting {
    answers: VecDeque<FromMonitor>,
    /// A newer one replaces it.
    status: Option<Status>,
    /// A request is being answered.
    is_busy: bool,
    /// Only the answers to what was asked are left.
    is_finishing: bool,
    has_ended: bool,
}

impl Outbox {
    fn put_status(&self, status: Status) {
        self.change(|waiting| waiting.status = Some(status));
    }

    /// Waits until there is room. `false`: the connection is over.
    fn expect_answer(&self) -> bool {
        let mut waiting = self.wait_while(|waiting| {
            waiting.answers.len() >= MOST_ANSWERS && !waiting.is_finishing && !waiting.has_ended
        });
        waiting.is_busy = !waiting.is_finishing && !waiting.has_ended;
        waiting.is_busy
    }

    fn put_answer(&self, answer: FromMonitor) {
        self.change(|waiting| {
            waiting.answers.push_back(answer);
            waiting.is_busy = false;
        });
    }

    /// Waits for the next message. `None`: there will be no more.
    fn next(&self) -> Option<FromMonitor> {
        let mut waiting = self.wait_while(|waiting| {
            let is_empty =
                waiting.answers.is_empty() && (waiting.status.is_none() || waiting.is_finishing);
            is_empty && !waiting.has_ended && (waiting.is_busy || !waiting.is_finishing)
        });
        if waiting.has_ended {
            return None;
        }
        let answer = waiting.answers.pop_front();
        self.changed.notify_all();
        if answer.is_some() || waiting.is_finishing {
            return answer;
        }
        let status = waiting.status.take()?;
        Some(FromMonitor::Status { status })
    }

    /// Sends the answers that are due, and then ends.
    fn finish(&self) {
        self.change(|waiting| waiting.is_finishing = true);
    }

    fn end(&self) {
        self.change(|waiting| waiting.has_ended = true);
    }

    /// Waits until the end, but not longer than `limit`.
    fn wait_empty(&self, limit: Duration) {
        let ended = self
            .changed
            .wait_timeout_while(lock(&self.state), limit, |waiting| !waiting.has_ended);
        drop(ended);
    }

    fn change(&self, change: impl FnOnce(&mut Waiting)) {
        change(&mut lock(&self.state));
        self.changed.notify_all();
    }

    fn wait_while(&self, condition: impl FnMut(&mut Waiting) -> bool) -> MutexGuard<'_, Waiting> {
        self.changed
            .wait_while(lock(&self.state), condition)
            .unwrap_or_else(PoisonError::into_inner)
    }
}

pub(crate) fn spawn(
    name: &str,
    work: impl FnOnce() + Send + 'static,
) -> io::Result<JoinHandle<()>> {
    thread::Builder::new().name(name.into()).spawn(work)
}

pub(crate) fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::message::{DisplayStatus, MAX_MESSAGE, Source};
    use crate::pipe::tests::name;
    use crate::{Client, Event, RequestError};
    use std::path::PathBuf;
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::sync::mpsc::{self, Receiver, Sender};

    const SOON: Duration = Duration::from_secs(5);

    fn status(wanted: u64) -> Status {
        Status {
            display: DisplayStatus::Waiting,
            source: Source::Draft,
            wanted,
            shown: None,
            problems: Vec::new(),
        }
    }

    #[derive(Debug, PartialEq)]
    enum Call {
        Run(ClientId, Command),
        Gone(ClientId),
    }

    /// Answers a draft called "bad" with a problem, everything else with 7.
    struct Recorder {
        calls: Mutex<Sender<Call>>,
        slow: Duration,
    }

    impl Handler for Recorder {
        fn run(&self, client: ClientId, command: Command) -> Result<u64, Problem> {
            thread::sleep(self.slow);
            if matches!(&command, Command::ShowDraft { text, .. } if text == "panic") {
                panic!("a test");
            }
            let is_bad = matches!(&command, Command::ShowDraft { text, .. } if text == "bad");
            let _ = lock(&self.calls).send(Call::Run(client, command));
            match is_bad {
                true => Err(problem()),
                false => Ok(7),
            }
        }

        fn gone(&self, client: ClientId) {
            let _ = lock(&self.calls).send(Call::Gone(client));
        }
    }

    fn problem() -> Problem {
        Problem {
            file: Some("theme.toml".into()),
            line: Some(3),
            message: "bad".into(),
        }
    }

    fn draft(text: &str) -> Command {
        Command::ShowDraft {
            text: text.into(),
            folder: PathBuf::from("C:\\"),
        }
    }

    struct Rig {
        name: String,
        server: Option<Server>,
        publisher: Publisher,
        calls: Receiver<Call>,
    }

    impl Rig {
        fn new(test: &str) -> Self {
            Self::with(test, Limits::USUAL, Duration::ZERO)
        }

        fn with(test: &str, limits: Limits, slow: Duration) -> Self {
            // The tests of `pipe` run at the same time and name their pipes too.
            let name = name(&format!("server-{test}"));
            let publisher = Publisher::new(status(0));
            let (sender, calls) = mpsc::channel();
            let handler = Arc::new(Recorder {
                calls: Mutex::new(sender),
                slow,
            });
            let server = Server::start_with(&name, publisher.clone(), handler, limits).unwrap();
            Self {
                name,
                server: Some(server),
                publisher,
                calls,
            }
        }

        fn client(&self) -> (Client, Receiver<Event>) {
            let (sender, events) = mpsc::channel();
            let on_event = move |event| {
                let _ = sender.send(event);
            };
            (Client::connect(&self.name, on_event).unwrap().0, events)
        }

        fn raw(&self) -> Raw {
            Raw(Pipe::connect(&self.name, SOON).unwrap(), Vec::new())
        }

        fn next_call(&self) -> Call {
            self.calls.recv_timeout(SOON).unwrap()
        }

        fn no_more_calls(&self) {
            let call = self.calls.recv_timeout(Duration::from_millis(50));
            assert!(call.is_err(), "{call:?}");
        }
    }

    /// A client that says whatever a test wants.
    struct Raw(Pipe, Vec<u8>);

    impl Raw {
        fn say(&self, line: &str) {
            self.0.write_line(line, SOON).unwrap();
        }

        fn hear(&mut self) -> String {
            self.0.read_line(&mut self.1).unwrap()
        }

        fn is_closed(&mut self) -> bool {
            self.0.read_line(&mut self.1).is_err()
        }
    }

    fn next_status(events: &Receiver<Event>) -> u64 {
        match events.recv_timeout(SOON).unwrap() {
            Event::Status(status) => status.wanted,
            Event::Closed => panic!("closed"),
        }
    }

    #[test]
    fn a_request_gets_its_answer() {
        let rig = Rig::new("answer");
        let (client, _events) = rig.client();
        assert_eq!(client.request(&draft("good")).unwrap(), 7);
        assert_eq!(rig.next_call(), Call::Run(1, draft("good")));
        match client.request(&draft("bad")).unwrap_err() {
            RequestError::Refused(refused) => assert_eq!(refused, problem()),
            RequestError::Lost(error) => panic!("{error}"),
        }
    }

    #[test]
    fn requests_from_several_threads_get_their_own_answers() {
        let rig = Rig::new("threads");
        let (client, _events) = rig.client();
        thread::scope(|scope| {
            for text in ["good", "bad"].repeat(4) {
                let client = &client;
                scope.spawn(move || {
                    for _ in 0..50 {
                        assert_eq!(client.request(&draft(text)).is_ok(), text == "good");
                    }
                });
            }
        });
    }

    #[test]
    fn the_status_arrives_on_every_change() {
        let rig = Rig::new("status");
        rig.publisher.set(status(1));
        let (sender, events) = mpsc::channel();
        let on_event = move |event| {
            let _ = sender.send(event);
        };
        let (_client, welcome) = Client::connect(&rig.name, on_event).unwrap();
        assert_eq!(welcome.protocol, PROTOCOL);
        assert_eq!(welcome.version, env!("CARGO_PKG_VERSION"));
        assert_eq!(welcome.status, Some(status(1)));
        assert_eq!(next_status(&events), 1);
        for wanted in [2, 3] {
            rig.publisher.set(status(wanted));
            assert_eq!(next_status(&events), wanted);
        }
        rig.publisher.set(status(3));
        assert!(events.recv_timeout(Duration::from_millis(50)).is_err());
        assert_eq!(rig.publisher.latest(), status(3));
    }

    #[test]
    fn a_change_during_hello_is_not_lost() {
        let rig = Rig::new("hello-race");
        let stop = AtomicBool::new(false);
        let clients: Vec<_> = thread::scope(|scope| {
            scope.spawn(|| {
                for wanted in 1.. {
                    rig.publisher.set(status(wanted));
                    if stop.load(Ordering::Relaxed) {
                        break;
                    }
                    thread::sleep(Duration::from_millis(1));
                }
            });
            let clients = (0..50).map(|_| rig.client()).collect();
            stop.store(true, Ordering::Relaxed);
            clients
        });
        let last = rig.publisher.latest().wanted;
        for (_client, events) in &clients {
            let mut seen = 0;
            while seen != last {
                let next = next_status(events);
                assert!(next > seen, "{next} after {seen}");
                seen = next;
            }
        }
    }

    #[test]
    fn another_version_can_only_stop() {
        let rig = Rig::new("version");
        let mut client = rig.raw();
        client.say(r#"{"id":1,"request":"hello","protocol":2}"#);
        let version = env!("CARGO_PKG_VERSION");
        let welcome = format!(r#"{{"id":1,"ok":{{"protocol":1,"version":"{version}"}}}}"#);
        assert_eq!(client.hear(), welcome);
        // It may not understand the status, so it gets none.
        rig.publisher.set(status(1));
        client.say(r#"{"id":2,"request":"redraw"}"#);
        let refused = client.hear();
        assert!(refused.starts_with(r#"{"id":2,"error":"#), "{refused}");
        assert!(
            refused.contains("protocol 1") && refused.contains("protocol 2"),
            "{refused}"
        );
        rig.no_more_calls();
        client.say(r#"{"id":3,"request":"stop"}"#);
        assert_eq!(client.hear(), r#"{"id":3,"ok":{"number":7}}"#);
        assert_eq!(rig.next_call(), Call::Run(1, Command::Stop));
    }

    #[test]
    fn hello_comes_first() {
        let rig = Rig::new("first");
        let mut client = rig.raw();
        client.say(r#"{"id":1,"request":"redraw"}"#);
        assert!(client.hear().contains("hello"));
        client.say(r#"{"id":2,"request":"stop"}"#);
        assert_eq!(client.hear(), r#"{"id":2,"ok":{"number":7}}"#);
        assert_eq!(rig.next_call(), Call::Run(1, Command::Stop));
        drop(client);
        rig.no_more_calls();
    }

    #[test]
    fn an_unknown_request_is_refused() {
        let rig = Rig::new("unknown");
        let mut client = rig.raw();
        client.say(r#"{"id":7,"request":"dance"}"#);
        let refused = client.hear();
        assert!(refused.starts_with(r#"{"id":7,"error":"#), "{refused}");
        client.say(r#"{"id":8,"request":"stop"}"#);
        assert_eq!(client.hear(), r#"{"id":8,"ok":{"number":7}}"#);
        for line in ["dance", r#"{"request":"stop"}"#] {
            let mut client = rig.raw();
            client.say(line);
            assert!(client.is_closed());
        }
    }

    #[test]
    fn an_oversized_message_closes_the_connection() {
        let rig = Rig::new("oversized");
        let (client, events) = rig.client();
        let mut raw = rig.raw();
        raw.say(r#"{"id":1,"request":"hello","protocol":1}"#);
        raw.hear();
        let _ = raw.0.write_line(&"x".repeat(2 * MAX_MESSAGE), SOON);
        assert!(raw.is_closed());
        assert_eq!(rig.next_call(), Call::Gone(2));

        let refused = client.request(&draft(&"x".repeat(MAX_MESSAGE)));
        assert!(
            matches!(refused, Err(RequestError::Refused(_))),
            "{refused:?}"
        );
        assert_eq!(client.request(&Command::Redraw).unwrap(), 7);
        assert_eq!(next_status(&events), 0);
        assert!(events.try_recv().is_err());
    }

    #[test]
    fn a_client_that_does_not_read_is_dropped() {
        let limits = Limits {
            write: Duration::from_millis(200),
            ..Limits::USUAL
        };
        let rig = Rig::with("silent", limits, Duration::ZERO);
        let mut silent = rig.raw();
        silent.say(r#"{"id":1,"request":"hello","protocol":1}"#);
        silent.hear();
        let (_client, events) = rig.client();
        let mut slowest = Duration::ZERO;
        for wanted in 1..=10_000 {
            let started = Instant::now();
            rig.publisher.set(status(wanted));
            slowest = slowest.max(started.elapsed());
        }
        assert!(slowest < Duration::from_millis(100), "{slowest:?}");
        while next_status(&events) != 10_000 {}
        assert_eq!(rig.next_call(), Call::Gone(1));
        rig.no_more_calls();
    }

    /// A client that asks and asks without reading must not fill the memory.
    #[test]
    fn a_client_that_reads_no_answers_is_dropped() {
        let limits = Limits {
            write: Duration::from_millis(200),
            ..Limits::USUAL
        };
        let rig = Rig::with("greedy", limits, Duration::ZERO);
        let client = rig.raw();
        let line = r#"{"id":1,"request":"stop"}"#;
        let refused = (0..100_000).find(|_| client.0.write_line(line, SOON).is_err());
        assert!(refused.is_some());
        assert!(rig.calls.try_iter().count() <= MOST_ANSWERS + 2);
    }

    #[test]
    fn gone_is_called_once() {
        let mut rig = Rig::with("gone", Limits::USUAL, Duration::from_millis(50));
        let (first, _events) = rig.client();
        drop(first);
        assert_eq!(rig.next_call(), Call::Gone(1));

        // It leaves while its command runs.
        let hasty = rig.raw();
        hasty.say(r#"{"id":1,"request":"hello","protocol":1}"#);
        hasty.say(r#"{"id":2,"request":"redraw"}"#);
        thread::sleep(Duration::from_millis(20));
        drop(hasty);
        // An unread welcome may end it before its command.
        match rig.next_call() {
            Call::Run(2, Command::Redraw) => assert_eq!(rig.next_call(), Call::Gone(2)),
            call => assert_eq!(call, Call::Gone(2)),
        }

        let (_third, _events) = rig.client();
        let (_fourth, _events) = rig.client();
        drop(rig.server.take());
        let mut gone = [rig.next_call(), rig.next_call()];
        gone.sort_by_key(|call| matches!(call, Call::Gone(4)));
        assert_eq!(gone, [Call::Gone(3), Call::Gone(4)]);
        rig.no_more_calls();
    }

    #[test]
    fn a_lost_monitor_is_an_event() {
        let mut rig = Rig::new("lost");
        let (client, events) = rig.client();
        assert_eq!(next_status(&events), 0);
        drop(rig.server.take());
        assert!(matches!(events.recv_timeout(SOON).unwrap(), Event::Closed));
        let lost = client.request(&Command::Redraw);
        assert!(matches!(lost, Err(RequestError::Lost(_))), "{lost:?}");
        assert!(events.recv_timeout(Duration::from_millis(50)).is_err());
        let connected = Client::connect(&rig.name, |_| {}).map(drop);
        assert_eq!(connected.unwrap_err().kind(), io::ErrorKind::NotFound);
    }

    #[test]
    fn the_last_answer_arrives() {
        for _ in 0..100 {
            let mut rig = Rig::new("last-answer");
            let (client, _events) = rig.client();
            let stopping = thread::spawn(move || client.request(&Command::Stop));
            assert_eq!(rig.next_call(), Call::Run(1, Command::Stop));
            drop(rig.server.take());
            assert_eq!(stopping.join().unwrap().unwrap(), 7);
        }
    }

    #[test]
    fn a_silent_client_does_not_hold_up_the_end() {
        let mut rig = Rig::new("end");
        let silent = rig.raw();
        silent.say(r#"{"id":1,"request":"hello","protocol":1}"#);
        thread::sleep(Duration::from_millis(50));
        let started = Instant::now();
        drop(rig.server.take());
        assert!(started.elapsed() < Duration::from_secs(3));
    }

    #[test]
    fn a_client_can_be_dropped_in_its_own_event() {
        let rig = Rig::new("own-event");
        let slot = Arc::new(Mutex::new(None));
        let (sender, dropped) = mpsc::channel();
        let on_event = {
            let slot: Arc<Mutex<Option<Client>>> = Arc::clone(&slot);
            move |_| {
                if lock(&slot).take().is_some() {
                    sender.send(()).unwrap();
                }
            }
        };
        let (client, _) = Client::connect(&rig.name, on_event).unwrap();
        *lock(&slot) = Some(client);
        rig.publisher.set(status(1));
        dropped.recv_timeout(SOON).unwrap();
        rig.publisher.set(status(2));
        assert_eq!(rig.next_call(), Call::Gone(1));
        assert!(dropped.recv_timeout(Duration::from_millis(50)).is_err());
    }

    #[test]
    fn waiting_for_a_living_process_times_out() {
        let rig = Rig::new("exit");
        let (client, _events) = rig.client();
        assert!(!client.wait_for_exit(Duration::from_millis(50)));
    }

    /// Else the client could take the status first and the older welcome after it.
    #[test]
    fn no_status_comes_between_the_welcome_and_its_status() {
        let publisher = Publisher::new(status(1));
        let outbox = Arc::<Outbox>::default();
        let mut setter = None;
        publisher.welcome(1, &outbox, true, |first| {
            assert_eq!(first, status(1));
            let publisher = publisher.clone();
            setter = Some(thread::spawn(move || publisher.set(status(2))));
            thread::sleep(Duration::from_millis(100));
            assert_eq!(lock(&outbox.state).status, None);
            FromMonitor::Status { status: first }
        });
        setter.unwrap().join().unwrap();
        for wanted in [1, 2] {
            let status = status(wanted);
            assert_eq!(outbox.next(), Some(FromMonitor::Status { status }));
        }
    }

    #[test]
    fn a_handler_that_panics_harms_nobody() {
        let rig = Rig::new("panic");
        let (client, _events) = rig.client();
        let started = Instant::now();
        let refused = client.request(&draft("panic"));
        assert!(
            matches!(refused, Err(RequestError::Refused(_))),
            "{refused:?}"
        );
        assert!(started.elapsed() < SOON);
        assert_eq!(client.request(&Command::Redraw).unwrap(), 7);
        assert_eq!(rig.next_call(), Call::Run(1, Command::Redraw));
        drop(client);
        assert_eq!(rig.next_call(), Call::Gone(1));
    }
}
