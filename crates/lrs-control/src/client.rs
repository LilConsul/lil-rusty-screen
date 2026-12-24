//! The other end of the channel, for programs that talk to the monitor.

use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::mpsc::{self, Sender};
use std::sync::{Arc, Mutex};
use std::thread::{self, JoinHandle};
use std::time::Duration;
use std::{fmt, io};

use crate::message::{
    Answer, Command, FromMonitor, MAX_MESSAGE, Outcome, PROTOCOL, Problem, Request, Status,
    ToMonitor, Welcome,
};
use crate::pipe::{Pipe, Process};
use crate::server::{lock, spawn};

/// For the monitor to become free for one more client.
const CONNECT: Duration = Duration::from_secs(2);
/// For the monitor to answer.
const ANSWER: Duration = Duration::from_secs(10);

#[derive(Debug, Clone, PartialEq)]
pub enum Event {
    /// The first one is that of the [`Welcome`].
    Status(Status),
    /// The monitor is gone, or no longer answers. Nothing comes after this. The monitor keeps
    /// the draft until the client is dropped.
    Closed,
}

#[derive(Debug)]
pub enum RequestError {
    /// The connection lives on.
    Refused(Problem),
    Lost(io::Error),
}

impl fmt::Display for RequestError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Refused(problem) => problem.fmt(f),
            Self::Lost(error) => write!(f, "lost the monitor: {error}"),
        }
    }
}

impl std::error::Error for RequestError {}

/// A connection to the monitor. Dropping it ends the draft that it showed.
pub struct Client {
    connection: Arc<Connection>,
    /// `None` if the monitor may not be watched, because it has more rights.
    monitor: Option<Process>,
    reader: Option<JoinHandle<()>>,
}

struct Connection {
    pipe: Pipe,
    last_id: AtomicU64,
    /// Keeps the lines of several threads apart.
    writing: Mutex<()>,
    /// Who waits for which answer. `None` after the connection is lost.
    waiting: Mutex<Option<HashMap<u64, Sender<Outcome>>>>,
    is_dropped: AtomicBool,
}

impl Client {
    /// `NotFound` if no monitor listens at `name`. A monitor with another protocol accepts only
    /// [`Command::Stop`], and sends no status.
    ///
    /// `on_event` runs on the client's own thread, and not after the client is dropped. Dropping
    /// waits for a running event, so an event must not wait for the thread that drops.
    pub fn connect(
        name: &str,
        mut on_event: impl FnMut(Event) + Send + 'static,
    ) -> io::Result<(Self, Welcome)> {
        let pipe = Pipe::connect(name, CONNECT)?;
        let monitor = Process::open(pipe.server_process()?).ok();
        let connection = Arc::new(Connection {
            pipe,
            last_id: AtomicU64::new(0),
            writing: Mutex::default(),
            waiting: Mutex::new(Some(HashMap::new())),
            is_dropped: AtomicBool::new(false),
        });
        let reader = spawn("channel", {
            let connection = Arc::clone(&connection);
            move || connection.read(&mut on_event)
        })?;
        let client = Self {
            connection,
            monitor,
            reader: Some(reader),
        };
        let hello = Request::Hello { protocol: PROTOCOL };
        match client.connection.ask(hello) {
            Ok(Answer::Welcome(welcome)) => Ok((client, welcome)),
            Ok(Answer::Number { .. }) => Err(io::ErrorKind::InvalidData.into()),
            Err(RequestError::Refused(problem)) => Err(io::Error::other(problem.to_string())),
            Err(RequestError::Lost(error)) => Err(error),
        }
    }

    /// Waits for the answer: the number of the state that is wanted now.
    pub fn request(&self, command: &Command) -> Result<u64, RequestError> {
        match self.connection.ask(Request::Command(command.clone()))? {
            Answer::Number { number } => Ok(number),
            Answer::Welcome(_) => Err(RequestError::Lost(io::ErrorKind::InvalidData.into())),
        }
    }

    /// Whether the monitor's process ended within `limit`.
    pub fn wait_for_exit(&self, limit: Duration) -> bool {
        self.monitor
            .as_ref()
            .is_some_and(|monitor| monitor.wait(limit))
    }
}

impl Drop for Client {
    fn drop(&mut self) {
        self.connection.is_dropped.store(true, Ordering::Release);
        self.connection.pipe.close();
        if let Some(reader) = self.reader.take()
            && reader.thread().id() != thread::current().id()
        {
            let _ = reader.join();
        }
    }
}

impl Connection {
    fn ask(&self, request: Request) -> Result<Answer, RequestError> {
        let refused = |message: String| RequestError::Refused(message.into());
        let id = self.last_id.fetch_add(1, Ordering::Relaxed) + 1;
        let line = serde_json::to_string(&ToMonitor { id, request })
            .map_err(|error| refused(error.to_string()))?;
        if line.len() >= MAX_MESSAGE {
            return Err(refused(format!(
                "the message has {} bytes, but {MAX_MESSAGE} is the limit",
                line.len() + 1
            )));
        }

        let (sender, answer) = mpsc::channel();
        match &mut *lock(&self.waiting) {
            Some(waiting) => waiting.insert(id, sender),
            None => return Err(RequestError::Lost(io::ErrorKind::NotConnected.into())),
        };
        let written = {
            let _alone = lock(&self.writing);
            self.pipe.write_line(&line, ANSWER)
        };
        let outcome = written.and_then(|()| {
            answer.recv_timeout(ANSWER).map_err(|error| match error {
                mpsc::RecvTimeoutError::Timeout => io::ErrorKind::TimedOut.into(),
                mpsc::RecvTimeoutError::Disconnected => io::ErrorKind::UnexpectedEof.into(),
            })
        });
        match outcome {
            Ok(Outcome::Ok(answer)) => Ok(answer),
            Ok(Outcome::Error(problem)) => Err(RequestError::Refused(problem)),
            Err(error) => {
                self.pipe.close();
                Err(RequestError::Lost(error))
            }
        }
    }

    fn read(&self, on_event: &mut dyn FnMut(Event)) {
        let mut tell = |event| {
            if !self.is_dropped.load(Ordering::Acquire) {
                on_event(event);
            }
        };
        let mut buffer = Vec::new();
        while let Ok(line) = self.pipe.read_line(&mut buffer) {
            match serde_json::from_str(&line) {
                Ok(FromMonitor::Reply { id, outcome }) => {
                    let status = match &outcome {
                        Outcome::Ok(Answer::Welcome(welcome)) => welcome.status.clone(),
                        _ => None,
                    };
                    if let Some(sender) = lock(&self.waiting).as_mut().and_then(|w| w.remove(&id)) {
                        let _ = sender.send(outcome);
                    }
                    if let Some(status) = status {
                        tell(Event::Status(status));
                    }
                }
                Ok(FromMonitor::Status { status }) => tell(Event::Status(status)),
                Err(_) => break,
            }
        }
        self.pipe.close();
        *lock(&self.waiting) = None;
        tell(Event::Closed);
    }
}
