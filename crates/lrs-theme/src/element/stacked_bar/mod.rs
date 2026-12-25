//! Several sensors as the parts of one whole, one after another in one bar.

mod pieces;

use std::time::Instant;

use lrs_lcd::{Rect, Size};
use lrs_sensors::Snapshot;

use self::pieces::{Piece, Shape, change};
use super::meter::{DIRECTION, Direction, METERS, TRACK, limit, number, way_left};
use super::property::ROTATION;
use super::{
    Area, Control, Corner, Element, ElementKind, Limit, Lowest, Property, Role, Selection, Values,
    on_screen,
};
use crate::assets::Assets;
use crate::frame::Frame;
use crate::placement::Placement;
use crate::theme::ThemeError;

pub(super) const KIND: ElementKind = ElementKind {
    key: "stacked_bar",
    name: "Stacked bar",
    properties: &[
        Property {
            key: "parts",
            name: "Parts",
            control: Control::Parts {
                at_least: 2,
                at_most: 5,
            },
            role: Role::Plain,
            default: None,
            initial: Some(
                r##"[{ sensor = "memory/used", color = "#46a0ff" }, { sensor = "memory/cache", color = "#3ecf8e" }]"##,
            ),
        },
        Property {
            key: "total",
            name: "Total",
            control: Control::Limit,
            role: Role::Plain,
            default: Some("100"),
            initial: Some(r#""memory/total""#),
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
            initial: Some("2"),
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
            initial: Some("4"),
        },
        TRACK,
        DIRECTION,
        ROTATION,
    ],
    build,
    check: None,
    group: Some(&METERS),
};

struct StackedBar {
    sensors: Vec<String>,
    total: Limit,
    /// Where the parts end, as shares of the whole. All of them move together, which keeps them in
    /// order.
    from: Vec<f64>,
    target: Vec<f64>,
    /// When the ends left `from`, or `None` at rest.
    started: Option<Instant>,
    shape: Shape,
    /// As shown: the parts and the rest.
    pieces: Vec<Option<Piece>>,
    /// Of the parts and the rest.
    colors: Vec<[u8; 4]>,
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
    let (length, thickness) = match direction {
        Direction::Right | Direction::Left => (size.width, size.height),
        Direction::Up | Direction::Down => (size.height, size.width),
    };
    let shape = Shape {
        length,
        thickness,
        gap: values.count("gap") as u16,
        radius: values.number("radius"),
    };
    let parts = values.parts("parts");
    let nothing = vec![0.0; parts.len()];
    let colors = parts.iter().map(|part| part.color);
    Ok(Box::new(StackedBar {
        sensors: parts.iter().map(|part| part.sensor.clone()).collect(),
        total: values.limit("total").clone(),
        from: nothing.clone(),
        pieces: shape.pieces(&nothing),
        target: nothing,
        started: None,
        shape,
        colors: colors.chain([values.color(TRACK.key)]).collect(),
        direction,
        size,
        placement: Placement::new(at, size, values.number(ROTATION.key)),
        screen,
    }))
}

impl StackedBar {
    /// Where the parts end, or `None` without a total.
    fn ends(&self, snapshot: &Snapshot) -> Option<Vec<f64>> {
        let total = limit(snapshot, &self.total).filter(|&total| total > 0.0)?;
        let mut sum = 0.0;
        let end = |id: &String| {
            // `max` also turns NaN into 0.
            sum += number(snapshot, id).unwrap_or(0.0).max(0.0);
            (sum / total).min(1.0)
        };
        Some(self.sensors.iter().map(end).collect())
    }

    fn position(&self, now: Instant) -> Vec<f64> {
        let left = way_left(self.started, now);
        let ends = self.from.iter().zip(&self.target);
        ends.map(|(from, target)| target + (from - target) * left)
            .collect()
    }

    /// The part of the box between two places along the bar: its top left and bottom right.
    fn stretch(&self, from: f64, to: f64) -> [[f64; 2]; 2] {
        let [width, height] = [self.size.width, self.size.height].map(f64::from);
        match self.direction {
            Direction::Right => [[from, 0.0], [to, height]],
            Direction::Left => [[width - to, 0.0], [width - from, height]],
            Direction::Down => [[0.0, from], [width, to]],
            Direction::Up => [[0.0, height - to], [width, height - from]],
        }
    }

    fn color(&self, blocks: &[Block], point: [f64; 2]) -> [u8; 4] {
        let mut mixed = [0.0; 3];
        let (mut opaque, mut covered) = (0.0, 0.0);
        for block in blocks {
            let [r, g, b, alpha] = block.color.map(f64::from);
            let cover = cover(block.to_edge(point));
            let share = cover * alpha / 255.0;
            for (sum, channel) in mixed.iter_mut().zip([r, g, b]) {
                *sum += channel * share;
            }
            opaque += share;
            covered += cover;
        }
        if opaque == 0.0 {
            return [0; 4];
        }
        // Where two parts meet at the long side of a turned bar, each has already faded with it.
        let fade = (cover(self.placement.to_edge(point).into()) / covered).min(1.0);
        let [r, g, b] = mixed.map(|sum| (sum / opaque).round() as u8);
        [r, g, b, (opaque * fade * 255.0).round() as u8]
    }
}

/// How much of a pixel lies inside an outline at this distance from its center.
fn cover(distance: f64) -> f64 {
    (0.5 - distance).clamp(0.0, 1.0)
}

/// A piece in the box, ready to draw.
struct Block {
    center: [f64; 2],
    half: [f64; 2],
    radius: f64,
    color: [u8; 4],
}

impl Block {
    /// The distance to the rounded outline, negative inside.
    fn to_edge(&self, point: [f64; 2]) -> f64 {
        let [x, y] = [0, 1].map(|i| (point[i] - self.center[i]).abs() - self.half[i] + self.radius);
        x.max(0.0).hypot(y.max(0.0)) + x.max(y).min(0.0) - self.radius
    }
}

impl Element for StackedBar {
    fn set_values(&mut self, snapshot: &Snapshot, now: Instant) {
        match self.ends(snapshot) {
            None => {
                self.target.fill(0.0);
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
        let pieces = self.shape.pieces(&self.position(now));
        // The rest of the way would not be visible.
        if pieces == self.shape.pieces(&self.target) {
            self.started = None;
        }
        let old = std::mem::replace(&mut self.pieces, pieces);
        let [from, to] = change(&old, &self.pieces)?;
        let [start, end] = self.stretch(from, to);
        // No margin for the smooth edges: the centers of all pixels outside are too far away.
        let Area { at, size } = self.placement.around(start, end);
        on_screen(at, size, self.screen)
    }

    fn moving_since(&self) -> Option<Instant> {
        self.started
    }

    fn bounds(&self) -> Option<Area> {
        Some(self.placement.bounds())
    }

    fn draw(&self, target: &mut Frame, area: Rect) {
        let block = |(piece, &color): (&Option<Piece>, _)| {
            let Piece { from, to, radius } = (*piece)?;
            let [start, end] = self.stretch(from, to);
            Some(Block {
                center: [0, 1].map(|i| (start[i] + end[i]) / 2.0),
                half: [0, 1].map(|i| (end[i] - start[i]) / 2.0),
                radius,
                color,
            })
        };
        let pieces = self.pieces.iter().zip(&self.colors);
        let blocks: Vec<Block> = pieces.filter_map(block).collect();
        self.placement
            .draw(target, area, |point| self.color(&blocks, point));
    }

    /// Of the whole bar, as a single part may be too short for handles.
    fn corners(&self) -> Vec<Corner> {
        let mut visible = self.pieces.iter().flatten();
        let first = visible.next().map_or(0.0, |piece| piece.radius);
        let last = visible.last().map_or(first, |piece| piece.radius);
        // Clockwise from the top left.
        let radii = match self.direction {
            Direction::Right => [first, last, last, first],
            Direction::Left => [last, first, first, last],
            Direction::Down => [first, first, last, last],
            Direction::Up => [last, last, first, first],
        };
        let [width, height] = [self.size.width, self.size.height].map(f64::from);
        let corners = [
            ([0.0, 0.0], [1.0, 1.0]),
            ([width, 0.0], [-1.0, 1.0]),
            ([width, height], [-1.0, -1.0]),
            ([0.0, height], [1.0, -1.0]),
        ];
        let place = |((at, inward), radius)| Corner {
            at: self.placement.to_screen(at),
            inward: self.placement.turn(inward),
            radius,
        };
        corners.into_iter().zip(radii).map(place).collect()
    }

    fn selection(&self) -> Option<Selection> {
        Some(self.placement.selection())
    }
}

#[cfg(test)]
mod tests {
    use lrs_sensors::{Group, GroupKind, Kind, Value};

    use super::*;
    use crate::ANIMATION;
    use crate::element::tests::{
        SCREEN, assert_leaves_no_marks, assert_parts_equal_the_whole, build, draw,
    };

    const DIRECTIONS: [&str; 4] = ["right", "down", "left", "up"];
    const RED: [u8; 3] = [255, 0, 0];
    const GREEN: [u8; 3] = [0, 255, 0];
    const BLUE: [u8; 3] = [0, 0, 255];
    const BLACK: [u8; 3] = [0; 3];

    const LOOKS: [&str; 6] = [
        "",
        "gap = 3\nradius = 4",
        "radius = 1000\nrotation = 90",
        "gap = 2\nradius = 5\nrotation = 30",
        "rotation = -7",
        "gap = 100\nradius = 2\nrotation = 45",
    ];

    /// The sensors `a/x`, `a/y` and `a/total`.
    fn reading(x: Option<f64>, y: Option<f64>, total: Option<f64>) -> Snapshot {
        let mut group = Group::new("a", GroupKind::Memory, "A");
        for (id, value) in [("x", x), ("y", y), ("total", total)] {
            group.number(id, id, Kind::Data, None);
            // `number` would leave out values like NaN.
            group.sensors.last_mut().unwrap().value = value.map(Value::Number);
        }
        Snapshot {
            groups: vec![group],
            diagnostics: vec![],
        }
    }

    fn both(x: f64, y: f64) -> Snapshot {
        reading(Some(x), Some(y), Some(100.0))
    }

    /// A red and a green part on a blue track, before their first values.
    fn empty([x, y]: [i32; 2], [width, height]: [u16; 2], more: &str) -> Box<dyn Element> {
        build(&format!(
            "type = \"stacked_bar\"\nat = [{x}, {y}]\nsize = [{width}, {height}]\n\
             parts = [{{ sensor = \"a/x\", color = \"#ff0000\" }}, \
             {{ sensor = \"a/y\", color = \"#00ff00\" }}]\ntrack = \"#0000ff\"\n{more}"
        ))
    }

    /// Takes the bar all the way to the values.
    fn show(bar: &mut dyn Element, snapshot: &Snapshot) -> Option<Rect> {
        let now = Instant::now();
        bar.set_values(snapshot, now);
        let area = bar.advance(now + ANIMATION);
        assert_eq!(bar.moving_since(), None);
        area
    }

    fn bar(at: [i32; 2], size: [u16; 2], values: [f64; 2], more: &str) -> Box<dyn Element> {
        let mut bar = empty(at, size, more);
        show(&mut *bar, &both(values[0], values[1]));
        bar
    }

    /// The colors of a bar from 10 to 110 with their lengths.
    fn runs(bar: &dyn Element) -> Vec<([u8; 3], usize)> {
        let frame = draw(bar, SCREEN);
        let row: Vec<_> = (10..110).map(|x| frame.pixel(x, 24)).collect();
        let runs = row.chunk_by(|one, other| one == other);
        runs.map(|run| (run[0], run.len())).collect()
    }

    #[test]
    fn parts_follow_each_other() {
        let bar = bar([10, 20], [100, 8], [30.0, 20.0], "");
        assert_eq!(runs(&*bar), [(RED, 30), (GREEN, 20), (BLUE, 50)]);
        let frame = draw(&*bar, SCREEN);
        let drawn = (0..SCREEN.height)
            .flat_map(|y| (0..SCREEN.width).map(move |x| (x, y)))
            .filter(|&(x, y)| frame.pixel(x, y) != BLACK);
        assert_eq!(drawn.count(), 800);
    }

    #[test]
    fn gaps_lie_between_visible_parts() {
        let runs = |values| runs(&*bar([10, 20], [100, 8], values, "gap = 4"));
        let gap = (BLACK, 4);
        assert_eq!(
            runs([25.0, 50.0]),
            [(RED, 23), gap, (GREEN, 46), gap, (BLUE, 23)]
        );
        assert_eq!(runs([0.0, 50.0]), [(GREEN, 48), gap, (BLUE, 48)]);
        assert_eq!(runs([50.0, 50.0]), [(RED, 48), gap, (GREEN, 48)]);
        assert_eq!(runs([0.0, 0.0]), [(BLUE, 100)]);
    }

    #[test]
    fn values_that_make_no_sense_count_as_nothing() {
        let mut bar = empty([10, 20], [100, 8], "total = \"a/total\"");
        let mut after = |x, y, total| {
            show(&mut *bar, &reading(x, y, total));
            runs(&*bar)
        };
        let (half, whole) = (Some(100.0), Some(200.0));
        assert_eq!(after(half, half, whole), [(RED, 50), (GREEN, 50)]);
        for nothing in [None, Some(-50.0), Some(f64::NAN), Some(f64::NEG_INFINITY)] {
            let expected = [(GREEN, 50), (BLUE, 50)];
            assert_eq!(after(nothing, half, whole), expected, "{nothing:?}");
            assert_eq!(after(half, half, nothing), [(BLUE, 100)], "{nothing:?}");
        }
        assert_eq!(after(half, half, Some(0.0)), [(BLUE, 100)]);
        let most = Some(150.0);
        assert_eq!(after(most, most, whole), [(RED, 75), (GREEN, 25)]);
        assert_eq!(after(Some(f64::INFINITY), half, whole), [(RED, 100)]);
    }

    #[test]
    fn a_sensor_that_is_absent_hides_only_its_part() {
        let mut bar = empty([10, 20], [100, 8], "");
        let mut snapshot = both(30.0, 20.0);
        snapshot.groups[0].sensors.remove(0);
        show(&mut *bar, &snapshot);
        assert_eq!(runs(&*bar), [(GREEN, 20), (BLUE, 80)]);
    }

    #[test]
    fn a_lost_total_empties_the_bar_at_once() {
        let mut bar = empty([10, 20], [100, 8], "total = \"a/total\"");
        show(&mut *bar, &both(30.0, 20.0));
        let now = Instant::now();
        bar.set_values(&reading(Some(30.0), Some(20.0), None), now);
        assert!(bar.advance(now).is_some());
        assert_eq!(bar.moving_since(), None);
        assert_eq!(runs(&*bar), [(BLUE, 100)]);
    }

    #[test]
    fn quarter_turns_equal_the_other_direction() {
        let more = "gap = 3\nradius = 4";
        for (step, direction) in DIRECTIONS.iter().enumerate() {
            for (quarters, degrees) in [(1, 90), (2, 180), (3, 270)] {
                let turned = format!("{more}\ndirection = \"{direction}\"\nrotation = {degrees}");
                let turned = bar([30, 40], [61, 10], [30.0, 25.0], &turned);
                let (at, size) = if quarters == 2 {
                    ([30, 40], [61, 10])
                } else {
                    ([56, 15], [10, 61])
                };
                let other = DIRECTIONS[(step + quarters) % 4];
                let upright = format!("{more}\ndirection = \"{other}\"");
                let upright = bar(at, size, [30.0, 25.0], &upright);
                assert!(
                    draw(&*turned, SCREEN) == draw(&*upright, SCREEN),
                    "{direction} turned by {degrees}"
                );
            }
        }
    }

    #[test]
    fn turned_parts_without_a_gap_have_no_seams() {
        let frame = draw(
            &*bar([10, 60], [100, 30], [30.0, 40.0], "rotation = 30"),
            SCREEN,
        );
        let around = (25..95).flat_map(|x| (45..105).map(move |y| (x, y)));
        let mut inside = 0;
        for (x, y) in around {
            // The place in the bar, from its center.
            let [dx, dy] = [f64::from(x) - 59.5, f64::from(y) - 74.5];
            let (sine, cosine) = 30_f64.to_radians().sin_cos();
            let [along, across] = [dx * cosine + dy * sine, dy * cosine - dx * sine];
            let sum: u16 = frame.pixel(x, y).into_iter().map(u16::from).sum();
            if along.abs() < 49.0 && across.abs() < 14.0 {
                inside += 1;
                assert!(sum.abs_diff(255) <= 2, "({x}, {y}): {sum}");
            }
            assert!(sum <= 257, "({x}, {y}): {sum}");
        }
        assert!(inside > 1000, "{inside}");
    }

    #[test]
    fn invisible_parts_leave_no_traces() {
        for look in LOOKS {
            for (values, absent) in [
                ([0.0, 60.0], 0),
                ([60.0, 0.0], 1),
                ([60.0, 40.0], 2),
                ([100.0, 40.0], 1),
            ] {
                let frame = draw(&*bar([20, 60], [80, 14], values, look), SCREEN);
                let mut pixels = (0..SCREEN.height)
                    .flat_map(|y| (0..SCREEN.width).map(move |x| (x, y)))
                    .map(|(x, y)| frame.pixel(x, y));
                assert!(pixels.clone().any(|pixel| pixel != BLACK), "{look}");
                assert!(
                    pixels.all(|pixel| pixel[absent] == 0),
                    "{look} at {values:?}"
                );
            }
        }
    }

    /// Around a bar of 40x24 at `[40, 54]`.
    const AROUND: Rect = Rect {
        x: 36,
        y: 42,
        width: 48,
        height: 48,
    };

    /// `before` and `after` show `AROUND`, `area` is on the screen.
    fn assert_reported(before: &Frame, after: &Frame, area: Option<Rect>, name: &str) {
        for (x, y) in (0..AROUND.height).flat_map(|y| (0..AROUND.width).map(move |x| (x, y))) {
            let [column, row] = [x + AROUND.x, y + AROUND.y];
            let is_reported = area.is_some_and(|area| {
                (area.x..area.x + area.width).contains(&column)
                    && (area.y..area.y + area.height).contains(&row)
            });
            assert!(
                is_reported || before.pixel(x, y) == after.pixel(x, y),
                "{name}: ({column}, {row})"
            );
        }
    }

    /// Larger steps hide an area that is slightly too small, as it is rounded out to whole pixels.
    #[test]
    fn steps_of_one_pixel_are_reported() {
        for look in ["", "radius = 3", "gap = 2\nradius = 3"] {
            for rotation in [30, -7, 45, 90] {
                let more = format!("{look}\nrotation = {rotation}");
                let mut moved = empty([40, 54], [40, 24], &more);
                let mut before = draw(&*moved, AROUND);
                for step in (0..=40).chain((0..40).rev()) {
                    // The boundary between the parts moves alone, then the one before the rest.
                    for pixels in [[step, 10], [step, 11]] {
                        let [x, y] = pixels.map(|pixels| 2.5 * f64::from(pixels));
                        let area = show(&mut *moved, &both(x, y));
                        let after = draw(&*moved, AROUND);
                        assert_reported(&before, &after, area, &format!("{more} at {pixels:?}"));
                        before = after;
                    }
                }
            }
        }
    }

    /// Goes through whole animations and through a change in the middle of one.
    #[test]
    fn every_step_reports_what_it_changes() {
        // Growing together, one growing while the other shrinks, from and to nothing, too much.
        const VALUES: [[f64; 2]; 10] = [
            [30.0, 20.0],
            [60.0, 20.0],
            [20.0, 70.0],
            [70.0, 5.0],
            [0.0, 50.0],
            [5.0, 95.0],
            [90.0, 60.0],
            [2.0, 3.0],
            [2.0, 60.0],
            [0.0, 0.0],
        ];
        const FRAMES: u32 = 20;
        for (i, look) in LOOKS.iter().enumerate() {
            for direction in [DIRECTIONS[i % 4], DIRECTIONS[(i + 1) % 4]] {
                let more = format!("{look}\ndirection = \"{direction}\"");
                let mut moved = empty([40, 54], [40, 24], &more);
                let mut before = draw(&*moved, AROUND);
                let mut now = Instant::now();
                for (step, [x, y]) in VALUES.into_iter().chain(VALUES).enumerate() {
                    moved.set_values(&both(x, y), now);
                    // In the second round new values come before the old ones are reached.
                    let frames = if step < VALUES.len() { FRAMES } else { 5 };
                    for _ in 0..frames {
                        now += ANIMATION / FRAMES;
                        let area = moved.advance(now);
                        let after = draw(&*moved, AROUND);
                        assert_reported(&before, &after, area, &format!("{more} at step {step}"));
                        before = after;
                    }
                    if step < VALUES.len() {
                        assert_eq!(moved.moving_since(), None);
                        let fresh = bar([40, 54], [40, 24], [x, y], &more);
                        assert!(before == draw(&*fresh, AROUND), "{more} at step {step}");
                    }
                }
            }
        }
    }

    #[test]
    fn a_stacked_bar_leaves_no_marks() {
        for look in &LOOKS[1..4] {
            let elements = format!(
                "[[element]]\ntype = \"rectangle\"\nat = [5, 5]\nsize = [110, 140]\n\
                 radius = 20\ncolor = \"#336699\"\n\
                 [[element]]\ntype = \"stacked_bar\"\nat = [20, 60]\nsize = [80, 14]\n\
                 parts = [{{ sensor = \"a/x\", color = \"#ff000080\" }}, \
                 {{ sensor = \"a/x\", color = \"#00ff0080\" }}]\n{look}"
            );
            assert_leaves_no_marks(&elements, &[0.0, 40.0, 10.0, 90.0, 0.0, 30.0]);
        }
    }

    #[test]
    fn ends_that_stay_are_not_reported() {
        let area = |x, width| {
            Some(Rect {
                x,
                y: 20,
                width,
                height: 8,
            })
        };
        let mut bar = bar([10, 20], [100, 8], [30.0, 20.0], "radius = 2");
        assert_eq!(show(&mut *bar, &both(30.0, 40.0)), area(58, 24));
        assert_eq!(show(&mut *bar, &both(40.0, 30.0)), area(38, 14));
        assert_eq!(show(&mut *bar, &both(50.0, 30.0)), area(48, 44));
        assert_eq!(show(&mut *bar, &both(50.0, 30.0)), None);
    }

    #[test]
    fn all_parts_arrive_together() {
        let mut bar = empty([10, 20], [100, 8], "");
        let start = Instant::now();
        bar.set_values(&both(40.0, 40.0), start);
        assert_eq!(bar.moving_since(), Some(start));
        bar.advance(start + ANIMATION / 2);
        // An eighth of the way is left.
        assert_eq!(runs(&*bar), [(RED, 35), (GREEN, 35), (BLUE, 30)]);
        bar.set_values(&both(10.0, 40.0), start + ANIMATION / 2);
        bar.advance(start + ANIMATION / 2);
        assert_eq!(runs(&*bar), [(RED, 35), (GREEN, 35), (BLUE, 30)]);
        bar.advance(start + ANIMATION * 2);
        assert_eq!(runs(&*bar), [(RED, 10), (GREEN, 40), (BLUE, 50)]);
    }

    #[test]
    fn handles_have_the_radius_of_the_part_in_their_corner() {
        let more = "radius = 6\ndirection = \"left\"";
        let corners = bar([10, 20], [100, 40], [4.0, 20.0], more).corners();
        let found: Vec<_> = corners.iter().map(|c| (c.at, c.inward, c.radius)).collect();
        let expected = [
            ([10.0, 20.0], [1.0, 1.0], 6.0),
            ([110.0, 20.0], [-1.0, 1.0], 2.0),
            ([110.0, 60.0], [-1.0, -1.0], 2.0),
            ([10.0, 60.0], [1.0, -1.0], 6.0),
        ];
        assert_eq!(found, expected);
    }

    #[test]
    fn parts_equal_the_whole() {
        for look in LOOKS {
            let bar = bar([-20, 70], [110, 25], [40.0, 30.0], look);
            assert_parts_equal_the_whole(&*bar, look);
        }
    }

    #[test]
    fn extremes_do_not_panic() {
        let part = Rect {
            x: 0,
            y: 0,
            width: 8,
            height: 8,
        };
        for size in [[1, 1], [2, 1], [1, 65535], [65535, 1], [65535, 65535]] {
            for at in [[i32::MIN, i32::MAX], [i32::MAX, i32::MIN], [0, 0]] {
                for direction in DIRECTIONS {
                    for rotation in [0, 45] {
                        let more = format!(
                            "gap = 100\nradius = 1000\ndirection = \"{direction}\"\n\
                             rotation = {rotation}"
                        );
                        let mut bar = empty(at, size, &more);
                        assert!(bar.bounds().is_some() && bar.selection().is_some());
                        for values in [[30.0, 30.0], [f64::MAX, f64::MAX], [0.0, 0.0]] {
                            show(&mut *bar, &both(values[0], values[1]));
                            draw(&*bar, part);
                        }
                    }
                }
            }
        }
    }
}
