use std::any::Any;
use std::convert::Infallible;
use std::fmt;
use std::panic::{self, AssertUnwindSafe};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender};
use std::sync::{Arc, Condvar, LazyLock, Mutex, MutexGuard, PoisonError};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use crate::collector::{Alias, Collector, Offer, Output};
use crate::model::Group;

/// A slow or panicking collector never stalls the others. Dropping `Sensors` joins every
/// thread, so it waits for a running `discover` or `collect` to finish.
pub struct Sensors {
    workers: Mutex<Workers>,
    changes: Arc<Changes>,
}

#[derive(Default)]
struct Workers {
    running: Vec<Worker>,
    /// Told to stop by [`Sensors::update`], but maybe still in a `collect`.
    retired: Vec<JoinHandle<()>>,
}

/// The generation advances when published readings change, or on [`Waker::wake`].
#[derive(Default)]
struct Changes {
    generation: Mutex<u64>,
    advanced: Condvar,
}

impl Changes {
    fn advance(&self) {
        *lock(&self.generation) += 1;
        self.advanced.notify_all();
    }
}

/// Interrupts [`Sensors::wait`] from another thread.
#[derive(Clone)]
pub struct Waker(Arc<Changes>);

impl Waker {
    pub fn wake(&self) {
        self.0.advance();
    }
}

impl fmt::Debug for Waker {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Waker").finish_non_exhaustive()
    }
}

struct Worker {
    slot: Arc<Mutex<Slot>>,
    variant: String,
    /// Never sends anything: dropping it disconnects the channel, which is the stop signal.
    stop: Sender<Infallible>,
    thread: JoinHandle<()>,
}

impl Worker {
    fn start(collector: Box<dyn Collector>, changes: &Arc<Changes>) -> Self {
        let name = collector.name();
        let variant = collector.variant().to_owned();
        let slot = Arc::new(Mutex::new(Slot::new(name)));
        let shared = Arc::clone(&slot);
        let changed = Arc::clone(changes);
        let (stop, stopped) = mpsc::channel();
        let thread = thread::Builder::new()
            .name(format!("lrs-sensors:{name}"))
            .spawn(move || run(collector, &shared, &changed, &stopped))
            .expect("failed to spawn a collector thread");
        Self {
            slot,
            variant,
            stop,
            thread,
        }
    }

    fn does_same(&self, collector: &dyn Collector) -> bool {
        lock(&self.slot).name == collector.name() && self.variant == collector.variant()
    }

    /// Returns at once; the thread ends after a running `discover` or `collect`.
    fn stop(self) -> JoinHandle<()> {
        drop(self.stop);
        self.thread
    }
}

impl Sensors {
    /// # Panics
    ///
    /// If the operating system cannot spawn a thread.
    #[must_use]
    pub fn start(collectors: Vec<Box<dyn Collector>>) -> Self {
        let changes = Arc::new(Changes::default());
        let running = collectors
            .into_iter()
            .map(|collector| Worker::start(collector, &changes))
            .collect();
        Self {
            workers: Mutex::new(Workers {
                running,
                retired: Vec::new(),
            }),
            changes,
        }
    }

    /// Runs `collectors` instead of the current ones. One with the same name and
    /// [`variant`](Collector::variant) as a running one is dropped, and the running one keeps
    /// its readings. The readings of the others disappear at once.
    ///
    /// # Panics
    ///
    /// If the operating system cannot spawn a thread.
    pub fn update(&self, collectors: Vec<Box<dyn Collector>>) {
        {
            let mut workers = lock(&self.workers);
            let mut old = std::mem::take(&mut workers.running);
            for collector in collectors {
                let worker = match old.iter().position(|worker| worker.does_same(&*collector)) {
                    Some(index) => old.remove(index),
                    None => Worker::start(collector, &self.changes),
                };
                workers.running.push(worker);
            }
            workers.retired.retain(|thread| !thread.is_finished());
            workers.retired.extend(old.into_iter().map(Worker::stop));
        }
        self.changes.advance();
    }

    /// Blocks until the generation differs from `seen` or `timeout` passes, and returns the
    /// current one. It starts at 0.
    #[must_use]
    pub fn wait(&self, seen: u64, timeout: Option<Duration>) -> u64 {
        let generation = lock(&self.changes.generation);
        let unchanged = |current: &mut u64| *current == seen;
        let advanced = &self.changes.advanced;
        match timeout {
            Some(timeout) => {
                *advanced
                    .wait_timeout_while(generation, timeout, unchanged)
                    .unwrap_or_else(PoisonError::into_inner)
                    .0
            }
            None => *advanced
                .wait_while(generation, unchanged)
                .unwrap_or_else(PoisonError::into_inner),
        }
    }

    /// Like dropping it, but without waiting for a collector that is busy. For the end of a
    /// program, whose exit ends that thread too.
    pub fn abandon(self) {
        let Workers { running, .. } = std::mem::take(&mut *lock(&self.workers));
        for worker in running {
            drop(worker.stop());
        }
    }

    #[must_use]
    pub fn waker(&self) -> Waker {
        Waker(Arc::clone(&self.changes))
    }

    /// Groups and diagnostics follow collector registration order, then extensions are merged
    /// (see [`Output::extend`]).
    #[must_use]
    pub fn snapshot(&self) -> Snapshot {
        let mut snapshot = Snapshot::default();
        let mut extensions = Vec::new();
        let mut aliases = Vec::new();
        for worker in &lock(&self.workers).running {
            let slot = lock(&worker.slot);
            snapshot.groups.extend_from_slice(&slot.groups);
            extensions.extend_from_slice(&slot.extensions);
            aliases.extend_from_slice(&slot.aliases);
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
        merge_extensions(&mut snapshot.groups, extensions);
        add_aliases(&mut snapshot.groups, aliases);
        snapshot
    }

    /// The sensors that this PC can have but that nothing reads yet, in the order of the collectors.
    #[must_use]
    pub fn offers(&self) -> Vec<Offer> {
        let mut offers: Vec<Offer> = lock(&self.workers)
            .running
            .iter()
            .flat_map(|worker| lock(&worker.slot).offers.clone())
            .collect();
        let groups = self.snapshot().groups;
        offers.retain(|offer| {
            let mut same = groups.iter().filter(|group| group.id == offer.group);
            same.all(|group| group.sensor(&offer.sensor).is_none())
        });
        offers
    }
}

/// On a sensor id clash the group's owner wins, then the earlier extension.
fn merge_extensions(groups: &mut [Group], extensions: Vec<Group>) {
    for extension in extensions {
        let Some(group) = groups
            .iter_mut()
            .find(|g| g.id == extension.id && g.kind == extension.kind)
        else {
            continue;
        };
        for sensor in extension.sensors {
            if group.sensor(&sensor.id).is_none() {
                group.sensors.push(sensor);
            }
        }
    }
}

/// Puts each one before the group that it copies. An id that a device has is left to the device.
fn add_aliases(groups: &mut Vec<Group>, aliases: Vec<Alias>) {
    for Alias { id, name, group } in aliases {
        if groups.iter().any(|group| group.id == id) {
            continue;
        }
        if let Some(index) = groups.iter().position(|g| g.id == group) {
            let sensors = groups[index].sensors.clone();
            let mut copy = Group::new(id, groups[index].kind, name);
            copy.sensors = sensors;
            groups.insert(index, copy);
        }
    }
}

impl fmt::Debug for Sensors {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let workers = lock(&self.workers);
        let names: Vec<&str> = workers.running.iter().map(|w| lock(&w.slot).name).collect();
        f.debug_struct("Sensors")
            .field("collectors", &names)
            .finish_non_exhaustive()
    }
}

impl Drop for Sensors {
    fn drop(&mut self) {
        let Workers { running, retired } = std::mem::take(&mut *lock(&self.workers));
        // Signal all before joining any, so they stop in parallel.
        let threads: Vec<_> = running.into_iter().map(Worker::stop).collect();
        for thread in threads.into_iter().chain(retired) {
            // Collector panics are caught on the thread, so there is nothing to report.
            let _ = thread.join();
        }
    }
}

#[derive(Debug, Clone, Default, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize))]
pub struct Snapshot {
    pub groups: Vec<Group>,
    pub diagnostics: Vec<Diagnostic>,
}

#[derive(Debug, Clone, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize))]
pub struct Diagnostic {
    pub collector: &'static str,
    pub message: String,
}

struct Slot {
    name: &'static str,
    status: Status,
    groups: Vec<Group>,
    extensions: Vec<Group>,
    aliases: Vec<Alias>,
    offers: Vec<Offer>,
    notes: Vec<String>,
}

enum Status {
    Pending,
    Active,
    Inactive(String),
    /// Never called again.
    Panicked(String),
}

impl Slot {
    fn new(name: &'static str) -> Self {
        Self {
            name,
            status: Status::Pending,
            groups: Vec::new(),
            extensions: Vec::new(),
            aliases: Vec::new(),
            offers: Vec::new(),
            notes: Vec::new(),
        }
    }

    /// Returns whether the readings or offers changed.
    fn publish(&mut self, out: Output) -> bool {
        let Output {
            groups,
            extensions,
            aliases,
            offers,
            notes,
        } = out;
        let changed = self.groups != groups
            || self.extensions != extensions
            || self.aliases != aliases
            || self.offers != offers;
        self.groups = groups;
        self.extensions = extensions;
        self.aliases = aliases;
        self.offers = offers;
        self.notes = notes;
        changed
    }

    /// Returns whether there were readings or offers to withdraw.
    fn reset(&mut self, status: Status) -> bool {
        self.status = status;
        self.notes.clear();
        let withdrawn =
            !self.groups.is_empty() || !self.extensions.is_empty() || !self.offers.is_empty();
        self.groups.clear();
        self.extensions.clear();
        self.aliases.clear();
        self.offers.clear();
        withdrawn
    }
}

/// Poisoning is ignored: no collector code runs under the lock.
fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

fn run(
    mut collector: Box<dyn Collector>,
    slot: &Mutex<Slot>,
    changes: &Changes,
    stop: &Receiver<Infallible>,
) {
    let withdraw = |status| {
        if lock(slot).reset(status) {
            changes.advance();
        }
    };
    let interval = collector.interval();
    let discover_interval = collector.discover_interval();
    let mut active = false;
    // `None` means never: not scheduled, or too far away to represent.
    let mut next_discover = Some(Instant::now());
    let mut next_collect: Option<Instant> = None;

    loop {
        if let Some(due) = next_discover.filter(|&due| due <= Instant::now()) {
            match guarded(|| collector.discover()) {
                Ok(Ok(())) => {
                    if !active {
                        // The slot is already empty: it was never filled, or `reset` cleared it.
                        active = true;
                        lock(slot).status = Status::Active;
                        next_collect = Some(Instant::now());
                    }
                }
                Ok(Err(err)) => {
                    active = false;
                    // Stale readings shown as live are worse than a gap.
                    withdraw(Status::Inactive(err.to_string()));
                    next_collect = None;
                }
                Err(message) => {
                    withdraw(Status::Panicked(message));
                    return;
                }
            }
            next_discover = discover_interval.and_then(|every| next_tick(due, every));
        }

        if let Some(due) = next_collect.filter(|&due| due <= Instant::now()) {
            let mut out = Output::default();
            match guarded(|| collector.collect(&mut out)) {
                Ok(()) => {
                    // Publish before advancing, so a woken reader sees the new values.
                    if lock(slot).publish(out) {
                        changes.advance();
                    }
                }
                Err(message) => {
                    withdraw(Status::Panicked(message));
                    return;
                }
            }
            next_collect = next_tick(due, interval);
        }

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

/// Periods are counted from here, see [`next_tick`].
static START: LazyLock<Instant> = LazyLock::new(Instant::now);

/// One period after `due`, or after now if the task overran, so a slow collector never
/// runs back to back. `None` (e.g. `Duration::MAX`) avoids an overflow panic.
///
/// The first one is 1/4 to 5/4 of a period away: from then on all collectors run at the same
/// moments, so that the processor and the display wake up once for all of them.
fn next_tick(due: Instant, period: Duration) -> Option<Instant> {
    let now = Instant::now();
    let next = match due.checked_add(period) {
        Some(next) if next >= now => next,
        _ => now.checked_add(period)?,
    };
    let since_start = next.saturating_duration_since(*START).as_nanos();
    let late = Duration::from_nanos_u128(since_start.checked_rem(period.as_nanos())?);
    let earlier = next - late;
    if late <= period / 4 * 3 && earlier >= now {
        Some(earlier)
    } else {
        earlier.checked_add(period)
    }
}

fn guarded<T>(f: impl FnOnce() -> T) -> Result<T, String> {
    // A panicked collector is never called again, so broken state is never observed.
    panic::catch_unwind(AssertUnwindSafe(f)).map_err(|payload| panic_message(&*payload))
}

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
    use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
    use std::thread;
    use std::time::{Duration, Instant};

    use super::*;
    use crate::collector::{CollectorError, Output};
    use crate::model::{GroupKind, Kind, Value};

    type Discover = Box<dyn FnMut() -> Result<(), CollectorError> + Send>;
    type Collect = Box<dyn FnMut(&mut Output) + Send>;

    struct Scripted {
        name: &'static str,
        variant: &'static str,
        interval: Duration,
        discover_interval: Option<Duration>,
        discover: Discover,
        collect: Collect,
    }

    impl Scripted {
        fn new(
            name: &'static str,
            interval: Duration,
            collect: impl FnMut(&mut Output) + Send + 'static,
        ) -> Self {
            Self {
                name,
                variant: "",
                interval,
                discover_interval: None,
                discover: Box::new(|| Ok(())),
                collect: Box::new(collect),
            }
        }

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
        fn may_provide(&self, _id: &str) -> bool {
            true
        }

        fn name(&self) -> &'static str {
            self.name
        }

        fn variant(&self) -> &str {
            self.variant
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

    #[test]
    fn collectors_meet_at_the_same_moments() {
        LazyLock::force(&START);
        let period = Duration::from_secs(1);
        let now = Instant::now();
        for started in (0..1000).step_by(50).map(Duration::from_millis) {
            let due = now + started;
            let first = next_tick(due, period).unwrap();
            assert_eq!((first - *START).subsec_nanos(), 0, "{started:?}");
            let gap = first - due;
            assert!(period / 4 <= gap && gap <= period * 5 / 4, "{gap:?}");
            assert_eq!(next_tick(first, period), Some(first + period));
        }
        assert_eq!(next_tick(now, Duration::MAX), None);
    }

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

    fn primary(
        name: &'static str,
        id: &'static str,
        kind: GroupKind,
        sensors: &'static [(&'static str, f64)],
    ) -> Scripted {
        Scripted::new(name, TICK, move |out| {
            let group = out.group(id, kind, id);
            for &(sensor, value) in sensors {
                group.number(sensor, sensor, Kind::Count, Some(value));
            }
        })
    }

    fn secondary(
        name: &'static str,
        id: &'static str,
        kind: GroupKind,
        sensors: &'static [(&'static str, f64)],
    ) -> Scripted {
        Scripted::new(name, TICK, move |out| {
            let group = out.extend(id, kind);
            for &(sensor, value) in sensors {
                group.number(sensor, sensor, Kind::Count, Some(value));
            }
        })
    }

    fn sensor_ids<'a>(snap: &'a Snapshot, group: &str) -> Vec<&'a str> {
        snap.groups
            .iter()
            .filter(|g| g.id == group)
            .flat_map(|g| g.sensors.iter().map(|s| s.id.as_str()))
            .collect()
    }

    #[test]
    fn extension_appends_to_primary_group() {
        let a = primary("a", "disk:a", GroupKind::Disk, &[("read", 1.0)]);
        let b = secondary("b", "disk:a", GroupKind::Disk, &[("temp", 2.0)]);
        let sensors = Sensors::start(vec![a.boxed(), b.boxed()]);
        let snap = wait_until(&sensors, PATIENCE, |s| {
            sensor_ids(s, "disk:a") == ["read", "temp"]
        });
        assert_eq!(group_ids(&snap), ["disk:a"]);
    }

    #[test]
    fn extension_merges_whatever_the_registration_order() {
        let a = secondary("b", "disk:a", GroupKind::Disk, &[("temp", 2.0)]);
        let b = primary("a", "disk:a", GroupKind::Disk, &[("read", 1.0)]);
        let sensors = Sensors::start(vec![a.boxed(), b.boxed()]);
        wait_until(&sensors, PATIENCE, |s| {
            sensor_ids(s, "disk:a") == ["read", "temp"]
        });
    }

    #[test]
    fn an_alias_shows_the_group_with_its_extensions() {
        let mut a = primary("a", "disk:a", GroupKind::Disk, &[("read", 1.0)]);
        let mut collect = a.collect;
        a.collect = Box::new(move |out| {
            collect(out);
            out.alias("disk:system", "System disk", "disk:a");
            out.alias("disk:data", "Second disk", "disk:gone");
        });
        let b = secondary("b", "disk:a", GroupKind::Disk, &[("temp", 2.0)]);
        let sensors = Sensors::start(vec![a.boxed(), b.boxed()]);
        let snap = wait_until(&sensors, PATIENCE, |s| {
            sensor_ids(s, "disk:system") == ["read", "temp"]
        });
        assert_eq!(group_ids(&snap), ["disk:system", "disk:a"]);
        assert_eq!(snap.groups[0].name, "System disk");
    }

    #[test]
    fn an_alias_never_hides_a_device() {
        let mut groups = vec![
            group_with("disk:a", GroupKind::Disk, &[("read", 1.0)]),
            group_with("disk:system", GroupKind::Disk, &[("read", 2.0)]),
        ];
        let alias = Alias {
            id: "disk:system".into(),
            name: String::new(),
            group: "disk:a".into(),
        };
        add_aliases(&mut groups, vec![alias]);
        assert_eq!(groups.len(), 2);
        assert_eq!(number(&groups[1], "read"), Some(2.0));
    }

    fn group_with(id: &str, kind: GroupKind, sensors: &[(&str, f64)]) -> Group {
        let mut group = Group::new(id, kind, "");
        for &(sensor, value) in sensors {
            group.number(sensor, sensor, Kind::Count, Some(value));
        }
        group
    }

    fn number(group: &Group, sensor: &str) -> Option<f64> {
        match group.sensor(sensor)?.value {
            Some(Value::Number(n)) => Some(n),
            _ => None,
        }
    }

    #[test]
    fn merge_drops_extension_without_primary_group() {
        let mut groups = [group_with("disk:a", GroupKind::Disk, &[("read", 1.0)])];
        let extension = group_with("disk:b", GroupKind::Disk, &[("temp", 2.0)]);
        merge_extensions(&mut groups, vec![extension]);
        assert_eq!(groups.len(), 1);
        assert_eq!(groups[0].sensors.len(), 1);
    }

    #[test]
    fn merge_drops_extension_of_other_kind() {
        let mut groups = [group_with("disk:a", GroupKind::Disk, &[("read", 1.0)])];
        let extension = group_with("disk:a", GroupKind::Network, &[("temp", 2.0)]);
        merge_extensions(&mut groups, vec![extension]);
        assert_eq!(groups[0].sensors.len(), 1);
    }

    #[test]
    fn merge_keeps_primary_sensor_on_id_clash() {
        let mut groups = [group_with("disk:a", GroupKind::Disk, &[("temp", 1.0)])];
        let extension = group_with("disk:a", GroupKind::Disk, &[("temp", 2.0)]);
        merge_extensions(&mut groups, vec![extension]);
        assert_eq!(groups[0].sensors.len(), 1);
        assert_eq!(number(&groups[0], "temp"), Some(1.0));
    }

    #[test]
    fn merge_first_extension_wins_on_new_sensor_clash() {
        let mut groups = [group_with("disk:a", GroupKind::Disk, &[("read", 1.0)])];
        let first = group_with("disk:a", GroupKind::Disk, &[("temp", 2.0)]);
        let second = group_with("disk:a", GroupKind::Disk, &[("temp", 3.0), ("life", 4.0)]);
        merge_extensions(&mut groups, vec![first, second]);
        let ids: Vec<_> = groups[0].sensors.iter().map(|s| s.id.as_str()).collect();
        assert_eq!(ids, ["read", "temp", "life"]);
        assert_eq!(number(&groups[0], "temp"), Some(2.0));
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
    fn wait_returns_on_a_new_value() {
        let sensors = Sensors::start(vec![Scripted::counter("c", TICK).boxed()]);
        let first = sensors.wait(0, Some(PATIENCE));
        assert_ne!(first, 0);
        assert_ne!(sensors.wait(first, Some(PATIENCE)), first);
    }

    #[test]
    fn wait_times_out() {
        let sensors = Sensors::start(Vec::new());
        assert_eq!(sensors.wait(0, Some(TICK)), 0);
    }

    #[test]
    fn equal_values_do_not_wake() {
        let collector = Counted::new(TICK, None);
        let collects = Arc::clone(&collector.collects);
        let sensors = collector.start();
        assert_eq!(sensors.wait(0, Some(PATIENCE)), 1);

        let deadline = Instant::now() + PATIENCE;
        while collects.load(Ordering::Relaxed) < 5 {
            assert!(Instant::now() < deadline, "the collector thread stopped");
            thread::sleep(TICK);
        }
        assert_eq!(sensors.wait(1, Some(TICK)), 1);
    }

    #[test]
    fn losing_a_device_wakes() {
        let gone = Arc::new(AtomicBool::new(false));
        let unplugged = Arc::clone(&gone);
        let collector = Scripted {
            discover_interval: Some(TICK),
            discover: Box::new(move || {
                if unplugged.load(Ordering::Relaxed) {
                    Err(CollectorError::new("device gone"))
                } else {
                    Ok(())
                }
            }),
            ..Scripted::new("s", TICK, |out| {
                out.group("s", GroupKind::System, "S");
            })
        };
        let sensors = Sensors::start(vec![collector.boxed()]);
        assert_eq!(sensors.wait(0, Some(PATIENCE)), 1);

        gone.store(true, Ordering::Relaxed);
        assert_eq!(sensors.wait(1, Some(PATIENCE)), 2);
        assert!(sensors.snapshot().groups.is_empty());
        // The discovery keeps failing the same way.
        assert_eq!(sensors.wait(2, Some(TICK * 10)), 2);
    }

    #[test]
    fn a_panic_that_withdraws_readings_wakes() {
        let mut calls = 0;
        let collector = Scripted::new("s", TICK, move |out| {
            calls += 1;
            assert!(calls == 1, "boom");
            out.group("s", GroupKind::System, "S");
        });
        let sensors = Sensors::start(vec![collector.boxed()]);
        let deadline = Instant::now() + PATIENCE;
        let mut seen = 0;
        while seen < 2 {
            assert!(Instant::now() < deadline, "stuck at generation {seen}");
            seen = sensors.wait(seen, Some(PATIENCE));
        }
        assert!(sensors.snapshot().groups.is_empty());
    }

    #[test]
    fn waker_interrupts_an_endless_wait() {
        let sensors = Sensors::start(Vec::new());
        let waker = sensors.waker();
        let waking = thread::spawn(move || {
            thread::sleep(TICK * 5);
            waker.wake();
        });
        assert_eq!(sensors.wait(0, None), 1);
        waking.join().unwrap();
    }

    #[test]
    fn a_change_before_wait_is_not_lost() {
        let sensors = Sensors::start(Vec::new());
        sensors.waker().wake();
        assert_eq!(sensors.wait(0, None), 1);
    }

    #[test]
    fn drop_stops_threads_promptly() {
        let collector = Counted::new(Duration::from_secs(10), None);
        let collects = Arc::clone(&collector.collects);
        let sensors = collector.start();
        // Park the thread until its next tick.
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

    /// Publishes `value` once, and counts how often it was discovered.
    fn constant(name: &'static str, value: f64) -> (Scripted, Arc<AtomicUsize>) {
        let mut collector = Scripted::new(name, Duration::MAX, move |out| {
            out.group(name, GroupKind::System, name)
                .number("x", "X", Kind::Count, Some(value));
        });
        let discovered = Arc::new(AtomicUsize::new(0));
        let count = Arc::clone(&discovered);
        collector.discover = Box::new(move || {
            count.fetch_add(1, Ordering::Relaxed);
            Ok(())
        });
        (collector, discovered)
    }

    fn values(snapshot: &Snapshot) -> Vec<(&str, f64)> {
        let value = |group: &Group| match group.sensor("x").and_then(|s| s.value.clone()) {
            Some(Value::Number(number)) => number,
            _ => f64::NAN,
        };
        let groups = snapshot.groups.iter();
        groups.map(|group| (&*group.id, value(group))).collect()
    }

    #[test]
    fn update_keeps_what_stays() {
        let (a, _) = constant("a", 1.0);
        let (b, _) = constant("b", 2.0);
        let sensors = Sensors::start(vec![a.boxed(), b.boxed()]);
        wait_until(&sensors, PATIENCE, |s| s.groups.len() == 2);

        let (same, discovered) = constant("a", 10.0);
        let (c, _) = constant("c", 3.0);
        let seen = sensors.wait(0, Some(Duration::ZERO));
        sensors.update(vec![same.boxed(), c.boxed()]);
        assert_ne!(sensors.wait(seen, Some(Duration::ZERO)), seen);
        assert_eq!(values(&sensors.snapshot())[0], ("a", 1.0));
        assert!(sensors.snapshot().groups.iter().all(|g| g.id != "b"));
        let snapshot = wait_until(&sensors, PATIENCE, |s| s.groups.len() == 2);
        assert_eq!(values(&snapshot), [("a", 1.0), ("c", 3.0)]);
        assert_eq!(discovered.load(Ordering::Relaxed), 0);
    }

    #[test]
    fn another_variant_is_another_collector() {
        let (old, _) = constant("a", 1.0);
        let sensors = Sensors::start(vec![old.boxed()]);
        wait_until(&sensors, PATIENCE, |s| s.groups.len() == 1);

        let (mut new, _) = constant("a", 2.0);
        new.variant = "other";
        let mut discover = new.discover;
        new.discover = Box::new(move || {
            thread::sleep(Duration::from_millis(100));
            discover()
        });
        sensors.update(vec![new.boxed()]);
        assert!(sensors.snapshot().groups.is_empty());
        let snapshot = wait_until(&sensors, PATIENCE, |s| s.groups.len() == 1);
        assert_eq!(values(&snapshot), [("a", 2.0)]);
    }

    #[test]
    fn update_does_not_wait_for_a_slow_collector() {
        let (entered, is_collecting) = mpsc::channel();
        let slow = Scripted::new("slow", TICK, move |_| {
            let _ = entered.send(());
            thread::sleep(Duration::from_millis(500));
        });
        let sensors = Sensors::start(vec![slow.boxed()]);
        is_collecting.recv_timeout(PATIENCE).unwrap();
        let started = Instant::now();
        sensors.update(Vec::new());
        assert!(started.elapsed() < Duration::from_millis(100));
    }

    #[test]
    fn groups_follow_the_new_order() {
        let sensors = Sensors::start(vec![
            constant("a", 1.0).0.boxed(),
            constant("b", 2.0).0.boxed(),
        ]);
        wait_until(&sensors, PATIENCE, |s| s.groups.len() == 2);
        sensors.update(vec![
            constant("b", 0.0).0.boxed(),
            constant("a", 0.0).0.boxed(),
        ]);
        assert_eq!(values(&sensors.snapshot()), [("b", 2.0), ("a", 1.0)]);
    }

    #[test]
    fn abandoning_does_not_wait_for_a_slow_collector() {
        let (busy, is_busy) = mpsc::channel();
        let slow = Scripted::new("slow", TICK, move |_| {
            let _ = busy.send(());
            thread::sleep(Duration::from_secs(5));
        });
        let calls = Arc::new(AtomicUsize::new(0));
        let counted = Arc::clone(&calls);
        let fast = Scripted::new("fast", TICK, move |_| {
            counted.fetch_add(1, Ordering::Relaxed);
        });
        let sensors = Sensors::start(vec![slow.boxed(), fast.boxed()]);
        is_busy.recv_timeout(PATIENCE).unwrap();
        let started = Instant::now();
        sensors.abandon();
        assert!(started.elapsed() < Duration::from_secs(1));
        thread::sleep(5 * TICK);
        let after = calls.load(Ordering::Relaxed);
        thread::sleep(10 * TICK);
        assert_eq!(calls.load(Ordering::Relaxed), after);
    }

    fn offer(group: &str, sensor: &str) -> Offer {
        Offer {
            group: group.into(),
            sensor: sensor.into(),
            name: "Power draw".into(),
            kind: Kind::Power,
            megabytes: 20,
        }
    }

    fn wait_for_offers(sensors: &Sensors, expected: &[Offer]) {
        wait_until(sensors, PATIENCE, |_| sensors.offers() == expected);
    }

    #[test]
    fn an_offer_ends_when_the_sensor_is_there() {
        let gpu = Scripted::new("gpu", TICK, |out| {
            out.group("gpu0", GroupKind::Gpu, "GPU");
            out.offer(offer("gpu0", "power/draw"));
            out.offer(offer("gpu1", "power/draw"));
        });
        let sensors = Sensors::start(vec![gpu.boxed()]);
        wait_for_offers(
            &sensors,
            &[offer("gpu0", "power/draw"), offer("gpu1", "power/draw")],
        );
        // It also counts when another collector adds the sensor to the group.
        let watts = Scripted::new("watts", TICK, |out| {
            let group = out.extend("gpu0", GroupKind::Gpu);
            group.number("power/draw", "Power draw", Kind::Power, None);
        });
        let gpu = Scripted::new("gpu", TICK, |_| unreachable!("the first one stays"));
        sensors.update(vec![gpu.boxed(), watts.boxed()]);
        wait_for_offers(&sensors, &[offer("gpu1", "power/draw")]);
    }

    #[test]
    fn offers_leave_with_their_collector() {
        let gpu = || {
            Scripted::new("gpu", TICK, |out| {
                out.offer(offer("gpu0", "power/draw"));
            })
        };
        let sensors = Sensors::start(vec![gpu().boxed()]);
        wait_for_offers(&sensors, &[offer("gpu0", "power/draw")]);
        sensors.update(vec![]);
        assert!(sensors.offers().is_empty());

        let is_gone = Arc::new(AtomicBool::new(false));
        let gone = Arc::clone(&is_gone);
        let mut lost = gpu();
        lost.discover_interval = Some(TICK);
        lost.discover = Box::new(move || match gone.load(Ordering::Relaxed) {
            true => Err(CollectorError::new("gone")),
            false => Ok(()),
        });
        sensors.update(vec![lost.boxed()]);
        wait_for_offers(&sensors, &[offer("gpu0", "power/draw")]);
        is_gone.store(true, Ordering::Relaxed);
        wait_for_offers(&sensors, &[]);
    }

    #[test]
    fn a_new_offer_wakes_a_reader() {
        let mut calls = 0;
        let gpu = Scripted::new("gpu", TICK, move |out| {
            calls += 1;
            if calls > 3 {
                out.offer(offer("gpu0", "power/draw"));
            }
        });
        let sensors = Sensors::start(vec![gpu.boxed()]);
        let mut seen = 0;
        while sensors.offers().is_empty() {
            let generation = sensors.wait(seen, Some(PATIENCE));
            assert_ne!(generation, seen, "nothing woke the reader");
            seen = generation;
        }
    }
}
