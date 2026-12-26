//! Two sensors in the two halves of one bar.

use std::time::Instant;

use lrs_lcd::{Rect, Size};
use lrs_sensors::Snapshot;

use super::meter::{
    COLOR, METERS, Meter, RANGE, SENSOR, TRACK, TRAIL, TRAIL_DELAY, TRAIL_FALL_COLOR,
    TRAIL_RISE_COLOR, TRAIL_THRESHOLD,
};
use super::property::ROTATION;
use super::segments::join;
use super::{
    Area, Control, Corner, Element, ElementKind, Lowest, Property, Role, Selection, Values,
    on_screen,
};
use crate::assets::Assets;
use crate::diff::union;
use crate::frame::Frame;
use crate::placement::Placement;
use crate::smooth::Paint;
use crate::theme::ThemeError;

pub(super) const KIND: ElementKind = ElementKind {
    key: "two_way_bar",
    name: "Two-way bar",
    properties: &[
        Property {
            key: "start_sensor",
            name: "Start sensor",
            ..SENSOR
        },
        Property {
            key: "end_sensor",
            name: "End sensor",
            initial: Some(r#""memory/load""#),
            ..SENSOR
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
            key: "gap",
            name: "Gap",
            control: Control::Count { at_most: 100 },
            role: Role::Plain,
            default: Some("0"),
            initial: Some("6"),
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
            initial: Some("3"),
        },
        Property {
            key: "scale",
            name: "Scale",
            control: Control::Choice(&[("own", "Own"), ("shared", "Shared")]),
            role: Role::Plain,
            default: Some(r#""own""#),
            initial: None,
        },
        Property {
            key: "start_range",
            name: "Start range",
            ..RANGE
        },
        Property {
            key: "end_range",
            name: "End range",
            ..RANGE
        },
        Property {
            key: "start_color",
            name: "Start color",
            ..COLOR
        },
        Property {
            key: "end_color",
            name: "End color",
            initial: Some(r##""#ffa046""##),
            ..COLOR
        },
        TRACK,
        Property {
            key: "direction",
            name: "Direction",
            control: Control::Choice(&[("horizontal", "Horizontal"), ("vertical", "Vertical")]),
            role: Role::Plain,
            default: Some(r#""horizontal""#),
            initial: None,
        },
        Property {
            key: "grow",
            name: "Grow",
            control: Control::Choice(&[("out", "Outward"), ("in", "Inward")]),
            role: Role::Plain,
            default: Some(r#""out""#),
            initial: None,
        },
        ROTATION,
        TRAIL,
        TRAIL_RISE_COLOR,
        TRAIL_FALL_COLOR,
        TRAIL_THRESHOLD,
        TRAIL_DELAY,
    ],
    build,
    check: None,
    group: Some(&METERS),
};

/// The shape of each half. Its points are along the half, from where it starts to grow, and across it.
struct Shape {
    length: f64,
    thickness: f64,
    radius: f64,
}

impl Shape {
    /// Of the halves of a bar of `length` pixels, on whole pixels: the gap takes what cannot be shared
    /// equally.
    fn new(length: u16, thickness: u16, gap: u32, radius: f64) -> Self {
        let length = match length {
            1 => 0.5,
            _ => f64::from((u32::from(length).saturating_sub(gap) / 2).max(1)),
        };
        let thickness = f64::from(thickness);
        Self {
            length,
            thickness,
            radius: radius.min(length.min(thickness) / 2.0),
        }
    }

    /// The distance to the outline, negative inside.
    fn to_edge(&self, [along, across]: [f64; 2]) -> f64 {
        let past_end = (along - self.length / 2.0).abs() - self.length / 2.0;
        self.round(past_end, across)
            .max((across - self.thickness / 2.0).abs() - self.thickness / 2.0)
    }

    /// The distance to the end of a part that is `filled` long. The long sides are left out: there
    /// the outline cuts it, and a second edge would let the track show through.
    fn to_filled(&self, [along, across]: [f64; 2], filled: f64) -> f64 {
        self.round(along - filled, across)
    }

    /// The distance to an end with rounded corners from a point that is `past_end` of its tip.
    fn round(&self, past_end: f64, across: f64) -> f64 {
        let ahead = past_end + self.radius;
        let aside = (across - self.thickness / 2.0).abs() - self.thickness / 2.0 + self.radius;
        if ahead > 0.0 && aside > 0.0 {
            ahead.hypot(aside) - self.radius
        } else {
            past_end
        }
    }
}

struct Half {
    meter: Meter,
    /// The filled part is painted as a border around the track that is left.
    paint: Paint,
}

struct TwoWayBar {
    /// The start and the end.
    halves: [Half; 2],
    shape: Shape,
    is_vertical: bool,
    is_inward: bool,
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
    let is_vertical = values.choice("direction") == "vertical";
    let [length, thickness] = if is_vertical {
        [size.height, size.width]
    } else {
        [size.width, size.height]
    };
    let shape = Shape::new(
        length,
        thickness,
        values.count("gap"),
        values.number("radius"),
    );
    let end_range = match values.choice("scale") {
        "shared" => "start_range",
        _ => "end_range",
    };
    let half = |sensor, range, color| Half {
        meter: Meter::with_keys(values, sensor, range, shape.length.ceil() as u16)
            .with_trail(values),
        paint: Paint {
            color: values.color(TRACK.key),
            border: values.color(color),
        },
    };
    Ok(Box::new(TwoWayBar {
        halves: [
            half("start_sensor", "start_range", "start_color"),
            half("end_sensor", end_range, "end_color"),
        ],
        shape,
        is_vertical,
        is_inward: values.choice("grow") == "in",
        size,
        placement: Placement::new(at, size, values.number(ROTATION.key)),
        screen,
    }))
}

impl TwoWayBar {
    fn length(&self) -> f64 {
        f64::from(if self.is_vertical {
            self.size.height
        } else {
            self.size.width
        })
    }

    /// From the box to a half, 0 or 1.
    fn to_half(&self, half: usize, [x, y]: [f64; 2]) -> [f64; 2] {
        let [from_start, across] = if self.is_vertical {
            [self.length() - y, x]
        } else {
            [x, y]
        };
        let from_tip = if half == 0 {
            from_start
        } else {
            self.length() - from_start
        };
        let along = if self.is_inward {
            from_tip
        } else {
            self.shape.length - from_tip
        };
        [along, across]
    }

    fn to_box(&self, half: usize, [along, across]: [f64; 2]) -> [f64; 2] {
        let from_tip = if self.is_inward {
            along
        } else {
            self.shape.length - along
        };
        let from_start = if half == 0 {
            from_tip
        } else {
            self.length() - from_tip
        };
        if self.is_vertical {
            [across, self.length() - from_start]
        } else {
            [from_start, across]
        }
    }

    /// The pixels that change when the end of a half moves between two lengths.
    fn change(&self, half: usize, [from, to]: [u16; 2]) -> Option<Rect> {
        // The rounding of the end lies behind it, and the smooth edges reach half a pixel further.
        let low = (f64::from(from) - self.shape.radius).max(0.0) - 0.5;
        let high = f64::from(to) + 0.5;
        let ends = [[low, -0.5], [high, self.shape.thickness + 0.5]];
        let [from, to] = ends.map(|point| self.to_box(half, point));
        let Area { at, size } = self.placement.around(from, to);
        on_screen(at, size, self.screen)
    }

    fn color(&self, half: usize, point: [f64; 2]) -> [u8; 4] {
        let point = self.to_half(half, point);
        let Half { meter, paint } = &self.halves[half];
        meter.color(paint, self.shape.to_edge(point) as f32, |filled| {
            -self.shape.to_filled(point, filled.into()) as f32
        })
    }
}

impl Element for TwoWayBar {
    fn set_values(&mut self, snapshot: &Snapshot, now: Instant) {
        for half in &mut self.halves {
            half.meter.set_values(snapshot, now);
        }
    }

    fn advance(&mut self, now: Instant) -> Option<Rect> {
        let passed = self.halves.each_mut().map(|half| half.meter.advance(now));
        (0..)
            .zip(passed)
            .filter_map(|(half, passed)| self.change(half, passed?))
            .reduce(union)
    }

    fn moving_since(&self) -> Option<Instant> {
        let started = self.halves.iter().filter_map(|h| h.meter.moving_since());
        started.min()
    }

    fn next_change(&self) -> Option<Instant> {
        let changes = self.halves.iter().filter_map(|h| h.meter.next_change());
        changes.min()
    }

    fn bounds(&self) -> Option<Area> {
        Some(self.placement.bounds())
    }

    fn draw(&self, target: &mut Frame, area: Rect) {
        self.placement.draw(target, area, |point| {
            match [0, 1].map(|half| self.color(half, point)) {
                [start, [.., 0]] => start,
                [[.., 0], end] => end,
                [start, end] => join(start, end),
            }
        });
    }

    fn corners(&self) -> Vec<Corner> {
        let [width, height] = [self.size.width, self.size.height].map(f64::from);
        [
            ([0.0, 0.0], [1.0, 1.0]),
            ([width, 0.0], [-1.0, 1.0]),
            ([width, height], [-1.0, -1.0]),
            ([0.0, height], [1.0, -1.0]),
        ]
        .into_iter()
        .map(|(at, inward)| Corner {
            at: self.placement.to_screen(at),
            inward: self.placement.turn(inward),
            radius: self.shape.radius,
        })
        .collect()
    }

    fn selection(&self) -> Option<Selection> {
        Some(self.placement.selection())
    }
}

#[cfg(test)]
mod tests {
    use std::path::Path;
    use std::time::Duration;

    use lrs_lcd::{Info, PixelFormat, Update};
    use lrs_sensors::{Group, GroupKind, Kind};

    use super::*;
    use crate::element::tests::{
        SCREEN, assert_leaves_no_marks, assert_no_marks_after, assert_parts_equal_the_whole,
        assert_trails_are_clean, build, draw,
    };
    use crate::scene::tests::fonts;
    use crate::theme::Theme;
    use crate::{ANIMATION, Scene};

    const RED: [u8; 3] = [255, 0, 0];
    const GREEN: [u8; 3] = [0, 255, 0];
    const BLUE: [u8; 3] = [0, 0, 255];
    const BLACK: [u8; 3] = [0; 3];

    const LOOKS: [&str; 7] = [
        "",
        "gap = 5\ngrow = \"in\"",
        "rotation = 30",
        "gap = 6\nradius = 1000",
        "radius = 4\nrotation = 30",
        "gap = 3\nradius = 1000\ngrow = \"in\"\nrotation = -7",
        "gap = 4\nradius = 3\nrotation = 90",
    ];

    fn reading(values: [Option<f64>; 2]) -> Snapshot {
        let mut group = Group::new("a", GroupKind::Cpu, "A");
        for (id, value) in ["x", "y"].into_iter().zip(values) {
            group.number(id, id, Kind::Load, value);
        }
        Snapshot {
            groups: vec![group],
            diagnostics: vec![],
        }
    }

    fn show(bar: &mut dyn Element, start: f64, end: f64) -> Option<Rect> {
        let now = Instant::now();
        bar.set_values(&reading([Some(start), Some(end)]), now);
        bar.advance(now + ANIMATION)
    }

    fn describe([x, y]: [i32; 2], [width, height]: [u16; 2], more: &str) -> String {
        format!(
            "[[element]]\ntype = \"two_way_bar\"\nstart_sensor = \"a/x\"\nend_sensor = \"a/y\"\n\
             at = [{x}, {y}]\nsize = [{width}, {height}]\nstart_color = \"#ff0000\"\n\
             end_color = \"#00ff00\"\ntrack = \"#0000ff\"\n{more}\n"
        )
    }

    /// A red and a green half on a blue track that have finished their way to `values`.
    fn bar(at: [i32; 2], size: [u16; 2], values: [f64; 2], more: &str) -> Box<dyn Element> {
        let mut bar = build(&describe(at, size, more));
        show(&mut *bar, values[0], values[1]);
        bar
    }

    fn pixels(area: Rect) -> impl Iterator<Item = (u16, u16)> {
        let Rect {
            x,
            y,
            width,
            height,
        } = area;
        (y..y + height).flat_map(move |y| (x..x + width).map(move |x| (x, y)))
    }

    /// One row of a bar at (10, 20) that is 8 pixels high, as runs of a color.
    fn runs(length: u16, values: [f64; 2], more: &str) -> Vec<([u8; 3], usize)> {
        let frame = draw(&*bar([10, 20], [length, 8], values, more), SCREEN);
        let row: Vec<_> = (10..10 + length).map(|x| frame.pixel(x, 24)).collect();
        let around = [9, 10 + length].map(|x| frame.pixel(x, 24));
        assert_eq!(around, [BLACK; 2], "{more}");
        row.chunk_by(|a, b| a == b)
            .map(|run| (run[0], run.len()))
            .collect()
    }

    #[test]
    fn each_half_shows_its_sensor() {
        let expected = [(BLUE, 30), (RED, 10), (GREEN, 20), (BLUE, 20)];
        assert_eq!(runs(80, [25.0, 50.0], ""), expected);
        let expected = [(BLUE, 30), (RED, 10), (BLACK, 6), (GREEN, 20), (BLUE, 20)];
        assert_eq!(runs(86, [25.0, 50.0], "gap = 6"), expected);
    }

    #[test]
    fn halves_can_grow_inward() {
        let expected = [(RED, 10), (BLUE, 30), (BLACK, 6), (BLUE, 20), (GREEN, 20)];
        assert_eq!(runs(86, [25.0, 50.0], "gap = 6\ngrow = \"in\""), expected);
    }

    #[test]
    fn a_scale_can_be_shared() {
        let ranges = "start_range = [0, 200]\nend_range = [0, 50]";
        let own = [(BLUE, 30), (RED, 10), (GREEN, 40)];
        assert_eq!(runs(80, [50.0, 50.0], ranges), own);
        let shared = [(BLUE, 30), (RED, 10), (GREEN, 10), (BLUE, 30)];
        let more = format!("{ranges}\nscale = \"shared\"");
        assert_eq!(runs(80, [50.0, 50.0], &more), shared);
    }

    #[test]
    fn the_middle_stays_in_the_middle() {
        for (length, gap, half, gap_shown) in [
            (80, 0, 40, 0),
            (81, 0, 40, 1),
            (81, 6, 37, 7),
            (81, 7, 37, 7),
            (10, 100, 1, 8),
            (3, 100, 1, 1),
            (2, 100, 1, 0),
        ] {
            let mut expected = vec![(RED, half), (BLACK, gap_shown), (GREEN, half)];
            expected.retain(|&(_, length)| length > 0);
            let row = runs(length, [100.0; 2], &format!("gap = {gap}"));
            assert_eq!(row, expected, "{length} long, gap {gap}");
        }
    }

    #[test]
    fn vertical_is_horizontal_turned() {
        for look in ["", "gap = 6\nradius = 4", "gap = 5\ngrow = \"in\""] {
            let vertical = format!("{look}\ndirection = \"vertical\"");
            let vertical = bar([53, 37], [14, 60], [30.0, 80.0], &vertical);
            let turned = format!("{look}\nrotation = -90");
            let turned = bar([30, 60], [60, 14], [30.0, 80.0], &turned);
            let [vertical, turned] = [vertical, turned].map(|bar| draw(&*bar, SCREEN));
            assert!(vertical == turned, "{look}");
        }
        // The start is at the bottom.
        let upright = bar([10, 20], [8, 80], [100.0; 2], "direction = \"vertical\"");
        let frame = draw(&*upright, SCREEN);
        assert_eq!([90, 30].map(|y| frame.pixel(14, y)), [RED, GREEN]);
    }

    #[test]
    fn empty_and_full_halves_have_clean_edges() {
        for look in LOOKS {
            for (values, absent) in [
                ([0.0, 0.0], &[0, 1][..]),
                ([100.0, 100.0], &[2]),
                ([0.0, 40.0], &[0]),
                ([40.0, 0.0], &[1]),
            ] {
                let frame = draw(&*bar([20, 60], [80, 14], values, look), SCREEN);
                let is_clean = pixels(SCREEN).all(|(x, y)| {
                    absent
                        .iter()
                        .all(|&channel| frame.pixel(x, y)[channel] == 0)
                });
                assert!(is_clean, "{look} at {values:?}");
            }
        }
    }

    #[test]
    fn small_values_stay_inside_the_track() {
        let around = Rect {
            x: 15,
            y: 25,
            width: 90,
            height: 85,
        };
        let strength = |[red, green, blue]: [u8; 3]| [red, green, blue].map(u16::from).iter().sum();
        for look in LOOKS {
            let picture = |value| draw(&*bar([20, 60], [80, 14], [value; 2], look), around);
            let empty = picture(0.0);
            let mut before = [0; 2];
            for value in (0..100).step_by(3).skip(1) {
                let frame = picture(value.into());
                let mut filled = [0; 2];
                for y in 0..around.height {
                    for x in 0..around.width {
                        let pixel = frame.pixel(x, y);
                        let [now, track]: [u16; 2] = [pixel, empty.pixel(x, y)].map(strength);
                        let off = now.abs_diff(track);
                        assert!(off <= 3, "{look} at {value}: ({x}, {y}) is off by {off}");
                        filled[0] += u32::from(pixel[0]);
                        filled[1] += u32::from(pixel[1]);
                    }
                }
                assert!(
                    filled[0] > before[0] && filled[1] > before[1],
                    "{look} at {value}: {filled:?} after {before:?}"
                );
                before = filled;
            }
        }
    }

    #[test]
    fn a_moving_end_has_the_rounding_of_the_track() {
        let more = "gap = 6\nradius = 1000";
        let frame = draw(&*bar([10, 20], [86, 16], [50.0; 2], more), SCREEN);
        for y in 20..36 {
            // The tips of the green part and of its track are 20 pixels apart.
            for x in 68..76 {
                let [_, green, blue] = frame.pixel(x, y);
                let track = frame.pixel(x + 20, y)[2];
                assert!(green.abs_diff(track) <= 1, "({x}, {y})");
                assert!(blue.abs_diff(255 - track) <= 1, "({x}, {y})");
            }
        }
    }

    #[test]
    fn turned_halves_have_no_seam() {
        for degrees in [30, 45, -7] {
            let more = format!("rotation = {degrees}");
            let frame = draw(&*bar([20, 60], [80, 40], [100.0; 2], &more), SCREEN);
            for y in 75..85 {
                for x in 50..70 {
                    let [red, green, _] = frame.pixel(x, y).map(u16::from);
                    assert!(
                        (253..=257).contains(&(red + green)),
                        "{degrees}: ({x}, {y})"
                    );
                }
            }
        }
    }

    /// Whole animations hide a short area, as it is rounded out to whole pixels, so every step is
    /// checked here.
    #[test]
    fn every_changed_pixel_is_reported() {
        let around = Rect {
            x: 35,
            y: 53,
            width: 50,
            height: 54,
        };
        const STEPS: u32 = 20;
        let there_and_back = || (1..=STEPS).chain((0..STEPS).rev());
        for look in LOOKS {
            for direction in ["horizontal", "vertical"] {
                let more = format!("{look}\ndirection = \"{direction}\"");
                for way in ["start", "end", "opposite"] {
                    let mut bar = bar([40, 63], [40, 34], [0.0, 50.0], &more);
                    let mut before = draw(&*bar, around);
                    for step in there_and_back() {
                        let value = 100.0 * f64::from(step) / f64::from(STEPS);
                        let area = match way {
                            "start" => show(&mut *bar, value, 50.0),
                            "end" => show(&mut *bar, 50.0, value),
                            _ => show(&mut *bar, value, 100.0 - value),
                        };
                        let after = draw(&*bar, around);
                        for (x, y) in pixels(around) {
                            let is_reported = area.is_some_and(|area| {
                                (area.x..area.x + area.width).contains(&x)
                                    && (area.y..area.y + area.height).contains(&y)
                            });
                            let [column, row] = [x - around.x, y - around.y];
                            assert!(
                                is_reported
                                    || before.pixel(column, row) == after.pixel(column, row),
                                "{more}, {way} at step {step}: ({x}, {y})"
                            );
                        }
                        before = after;
                    }
                }
            }
        }
    }

    fn scene(elements: &str) -> Scene {
        let toml = format!("name = \"T\"\nsize = [120, 160]\nbackground = \"#336699\"\n{elements}");
        let theme = Theme::parse(&toml, Path::new(""), &fonts()).unwrap();
        let info = Info {
            size: theme.size,
            format: PixelFormat::Rgb565,
            update: Update::Rects {
                command_cost: 11,
                max_pixels: 1000,
                needs_neighbors: false,
            },
        };
        Scene::new(theme, info).unwrap()
    }

    #[test]
    fn both_halves_finish() {
        let toml = describe([10, 20], [100, 14], "gap = 6\nradius = 7");
        let start = Instant::now();
        let later = start + ANIMATION / 2;
        // Also when the half that moves first loses its value on the way.
        for (first, second) in [
            ([Some(90.0), Some(0.0)], [Some(90.0), Some(70.0)]),
            ([Some(0.0), Some(90.0)], [Some(70.0), Some(90.0)]),
            ([Some(90.0), Some(0.0)], [None, Some(70.0)]),
            ([Some(0.0), Some(90.0)], [Some(70.0), None]),
        ] {
            let mut moved = scene(&toml);
            moved.set_values(&reading(first), start);
            moved.render(start);
            while let Some(now) = moved.next_frame().filter(|&now| now < later) {
                moved.render(now);
            }
            moved.set_values(&reading(second), later);
            moved.render(later);
            let mut end = later;
            while let Some(now) = moved.next_frame() {
                assert!(now < later + 2 * ANIMATION, "{second:?} never ends");
                moved.render(now);
                end = now;
            }
            // The last steps are smaller than a pixel.
            assert!(end > later + ANIMATION / 2, "{second:?}");

            let mut fresh = scene(&toml);
            fresh.set_values(&reading(second), later);
            fresh.render(later + ANIMATION);
            assert!(moved.frame() == fresh.frame(), "{second:?}");
        }
    }

    #[test]
    fn a_missing_value_empties_only_its_half() {
        let mut bar = bar([10, 20], [80, 8], [50.0, 50.0], "");
        let now = Instant::now();
        bar.set_values(&reading([None, Some(100.0)]), now);
        assert_eq!(bar.moving_since(), Some(now));
        bar.advance(now + Duration::from_millis(1));
        assert_eq!(draw(&*bar, SCREEN).pixel(49, 24), BLUE);
        bar.advance(now + ANIMATION);
        assert_eq!(bar.moving_since(), None);
        assert_eq!(draw(&*bar, SCREEN).pixel(89, 24), GREEN);
    }

    #[test]
    fn no_marks_are_left() {
        for look in LOOKS {
            // The halves show one sensor on different scales, so they move at different speeds.
            let elements = format!(
                "[[element]]\ntype = \"rectangle\"\nat = [5, 5]\nsize = [110, 140]\n\
                 radius = 20\ncolor = \"#336699\"\n\
                 [[element]]\ntype = \"two_way_bar\"\nstart_sensor = \"a/x\"\n\
                 end_sensor = \"a/x\"\nend_range = [20, 60]\nat = [20, 60]\nsize = [80, 14]\n\
                 start_color = \"#ff000080\"\nend_color = \"#00ff0080\"\n\
                 track = \"#22273480\"\n{look}"
            );
            assert_leaves_no_marks(&elements, &[0.0, 90.0, 10.0, 100.0, 0.0, 40.0]);
        }
    }

    #[test]
    fn parts_equal_the_whole() {
        for look in LOOKS {
            let bar = bar([-20, 70], [110, 25], [60.0, 30.0], look);
            assert_parts_equal_the_whole(&*bar, look);
        }
    }

    #[test]
    fn handles_stand_in_the_corners() {
        for direction in ["horizontal", "vertical"] {
            let more = format!("gap = 6\nradius = 5\ndirection = \"{direction}\"");
            let bar = bar([10, 20], [80, 40], [0.0; 2], &more);
            let corners = [
                ([10.0, 20.0], [1.0, 1.0]),
                ([90.0, 20.0], [-1.0, 1.0]),
                ([90.0, 60.0], [-1.0, -1.0]),
                ([10.0, 60.0], [1.0, -1.0]),
            ]
            .map(|(at, inward)| Corner {
                at,
                inward,
                radius: 5.0,
            });
            assert_eq!(bar.corners(), corners, "{direction}");
        }
        // Halves of 37 by 16 pixels.
        let bar = bar([10, 20], [80, 16], [0.0; 2], "gap = 6\nradius = 1000");
        assert_eq!(bar.corners()[0].radius, 8.0);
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
                for look in LOOKS {
                    for direction in ["horizontal", "vertical"] {
                        let more = format!("{look}\ndirection = \"{direction}\"");
                        let mut bar = bar(at, size, [0.0; 2], &more);
                        assert!(bar.bounds().is_some() && bar.selection().is_some());
                        for value in [50.0, 100.0] {
                            show(&mut *bar, value, value);
                            assert_eq!(bar.moving_since(), None);
                            draw(&*bar, part);
                        }
                    }
                }
            }
        }
    }

    #[test]
    fn trails_are_clean() {
        let around = Rect {
            x: 35,
            y: 53,
            width: 50,
            height: 54,
        };
        for look in LOOKS {
            for direction in ["horizontal", "vertical"] {
                let more = format!("{look}\ndirection = \"{direction}\"");
                let toml = describe([40, 63], [40, 34], &more).replace("a/y", "a/x");
                assert_trails_are_clean(&toml, around);
            }
        }
    }

    #[test]
    fn each_half_has_its_own_trail() {
        const RISE: [u8; 3] = [255, 255, 0];
        const FALL: [u8; 3] = [255, 255, 255];
        let more = "trail = \"both\"\ntrail_rise_color = \"#ffff00\"\n\
                    trail_fall_color = \"#ffffff\"";
        let mut bar = bar([10, 20], [80, 8], [75.0, 25.0], more);
        let change = Instant::now();
        bar.set_values(&reading([Some(25.0), Some(25.0)]), change);
        bar.advance(change + ANIMATION);
        let later = change + ANIMATION;
        bar.set_values(&reading([Some(25.0), Some(75.0)]), later);
        bar.advance(later + Duration::from_millis(100));
        let first_waits = bar.next_change().unwrap() - change;
        assert_eq!(first_waits.as_millis(), 600);
        let row = |bar: &dyn Element| {
            let frame = draw(bar, SCREEN);
            let row: Vec<_> = (10..90).map(|x| frame.pixel(x, 24)).collect();
            row.chunk_by(|a, b| a == b)
                .map(|run| (run[0], run.len()))
                .collect::<Vec<_>>()
        };
        let start = [(BLUE, 10), (FALL, 20), (RED, 10)];
        assert_eq!(row(&*bar)[..3], start);
        // The first trail is over, the second still waits.
        bar.advance(later + Duration::from_millis(600));
        let expected = [(BLUE, 30), (RED, 10), (GREEN, 10), (RISE, 20), (BLUE, 10)];
        assert_eq!(row(&*bar), expected);
        bar.advance(later + Duration::from_millis(1001));
        assert_eq!(bar.moving_since(), None);
    }

    #[test]
    fn trails_leave_no_marks() {
        for look in LOOKS {
            let elements = format!(
                "[[element]]\ntype = \"rectangle\"\nat = [5, 5]\nsize = [110, 140]\n\
                 radius = 20\ncolor = \"#336699\"\n\
                 [[element]]\ntype = \"two_way_bar\"\nstart_sensor = \"a/x\"\n\
                 end_sensor = \"a/x\"\nend_range = [20, 60]\nat = [20, 60]\nsize = [80, 14]\n\
                 start_color = \"#ff000080\"\nend_color = \"#00ff0080\"\n\
                 track = \"#22273480\"\ntrail = \"both\"\ntrail_rise_color = \"#ffff0080\"\n{look}"
            );
            let values = [0.0, 90.0, 10.0, 100.0, 0.0, 40.0];
            assert_no_marks_after(&elements, &values, Duration::from_secs(1));
        }
    }
}
