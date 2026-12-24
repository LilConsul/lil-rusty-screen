use std::time::Instant;

use lrs_lcd::{Rect, Size};
use lrs_sensors::{Snapshot, Value};

use super::{
    Area, Control, Element, ElementKind, Limit, Property, Role, Values, on_screen, relative,
};
use crate::assets::Assets;
use crate::frame::Frame;
use crate::scene::ANIMATION;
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

    /// The part between `from` and `to` pixels along the bar's direction.
    fn strip(&self, from: u16, to: u16) -> ([i32; 2], Size) {
        let Size { width, height } = self.size;
        let [x, y] = self.at;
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
            Direction::Right => ([x.saturating_add(from.into()), y], across),
            Direction::Left => ([x.saturating_add((width - to).into()), y], across),
            Direction::Down => ([x, y.saturating_add(from.into())], along),
            Direction::Up => ([x, y.saturating_add((height - to).into())], along),
        }
    }
}

fn build(
    values: &Values,
    _assets: &mut Assets,
    screen: Size,
) -> Result<Box<dyn Element>, ThemeError> {
    Ok(Box::new(Bar {
        sensor: values.sensor("sensor").to_owned(),
        at: values.position("at"),
        size: values.size("size"),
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
        let (at, size) = self.strip(before.min(self.filled), before.max(self.filled));
        on_screen(at, size, self.screen)
    }

    fn moving_since(&self) -> Option<Instant> {
        self.started
    }

    fn bounds(&self) -> Option<Area> {
        Some(Area {
            at: self.at,
            size: self.size,
        })
    }

    fn draw(&self, target: &mut Frame, area: Rect) {
        let [x, y] = relative(self.at, area);
        target.fill(x, y, self.size, self.track);
        let (at, size) = self.strip(0, self.filled);
        let [x, y] = relative(at, area);
        target.fill(x, y, size, self.color);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::element::tests::build;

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
}
