//! What every kind that shows a value along a length does with that value.

use std::time::Instant;

use lrs_sensors::{Snapshot, Value};

use super::{Control, KindGroup, Limit, Property, Role, Values};
use crate::scene::ANIMATION;
use crate::template::find;

pub(super) const METERS: KindGroup = KindGroup {
    key: "meters",
    name: "Meters",
};

pub(super) const SENSOR: Property = Property {
    key: "sensor",
    name: "Sensor",
    control: Control::Sensor,
    role: Role::Plain,
    default: None,
    initial: Some(r#""cpu/load/total""#),
};

pub(super) const RANGE: Property = Property {
    key: "range",
    name: "Range",
    control: Control::Range,
    role: Role::Plain,
    default: Some("[0, 100]"),
    initial: None,
};

pub(super) const COLOR: Property = Property {
    key: "color",
    name: "Color",
    control: Control::Color,
    role: Role::Plain,
    default: None,
    initial: Some(r##""#46a0ff""##),
};

pub(super) const TRACK: Property = Property {
    key: "track",
    name: "Track",
    control: Control::Color,
    role: Role::Plain,
    default: Some(r##""#00000000""##),
    initial: Some(r##""#222734""##),
};

pub(super) const DIRECTION: Property = Property {
    key: "direction",
    name: "Direction",
    control: Control::Choice(&[
        ("right", "Right"),
        ("left", "Left"),
        ("up", "Up"),
        ("down", "Down"),
    ]),
    role: Role::Plain,
    default: Some(r#""right""#),
    initial: None,
};

/// The way the filled part grows.
#[derive(Clone, Copy)]
pub(super) enum Direction {
    Right,
    Left,
    Up,
    Down,
}

impl Direction {
    pub fn read(values: &Values) -> Self {
        match values.choice(DIRECTION.key) {
            "right" => Self::Right,
            "left" => Self::Left,
            "up" => Self::Up,
            "down" => Self::Down,
            other => unreachable!("{other} is not described"),
        }
    }
}

/// A sensor's value on its way along a number of steps, one for each pixel.
pub(super) struct Meter {
    sensor: String,
    range: [Limit; 2],
    steps: u16,
    from: f64,
    target: f64,
    /// When the value left `from`, or `None` at rest.
    started: Option<Instant>,
    filled: u16,
}

impl Meter {
    /// Reads `sensor` and `range`.
    pub fn new(values: &Values, steps: u16) -> Self {
        Self::with_keys(values, SENSOR.key, RANGE.key, steps)
    }

    pub fn with_keys(values: &Values, sensor: &str, range: &str, steps: u16) -> Self {
        Self {
            sensor: values.sensor(sensor).to_owned(),
            range: values.range(range).clone(),
            steps,
            from: 0.0,
            target: 0.0,
            started: None,
            filled: 0,
        }
    }

    pub fn set_values(&mut self, snapshot: &Snapshot, now: Instant) {
        match self.fraction(snapshot) {
            None => {
                self.target = 0.0;
                self.started = None;
            }
            Some(target) if target != self.target => {
                self.from = self.position(now);
                self.target = target;
                self.started = Some(now);
            }
            Some(_) => {}
        }
    }

    /// Moves to `now` and returns the steps the end has passed, the lower one first.
    pub fn advance(&mut self, now: Instant) -> Option<[u16; 2]> {
        let before = self.filled;
        self.filled = self.to_steps(self.position(now));
        // The rest of the way would not be visible.
        if self.filled == self.to_steps(self.target) {
            self.started = None;
        }
        let passed = [before.min(self.filled), before.max(self.filled)];
        (passed[0] < passed[1]).then_some(passed)
    }

    pub fn moving_since(&self) -> Option<Instant> {
        self.started
    }

    pub fn filled(&self) -> u16 {
        self.filled
    }

    pub fn steps(&self) -> u16 {
        self.steps
    }

    fn fraction(&self, snapshot: &Snapshot) -> Option<f64> {
        let value = number(snapshot, &self.sensor)?;
        let [min, max] = &self.range;
        let (min, max) = (limit(snapshot, min)?, limit(snapshot, max)?);
        let fraction = (value - min) / (max - min);
        (min < max && !fraction.is_nan()).then(|| fraction.clamp(0.0, 1.0))
    }

    fn position(&self, now: Instant) -> f64 {
        self.target + (self.from - self.target) * way_left(self.started, now)
    }

    fn to_steps(&self, fraction: f64) -> u16 {
        (fraction * f64::from(self.steps)).round() as u16
    }
}

/// The part of the way from the old value to the new one that is still ahead: 1 at the start, 0 at rest.
pub(super) fn way_left(started: Option<Instant>, now: Instant) -> f64 {
    let Some(started) = started else {
        return 0.0;
    };
    let elapsed = now.saturating_duration_since(started);
    let left = 1.0 - elapsed.div_duration_f64(ANIMATION).min(1.0);
    left.powi(3)
}

pub(super) fn number(snapshot: &Snapshot, id: &str) -> Option<f64> {
    match find(snapshot, id)?.value {
        Some(Value::Number(number)) => Some(number),
        _ => None,
    }
}

pub(super) fn limit(snapshot: &Snapshot, limit: &Limit) -> Option<f64> {
    match limit {
        Limit::Number(limit) => Some(*limit),
        Limit::Sensor(id) => number(snapshot, id),
    }
}

#[cfg(test)]
mod tests {
    use std::path::Path;
    use std::time::Duration;

    use lrs_sensors::{Group, GroupKind, Kind};

    use super::*;
    use crate::element::property::Folders;

    fn reading(value: Option<f64>) -> Snapshot {
        let mut group = Group::new("a", GroupKind::Cpu, "A");
        group.number("x", "x", Kind::Load, value);
        Snapshot {
            groups: vec![group],
            diagnostics: vec![],
        }
    }

    #[test]
    fn steps_are_reported_once() {
        let nowhere = Path::new("");
        let folders = Folders {
            theme: nowhere,
            fonts: nowhere,
        };
        let toml = "sensor = \"a/x\"".parse().unwrap();
        let values = Values::read(const { &[SENSOR, RANGE] }, toml, folders).unwrap();
        let mut meter = Meter::new(&values, 100);
        let mut now = Instant::now();

        for (value, from) in [(40, 0), (10, 40)] {
            meter.set_values(&reading(Some(value.into())), now);
            assert_eq!(meter.moving_since(), Some(now));
            let mut end = from;
            let mut reports = 0;
            for _ in 0..=30 {
                if let Some([low, high]) = meter.advance(now) {
                    let [near, far] = if value > from {
                        [low, high]
                    } else {
                        [high, low]
                    };
                    assert_eq!(near, end, "on the way from {from} to {value}");
                    end = far;
                    reports += 1;
                }
                now += ANIMATION / 30;
            }
            assert_eq!([end, meter.filled()], [value; 2]);
            assert!(reports > 5, "{reports}");
            assert_eq!(meter.moving_since(), None);
            assert_eq!(meter.advance(now + Duration::from_secs(1)), None);
        }

        meter.set_values(&reading(None), now);
        assert_eq!(meter.advance(now), Some([0, 10]));
        assert_eq!(meter.moving_since(), None);
    }
}
