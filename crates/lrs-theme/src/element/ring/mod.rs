//! A sensor's value along an arc.

mod arc;
mod ticks;

use std::time::Instant;

use lrs_lcd::{Rect, Size};
use lrs_sensors::Snapshot;

use self::arc::{Arc, box_around};
use self::ticks::{LONG_EVERY, TICK_COLOR, TICK_GAP, TICK_LENGTH, TICK_WIDTH, TICKS, Ticks};
use super::meter::{
    COLOR, METERS, Meter, RANGE, SENSOR, TRACK, TRAIL, TRAIL_DELAY, TRAIL_FALL_COLOR,
    TRAIL_RISE_COLOR, TRAIL_THRESHOLD,
};
use super::{
    Area, Control, Corner, Element, ElementKind, Lowest, Property, Role, Selection, Values,
    blend_each, on_screen,
};
use crate::assets::Assets;
use crate::frame::Frame;
use crate::smooth::Paint;
use crate::theme::ThemeError;

const fn angle(
    key: &'static str,
    name: &'static str,
    role: Role,
    default: &'static str,
    initial: &'static str,
) -> Property {
    Property {
        key,
        name,
        control: Control::Number {
            lowest: Lowest::AtLeast(-360.0),
            at_most: 360.0,
        },
        role,
        default: Some(default),
        initial: Some(initial),
    }
}

pub(super) const KIND: ElementKind = ElementKind {
    key: "ring",
    name: "Ring",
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
            key: "diameter",
            name: "Diameter",
            control: Control::Number {
                lowest: Lowest::AtLeast(1.0),
                at_most: 4096.0,
            },
            role: Role::Resize,
            default: None,
            initial: Some("120"),
        },
        Property {
            key: "thickness",
            name: "Thickness",
            control: Control::Number {
                lowest: Lowest::Above(0.0),
                at_most: 4096.0,
            },
            role: Role::Thickness,
            default: None,
            initial: Some("12"),
        },
        angle("start", "Start", Role::Start, "0", "-135"),
        angle("end", "End", Role::End, "360", "135"),
        Property {
            key: "radius",
            name: "Corners",
            control: Control::Number {
                lowest: Lowest::AtLeast(0.0),
                at_most: 1000.0,
            },
            role: Role::Round,
            default: Some("0"),
            initial: Some("6"),
        },
        RANGE,
        COLOR,
        TRACK,
        TICKS,
        LONG_EVERY,
        TICK_LENGTH,
        TICK_WIDTH,
        TICK_GAP,
        TICK_COLOR,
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
    let sweep = (values.number("end") - values.number("start")).abs();
    if sweep > 0.0 && sweep <= 360.0 {
        Ok(())
    } else {
        Err("`start` and `end` must differ, by at most 360".into())
    }
}

struct Ring {
    meter: Meter,
    arc: Arc,
    at: [i32; 2],
    diameter: f64,
    /// The filled part is painted as a border around the track that is left.
    paint: Paint,
    ticks: Option<Ticks>,
    tick_color: [u8; 4],
    bounds: Area,
    screen: Size,
}

fn build(
    values: &Values,
    _assets: &mut Assets,
    screen: Size,
) -> Result<Box<dyn Element>, ThemeError> {
    let (at, diameter) = (values.position("at"), values.number("diameter"));
    let outer = diameter / 2.0;
    let arc = Arc::new(
        at.map(|edge| f64::from(edge) + outer),
        outer,
        values.number("thickness"),
        ["start", "end"].map(|key| values.number(key)),
        values.number("radius"),
    );
    let ticks = Ticks::new(values, &arc);
    let boxes = [
        Some(arc.around(0.0, arc.sweep())),
        ticks.as_ref().map(Ticks::around),
    ];
    let corners = boxes.into_iter().flatten();
    let around =
        box_around(corners.flat_map(|[left, top, right, bottom]| [[left, top], [right, bottom]]));
    let length = outer * arc.sweep().to_radians();
    Ok(Box::new(Ring {
        meter: Meter::new(values, length.round().max(1.0) as u16).with_trail(values),
        arc,
        at,
        diameter,
        paint: Paint {
            color: values.color("track"),
            border: values.color("color"),
        },
        ticks,
        tick_color: values.color(TICK_COLOR.key),
        bounds: whole_pixels(around, 0.0),
        screen,
    }))
}

impl Ring {
    fn degrees(&self, steps: u16) -> f64 {
        self.arc.sweep() * f64::from(steps) / f64::from(self.meter.steps())
    }

    /// The pixels that change when the end of the filled part moves between two angles.
    fn change(&self, from: f64, to: f64) -> Area {
        let reach = self.arc.reach();
        // Near the start the roundings still depend on the length of the filled part.
        let low = if from < 2.0 * reach {
            0.0
        } else {
            from - reach
        };
        // A full circle has no ends, so the start changes too when it closes or opens.
        let is_closing = self.arc.is_circle() && to == self.arc.sweep();
        let high = if is_closing { to + reach } else { to };
        // The smooth edges reach half a pixel further.
        whole_pixels(self.arc.around(low, high), 0.5)
    }
}

/// The smallest area of whole pixels around a box that is `margin` larger on each side.
fn whole_pixels([left, top, right, bottom]: [f64; 4], margin: f64) -> Area {
    let [left, top] = [left, top].map(|edge| (edge - margin).floor());
    let [right, bottom] = [right, bottom].map(|edge| (edge + margin).ceil());
    Area {
        at: [left as i32, top as i32],
        size: Size {
            width: (right - left) as u16,
            height: (bottom - top) as u16,
        },
    }
}

impl Element for Ring {
    fn set_values(&mut self, snapshot: &Snapshot, now: Instant) {
        self.meter.set_values(snapshot, now);
    }

    fn advance(&mut self, now: Instant) -> Option<Rect> {
        let [from, to] = self.meter.advance(now)?;
        let Area { at, size } = self.change(self.degrees(from), self.degrees(to));
        on_screen(at, size, self.screen)
    }

    fn moving_since(&self) -> Option<Instant> {
        self.meter.moving_since()
    }

    fn next_change(&self) -> Option<Instant> {
        self.meter.next_change()
    }

    fn bounds(&self) -> Option<Area> {
        Some(self.bounds)
    }

    fn draw(&self, target: &mut Frame, area: Rect) {
        blend_each(target, area, self.bounds, |point| {
            self.meter
                .color(&self.paint, self.arc.to_edge(point), |steps| {
                    -self.arc.to_filled(point, self.degrees(steps))
                })
        });
        if let Some(ticks) = &self.ticks {
            let [red, green, blue, alpha] = self.tick_color;
            blend_each(target, area, self.bounds, |point| {
                let alpha = f32::from(alpha) * ticks.opacity(point);
                [red, green, blue, alpha.round() as u8]
            });
        }
    }

    fn corners(&self) -> Vec<Corner> {
        self.arc.corners()
    }

    fn selection(&self) -> Option<Selection> {
        let [left, top] = self.at.map(f64::from);
        let [right, bottom] = [left, top].map(|edge| edge + self.diameter);
        Some(Selection {
            corners: [[left, top], [right, top], [right, bottom], [left, bottom]],
            pivot: [left, top].map(|edge| edge + self.diameter / 2.0),
        })
    }
}

#[cfg(test)]
mod tests {
    use std::time::{Duration, Instant};

    use lrs_lcd::{Rect, Size};

    use crate::element::tests::{
        SCREEN, assert_leaves_no_marks, assert_no_marks_after, assert_parts_equal_the_whole,
        assert_trails_are_clean, build, draw, show,
    };
    use crate::element::{Area, Element};
    use crate::frame::Frame;

    const ARC: [i32; 2] = [-135, 135];
    const CIRCLE: [i32; 2] = [0, 360];
    const RED: [u8; 3] = [255, 0, 0];
    const BLUE: [u8; 3] = [0, 0, 255];
    const BLACK: [u8; 3] = [0; 3];

    /// A red ring on a blue track around (60, 60) that has finished its way to `value`.
    fn ring([start, end]: [i32; 2], thickness: u16, radius: u16, value: f64) -> Box<dyn Element> {
        let mut ring = build(&format!(
            "type = \"ring\"\nsensor = \"a/x\"\nat = [10, 10]\ndiameter = 100\n\
             thickness = {thickness}\nstart = {start}\nend = {end}\nradius = {radius}\n\
             color = \"#ff0000\"\ntrack = \"#0000ff\""
        ));
        show(&mut *ring, value);
        ring
    }

    fn picture(angles: [i32; 2], thickness: u16, radius: u16, value: f64) -> Frame {
        draw(&*ring(angles, thickness, radius, value), SCREEN)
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

    #[test]
    fn an_arc_leaves_its_gap_empty() {
        let frame = picture(ARC, 10, 0, 0.0);
        for (x, y) in [(60, 15), (15, 60), (105, 60)] {
            assert_eq!(frame.pixel(x, y), BLUE, "({x}, {y})");
        }
        for (x, y) in [(60, 105), (60, 60), (11, 11)] {
            assert_eq!(frame.pixel(x, y), BLACK, "({x}, {y})");
        }
        assert_eq!(picture(CIRCLE, 10, 0, 0.0).pixel(60, 105), BLUE);
    }

    #[test]
    fn a_value_fills_from_the_start() {
        let clockwise = picture(ARC, 10, 0, 50.0);
        let counterclockwise = picture([135, -135], 10, 0, 50.0);
        for (frame, left, right) in [(&clockwise, RED, BLUE), (&counterclockwise, BLUE, RED)] {
            assert_eq!(frame.pixel(15, 60), left);
            assert_eq!(frame.pixel(105, 60), right);
        }
        for (x, y) in pixels(SCREEN) {
            let mirrored = counterclockwise.pixel(119 - x, y);
            for (one, other) in clockwise.pixel(x, y).into_iter().zip(mirrored) {
                assert!(one.abs_diff(other) <= 1, "({x}, {y})");
            }
        }
    }

    #[test]
    fn empty_and_full_rings_have_clean_edges() {
        for angles in [ARC, [135, -135], CIRCLE, [360, 0]] {
            for thickness in [10, 50] {
                for radius in [0, 4, 1000] {
                    for (value, absent) in [(0.0, 0), (100.0, 2)] {
                        let frame = picture(angles, thickness, radius, value);
                        let is_clean = pixels(SCREEN).all(|(x, y)| frame.pixel(x, y)[absent] == 0);
                        assert!(
                            is_clean,
                            "{angles:?}, {thickness} thick, radius {radius} at {value}"
                        );
                    }
                }
            }
        }
    }

    #[test]
    fn small_and_large_values_stay_inside_the_track() {
        let strength = |frame: &Frame, x, y| {
            let [red, _, blue] = frame.pixel(x, y).map(u16::from);
            red + blue
        };
        for angles in [ARC, CIRCLE] {
            let empty = picture(angles, 10, 1000, 0.0);
            let mut before = 0;
            for value in 1..100 {
                let frame = picture(angles, 10, 1000, value.into());
                let mut red = 0;
                for (x, y) in pixels(SCREEN) {
                    let off = strength(&frame, x, y).abs_diff(strength(&empty, x, y));
                    assert!(
                        off <= 2,
                        "{angles:?} at {value}: ({x}, {y}) is off by {off}"
                    );
                    red += u32::from(frame.pixel(x, y)[0]);
                }
                assert!(red > before, "{angles:?} at {value}: {red} after {before}");
                before = red;
            }
        }
    }

    #[test]
    fn ends_stop_at_their_angle() {
        let flat = picture([-90, 90], 20, 0, 0.0);
        assert_eq!(flat.pixel(20, 59), BLUE);
        assert!((0..SCREEN.width).all(|x| flat.pixel(x, 60) == BLACK));

        let round = picture([-90, 90], 20, 1000, 0.0);
        for x in [11, 28] {
            assert!(round.pixel(x, 59)[2] <= 80, "{x}: {:?}", round.pixel(x, 59));
        }
        assert_eq!(round.pixel(20, 57), BLUE);
        assert!(round == picture([-90, 90], 20, 10, 0.0));
    }

    /// Whole animations hide a short area, as it is rounded out to whole pixels, so every step of
    /// one pixel is checked here.
    #[test]
    fn a_ring_reports_every_pixel_it_changes() {
        let around = Rect {
            x: 9,
            y: 9,
            width: 42,
            height: 42,
        };
        let arcs = [ARC, [135, -135], CIRCLE, [360, 0], [20, 340]];
        let thin = arcs.iter().flat_map(|&arc| [(arc, 10, 0), (arc, 10, 1000)]);
        for ([start, end], thickness, radius) in thin.chain([(ARC, 20, 4)]) {
            let name = format!("{start} to {end}, {thickness} thick, radius {radius}");
            let mut ring = build(&format!(
                "type = \"ring\"\nsensor = \"a/x\"\nat = [10, 10]\ndiameter = 40\n\
                 thickness = {thickness}\nstart = {start}\nend = {end}\nradius = {radius}\n\
                 color = \"#ff0000\"\ntrack = \"#0000ff\""
            ));
            let steps = (20.0 * f64::from(end - start).abs().to_radians()).round() as u16;
            let mut before = draw(&*ring, around);
            for step in (1..=steps).chain((0..steps).rev()) {
                let area = show(&mut *ring, 100.0 * f64::from(step) / f64::from(steps));
                let area = area.unwrap_or_else(|| panic!("{name}: no change at {step}"));
                let after = draw(&*ring, around);
                for (x, y) in pixels(around) {
                    let is_reported = (area.x..area.x + area.width).contains(&x)
                        && (area.y..area.y + area.height).contains(&y);
                    let [column, row] = [x - around.x, y - around.y];
                    assert!(
                        is_reported || before.pixel(column, row) == after.pixel(column, row),
                        "{name} at step {step}: ({x}, {y})"
                    );
                }
                before = after;
            }
        }
    }

    #[test]
    fn a_ring_leaves_no_marks() {
        for [start, end] in [ARC, CIRCLE] {
            let elements = format!(
                "[[element]]\ntype = \"rectangle\"\nat = [5, 5]\nsize = [110, 140]\n\
                 radius = 20\ncolor = \"#336699\"\n\
                 [[element]]\ntype = \"ring\"\nsensor = \"a/x\"\nat = [10, 20]\n\
                 diameter = 100\nthickness = 14\nstart = {start}\nend = {end}\nradius = 7\n\
                 color = \"#ff000080\"\ntrack = \"#222734\""
            );
            assert_leaves_no_marks(&elements, &[0.0, 90.0, 10.0, 100.0, 0.0, 40.0]);
        }
    }

    #[test]
    fn handles_stand_in_the_centers_of_the_rounding() {
        for (angles, thickness, count) in [(ARC, 10, 4), ([135, -135], 10, 4), (ARC, 50, 2)] {
            let corners = ring(angles, thickness, 4, 0.0).corners();
            assert_eq!(corners.len(), count);
            for corner in corners {
                assert_eq!(corner.radius, 4.0);
                let [x, y] = [0, 1].map(|i| corner.at[i] + corner.inward[i] * corner.radius - 60.0);
                // The ends lie on the diagonals through the center.
                let to_end = (x.abs() - y.abs()).abs() / 2.0_f64.sqrt();
                assert!((to_end - 4.0).abs() < 1e-6, "{to_end} from the end");
                assert!(y > 0.0, "{y}");
                let from_center = x.hypot(y);
                let inner = f64::from(50 - thickness);
                let to_edge = (50.0 - from_center).min(from_center - inner);
                let is_slice = inner == 0.0;
                let to_edge = if is_slice {
                    50.0 - from_center
                } else {
                    to_edge
                };
                assert!((to_edge - 4.0).abs() < 1e-6, "{to_edge} from the edge");
            }
        }
        assert!(ring(CIRCLE, 10, 4, 0.0).corners().is_empty());
    }

    #[test]
    fn the_frame_is_the_whole_circle() {
        let half = ring([-90, 90], 10, 0, 0.0);
        let selection = half.selection().unwrap();
        let corners = [[10.0, 10.0], [110.0, 10.0], [110.0, 110.0], [10.0, 110.0]];
        assert_eq!(selection.corners, corners);
        assert_eq!(selection.pivot, [60.0, 60.0]);
        let size = Size {
            width: 100,
            height: 50,
        };
        assert_eq!(half.bounds(), Some(Area { at: [10, 10], size }));
    }

    #[test]
    fn parts_equal_the_whole() {
        let mut ring = build(
            "type = \"ring\"\nsensor = \"a/x\"\nat = [-20, 90]\ndiameter = 110\nthickness = 15\n\
             start = 20\nend = 340\nradius = 7\ncolor = \"#ff000080\"\ntrack = \"#0000ff\"",
        );
        show(&mut *ring, 30.0);
        assert_parts_equal_the_whole(&*ring, "a ring");
    }

    #[test]
    fn extremes_do_not_panic() {
        let part = Rect {
            x: 0,
            y: 0,
            width: 8,
            height: 8,
        };
        for diameter in [1, 4096] {
            for thickness in [0.01, 4096.0] {
                for [x, y] in [[i32::MIN, i32::MAX], [i32::MAX, i32::MIN], [0, 0]] {
                    for end in [0.01, 360.0] {
                        let mut ring = build(&format!(
                            "type = \"ring\"\nsensor = \"a/x\"\nat = [{x}, {y}]\n\
                             diameter = {diameter}\nthickness = {thickness}\nend = {end}\n\
                             radius = 1000\ncolor = \"#ffffff\""
                        ));
                        assert!(ring.bounds().is_some() && ring.selection().is_some());
                        for value in [0.0, 50.0, 100.0] {
                            show(&mut *ring, value);
                            assert_eq!(ring.moving_since(), None::<Instant>);
                            draw(&*ring, part);
                        }
                    }
                }
            }
        }
    }

    #[test]
    fn trails_are_clean() {
        let around = Rect {
            x: 9,
            y: 9,
            width: 42,
            height: 42,
        };
        for ([start, end], thickness, radius) in [
            (ARC, 10, 0),
            ([135, -135], 10, 1000),
            (CIRCLE, 10, 0),
            (CIRCLE, 10, 1000),
            ([20, 340], 20, 4),
        ] {
            let toml = format!(
                "type = \"ring\"\nsensor = \"a/x\"\nat = [10, 10]\ndiameter = 40\n\
                 thickness = {thickness}\nstart = {start}\nend = {end}\nradius = {radius}\n\
                 color = \"#ff0000\"\ntrack = \"#0000ff\""
            );
            assert_trails_are_clean(&toml, around);
        }
    }

    #[test]
    fn trails_leave_no_marks() {
        for [start, end] in [ARC, CIRCLE] {
            let elements = format!(
                "[[element]]\ntype = \"rectangle\"\nat = [5, 5]\nsize = [110, 140]\n\
                 radius = 20\ncolor = \"#336699\"\n\
                 [[element]]\ntype = \"ring\"\nsensor = \"a/x\"\nat = [10, 20]\n\
                 diameter = 100\nthickness = 14\nstart = {start}\nend = {end}\nradius = 7\n\
                 color = \"#ff000080\"\ntrack = \"#222734\"\ntrail = \"both\"\n\
                 trail_fall_color = \"#ffffff80\""
            );
            let values = [0.0, 90.0, 10.0, 100.0, 0.0, 40.0];
            assert_no_marks_after(&elements, &values, Duration::from_secs(1));
        }
    }
}
