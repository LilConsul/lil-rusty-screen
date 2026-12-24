#[derive(Debug, Clone, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize))]
pub struct Group {
    pub id: String,
    pub kind: GroupKind,
    pub name: String,
    /// Ids are unique within the group.
    pub sensors: Vec<Sensor>,
}

impl Group {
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

    /// NaN and infinity are stored as `None`: JSON cannot represent them.
    pub fn number(&mut self, id: &str, name: &str, kind: Kind, value: Option<f64>) {
        let value = value.filter(|v| v.is_finite()).map(Value::Number);
        self.push(id, name, kind, value);
    }

    pub fn text(&mut self, id: &str, name: &str, value: Option<String>) {
        self.push(id, name, Kind::Text, value.map(Value::Text));
    }

    pub fn series(&mut self, id: &str, name: &str, kind: Kind, value: Option<Vec<f32>>) {
        self.push(id, name, kind, value.map(Value::Series));
    }

    #[must_use]
    pub fn sensor(&self, id: &str) -> Option<&Sensor> {
        self.sensors.iter().find(|s| s.id == id)
    }

    /// Bad or duplicate ids are programmer errors, so only debug builds check them.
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

#[derive(Debug, Clone, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize))]
pub struct Sensor {
    pub id: String,
    pub name: String,
    pub kind: Kind,
    pub value: Option<Value>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize))]
#[non_exhaustive]
pub enum GroupKind {
    Cpu,
    Gpu,
    Memory,
    Disk,
    Volume,
    Network,
    System,
    Processes,
    Media,
    Audio,
    Ping,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize))]
#[non_exhaustive]
pub enum Kind {
    Load,
    Temperature,
    Clock,
    TransferRate,
    Power,
    Data,
    Throughput,
    Fan,
    Duration,
    Latency,
    Count,
    Ratio,
    Text,
    Spectrum,
}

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

#[derive(Debug, Clone, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize))]
pub enum Value {
    /// Always finite.
    Number(f64),
    Text(String),
    Series(Vec<f32>),
}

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

/// A single segment, so that `<group id>/<sensor id>` stays unambiguous.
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
