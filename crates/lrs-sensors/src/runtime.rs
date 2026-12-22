//! The threaded runtime: [`Sensors`] drives each [`Collector`] on its own thread and
//! serves the latest readings of all of them as a [`Snapshot`].

use std::any::Any;
use std::convert::Infallible;
use std::fmt;
use std::panic::{self, AssertUnwindSafe};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use crate::collector::{Collector, Output};
use crate::model::Group;

/// Runs a set of [`Collector`]s, each on its own thread, and serves their latest readings.
///
/// A slow, failing or panicking collector never delays or stops the others. Dropping
/// `Sensors` stops every thread and waits for them to exit; a thread in the middle of a
/// `discover` or `collect` call finishes that call first.
pub struct Sensors {
    /// One slot per collector, in registration order.
    slots: Vec<Arc<Mutex<Slot>>>,
    workers: Vec<Worker>,
}

/// The handles needed to stop and join one collector thread.
struct Worker {
    /// Never sends anything: dropping it disconnects the channel, which is the stop signal.
    stop: Sender<Infallible>,
    thread: JoinHandle<()>,
}

impl Sensors {
    /// Starts one thread per collector.
    ///
    /// Each thread runs [`Collector::discover`] first, then [`Collector::collect`] every
    /// [`Collector::interval`], and repeats `discover` every
    /// [`Collector::discover_interval`]. A collector contributes nothing to
    /// [`snapshot`](Self::snapshot) until its first `collect` completes.
    ///
    /// # Panics
    ///
    /// If the operating system cannot spawn a thread.
    #[must_use]
    pub fn start(collectors: Vec<Box<dyn Collector>>) -> Self {
        let (slots, workers) = collectors
            .into_iter()
            .map(|collector| {
                let name = collector.name();
                let slot = Arc::new(Mutex::new(Slot::new(name)));
                let shared = Arc::clone(&slot);
                let (stop, stopped) = mpsc::channel();
                let thread = thread::Builder::new()
                    .name(format!("lrs-sensors:{name}"))
                    .spawn(move || run(collector, &shared, &stopped))
                    .expect("failed to spawn a collector thread");
                (slot, Worker { stop, thread })
            })
            .unzip();
        Self { slots, workers }
    }

    /// Copies the latest readings of every collector.
    ///
    /// Groups come in collector registration order, and within a collector in the order
    /// it produced them. Diagnostics follow the same order: a collector's status (failed
    /// discovery or panic) first, then the notes of its last `collect`.
    #[must_use]
    pub fn snapshot(&self) -> Snapshot {
        let mut snapshot = Snapshot::default();
        for slot in &self.slots {
            let slot = lock(slot);
            snapshot.groups.extend_from_slice(&slot.groups);
            let status = match &slot.status {
                Status::Pending | Status::Active => None,
                Status::Inactive(message) => Some(message.clone()),
                Status::Panicked(message) => Some(format!("panicked: {message}")),
            };
            let messages = status.into_iter().chain(slot.notes.iter().cloned());
            snapshot
                .diagnostics
                .extend(messages.map(|message| Diagnostic {
                    collector: slot.name,
                    message,
                }));
        }
        snapshot
    }
}

impl fmt::Debug for Sensors {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let names: Vec<&str> = self.slots.iter().map(|slot| lock(slot).name).collect();
        f.debug_struct("Sensors")
            .field("collectors", &names)
            .finish_non_exhaustive()
    }
}

impl Drop for Sensors {
    fn drop(&mut self) {
        // Signal every thread before joining any, so they all wind down in parallel.
        let threads: Vec<_> = self
            .workers
            .drain(..)
            .map(|Worker { stop, thread }| {
                drop(stop);
                thread
            })
            .collect();
        for thread in threads {
            // Collector panics are caught on the thread itself, so a join error cannot
            // carry anything actionable, and a destructor has nowhere to report it.
            let _ = thread.join();
        }
    }
}

/// The latest readings of every collector, as returned by [`Sensors::snapshot`].
#[derive(Debug, Clone, Default, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize))]
pub struct Snapshot {
    /// Every published group, in collector registration order.
    pub groups: Vec<Group>,
    /// Why some readings may be missing: failed discoveries, panics and collector notes.
    pub diagnostics: Vec<Diagnostic>,
}

/// A human-readable message attributed to the collector it came from.
#[derive(Debug, Clone, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize))]
pub struct Diagnostic {
    /// [`Collector::name`] of the collector concerned.
    pub collector: &'static str,
    /// What went wrong or is unavailable.
    pub message: String,
}

/// What one collector last published, shared between its thread and [`Sensors`].
struct Slot {
    name: &'static str,
    status: Status,
    groups: Vec<Group>,
    /// Notes of the last `collect`.
    notes: Vec<String>,
}

/// Where a collector is in its lifecycle.
enum Status {
    /// Not discovered yet.
    Pending,
    /// Discovered; `collect` runs every interval.
    Active,
    /// The last `discover` failed with this message; publishes nothing until a retry
    /// (every discover interval) succeeds.
    Inactive(String),
    /// `discover` or `collect` panicked with this message; never called again.
    Panicked(String),
}

impl Slot {
    fn new(name: &'static str) -> Self {
        Self {
            name,
            status: Status::Pending,
            groups: Vec::new(),
            notes: Vec::new(),
        }
    }

    /// Enters `status` and withdraws everything published so far.
    fn reset(&mut self, status: Status) {
        self.status = status;
        self.groups.clear();
        self.notes.clear();
    }
}

/// Locks a slot, ignoring poisoning: collector code never runs while the lock is held,
/// so a panic cannot leave a slot half-updated.
fn lock(slot: &Mutex<Slot>) -> MutexGuard<'_, Slot> {
    slot.lock().unwrap_or_else(PoisonError::into_inner)
}

/// The body of one collector thread; returns when `stop` disconnects or the collector panics.
fn run(mut collector: Box<dyn Collector>, slot: &Mutex<Slot>, stop: &Receiver<Infallible>) {
    let interval = collector.interval();
    let discover_interval = collector.discover_interval();
    let mut active = false;
    // Deadlines; `None` means never (not scheduled, or too far away to represent).
    let mut next_discover = Some(Instant::now());
    let mut next_collect: Option<Instant> = None;

    loop {
        if let Some(due) = next_discover.filter(|&due| due <= Instant::now()) {
            match guarded(|| collector.discover()) {
                Ok(Ok(())) => {
                    if !active {
                        // The slot is empty here: Pending never published, and the `Err`
                        // arm below withdrew everything when the collector went inactive.
                        active = true;
                        lock(slot).status = Status::Active;
                        next_collect = Some(Instant::now());
                    }
                }
                Ok(Err(err)) => {
                    active = false;
                    // The devices may be gone: stale readings shown as live are worse
                    // than a gap.
                    lock(slot).reset(Status::Inactive(err.to_string()));
                    next_collect = None;
                }
                Err(message) => {
                    lock(slot).reset(Status::Panicked(message));
                    return;
                }
            }
            next_discover = discover_interval.and_then(|every| next_tick(due, every));
        }

        if let Some(due) = next_collect.filter(|&due| due <= Instant::now()) {
            let mut out = Output::default();
            match guarded(|| collector.collect(&mut out)) {
                Ok(()) => {
                    let (groups, notes) = out.into_parts();
                    let mut slot = lock(slot);
                    slot.groups = groups;
                    slot.notes = notes;
                }
                Err(message) => {
                    lock(slot).reset(Status::Panicked(message));
                    return;
                }
            }
            next_collect = next_tick(due, interval);
        }

        // Sleep until the earliest deadline, or indefinitely if nothing is scheduled
        // (for example discovery failed and is never retried): only the stop signal can
        // wake us then.
        let signal = match next_discover.into_iter().chain(next_collect).min() {
            Some(wake) => stop.recv_timeout(wake.saturating_duration_since(Instant::now())),
            None => stop.recv().map_err(|_| RecvTimeoutError::Disconnected),
        };
        match signal {
            Ok(never) => match never {},
            Err(RecvTimeoutError::Timeout) => {}
            Err(RecvTimeoutError::Disconnected) => return,
        }
    }
}

/// The deadline after `due` for a task repeating every `period`: one period after `due`,
/// or one period from now if the task overran. A collector slower than its interval thus
/// keeps a pause between runs instead of looping back to back to catch up.
///
/// `None` if the deadline cannot be represented (a period like `Duration::MAX`): such a
/// task never runs again rather than panicking the thread outside `catch_unwind`.
fn next_tick(due: Instant, period: Duration) -> Option<Instant> {
    let now = Instant::now();
    match due.checked_add(period) {
        Some(next) if next >= now => Some(next),
        _ => now.checked_add(period),
    }
}

/// Runs collector code, turning a panic into its message.
fn guarded<T>(f: impl FnOnce() -> T) -> Result<T, String> {
    // AssertUnwindSafe: after a panic the collector is never called again and its partial
    // `Output` is dropped, so no state broken by the unwind is ever observed.
    panic::catch_unwind(AssertUnwindSafe(f)).map_err(|payload| panic_message(&*payload))
}

/// Extracts the message of a `panic!` payload (a `&str` or a `String`).
fn panic_message(payload: &(dyn Any + Send)) -> String {
    payload
        .downcast_ref::<&str>()
        .map(|message| (*message).to_owned())
        .or_else(|| payload.downcast_ref::<String>().cloned())
        .unwrap_or_else(|| "unknown panic".to_owned())
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::thread;
    use std::time::{Duration, Instant};

    use super::*;
    use crate::collector::{CollectorError, Output};
    use crate::model::{GroupKind, Kind, Value};

    type Discover = Box<dyn FnMut() -> Result<(), CollectorError> + Send>;
    type Collect = Box<dyn FnMut(&mut Output) + Send>;

    /// A collector whose behavior is scripted by closures.
    struct Scripted {
        name: &'static str,
        interval: Duration,
        discover_interval: Option<Duration>,
        discover: Discover,
        collect: Collect,
    }

    impl Scripted {
        /// Discovers once, successfully, then runs `collect` every `interval`.
        fn new(
            name: &'static str,
            interval: Duration,
            collect: impl FnMut(&mut Output) + Send + 'static,
        ) -> Self {
            Self {
                name,
                interval,
                discover_interval: None,
                discover: Box::new(|| Ok(())),
                collect: Box::new(collect),
            }
        }

        /// Emits one group `name` with a `count` sensor that increases on every collect.
        fn counter(name: &'static str, interval: Duration) -> Self {
            let mut n = 0.0;
            Self::new(name, interval, move |out| {
                n += 1.0;
                out.group(name, GroupKind::System, name).number(
                    "count",
                    "Count",
                    Kind::Count,
                    Some(n),
                );
            })
        }

        fn boxed(self) -> Box<dyn Collector> {
            Box::new(self)
        }
    }

    impl Collector for Scripted {
        fn name(&self) -> &'static str {
            self.name
        }

        fn interval(&self) -> Duration {
            self.interval
        }

        fn discover_interval(&self) -> Option<Duration> {
            self.discover_interval
        }

        fn discover(&mut self) -> Result<(), CollectorError> {
            (self.discover)()
        }

        fn collect(&mut self, out: &mut Output) {
            (self.collect)(out);
        }
    }

    const TICK: Duration = Duration::from_millis(10);
    const PATIENCE: Duration = Duration::from_secs(2);

    /// Polls `snapshot()` every 5 ms until `cond` holds, then returns that snapshot.
    fn wait_until(
        sensors: &Sensors,
        timeout: Duration,
        cond: impl Fn(&Snapshot) -> bool,
    ) -> Snapshot {
        let deadline = Instant::now() + timeout;
        loop {
            let snap = sensors.snapshot();
            if cond(&snap) {
                return snap;
            }
            assert!(
                Instant::now() < deadline,
                "condition not met within {timeout:?}; last snapshot: {snap:#?}"
            );
            thread::sleep(Duration::from_millis(5));
        }
    }

    fn group_ids(snap: &Snapshot) -> Vec<&str> {
        snap.groups.iter().map(|g| g.id.as_str()).collect()
    }

    /// The `count` reading of group `id`, if published.
    fn count(snap: &Snapshot, id: &str) -> Option<f64> {
        let group = snap.groups.iter().find(|g| g.id == id)?;
        match group.sensor("count")?.value {
            Some(Value::Number(n)) => Some(n),
            _ => None,
        }
    }

    fn diagnostic(collector: &'static str, message: &str) -> Diagnostic {
        Diagnostic {
            collector,
            message: message.to_owned(),
        }
    }

    #[test]
    fn groups_follow_registration_order() {
        let a = Scripted::new("a", TICK, |out| {
            out.group("a", GroupKind::System, "A");
        });
        let b = Scripted::new("b", TICK, |out| {
            out.group("b1", GroupKind::System, "B1");
            out.group("b2", GroupKind::System, "B2");
        });
        let sensors = Sensors::start(vec![a.boxed(), b.boxed()]);
        wait_until(&sensors, PATIENCE, |s| group_ids(s) == ["a", "b1", "b2"]);
    }

    #[test]
    fn debug_names_the_collectors() {
        let a = Scripted::new("a", TICK, |_| {});
        let b = Scripted::new("b", TICK, |_| {});
        let sensors = Sensors::start(vec![a.boxed(), b.boxed()]);
        assert_eq!(
            format!("{sensors:?}"),
            r#"Sensors { collectors: ["a", "b"], .. }"#
        );
    }

    #[test]
    fn discover_error_is_a_diagnostic_and_is_retried() {
        let mut calls = 0;
        let collector = Scripted {
            discover_interval: Some(Duration::from_millis(100)),
            discover: Box::new(move || {
                calls += 1;
                if calls == 1 {
                    Err(CollectorError::new("no driver"))
                } else {
                    Ok(())
                }
            }),
            ..Scripted::new("s", TICK, |out| {
                out.group("s", GroupKind::System, "S");
            })
        };
        let sensors = Sensors::start(vec![collector.boxed()]);

        let failed = wait_until(&sensors, PATIENCE, |s| !s.diagnostics.is_empty());
        assert_eq!(failed.diagnostics, [diagnostic("s", "no driver")]);
        assert!(failed.groups.is_empty());

        wait_until(&sensors, PATIENCE, |s| {
            group_ids(s) == ["s"] && s.diagnostics.is_empty()
        });
    }

    #[test]
    fn notes_become_diagnostics() {
        let collector = Scripted::new("s", TICK, |out| out.note("temp unavailable"));
        let sensors = Sensors::start(vec![collector.boxed()]);
        let snap = wait_until(&sensors, PATIENCE, |s| !s.diagnostics.is_empty());
        assert_eq!(snap.diagnostics, [diagnostic("s", "temp unavailable")]);
    }

    #[test]
    fn panic_is_isolated() {
        let bad = Scripted::new("bad", TICK, |_| panic!("boom"));
        let good = Scripted::counter("good", TICK);
        let sensors = Sensors::start(vec![bad.boxed(), good.boxed()]);

        wait_until(&sensors, PATIENCE, |s| {
            s.diagnostics.contains(&diagnostic("bad", "panicked: boom"))
        });
        let first = count(&sensors.snapshot(), "good").expect("good publishes a count");
        thread::sleep(Duration::from_millis(100));
        let second = count(&sensors.snapshot(), "good").expect("good publishes a count");
        assert!(second > first, "good stalled at {first} after bad panicked");
    }

    #[test]
    fn slow_collector_does_not_block_fast_one() {
        let slow = Scripted::new("slow", TICK, |_| thread::sleep(Duration::from_millis(500)));
        let fast = Scripted::counter("fast", TICK);
        let sensors = Sensors::start(vec![slow.boxed(), fast.boxed()]);
        wait_until(&sensors, Duration::from_millis(300), |s| {
            count(s, "fast").is_some_and(|n| n >= 5.0)
        });
    }

    #[test]
    fn failed_rediscovery_withdraws_groups() {
        let mut calls = 0;
        let collector = Scripted {
            discover_interval: Some(Duration::from_millis(100)),
            discover: Box::new(move || {
                calls += 1;
                if calls == 1 {
                    Ok(())
                } else {
                    Err(CollectorError::new("device gone"))
                }
            }),
            ..Scripted::new("s", TICK, |out| {
                out.group("s", GroupKind::System, "S");
                out.note("fan unavailable");
            })
        };
        let sensors = Sensors::start(vec![collector.boxed()]);

        wait_until(&sensors, PATIENCE, |s| group_ids(s) == ["s"]);
        wait_until(&sensors, PATIENCE, |s| {
            s.groups.is_empty() && s.diagnostics == [diagnostic("s", "device gone")]
        });
    }

    #[test]
    fn drop_stops_threads_promptly() {
        let collector = Counted::new(Duration::from_secs(10), None);
        let collects = Arc::clone(&collector.collects);
        let sensors = collector.start();
        // Wait for the first collect so the thread is parked until its next tick.
        wait_until(&sensors, PATIENCE, |s| !s.groups.is_empty());

        assert_drops_promptly(sensors);
        assert_eq!(collects.load(Ordering::Relaxed), 1);
    }

    #[test]
    fn unrepresentable_interval_collects_once_and_keeps_running() {
        let collector = Counted::new(Duration::MAX, Some(TICK));
        let (collects, discovers) = (
            Arc::clone(&collector.collects),
            Arc::clone(&collector.discovers),
        );
        let sensors = collector.start();
        wait_until(&sensors, PATIENCE, |s| !s.groups.is_empty());
        // Rediscoveries prove that scheduling the next collect did not kill the thread.
        let deadline = Instant::now() + PATIENCE;
        while discovers.load(Ordering::Relaxed) < 3 {
            assert!(Instant::now() < deadline, "the collector thread stopped");
            thread::sleep(Duration::from_millis(5));
        }

        assert_drops_promptly(sensors);
        assert_eq!(collects.load(Ordering::Relaxed), 1);
    }

    /// A collector counting its `discover` and `collect` calls.
    struct Counted {
        collector: Scripted,
        discovers: Arc<AtomicUsize>,
        collects: Arc<AtomicUsize>,
    }

    impl Counted {
        fn new(interval: Duration, discover_interval: Option<Duration>) -> Self {
            let discovers = Arc::new(AtomicUsize::new(0));
            let collects = Arc::new(AtomicUsize::new(0));
            let (discovered, collected) = (Arc::clone(&discovers), Arc::clone(&collects));
            let collector = Scripted {
                discover_interval,
                discover: Box::new(move || {
                    discovered.fetch_add(1, Ordering::Relaxed);
                    Ok(())
                }),
                ..Scripted::new("idle", interval, move |out| {
                    collected.fetch_add(1, Ordering::Relaxed);
                    out.group("idle", GroupKind::System, "Idle");
                })
            };
            Self {
                collector,
                discovers,
                collects,
            }
        }

        fn start(self) -> Sensors {
            Sensors::start(vec![self.collector.boxed()])
        }
    }

    fn assert_drops_promptly(sensors: Sensors) {
        let started = Instant::now();
        drop(sensors);
        let elapsed = started.elapsed();
        assert!(
            elapsed < Duration::from_millis(200),
            "drop took {elapsed:?}"
        );
    }
}
