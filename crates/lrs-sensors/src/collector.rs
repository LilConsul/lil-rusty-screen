//! The [`Collector`] trait implemented by every sensor source, plus the
//! [`Output`] it fills and the [`CollectorError`] it can fail with.

use std::error::Error;
use std::fmt;
use std::time::Duration;

use crate::model::{Group, GroupKind};

/// A source of sensor readings (CPU, GPU, memory, ...).
///
/// The runtime owns each collector on a dedicated thread and drives it: it
/// calls [`discover`](Collector::discover) first, then [`collect`](Collector::collect)
/// every [`interval`](Collector::interval), and repeats `discover` every
/// [`discover_interval`](Collector::discover_interval) when that is `Some`.
///
/// A collector may also extend groups owned by another collector, see
/// [`Output::extend`].
///
/// The groups a collector publishes keep a stable shape: a sensor a device can never
/// provide is absent, and a sensor that has no value this sample is present with
/// `value: None`.
pub trait Collector: Send {
    /// Short, stable name used to attribute diagnostics (for example `"gpu"`).
    fn name(&self) -> &'static str;

    /// Time between two [`collect`](Collector::collect) calls.
    fn interval(&self) -> Duration;

    /// Time between two [`discover`](Collector::discover) calls, or `None` if
    /// the set of devices never changes after the first successful discovery.
    ///
    /// Defaults to every 5 seconds so hot-plugged hardware shows up quickly.
    fn discover_interval(&self) -> Option<Duration> {
        Some(Duration::from_secs(5))
    }

    /// Finds (or re-finds) the devices this collector reads.
    ///
    /// Called before the first `collect` and then periodically. An `Err` means
    /// the collector is unavailable right now (no such hardware, driver
    /// missing): the runtime records the error as a diagnostic, skips
    /// `collect` and retries discovery later. It never stops the other
    /// collectors. Missing optional capabilities (admin rights, a driver) are
    /// not errors; report them with [`Output::note`] from `collect` instead.
    fn discover(&mut self) -> Result<(), CollectorError>;

    /// Reads every sensor once and writes the result into `out`.
    ///
    /// Called every [`interval`](Collector::interval) after a successful
    /// `discover`. It is infallible, and keeps the shape of its groups stable: a
    /// sensor the device can never provide is left out (ideally with an
    /// [`Output::note`] saying why), while a sensor that has no value this sample
    /// is still published, with a `None` value.
    fn collect(&mut self, out: &mut Output);
}

/// What one [`Collector::collect`] call produced: sensor groups, extensions to
/// other collectors' groups, and human-readable diagnostics.
///
/// A *primary* collector owns a group and publishes it with [`group`](Output::group).
/// A *secondary* collector adds sensors to a group it does not own with
/// [`extend`](Output::extend); the runtime merges them in [`Sensors::snapshot`].
///
/// [`Sensors::snapshot`]: crate::Sensors::snapshot
#[derive(Debug, Default)]
pub struct Output {
    groups: Vec<Group>,
    extensions: Vec<Group>,
    notes: Vec<String>,
}

impl Output {
    /// Starts a new group and returns it so sensors can be added to it.
    pub fn group(
        &mut self,
        id: impl Into<String>,
        kind: GroupKind,
        name: impl Into<String>,
    ) -> &mut Group {
        self.groups.push(Group::new(id, kind, name));
        self.groups
            .last_mut()
            .expect("a group was pushed just above")
    }

    /// Starts an extension of the group `id` of `kind` that another (primary) collector
    /// publishes, and returns it so sensors can be added to it.
    ///
    /// Only the `id`, `kind` and `sensors` of the returned group matter; its name is empty.
    /// In the snapshot the sensors are appended to the group with the same `id` **and**
    /// `kind`. If no such group exists, the extension is dropped; a sensor whose id the
    /// group already has is dropped too, so the primary collector wins.
    pub fn extend(&mut self, id: impl Into<String>, kind: GroupKind) -> &mut Group {
        self.extensions.push(Group::new(id, kind, ""));
        self.extensions
            .last_mut()
            .expect("an extension was pushed just above")
    }

    /// Records a diagnostic, for example why a sensor has no value.
    pub fn note(&mut self, message: impl Into<String>) {
        self.notes.push(message.into());
    }

    /// The groups produced so far, in insertion order.
    #[must_use]
    pub fn groups(&self) -> &[Group] {
        &self.groups
    }

    /// The extensions started with [`extend`](Output::extend) so far, in insertion order.
    #[must_use]
    pub fn extensions(&self) -> &[Group] {
        &self.extensions
    }

    /// The diagnostics recorded so far, in insertion order.
    #[must_use]
    pub fn notes(&self) -> &[String] {
        &self.notes
    }

    /// Splits the output so the runtime can take ownership without cloning.
    pub(crate) fn into_parts(self) -> (Vec<Group>, Vec<Group>, Vec<String>) {
        (self.groups, self.extensions, self.notes)
    }
}

/// Why a collector could not discover its devices.
///
/// Wraps any underlying error without exposing its type, keeping third-party
/// error types out of the public API.
#[derive(Debug)]
pub struct CollectorError {
    message: String,
    source: Option<Box<dyn Error + Send + Sync + 'static>>,
}

impl CollectorError {
    /// Creates an error with only a message.
    pub fn new(message: impl Into<String>) -> Self {
        Self {
            message: message.into(),
            source: None,
        }
    }

    /// Creates an error that carries the underlying cause.
    pub fn with_source(
        message: impl Into<String>,
        source: impl Error + Send + Sync + 'static,
    ) -> Self {
        Self {
            message: message.into(),
            source: Some(Box::new(source)),
        }
    }
}

impl fmt::Display for CollectorError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match &self.source {
            Some(source) => write!(f, "{}: {source}", self.message),
            None => f.write_str(&self.message),
        }
    }
}

impl Error for CollectorError {
    fn source(&self) -> Option<&(dyn Error + 'static)> {
        self.source.as_deref().map(|e| e as &(dyn Error + 'static))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::Kind;

    #[test]
    fn output_collects_groups_and_notes() {
        let mut out = Output::default();
        out.group("gpu0", GroupKind::Gpu, "A")
            .number("load", "Load", Kind::Load, Some(1.0));
        out.group("gpu1", GroupKind::Gpu, "B");
        out.note("fan unavailable");
        assert_eq!(out.groups().len(), 2);
        assert_eq!(out.groups()[0].sensors.len(), 1);
        assert_eq!(out.notes(), ["fan unavailable"]);
    }

    #[test]
    fn extend_is_kept_apart_from_groups() {
        let mut out = Output::default();
        out.group("disk:a", GroupKind::Disk, "A");
        out.extend("disk:a", GroupKind::Disk)
            .number("temp", "Temp", Kind::Temperature, Some(40.0));
        assert_eq!(out.groups().len(), 1);
        assert_eq!(out.extensions().len(), 1);
        assert_eq!(out.extensions()[0].sensors.len(), 1);
    }

    #[test]
    fn error_display_includes_the_source() {
        let io = std::io::Error::other("driver missing");
        let err = CollectorError::with_source("cannot open the driver", io);
        assert_eq!(err.to_string(), "cannot open the driver: driver missing");
        assert!(std::error::Error::source(&err).is_some());
        assert_eq!(CollectorError::new("no GPU").to_string(), "no GPU");
    }
}
