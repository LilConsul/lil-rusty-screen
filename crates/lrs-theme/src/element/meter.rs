//! What every kind that shows a value along a length does with that value.

use std::time::{Duration, Instant};

use lrs_sensors::{Snapshot, Value};

use super::{Control, KindGroup, Limit, Lowest, Property, Role, Values};
use crate::scene::ANIMATION;
use crate::smooth::{Beside, Edges, Paint};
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

pub(super) const TRAIL: Property = Property {
    key: "trail",
    name: "Trail",
    control: Control::Choice(&[
        ("off", "Off"),
        ("rise", "After a rise"),
        ("fall", "After a fall"),
        ("both", "After both"),
    ]),
    role: Role::Plain,
    default: Some(r#""off""#),
    initial: None,
};

pub(super) const TRAIL_RISE_COLOR: Property = Property {
    key: "trail_rise_color",
    name: "Trail rise color",
    control: Control::Color,
    role: Role::Plain,
    default: Some(r##""#ff5a5a""##),
    initial: None,
};

pub(super) const TRAIL_FALL_COLOR: Property = Property {
    key: "trail_fall_color",
    name: "Trail fall color",
    control: Control::Color,
    role: Role::Plain,
    default: Some(r##""#ebeef5""##),
    initial: None,
};

/// Percent of the range.
pub(super) const TRAIL_THRESHOLD: Property = Property {
    key: "trail_threshold",
    name: "Trail threshold",
    control: Control::Number {
        lowest: Lowest::AtLeast(0.0),
        at_most: 100.0,
    },
    role: Role::Plain,
    default: Some("10"),
    initial: None,
};

/// Seconds.
pub(super) const TRAIL_DELAY: Property = Property {
    key: "trail_delay",
    name: "Trail delay",
    control: Control::Number {
        lowest: Lowest::AtLeast(0.0),
        at_most: 5.0,
    },
    role: Role::Plain,
    default: Some("0.6"),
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

/// Fractions closer than this are the same.
const ROUNDING: f64 = 1e-9;

/// Which changes leave a trail, and in which color.
#[derive(Default)]
struct Rules {
    rise: Option<[u8; 4]>,
    fall: Option<[u8; 4]>,
    /// As a part of the range.
    threshold: f64,
    delay: Duration,
}

/// A second, slow edge after a sharp change. The filled part reaches to the lower one of the two
/// edges, and the trail lies between them.
#[derive(Clone, Copy)]
struct Trail {
    is_rise: bool,
    color: [u8; 4],
    from: f64,
    to: f64,
    started: Instant,
    /// When it leaves for the newest value, `None` once it has.
    leaves: Option<Instant>,
}

impl Trail {
    fn position(&self, now: Instant) -> f64 {
        self.to + (self.from - self.to) * way_left(Some(self.started), now)
    }
}

/// What the picture shows, in steps. Without a trail `end` is `filled`.
#[derive(Clone, Copy, Default)]
struct Shown {
    filled: u16,
    end: u16,
    color: [u8; 4],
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
    has_value: bool,
    rules: Rules,
    trail: Option<Trail>,
    shown: Shown,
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
            has_value: false,
            rules: Rules::default(),
            trail: None,
            shown: Shown::default(),
        }
    }

    /// Reads the properties of the trail.
    pub fn with_trail(mut self, values: &Values) -> Self {
        let choice = values.choice(TRAIL.key);
        let color = |way, color: Property| {
            [way, "both"]
                .contains(&choice)
                .then(|| values.color(color.key))
        };
        self.rules = Rules {
            rise: color("rise", TRAIL_RISE_COLOR),
            fall: color("fall", TRAIL_FALL_COLOR),
            threshold: values.number(TRAIL_THRESHOLD.key) / 100.0,
            delay: Duration::from_secs_f64(values.number(TRAIL_DELAY.key)),
        };
        self
    }

    pub fn set_values(&mut self, snapshot: &Snapshot, now: Instant) {
        let had_value = self.has_value;
        match self.fraction(snapshot) {
            None => {
                self.target = 0.0;
                self.started = None;
                self.has_value = false;
                self.trail = None;
            }
            Some(target) => {
                self.has_value = true;
                if target != self.target {
                    self.release_trail(now);
                    self.from = self.position(now);
                    self.started = Some(now);
                    self.change_trail(target, had_value, now);
                    self.target = target;
                }
            }
        }
    }

    /// Lets a slow edge that has waited long enough leave at exactly its time, whenever this is called.
    fn release_trail(&mut self, now: Instant) {
        if let Some(trail) = &mut self.trail
            && let Some(leaves) = trail.leaves.filter(|&leaves| leaves <= now)
        {
            *trail = Trail {
                from: trail.position(leaves),
                to: self.target,
                started: leaves,
                leaves: None,
                ..*trail
            };
        }
    }

    /// Prepares both edges for a new target. They never jump, but may swap their roles.
    fn change_trail(&mut self, target: f64, had_value: bool, now: Instant) {
        let fast = self.from;
        let slow = self.trail.map_or(fast, |trail| trail.position(now));
        let (low, high) = (fast.min(slow), fast.max(slow));
        let is_rise = target > self.target;
        // An edge may still be so far away that the filled part moves against the value.
        let (color, is_visible) = if is_rise {
            (self.rules.rise, low < target)
        } else {
            (self.rules.fall, high > target)
        };
        // 0.5 - 0.4 is slightly less than 0.1.
        let is_sharp = (target - self.target).abs() >= self.rules.threshold - ROUNDING;
        let color = color.filter(|_| had_value && is_visible && is_sharp);

        match (color, &mut self.trail) {
            // An edge that waits already keeps its time, and one that moves arrives first: a new delay
            // for every change could hold it back forever.
            (Some(_), Some(trail)) if trail.is_rise == is_rise => {
                trail.leaves.get_or_insert(now + self.rules.delay);
            }
            (Some(color), trail) => {
                let slow = if is_rise { low } else { high };
                self.from = if is_rise { high } else { low };
                *trail = Some(Trail {
                    is_rise,
                    color,
                    from: slow,
                    to: slow,
                    started: now,
                    leaves: Some(now + self.rules.delay),
                });
            }
            (None, Some(trail)) if trail.leaves.is_none() => {
                (trail.from, trail.to, trail.started) = (slow, target, now);
            }
            (None, _) => {}
        }
    }

    /// Moves to `now` and returns the steps where the picture changes, the lower one first.
    pub fn advance(&mut self, now: Instant) -> Option<[u16; 2]> {
        let before = self.shown;
        self.release_trail(now);
        let fast = self.position(now);
        let mut edges = [self.to_steps(fast); 2];
        // The rest of the way would not be visible.
        if edges[0] == self.to_steps(self.target) {
            self.started = None;
        }
        if let Some(trail) = self.trail {
            let slow = trail.position(now);
            // Both edges start in one place, where rounding must not look like passing.
            let lead = if trail.is_rise {
                fast - slow
            } else {
                slow - fast
            };
            edges[1] = self.to_steps(slow);
            if lead < -ROUNDING || (self.started.is_none() && edges[0] == edges[1]) {
                self.trail = None;
                edges[1] = edges[0];
            }
            self.shown.color = trail.color;
        }
        self.shown.filled = edges[0].min(edges[1]);
        self.shown.end = edges[0].max(edges[1]);

        let after = self.shown;
        let has_new_color =
            before.color != after.color && before.filled < before.end && after.filled < after.end;
        let passed = [
            [before.filled, after.filled],
            [before.end, after.end],
            if has_new_color {
                [after.filled, after.end]
            } else {
                [0; 2]
            },
        ];
        passed
            .into_iter()
            .map(|[from, to]| [from.min(to), from.max(to)])
            .filter(|[low, high]| low < high)
            .reduce(|one, other| [one[0].min(other[0]), one[1].max(other[1])])
    }

    pub fn moving_since(&self) -> Option<Instant> {
        let trail = self.trail.filter(|trail| trail.leaves.is_none());
        self.started.or(trail.map(|trail| trail.started))
    }

    /// When a waiting trail leaves. Nothing moves before that.
    pub fn next_change(&self) -> Option<Instant> {
        self.trail?.leaves
    }

    pub fn filled(&self) -> u16 {
        self.shown.filled
    }

    /// Where the trail after the filled part ends, and its color.
    pub fn trail(&self) -> (u16, [u8; 4]) {
        (self.shown.end, self.shown.color)
    }

    /// The color of a point `outer` pixels from the outline. `depth` is how deep it lies in a part that is
    /// filled that many steps, negative beyond its end. The border of `paint` is the filled part, and its
    /// color the track.
    pub fn color(&self, paint: &Paint, outer: f32, depth: impl Fn(u16) -> f32) -> [u8; 4] {
        // The end of an empty or a full part would be smoothed along the outline.
        let depth = |steps| {
            if steps == 0 {
                f32::NEG_INFINITY
            } else if steps == self.steps {
                f32::INFINITY
            } else {
                depth(steps)
            }
        };
        let Shown { filled, end, color } = self.shown;
        let edges = Edges {
            outer,
            inner: depth(filled),
        };
        if end == filled {
            return paint.at(edges);
        }
        let inner = depth(end);
        paint.beside(edges, Beside { color, inner })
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

    const RISE: [u8; 4] = [255, 90, 90, 255];
    const FALL: [u8; 4] = [235, 238, 245, 255];

    /// A meter of 100 steps with trails, and its time.
    struct Bench {
        meter: Meter,
        now: Instant,
    }

    impl Bench {
        fn new(more: &str) -> Self {
            let nowhere = Path::new("");
            let folders = Folders {
                theme: nowhere,
                fonts: nowhere,
            };
            const PROPERTIES: &[Property] = &[
                SENSOR,
                RANGE,
                TRAIL,
                TRAIL_RISE_COLOR,
                TRAIL_FALL_COLOR,
                TRAIL_THRESHOLD,
                TRAIL_DELAY,
            ];
            let toml = format!("sensor = \"a/x\"\n{more}").parse().unwrap();
            let values = Values::read(PROPERTIES, toml, folders).unwrap();
            Self {
                meter: Meter::new(&values, 100).with_trail(&values),
                now: Instant::now(),
            }
        }

        /// At rest at `value`.
        fn at(value: u32, more: &str) -> Self {
            let mut bench = Self::new(more);
            bench.set(value);
            bench.wait(400);
            assert_eq!(bench.meter.moving_since(), None);
            bench
        }

        fn set(&mut self, value: u32) {
            let snapshot = reading(Some(value.into()));
            self.meter.set_values(&snapshot, self.now);
        }

        fn wait(&mut self, millis: u64) {
            self.now += Duration::from_millis(millis);
            self.meter.advance(self.now);
        }

        /// The ends of the filled part and of the trail.
        fn ends(&self) -> [u16; 2] {
            [self.meter.filled(), self.meter.trail().0]
        }

        /// Like [`Self::ends`], once the edges have come to rest for now.
        fn after(&mut self, millis: u64) -> [u16; 2] {
            self.wait(millis);
            self.ends()
        }
    }

    const BOTH: &str = "trail = \"both\"";

    #[test]
    fn a_fall_keeps_the_lost_piece_for_a_while() {
        let mut bench = Bench::at(80, BOTH);
        bench.set(30);
        for (wait, ends) in [
            (0, [80, 80]),
            (200, [36, 80]),
            (300, [30, 80]),
            (99, [30, 80]),
            (201, [30, 36]),
            (200, [30, 30]),
        ] {
            assert_eq!(bench.after(wait), ends);
            assert_eq!(bench.meter.trail().1, FALL);
        }
        assert_eq!(bench.meter.moving_since(), None);
    }

    #[test]
    fn a_rise_shows_the_gained_piece_first() {
        let mut bench = Bench::at(30, BOTH);
        bench.set(80);
        for (wait, ends) in [
            (0, [30, 30]),
            (200, [30, 74]),
            (399, [30, 80]),
            (201, [74, 80]),
            (200, [80, 80]),
        ] {
            assert_eq!(bench.after(wait), ends);
        }
        assert_eq!(bench.meter.trail().1, RISE);
        assert_eq!(bench.meter.moving_since(), None);
    }

    #[test]
    fn each_direction_can_be_off() {
        for (trail, rises, falls) in [
            ("off", false, false),
            ("rise", true, false),
            ("fall", false, true),
            ("both", true, true),
        ] {
            let more = format!("trail = \"{trail}\"");
            for (from, to, is_visible) in [(20, 70, rises), (70, 20, falls)] {
                let mut bench = Bench::at(from, &more);
                bench.set(to);
                let [filled, end] = bench.after(400);
                assert_eq!(filled < end, is_visible, "{trail}: {from} to {to}");
                assert_eq!(bench.meter.moving_since(), None, "it waits");
                assert_eq!(bench.meter.next_change().is_some(), is_visible);
            }
        }
    }

    #[test]
    fn the_threshold_itself_is_sharp() {
        for from in (0..=100).step_by(5) {
            for to in (0..=100).filter(|&to| to != from) {
                let mut bench = Bench::at(from, BOTH);
                bench.set(to);
                bench.wait(0);
                let [filled, end] = bench.after(400);
                let is_sharp = from.abs_diff(to) >= 10;
                let expected = if is_sharp {
                    [from.min(to), from.max(to)]
                } else {
                    [to; 2]
                };
                assert_eq!([filled, end].map(u32::from), expected, "{from} to {to}");
            }
        }
    }

    #[test]
    fn appearing_and_vanishing_values_leave_no_trail() {
        let mut bench = Bench::new(BOTH);
        bench.set(90);
        bench.wait(100);
        assert_eq!(bench.ends()[0], bench.ends()[1]);
        bench.wait(300);
        bench.set(20);
        assert_eq!(bench.after(400), [20, 90]);
        bench.meter.set_values(&reading(None), bench.now);
        assert_eq!(bench.meter.advance(bench.now), Some([0, 90]));
        assert_eq!((bench.ends(), bench.meter.moving_since()), ([0; 2], None));
        bench.set(70);
        assert_eq!(bench.after(400), [70; 2]);
        assert_eq!(bench.meter.moving_since(), None);
    }

    #[test]
    fn a_trail_grows_in_its_direction() {
        // The slow edge still waits: it keeps its time.
        let mut bench = Bench::at(90, "trail = \"both\"\ntrail_delay = 1");
        bench.set(60);
        assert_eq!(bench.after(500), [60, 90]);
        bench.set(20);
        assert_eq!(bench.after(499), [20, 90]);
        assert_eq!(bench.after(401), [20, 20]);

        // It moves: it arrives, then waits again.
        let mut bench = Bench::at(90, BOTH);
        bench.set(60);
        assert_eq!(bench.after(800), [60, 64]);
        bench.set(20);
        assert_eq!(bench.after(400), [20, 60]);
        assert_eq!(bench.after(199), [20, 60]);
        assert_eq!(bench.after(401), [20, 20]);
    }

    #[test]
    fn a_trail_can_turn_around() {
        let mut bench = Bench::at(20, BOTH);
        bench.set(80);
        assert_eq!(bench.after(500), [20, 80]);
        assert_eq!(bench.meter.trail().1, RISE);
        bench.set(50);
        // Only the color changes at first.
        assert_eq!(bench.meter.advance(bench.now), Some([20, 80]));
        assert_eq!((bench.ends(), bench.meter.trail().1), ([20, 80], FALL));
        assert_eq!(bench.after(400), [50, 80]);
        assert_eq!(bench.after(600), [50, 50]);
        assert_eq!(bench.meter.moving_since(), None);
    }

    #[test]
    fn a_small_change_only_moves_the_goal() {
        let mut bench = Bench::at(80, BOTH);
        bench.set(30);
        bench.wait(500);
        bench.set(35);
        assert_eq!(bench.after(99), [33, 80]);
        assert_eq!(bench.after(401), [35, 35]);

        // Back past the slow edge.
        let mut bench = Bench::at(50, "trail = \"fall\"");
        bench.set(30);
        assert_eq!(bench.after(400), [30, 50]);
        bench.set(70);
        assert_eq!(bench.after(400), [70, 70]);
        assert_eq!(bench.meter.moving_since(), None);
    }

    #[test]
    fn a_steady_climb_does_not_hold_the_slow_edge() {
        // The delay is a multiple of the time between two values.
        let mut bench = Bench::at(
            0,
            "trail = \"both\"\ntrail_threshold = 1\ntrail_delay = 0.5",
        );
        for value in 1..=100 {
            bench.set(value);
            let [filled, _] = bench.after(100);
            assert!(u32::from(filled) + 11 >= value, "{filled} at {value}");
        }
    }

    #[test]
    fn edges_never_jump_and_always_arrive() {
        const TICK: u64 = 5;
        let mut state = 0x9E37_79B9_u32;
        let mut random = |limit: u32| {
            state ^= state << 13;
            state ^= state >> 17;
            state ^= state << 5;
            state % limit
        };
        for round in 0..300 {
            let delay = [0_u32, 100, 300, 600, 1500][random(5) as usize];
            let trail = ["rise", "fall", "both"][random(3) as usize];
            let threshold = random(30);
            let more = format!(
                "trail = \"{trail}\"\ntrail_threshold = {threshold}\n\
                 trail_delay = {}",
                f64::from(delay) / 1000.0
            );
            let mut bench = Bench::at(random(101), &more);
            let colors = |bench: &Bench| {
                let [filled, end] = bench.ends();
                let color = bench.meter.trail().1;
                std::array::from_fn::<_, 100, _>(|step| {
                    let step = step as u16;
                    if step < filled {
                        [1; 4]
                    } else if step < end {
                        color
                    } else {
                        [0; 4]
                    }
                })
            };
            let mut shown = colors(&bench);
            let mut value = 0;
            for _ in 0..12 {
                value = random(101);
                bench.set(value);
                for _ in 0..random(200) {
                    let before = bench.ends();
                    bench.now += Duration::from_millis(TICK);
                    if let Some([low, high]) = bench.meter.advance(bench.now) {
                        let passed = usize::from(low)..usize::from(high);
                        shown[passed.clone()].copy_from_slice(&colors(&bench)[passed]);
                    }
                    assert!(shown == colors(&bench), "round {round}: {more}");
                    let after = bench.ends();
                    // The animation is fastest at its start: 3.75 % of its way in 5 ms.
                    assert!(
                        (0..2).all(|i| before[i].abs_diff(after[i]) <= 5),
                        "round {round}: {before:?} to {after:?} with {more}"
                    );
                }
            }
            let ends = bench.after(u64::from(delay) + 401);
            assert_eq!(ends, [value as u16; 2], "round {round}: {more}");
            assert_eq!(bench.meter.moving_since(), None, "round {round}: {more}");
        }
    }
}
