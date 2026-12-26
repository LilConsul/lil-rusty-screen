use std::error::Error;
use std::fmt;
use std::time::Duration;

use crate::model::{Group, GroupKind, Kind};

/// A sensor source. The runtime drives each one on its own thread.
pub trait Collector: Send {
    /// Attributes diagnostics, for example `"gpu"`.
    fn name(&self) -> &'static str;

    /// Tells apart collectors of one name that work differently, for example by their target.
    fn variant(&self) -> &str {
        ""
    }

    fn interval(&self) -> Duration;

    /// Whether this collector may provide the `<group id>/<sensor id>` in `id`, judged by the
    /// text alone, without reading hardware.
    fn may_provide(&self, id: &str) -> bool;

    /// `None` means the devices never change after the first successful discovery.
    fn discover_interval(&self) -> Option<Duration> {
        Some(Duration::from_secs(5))
    }

    /// `Err` means unavailable for now: it becomes a diagnostic and discovery is retried.
    /// A missing optional capability (admin rights, a driver) is a [`Output::note`], not an error.
    fn discover(&mut self) -> Result<(), CollectorError>;

    /// Called after a successful `discover`. See the crate docs for absent versus `None`.
    fn collect(&mut self, out: &mut Output);
}

/// Drops the collectors that provide none of `ids`.
pub fn only_for<'a>(
    collectors: Vec<Box<dyn Collector>>,
    ids: impl Iterator<Item = &'a str> + Clone,
) -> Vec<Box<dyn Collector>> {
    collectors
        .into_iter()
        .filter(|collector| ids.clone().any(|id| collector.may_provide(id)))
        .collect()
}

/// A sensor that this PC can have, left out because reading it costs memory.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Offer {
    /// The id of its group.
    pub group: String,
    /// Its id inside the group.
    pub sensor: String,
    pub name: String,
    pub kind: Kind,
    pub megabytes: u16,
}

/// One more id of a group, for a role that every PC has, such as the disk with Windows.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Alias {
    pub id: String,
    pub name: String,
    /// The id of the group with that role now.
    pub group: String,
}

#[derive(Debug, Default)]
pub struct Output {
    pub(crate) groups: Vec<Group>,
    pub(crate) extensions: Vec<Group>,
    pub(crate) aliases: Vec<Alias>,
    pub(crate) offers: Vec<Offer>,
    pub(crate) notes: Vec<String>,
}

impl Output {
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

    /// The `sensors` are appended to the group with the same `id` and `kind`, if its primary
    /// collector publishes one. The primary wins on a sensor id clash; the name is unused.
    pub fn extend(&mut self, id: impl Into<String>, kind: GroupKind) -> &mut Group {
        self.extensions.push(Group::new(id, kind, ""));
        self.extensions
            .last_mut()
            .expect("an extension was pushed just above")
    }

    /// Shows the group `group`, with what extends it, under the id `id` too. So a theme can name
    /// a device by its role and work on every PC.
    pub fn alias(
        &mut self,
        id: impl Into<String>,
        name: impl Into<String>,
        group: impl Into<String>,
    ) {
        self.aliases.push(Alias {
            id: id.into(),
            name: name.into(),
            group: group.into(),
        });
    }

    /// Names a sensor that is off by default, for a program that lets the user choose sensors.
    pub fn offer(&mut self, offer: Offer) {
        self.offers.push(offer);
    }

    pub fn note(&mut self, message: impl Into<String>) {
        self.notes.push(message.into());
    }

    #[must_use]
    pub fn groups(&self) -> &[Group] {
        &self.groups
    }

    #[must_use]
    pub fn extensions(&self) -> &[Group] {
        &self.extensions
    }

    #[must_use]
    pub fn offers(&self) -> &[Offer] {
        &self.offers
    }

    #[must_use]
    pub fn notes(&self) -> &[String] {
        &self.notes
    }
}

/// Hides the source's type, keeping third-party errors out of the public API.
#[derive(Debug)]
pub struct CollectorError {
    message: String,
    source: Option<Box<dyn Error + Send + Sync + 'static>>,
}

impl CollectorError {
    pub fn new(message: impl Into<String>) -> Self {
        Self {
            message: message.into(),
            source: None,
        }
    }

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
