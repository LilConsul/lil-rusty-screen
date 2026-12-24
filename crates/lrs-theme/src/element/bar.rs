use std::time::Instant;

use lrs_lcd::{Rect, Size};
use lrs_sensors::{Snapshot, Value};

use super::property::ROTATION;
use super::{
    Area, Control, Element, ElementKind, Limit, Property, Role, Selection, Values, on_screen,
    relative,
};
use crate::assets::Assets;
use crate::frame::Frame;
use crate::placement::Placement;
use crate::scene::ANIMATION;
use crate::smooth::{Edges, Paint};
use crate::template::find;
use crate::theme::ThemeError;

pub(super) const KIND: ElementKind = ElementKind {
    key: "bar",
    name: "Bar",
    properties: &[
        Property {
            key: "sensor",
            name: "Sensor",
            control: Control::Sensor,
            role: Role::Plain,
            default: None,
            initial: Some(r#""cpu/load/total""#),
        },
        Property {
            key: "at",
            name: "Position",
            control: Control::Position,
            role: Role::Move,
            default: None,
            initial: Some("[20, 20]"),
        },
        Property {
            key: "size",
            name: "Size",
            control: Control::Size,
            role: Role::Resize,
            default: None,
            initial: Some("[200, 18]"),
        },
        Property {
            key: "range",
            name: "Range",
            control: Control::Range,
            role: Role::Plain,
            default: Some("[0, 100]"),
            initial: None,
        },
        Property {
            key: "color",
            name: "Color",
            control: Control::Color,
            role: Role::Plain,
            default: None,
            initial: Some(r##""#46a0ff""##),
        },
        Property {
            key: "track",
            name: "Track",
            control: Control::Color,
            role: Role::Plain,
            default: Some(r##""#00000000""##),
            initial: Some(r##""#222734""##),
        },
        Property {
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
        },
        ROTATION,
    ],
    build,
    group: None,
};

/// The way the bar grows.
enum Direction {
    Right,
    Left,
    Up,
    Down,
}

struct Bar {
    sensor: String,
    at: [i32; 2],
    size: Size,
    range: [Limit; 2],
    color: [u8; 4],
    track: [u8; 4],
    direction: Direction,
    placement: Placement,
    screen: Size,
    from: f64,
    target: f64,
    /// When the bar left `from`, or `None` at rest.
    started: Option<Instant>,
    filled: u16,
}

impl Bar {
    fn fraction(&self, snapshot: &Snapshot) -> Option<f64> {
        let number = |id: &str| match find(snapshot, id)?.value {
            Some(Value::Number(number)) => Some(number),
            _ => None,
        };
        let limit = |limit: &Limit| match limit {
            Limit::Number(limit) => Some(*limit),
            Limit::Sensor(id) => number(id),
        };
        let value = number(&self.sensor)?;
        let [min, max] = &self.range;
        let (min, max) = (limit(min)?, limit(max)?);
        let fraction = (value - min) / (max - min);
        (min < max && !fraction.is_nan()).then(|| fraction.clamp(0.0, 1.0))
    }

    fn position(&self, now: Instant) -> f64 {
        let Some(started) = self.started else {
            return self.target;
        };
        let elapsed = now.saturating_duration_since(started);
        let left = 1.0 - elapsed.div_duration_f64(ANIMATION).min(1.0);
        self.target + (self.from - self.target) * left.powi(3)
    }

    fn pixels(&self, fraction: f64) -> u16 {
        let Size { width, height } = self.size;
        let length = match self.direction {
            Direction::Right | Direction::Left => width,
            Direction::Up | Direction::Down => height,
        };
        (fraction * f64::from(length)).round() as u16
    }

    /// The part between `from` and `to` pixels along the bar's direction, from the top left of the
    /// bar before turning.
    fn span(&self, from: u16, to: u16) -> ([u16; 2], Size) {
        let Size { width, height } = self.size;
        let length = to - from;
        let across = Size {
            width: length,
            height,
        };
        let along = Size {
            width,
            height: length,
        };
        match self.direction {
            Direction::Right => ([from, 0], across),
            Direction::Left => ([width - to, 0], across),
            Direction::Down => ([0, from], along),
            Direction::Up => ([0, height - to], along),
        }
    }

    /// The same part on the screen, for a bar that is not turned.
    fn strip(&self, from: u16, to: u16) -> ([i32; 2], Size) {
        let ([left, top], size) = self.span(from, to);
        let [x, y] = self.at;
        let at = [x.saturating_add(left.into()), y.saturating_add(top.into())];
        (at, size)
    }

    /// The pixels of a turned bar that change when its end moves between `from` and `to`.
    fn turned_change(&self, from: u16, to: u16) -> Area {
        let ([left, top], size) = self.span(from, to);
        let start = [f64::from(left), f64::from(top)];
        let end = [
            start[0] + f64::from(size.width),
            start[1] + f64::from(size.height),
        ];
        // The smooth edges reach half a pixel further.
        self.placement
            .around(start.map(|v| v - 0.5), end.map(|v| v + 0.5))
    }

    /// How deep a point of the box lies in the filled part, negative beyond its end.
    fn depth(&self, [x, y]: [f64; 2]) -> f32 {
        let Size { width, height } = self.size;
        // The end of an empty or a full bar would be smoothed along the edge of the box.
        if self.filled == 0 {
            return f32::NEG_INFINITY;
        }
        if self.filled == self.pixels(1.0) {
            return f32::INFINITY;
        }
        let filled = f64::from(self.filled);
        let depth = match self.direction {
            Direction::Right => filled - x,
            Direction::Left => x - (f64::from(width) - filled),
            Direction::Down => filled - y,
            Direction::Up => y - (f64::from(height) - filled),
        };
        depth as f32
    }
}

fn build(
    values: &Values,
    _assets: &mut Assets,
    screen: Size,
) -> Result<Box<dyn Element>, ThemeError> {
    let (at, size) = (values.position("at"), values.size("size"));
    Ok(Box::new(Bar {
        sensor: values.sensor("sensor").to_owned(),
        at,
        size,
        range: values.range("range").clone(),
        color: values.color("color"),
        track: values.color("track"),
        direction: match values.choice("direction") {
            "right" => Direction::Right,
            "left" => Direction::Left,
            "up" => Direction::Up,
            "down" => Direction::Down,
            other => unreachable!("{other} is not described"),
        },
        placement: Placement::new(at, size, values.number("rotation")),
        screen,
        from: 0.0,
        target: 0.0,
        started: None,
        filled: 0,
    }))
}

impl Element for Bar {
    fn set_values(&mut self, snapshot: &Snapshot, now: Instant) {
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

    fn advance(&mut self, now: Instant) -> Option<Rect> {
        let before = self.filled;
        self.filled = self.pixels(self.position(now));
        // The rest of the way would not be visible.
        if self.filled == self.pixels(self.target) {
            self.started = None;
        }
        let (from, to) = (before.min(self.filled), before.max(self.filled));
        if from == to {
            return None;
        }
        let (at, size) = if self.placement.is_upright() {
            self.strip(from, to)
        } else {
            let area = self.turned_change(from, to);
            (area.at, area.size)
        };
        on_screen(at, size, self.screen)
    }

    fn moving_since(&self) -> Option<Instant> {
        self.started
    }

    fn bounds(&self) -> Option<Area> {
        Some(self.placement.bounds())
    }

    fn draw(&self, target: &mut Frame, area: Rect) {
        if self.placement.is_upright() {
            let [x, y] = relative(self.at, area);
            target.fill(x, y, self.size, self.track);
            let (at, size) = self.strip(0, self.filled);
            let [x, y] = relative(at, area);
            target.fill(x, y, size, self.color);
            return;
        }
        // The filled part is painted as a border around the track that is left.
        let paint = Paint {
            color: self.track,
            border: self.color,
        };
        self.placement.draw(target, area, |point| {
            paint.at(Edges {
                outer: self.placement.to_edge(point),
                inner: self.depth(point),
            })
        });
    }

    fn selection(&self) -> Option<Selection> {
        Some(self.placement.selection())
    }
}

#[cfg(test)]
mod tests {
    use lrs_sensors::{Group, GroupKind, Kind};

    use super::*;
    use crate::element::tests::{
        SCREEN, assert_leaves_no_marks, assert_parts_equal_the_whole, build, draw,
    };

    const DIRECTIONS: [&str; 4] = ["right", "down", "left", "up"];

    /// A red bar on a blue track that has finished its way to `value`.
    fn bar(
        [x, y]: [i32; 2],
        [width, height]: [u16; 2],
        value: f64,
        more: &str,
    ) -> Box<dyn Element> {
        let mut bar = build(&format!(
            "type = \"bar\"\nsensor = \"a/x\"\nat = [{x}, {y}]\nsize = [{width}, {height}]\n\
             color = \"#ff0000\"\ntrack = \"#0000ff\"\n{more}"
        ));
        show(&mut *bar, value);
        bar
    }

    /// Takes the bar all the way to `value` and returns what it reports as changed.
    fn show(bar: &mut dyn Element, value: f64) -> Option<Rect> {
        let mut group = Group::new("a", GroupKind::Cpu, "A");
        group.number("x", "x", Kind::Load, Some(value));
        let snapshot = Snapshot {
            groups: vec![group],
            diagnostics: vec![],
        };
        let now = Instant::now();
        bar.set_values(&snapshot, now);
        bar.advance(now + ANIMATION)
    }

    #[test]
    fn bounds_reach_outside_the_screen() {
        let bar = build(
            "type = \"bar\"\nsensor = \"a/x\"\nat = [-20, 150]\nsize = [100, 30]\n\
             color = \"#ff0000\"",
        );
        let size = Size {
            width: 100,
            height: 30,
        };
        let at = [-20, 150];
        assert_eq!(bar.bounds(), Some(Area { at, size }));
    }

    #[test]
    fn quarter_turns_equal_the_other_direction() {
        for (step, direction) in DIRECTIONS.iter().enumerate() {
            for (quarters, degrees) in [(1, 90), (2, 180), (3, 270)] {
                let more = format!("direction = \"{direction}\"\nrotation = {degrees}");
                let turned = bar([30, 40], [41, 10], 30.0, &more);
                let (at, size) = if quarters == 2 {
                    ([30, 40], [41, 10])
                } else {
                    ([46, 25], [10, 41])
                };
                let other = DIRECTIONS[(step + quarters) % 4];
                let upright = bar(at, size, 30.0, &format!("direction = \"{other}\""));
                assert!(
                    draw(&*turned, SCREEN) == draw(&*upright, SCREEN),
                    "{direction} turned by {degrees}"
                );
            }
        }
    }

    #[test]
    fn a_turned_bar_has_clean_edges() {
        for direction in DIRECTIONS {
            for (value, has_red, has_blue) in
                [(100.0, true, false), (0.0, false, true), (50.0, true, true)]
            {
                let more = format!("direction = \"{direction}\"\nrotation = 30");
                let frame = draw(&*bar([30, 60], [60, 12], value, &more), SCREEN);
                let has = |channel: usize| {
                    (0..SCREEN.height)
                        .any(|y| (0..SCREEN.width).any(|x| frame.pixel(x, y)[channel] != 0))
                };
                assert_eq!(
                    [has(0), has(2)],
                    [has_red, has_blue],
                    "{direction} at {value}"
                );
            }
        }
    }

    #[test]
    fn a_turned_bar_leaves_no_marks() {
        let card = "[[element]]\ntype = \"rectangle\"\nat = [5, 5]\nsize = [110, 140]\n\
                    radius = 20\ncolor = \"#336699\"\n";
        for degrees in [30, 90, -7] {
            for direction in DIRECTIONS {
                let elements = format!(
                    "{card}[[element]]\ntype = \"bar\"\nsensor = \"a/x\"\nat = [20, 60]\n\
                     size = [80, 14]\ncolor = \"#ff000080\"\ndirection = \"{direction}\"\n\
                     rotation = {degrees}"
                );
                assert_leaves_no_marks(&elements, &[0.0, 90.0, 10.0, 100.0, 0.0, 40.0]);
            }
        }
    }

    /// Whole animations hide a short area, as it is rounded out to whole pixels, so every step of
    /// one pixel is checked here.
    #[test]
    fn a_turned_bar_reports_every_pixel_it_changes() {
        for degrees in [30, -7] {
            for direction in DIRECTIONS {
                let more = format!("direction = \"{direction}\"\nrotation = {degrees}");
                let mut turned = bar([20, 60], [80, 14], 0.0, &more);
                let mut before = draw(&*turned, SCREEN);
                for value in (1..=100).chain((0..100).rev()) {
                    let area = show(&mut *turned, value.into());
                    let after = draw(&*turned, SCREEN);
                    for (x, y) in
                        (0..SCREEN.height).flat_map(|y| (0..SCREEN.width).map(move |x| (x, y)))
                    {
                        let is_reported = area.is_some_and(|area| {
                            (area.x..area.x + area.width).contains(&x)
                                && (area.y..area.y + area.height).contains(&y)
                        });
                        assert!(
                            is_reported || before.pixel(x, y) == after.pixel(x, y),
                            "{direction} turned by {degrees} at {value}: ({x}, {y})"
                        );
                    }
                    before = after;
                }
            }
        }
    }

    #[test]
    fn full_turns_change_nothing() {
        let upright = draw(&*bar([10, 20], [60, 12], 40.0, ""), SCREEN);
        for degrees in [0, 360, -360] {
            let turned = bar([10, 20], [60, 12], 40.0, &format!("rotation = {degrees}"));
            assert!(draw(&*turned, SCREEN) == upright, "{degrees}");
        }
    }

    #[test]
    fn parts_equal_the_whole() {
        let turned = bar([-10, 140], [80, 20], 50.0, "rotation = 30");
        assert_parts_equal_the_whole(&*turned, "a turned bar");
    }

    #[test]
    fn turned_extremes_do_not_panic() {
        let part = Rect {
            x: 0,
            y: 0,
            width: 8,
            height: 8,
        };
        // Here the drawn part is in the middle of the largest bar.
        let middle = [-32768, -32768];
        for at in [[i32::MIN, i32::MAX], [i32::MAX, i32::MIN], [0, 0], middle] {
            for side in [1, u16::MAX] {
                for value in [0.0, 50.0, 100.0] {
                    for direction in DIRECTIONS {
                        let more = format!("direction = \"{direction}\"\nrotation = 45");
                        let turned = bar(at, [side, side], value, &more);
                        assert!(turned.bounds().is_some());
                        draw(&*turned, part);
                    }
                }
            }
        }
    }
}
