//! Public data model: a catalog of [`Group`]s, each holding an ordered list of [`Sensor`]s.
//!
//! The shape of the catalog stays stable between refreshes: a sensor a device can never
//! provide is absent, while a sensor that has no value this sample is present with
//! `value: None`.

/// A hardware component or logical source (a CPU, one GPU, a volume, ...) and its sensors.
#[derive(Debug, Clone, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize))]
pub struct Group {
    /// Stable identifier, unique among groups (see [`is_valid_id`]).
    pub id: String,
    /// What kind of component this group describes.
    pub kind: GroupKind,
    /// Human-readable name.
    pub name: String,
    /// Sensors in insertion order; ids are unique within the group.
    pub sensors: Vec<Sensor>,
}

impl Group {
    /// Creates an empty group.
    pub fn new(id: impl Into<String>, kind: GroupKind, name: impl Into<String>) -> Self {
        let id = id.into();
        debug_assert!(is_valid_group_id(&id), "invalid group id {id:?}");
        Self {
            id,
            kind,
            name: name.into(),
            sensors: Vec::new(),
        }
    }

    /// Appends a numeric sensor. Non-finite values are stored as `None`, because
    /// NaN and infinity have no JSON representation and mean "no reading" anyway.
    pub fn number(&mut self, id: &str, name: &str, kind: Kind, value: Option<f64>) {
        let value = value.filter(|v| v.is_finite()).map(Value::Number);
        self.push(id, name, kind, value);
    }

    /// Appends a text sensor.
    pub fn text(&mut self, id: &str, name: &str, value: Option<String>) {
        self.push(id, name, Kind::Text, value.map(Value::Text));
    }

    /// Appends a sensor holding a series of samples (for example spectrum bands).
    pub fn series(&mut self, id: &str, name: &str, kind: Kind, value: Option<Vec<f32>>) {
        self.push(id, name, kind, value.map(Value::Series));
    }

    /// Looks a sensor up by id.
    #[must_use]
    pub fn sensor(&self, id: &str) -> Option<&Sensor> {
        self.sensors.iter().find(|s| s.id == id)
    }

    /// Single insertion point so the id invariants hold for every helper. They are checked
    /// in debug builds only: a bad or duplicate id is a programmer error, not a runtime condition.
    fn push(&mut self, id: &str, name: &str, kind: Kind, value: Option<Value>) {
        debug_assert!(is_valid_id(id), "invalid sensor id {id:?}");
        debug_assert!(
            self.sensor(id).is_none(),
            "duplicate sensor id {id:?} in group {:?}",
            self.id
        );
        self.sensors.push(Sensor {
            id: id.to_owned(),
            name: name.to_owned(),
            kind,
            value,
        });
    }
}

/// One measurement or property of a [`Group`].
#[derive(Debug, Clone, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize))]
pub struct Sensor {
    /// Stable identifier, unique within its group (see [`is_valid_id`]).
    pub id: String,
    /// Human-readable name.
    pub name: String,
    /// Quantity measured; determines the unit.
    pub kind: Kind,
    /// Current reading, or `None` when unavailable.
    pub value: Option<Value>,
}

/// The component category of a [`Group`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize))]
#[non_exhaustive]
pub enum GroupKind {
    /// Processor.
    Cpu,
    /// Graphics adapter.
    Gpu,
    /// System memory.
    Memory,
    /// Physical disk.
    Disk,
    /// Mounted volume.
    Volume,
    /// Network adapter.
    Network,
    /// Operating-system level information.
    System,
    /// Running processes.
    Processes,
    /// Media playback.
    Media,
    /// Audio devices and levels.
    Audio,
    /// Network reachability probe.
    Ping,
}

/// The quantity a [`Sensor`] measures.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize))]
#[non_exhaustive]
pub enum Kind {
    /// Utilization in percent.
    Load,
    /// Temperature in degrees Celsius.
    Temperature,
    /// Frequency in MHz.
    Clock,
    /// Memory transfer rate in MT/s.
    TransferRate,
    /// Power draw in watts.
    Power,
    /// Amount of data in bytes.
    Data,
    /// Data rate in bytes per second.
    Throughput,
    /// Fan speed in RPM.
    Fan,
    /// Time span in seconds.
    Duration,
    /// Round-trip delay in milliseconds.
    Latency,
    /// Dimensionless count.
    Count,
    /// Fraction expressed in percent.
    Ratio,
    /// Free-form text.
    Text,
    /// Series of band levels.
    Spectrum,
}

/// Every [`Kind`], so tests can assert that a source exercises the whole vocabulary.
#[cfg(test)]
pub(crate) const ALL_KINDS: [Kind; 14] = [
    Kind::Load,
    Kind::Temperature,
    Kind::Clock,
    Kind::TransferRate,
    Kind::Power,
    Kind::Data,
    Kind::Throughput,
    Kind::Fan,
    Kind::Duration,
    Kind::Latency,
    Kind::Count,
    Kind::Ratio,
    Kind::Text,
    Kind::Spectrum,
];

impl Kind {
    /// Display unit for readings of this kind; empty when none applies.
    #[must_use]
    pub const fn unit(self) -> &'static str {
        match self {
            Self::Load | Self::Ratio => "%",
            Self::Temperature => "°C",
            Self::Clock => "MHz",
            Self::TransferRate => "MT/s",
            Self::Power => "W",
            Self::Data => "B",
            Self::Throughput => "B/s",
            Self::Fan => "RPM",
            Self::Duration => "s",
            Self::Latency => "ms",
            Self::Count | Self::Text | Self::Spectrum => "",
        }
    }
}

/// A sensor reading.
#[derive(Debug, Clone, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize))]
pub enum Value {
    /// A finite number in the unit of the sensor's [`Kind`].
    Number(f64),
    /// Free-form text.
    Text(String),
    /// A series of samples.
    Series(Vec<f32>),
}

/// Whether `id` is a well-formed group or sensor id: non-empty, made of lowercase ASCII
/// letters, digits and `_ . : -`, with `/` allowed only as a separator between
/// non-empty segments (e.g. `temp/core3`).
#[must_use]
pub fn is_valid_id(id: &str) -> bool {
    // An empty id splits into one empty segment, so it is rejected here too.
    id.split('/').all(|segment| {
        !segment.is_empty()
            && segment
                .bytes()
                .all(|b| matches!(b, b'a'..=b'z' | b'0'..=b'9' | b'_' | b'.' | b':' | b'-'))
    })
}

/// Whether `id` is a well-formed group id: like [`is_valid_id`] but a single segment, since
/// the full address of a reading is `<group id>/<sensor id>` and must stay unambiguous.
#[must_use]
pub fn is_valid_group_id(id: &str) -> bool {
    !id.contains('/') && is_valid_id(id)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn group_ids_are_single_segment() {
        assert!(is_valid_group_id("disk:abc_1"));
        assert!(!is_valid_group_id("a/b"));
        assert!(!is_valid_group_id(""));
        assert!(!is_valid_id("a/"));
    }

    #[cfg(feature = "serde")]
    #[test]
    fn serialized_wire_format_is_stable() {
        let mut g = Group::new("cpu", GroupKind::Cpu, "CPU");
        g.number("load", "Load", Kind::Load, Some(12.5));
        g.text("model", "Model", Some("X".into()));
        g.number("temp", "Temp", Kind::Temperature, None);
        let json = serde_json::to_string(&g).unwrap();
        assert_eq!(
            json,
            r#"{"id":"cpu","kind":"Cpu","name":"CPU","sensors":[{"id":"load","name":"Load","kind":"Load","value":{"Number":12.5}},{"id":"model","name":"Model","kind":"Text","value":{"Text":"X"}},{"id":"temp","name":"Temp","kind":"Temperature","value":null}]}"#
        );
    }

    #[test]
    fn helpers_append_sensors_in_order() {
        let mut g = Group::new("cpu", GroupKind::Cpu, "Test CPU");
        g.number("load/total", "Total load", Kind::Load, Some(12.5));
        g.text("model", "Model", Some("X".into()));
        g.series("bands", "Spectrum", Kind::Spectrum, Some(vec![0.5]));
        let ids: Vec<_> = g.sensors.iter().map(|s| s.id.as_str()).collect();
        assert_eq!(ids, ["load/total", "model", "bands"]);
        assert_eq!(g.sensor("model").unwrap().kind, Kind::Text);
        assert_eq!(
            g.sensor("load/total").unwrap().value,
            Some(Value::Number(12.5))
        );
    }

    #[test]
    fn non_finite_numbers_become_none() {
        let mut g = Group::new("gpu0", GroupKind::Gpu, "GPU");
        g.number("load", "Load", Kind::Load, Some(f64::NAN));
        g.number("power", "Power", Kind::Power, Some(f64::INFINITY));
        assert!(g.sensors.iter().all(|s| s.value.is_none()));
    }

    #[test]
    fn ids_are_validated() {
        assert!(is_valid_id("temp/core3"));
        assert!(is_valid_id("disk:abc_1.2-x"));
        assert!(!is_valid_id(""));
        assert!(!is_valid_id("Temp"));
        assert!(!is_valid_id("a//b"));
        assert!(!is_valid_id("/a"));
        assert!(!is_valid_id("a b"));
    }

    #[test]
    #[should_panic]
    #[cfg(debug_assertions)]
    fn duplicate_sensor_id_panics_in_debug() {
        let mut g = Group::new("cpu", GroupKind::Cpu, "CPU");
        g.number("load", "Load", Kind::Load, None);
        g.number("load", "Load", Kind::Load, None);
    }

    #[test]
    fn units_follow_the_spec() {
        assert_eq!(Kind::Temperature.unit(), "°C");
        assert_eq!(Kind::TransferRate.unit(), "MT/s");
        assert_eq!(Kind::Throughput.unit(), "B/s");
        assert_eq!(Kind::Text.unit(), "");
    }
}
