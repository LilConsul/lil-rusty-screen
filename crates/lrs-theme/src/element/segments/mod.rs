//! A sensor's value as a row of cells.

mod cells;

use std::time::Instant;

use lrs_lcd::{Rect, Size};
use lrs_sensors::Snapshot;

use self::cells::{Cells, Shape};
use super::meter::{
    COLOR, DIRECTION, Direction, METERS, Meter, RANGE, SENSOR, TRACK, TRAIL, TRAIL_DELAY,
    TRAIL_FALL_COLOR, TRAIL_RISE_COLOR, TRAIL_THRESHOLD,
};
use super::property::ROTATION;
use super::{
    Area, Control, Corner, Element, ElementKind, Lowest, Property, Role, Selection, Values,
    on_screen,
};
use crate::assets::Assets;
use crate::frame::Frame;
use crate::placement::Placement;
use crate::smooth::Paint;
use crate::theme::ThemeError;

pub(super) const KIND: ElementKind = ElementKind {
    key: "segments",
    name: "Segments",
    properties: &[
        SENSOR,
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
            key: "count",
            name: "Count",
            control: Control::Count { at_most: 100 },
            role: Role::Plain,
            default: Some("10"),
            initial: None,
        },
        Property {
            key: "gap",
            name: "Gap",
            control: Control::Count { at_most: 100 },
            role: Role::Plain,
            default: Some("4"),
            initial: None,
        },
        Property {
            key: "radius",
            name: "Corners",
            control: Control::Number {
                lowest: Lowest::AtLeast(0.0),
                at_most: 1000.0,
            },
            role: Role::Round,
            default: Some("0"),
            initial: Some("2"),
        },
        Property {
            key: "tilt",
            name: "Tilt",
            control: Control::Number {
                lowest: Lowest::AtLeast(-45.0),
                at_most: 45.0,
            },
            role: Role::Plain,
            default: Some("0"),
            initial: None,
        },
        Property {
            key: "last",
            name: "Last segment",
            control: Control::Choice(&[("whole", "Whole"), ("partial", "Partial")]),
            role: Role::Plain,
            default: Some(r#""whole""#),
            initial: None,
        },
        RANGE,
        COLOR,
        TRACK,
        DIRECTION,
        ROTATION,
        TRAIL,
        TRAIL_RISE_COLOR,
        TRAIL_FALL_COLOR,
        TRAIL_THRESHOLD,
        TRAIL_DELAY,
    ],
    build,
    check: Some(check),
    group: Some(&METERS),
};

fn check(values: &Values) -> Result<(), String> {
    if values.count("count") > 0 {
        Ok(())
    } else {
        Err("`count` must be at least 1".into())
    }
}

struct Segments {
    meter: Meter,
    cells: Cells,
    is_partial: bool,
    /// The lit part is painted as a border around the track that is left.
    paint: Paint,
    direction: Direction,
    size: Size,
    placement: Placement,
    screen: Size,
}

fn build(
    values: &Values,
    _assets: &mut Assets,
    screen: Size,
) -> Result<Box<dyn Element>, ThemeError> {
    let (at, size) = (values.position("at"), values.size("size"));
    let direction = Direction::read(values);
    let [width, height] = [size.width, size.height].map(f64::from);
    let along = match direction {
        Direction::Right | Direction::Left => [width, height],
        Direction::Up | Direction::Down => [height, width],
    };
    let count = values.count("count") as u16;
    let shape = Shape {
        count,
        gap: values.count("gap").into(),
        radius: values.number("radius"),
        tilt: values.number("tilt"),
    };
    let rotation = values.number(ROTATION.key);
    let cells = Cells::new(along, &shape, rotation % 90.0 == 0.0);
    let is_partial = values.choice("last") == "partial";
    let steps = if is_partial {
        cells.room().round().max(1.0) as u16
    } else {
        count
    };
    Ok(Box::new(Segments {
        meter: Meter::new(values, steps).with_trail(values),
        cells,
        is_partial,
        paint: Paint {
            color: values.color("track"),
            border: values.color("color"),
        },
        direction,
        size,
        placement: Placement::new(at, size, rotation),
        screen,
    }))
}

impl Segments {
    /// From the box to along and across the direction.
    fn to_cells(&self, [x, y]: [f64; 2]) -> [f64; 2] {
        match self.direction {
            Direction::Right => [x, y],
            Direction::Left => [f64::from(self.size.width) - x, y],
            Direction::Down => [y, x],
            Direction::Up => [f64::from(self.size.height) - y, x],
        }
    }

    fn to_box(&self, [along, across]: [f64; 2]) -> [f64; 2] {
        match self.direction {
            Direction::Right => [along, across],
            Direction::Left => [f64::from(self.size.width) - along, across],
            Direction::Down => [across, along],
            Direction::Up => [across, f64::from(self.size.height) - along],
        }
    }

    fn thickness(&self) -> f64 {
        f64::from(match self.direction {
            Direction::Right | Direction::Left => self.size.height,
            Direction::Up | Direction::Down => self.size.width,
        })
    }

    /// The length of the lit part without the gaps.
    fn filled(&self, steps: u16) -> f64 {
        if self.is_partial {
            self.cells.room() * (f64::from(steps) / f64::from(self.meter.steps()))
        } else {
            self.cells.edge(steps)
        }
    }

    fn color(&self, point: [f64; 2]) -> [u8; 4] {
        let at = |cell| {
            let outer = self.cells.to_edge(cell, point);
            self.meter.color(&self.paint, outer, |steps| {
                self.cells.to_filled(cell, point, self.filled(steps))
            })
        };
        let (cell, neighbor) = self.cells.near(point);
        match neighbor.map(at) {
            Some(other) if other[3] > 0 => join(at(cell), other),
            _ => at(cell),
        }
    }
}

/// The color of a pixel that two cells cover side by side, not one above the other.
pub(super) fn join(one: [u8; 4], other: [u8; 4]) -> [u8; 4] {
    let [a, b] = [one, other].map(|color| u32::from(color[3]));
    let channel = |i: usize| {
        let sum = u32::from(one[i]) * a + u32::from(other[i]) * b;
        ((sum + (a + b) / 2) / (a + b)) as u8
    };
    [channel(0), channel(1), channel(2), (a + b).min(255) as u8]
}

impl Element for Segments {
    fn set_values(&mut self, snapshot: &Snapshot, now: Instant) {
        self.meter.set_values(snapshot, now);
    }

    fn advance(&mut self, now: Instant) -> Option<Rect> {
        let [from, to] = self.meter.advance(now)?;
        let [low, high] = self.cells.reach(self.filled(from), self.filled(to));
        // The smooth edges reach half a pixel further.
        let ends = [[low, -0.5], [high, self.thickness() + 0.5]];
        let [from, to] = ends.map(|point| self.to_box(point));
        let Area { at, size } = self.placement.around(from, to);
        on_screen(at, size, self.screen)
    }

    fn moving_since(&self) -> Option<Instant> {
        self.meter.moving_since()
    }

    fn next_change(&self) -> Option<Instant> {
        self.meter.next_change()
    }

    fn bounds(&self) -> Option<Area> {
        Some(self.placement.bounds())
    }

    fn draw(&self, target: &mut Frame, area: Rect) {
        self.placement
            .draw(target, area, |point| self.color(self.to_cells(point)));
    }

    fn corners(&self) -> Vec<Corner> {
        let origin = self.to_box([0.0, 0.0]);
        let place = |(at, inward, radius)| {
            let tip = self.to_box(inward);
            Corner {
                at: self.placement.to_screen(self.to_box(at)),
                inward: self.placement.turn([0, 1].map(|i| tip[i] - origin[i])),
                radius,
            }
        };
        self.cells.corners().into_iter().map(place).collect()
    }

    fn selection(&self) -> Option<Selection> {
        Some(self.placement.selection())
    }
}

#[cfg(test)]
mod tests {
    use std::path::Path;
    use std::time::Duration;

    use super::*;
    use crate::element::tests::{
        SCREEN, assert_leaves_no_marks, assert_no_marks_after, assert_parts_equal_the_whole,
        assert_trails_are_clean, build, draw, show,
    };
    use crate::scene::tests::fonts;
    use crate::theme::Theme;

    const DIRECTIONS: [&str; 4] = ["right", "down", "left", "up"];
    const RED: [u8; 3] = [255, 0, 0];
    const BLUE: [u8; 3] = [0, 0, 255];
    const BLACK: [u8; 3] = [0; 3];

    /// Red cells on a blue track that have finished their way to `value`.
    fn segments(
        [x, y]: [i32; 2],
        [width, height]: [u16; 2],
        value: f64,
        more: &str,
    ) -> Box<dyn Element> {
        let mut segments = build(&format!(
            "type = \"segments\"\nsensor = \"a/x\"\nat = [{x}, {y}]\nsize = [{width}, {height}]\n\
             color = \"#ff0000\"\ntrack = \"#0000ff\"\n{more}"
        ));
        show(&mut *segments, value);
        segments
    }

    fn pixels() -> impl Iterator<Item = (u16, u16)> {
        (0..SCREEN.height).flat_map(|y| (0..SCREEN.width).map(move |x| (x, y)))
    }

    fn count(frame: &Frame, color: [u8; 3]) -> usize {
        pixels()
            .filter(|&(x, y)| frame.pixel(x, y) == color)
            .count()
    }

    #[test]
    fn a_value_lights_whole_cells() {
        // 10 cells of 6 by 8 pixels.
        for (value, lit) in [(0.0, 0), (4.0, 0), (63.0, 6), (100.0, 10)] {
            let frame = draw(&*segments([10, 20], [96, 8], value, "count = 10"), SCREEN);
            assert_eq!(count(&frame, RED), lit * 48, "{value}");
            assert_eq!(count(&frame, BLUE), (10 - lit) * 48, "{value}");
            assert_eq!(count(&frame, BLACK), 120 * 160 - 480, "{value}");
        }
    }

    #[test]
    fn the_last_cell_can_fill_in_part() {
        let more = "count = 4\ngap = 5\nlast = \"partial\"";
        let frame = draw(&*segments([10, 20], [55, 8], 30.0, more), SCREEN);
        let row: Vec<_> = (10..65).map(|x| frame.pixel(x, 24)).collect();
        assert!(row[..10].iter().all(|&pixel| pixel == RED));
        assert!(row[10..15].iter().all(|&pixel| pixel == BLACK));
        assert!(row[15..17].iter().all(|&pixel| pixel == RED));
        assert!(row[17..25].iter().all(|&pixel| pixel == BLUE));
    }

    #[test]
    fn directions_are_turned_or_mirrored() {
        let assert_alike = |one: &Frame, other: &Frame, place: fn(u16, u16) -> (u16, u16), name| {
            for (x, y) in pixels() {
                let (column, row) = place(x, y);
                for (a, b) in one.pixel(x, y).into_iter().zip(other.pixel(column, row)) {
                    assert!(a.abs_diff(b) <= 1, "{name} at ({x}, {y})");
                }
            }
        };
        for tilt in [0, 20] {
            let more = format!("count = 5\ngap = 3\nradius = 2\ntilt = {tilt}\nlast = \"partial\"");
            let picture = |at, size, direction: &str, rotation| {
                let more = format!("{more}\ndirection = \"{direction}\"\nrotation = {rotation}");
                draw(&*segments(at, size, 50.0, &more), SCREEN)
            };
            let right = picture([30, 60], [60, 14], "right", 0);
            let up = picture([53, 37], [14, 60], "up", 0);
            let turned = picture([30, 60], [60, 14], "right", -90);
            assert_alike(&up, &turned, |x, y| (x, y), "up");
            let left = picture([30, 60], [60, 14], "left", 0);
            assert_alike(&left, &right, |x, y| (119 - x, y), "left");
            let down = picture([53, 63], [14, 60], "down", 0);
            assert_alike(&down, &up, |x, y| (x, 159 - y), "down");
        }
    }

    const LOOKS: [&str; 6] = [
        "",
        "tilt = 30",
        "tilt = -45\nradius = 3",
        "radius = 1000\nrotation = 30",
        "tilt = 20\nrotation = -7",
        "gap = 0\ntilt = 30\nrotation = 90",
    ];

    #[test]
    fn empty_and_full_segments_have_clean_edges() {
        for look in LOOKS {
            for last in ["whole", "partial"] {
                let more = format!("{look}\nlast = \"{last}\"\ncount = 5");
                for (value, absent) in [(0.0, 0), (100.0, 2)] {
                    let frame = draw(&*segments([20, 60], [80, 14], value, &more), SCREEN);
                    let is_clean = pixels().all(|(x, y)| frame.pixel(x, y)[absent] == 0);
                    assert!(is_clean, "{more} at {value}");
                    assert!(count(&frame, BLACK) < 120 * 160, "{more} at {value}");
                }
            }
        }
    }

    #[test]
    fn cells_without_a_gap_have_no_seams() {
        for look in ["tilt = 30", "rotation = 30", "tilt = -20\nrotation = 10"] {
            let more = format!("gap = 0\ncount = 7\n{look}");
            let frame = draw(&*segments([20, 50], [80, 40], 100.0, &more), SCREEN);
            // Far from the slanted ends and the turned sides.
            for y in 62..78 {
                for x in 48..72 {
                    let [red, green, blue] = frame.pixel(x, y);
                    assert!(
                        red >= 253 && green == 0 && blue == 0,
                        "{look} at ({x}, {y}): {red}"
                    );
                }
            }
        }
    }

    /// Whole animations hide a short area, as it is rounded out to whole pixels, so every step is
    /// checked here.
    #[test]
    fn segments_report_every_pixel_they_change() {
        let around = Rect {
            x: 25,
            y: 45,
            width: 70,
            height: 66,
        };
        for look in LOOKS {
            for (last, steps) in [("whole", 5), ("partial", 60)] {
                for direction in DIRECTIONS {
                    let more = format!(
                        "{look}\nlast = \"{last}\"\ncount = 5\ndirection = \"{direction}\""
                    );
                    let mut cells = segments([40, 60], [40, 36], 0.0, &more);
                    let mut before = draw(&*cells, around);
                    for step in (1..=steps).chain((0..steps).rev()) {
                        let value = 100.0 * f64::from(step) / f64::from(steps);
                        let area = show(&mut *cells, value);
                        let after = draw(&*cells, around);
                        for (x, y) in
                            pixels().filter(|&(x, y)| x < around.width && y < around.height)
                        {
                            let [column, row] = [x + around.x, y + around.y];
                            let is_reported = area.is_some_and(|area| {
                                (area.x..area.x + area.width).contains(&column)
                                    && (area.y..area.y + area.height).contains(&row)
                            });
                            assert!(
                                is_reported || before.pixel(x, y) == after.pixel(x, y),
                                "{more} at step {step}: ({column}, {row})"
                            );
                        }
                        before = after;
                    }
                }
            }
        }
    }

    #[test]
    fn segments_leave_no_marks() {
        for look in LOOKS {
            for last in ["whole", "partial"] {
                let elements = format!(
                    "[[element]]\ntype = \"rectangle\"\nat = [5, 5]\nsize = [110, 140]\n\
                     radius = 20\ncolor = \"#336699\"\n\
                     [[element]]\ntype = \"segments\"\nsensor = \"a/x\"\nat = [20, 60]\n\
                     size = [80, 14]\ncolor = \"#ff000080\"\ntrack = \"#222734\"\ncount = 6\n\
                     last = \"{last}\"\n{look}"
                );
                assert_leaves_no_marks(&elements, &[0.0, 90.0, 10.0, 100.0, 0.0, 40.0]);
            }
        }
    }

    #[test]
    fn handles_stand_in_the_centers_of_the_rounding() {
        for look in [
            "",
            "tilt = 30",
            "tilt = 30\nrotation = 30\ndirection = \"up\"",
        ] {
            let more = format!("count = 2\nradius = 4\n{look}");
            let corners = segments([20, 60], [80, 60], 0.0, &more).corners();
            assert_eq!(corners.len(), 4, "{look}");
            let at: Vec<_> = corners.iter().map(|corner| corner.at).collect();
            for (i, corner) in corners.iter().enumerate() {
                assert_eq!(corner.radius, 4.0, "{look}");
                for next in [at[(i + 1) % 4], at[(i + 3) % 4]] {
                    let side = [0, 1].map(|axis| next[axis] - corner.at[axis]);
                    let [x, y] = corner.inward.map(|v| v * corner.radius);
                    let distance = (x * side[1] - y * side[0]).abs() / side[0].hypot(side[1]);
                    assert!((distance - 4.0).abs() < 1e-6, "{look}: {distance}");
                }
            }
        }
    }

    #[test]
    fn parts_equal_the_whole() {
        for look in LOOKS {
            let cells = segments([-20, 70], [110, 25], 60.0, look);
            assert_parts_equal_the_whole(&*cells, look);
        }
    }

    #[test]
    fn a_count_of_zero_is_an_error() {
        let toml = "name = \"T\"\nsize = [120, 160]\nbackground = \"#000000\"\n\
                    [[element]]\ntype = \"segments\"\n\
                    sensor = \"a/x\"\nat = [0, 0]\nsize = [50, 9]\ncolor = \"#ffffff\"\ncount = 0";
        let err = Theme::parse(toml, Path::new(""), &fonts()).unwrap_err();
        let message = err.to_string();
        let expected = "theme.toml:4: `count` must be at least 1";
        assert!(message.ends_with(expected), "{message}");
    }

    #[test]
    fn extremes_do_not_panic() {
        let part = Rect {
            x: 0,
            y: 0,
            width: 8,
            height: 8,
        };
        for size in [[1, 1], [1, 65535], [65535, 1], [65535, 65535], [9, 3]] {
            for at in [[i32::MIN, i32::MAX], [i32::MAX, i32::MIN], [0, 0]] {
                for count in [1, 100] {
                    for last in ["whole", "partial"] {
                        for tilt in [0, 45] {
                            let more = format!(
                                "count = {count}\ngap = 100\nradius = 1000\ntilt = {tilt}\n\
                                 last = \"{last}\"\ndirection = \"up\""
                            );
                            let mut cells = segments(at, size, 0.0, &more);
                            assert!(cells.bounds().is_some() && cells.selection().is_some());
                            for value in [50.0, 100.0] {
                                show(&mut *cells, value);
                                assert_eq!(cells.moving_since(), None);
                                draw(&*cells, part);
                            }
                        }
                    }
                }
            }
        }
    }

    #[test]
    fn trails_are_clean() {
        let around = Rect {
            x: 25,
            y: 45,
            width: 70,
            height: 66,
        };
        for (look, direction) in LOOKS.into_iter().zip(DIRECTIONS.into_iter().cycle()) {
            for last in ["whole", "partial"] {
                let toml = format!(
                    "type = \"segments\"\nsensor = \"a/x\"\nat = [40, 60]\nsize = [40, 36]\n\
                     color = \"#ff0000\"\ntrack = \"#0000ff\"\ncount = 5\nlast = \"{last}\"\n\
                     direction = \"{direction}\"\n{look}"
                );
                assert_trails_are_clean(&toml, around);
            }
        }
    }

    #[test]
    fn a_trail_has_whole_cells() {
        const WHITE: [u8; 3] = [255; 3];
        for (delay, trail) in [("0.6", 5), ("0", 0)] {
            let more =
                format!("trail = \"both\"\ntrail_fall_color = \"#ffffff\"\ntrail_delay = {delay}");
            // 10 cells of 6 by 8 pixels.
            let mut cells = segments([10, 20], [96, 8], 80.0, &more);
            show(&mut *cells, 34.0);
            let frame = draw(&*cells, SCREEN);
            let lit = [RED, WHITE, BLUE].map(|color| count(&frame, color));
            assert_eq!(lit, [3 * 48, trail * 48, (7 - trail) * 48], "{delay}");
        }
    }

    #[test]
    fn trails_leave_no_marks() {
        for look in LOOKS {
            let elements = format!(
                "[[element]]\ntype = \"rectangle\"\nat = [5, 5]\nsize = [110, 140]\n\
                 radius = 20\ncolor = \"#336699\"\n\
                 [[element]]\ntype = \"segments\"\nsensor = \"a/x\"\nat = [20, 60]\n\
                 size = [80, 14]\ncolor = \"#ff000080\"\ntrack = \"#222734\"\ncount = 6\n\
                 last = \"partial\"\ntrail = \"both\"\ntrail_rise_color = \"#ffff0080\"\n{look}"
            );
            let values = [0.0, 90.0, 10.0, 100.0, 0.0, 40.0];
            assert_no_marks_after(&elements, &values, Duration::from_secs(1));
        }
    }
}
