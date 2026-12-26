use std::time::Instant;

use lrs_lcd::{Rect, Size};
use lrs_sensors::Snapshot;

use super::meter::{
    COLOR, DIRECTION, Direction, METERS, Meter, RANGE, SENSOR, TRACK, TRAIL, TRAIL_DELAY,
    TRAIL_FALL_COLOR, TRAIL_RISE_COLOR, TRAIL_THRESHOLD,
};
use super::property::ROTATION;
use super::{
    Area, Control, Element, ElementKind, Property, Role, Selection, Values, on_screen, relative,
};
use crate::assets::Assets;
use crate::frame::Frame;
use crate::placement::Placement;
use crate::smooth::Paint;
use crate::theme::ThemeError;

pub(super) const KIND: ElementKind = ElementKind {
    key: "bar",
    name: "Bar",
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
    check: None,
    group: Some(&METERS),
};

struct Bar {
    meter: Meter,
    at: [i32; 2],
    size: Size,
    color: [u8; 4],
    track: [u8; 4],
    direction: Direction,
    placement: Placement,
    screen: Size,
}

impl Bar {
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

    /// How deep a point of the box lies in a filled part, negative beyond its end.
    fn depth(&self, [x, y]: [f64; 2], filled: u16) -> f32 {
        let Size { width, height } = self.size;
        let filled = f64::from(filled);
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
    let direction = Direction::read(values);
    let length = match direction {
        Direction::Right | Direction::Left => size.width,
        Direction::Up | Direction::Down => size.height,
    };
    Ok(Box::new(Bar {
        meter: Meter::new(values, length).with_trail(values),
        at,
        size,
        color: values.color("color"),
        track: values.color("track"),
        direction,
        placement: Placement::new(at, size, values.number("rotation")),
        screen,
    }))
}

impl Element for Bar {
    fn set_values(&mut self, snapshot: &Snapshot, now: Instant) {
        self.meter.set_values(snapshot, now);
    }

    fn advance(&mut self, now: Instant) -> Option<Rect> {
        let [from, to] = self.meter.advance(now)?;
        let (at, size) = if self.placement.is_upright() {
            self.strip(from, to)
        } else {
            let area = self.turned_change(from, to);
            (area.at, area.size)
        };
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
        if self.placement.is_upright() {
            let [x, y] = relative(self.at, area);
            target.fill(x, y, self.size, self.track);
            let filled = self.meter.filled();
            let (end, trail) = self.meter.trail();
            for (from, to, color) in [(0, filled, self.color), (filled, end, trail)] {
                let (at, size) = self.strip(from, to);
                let [x, y] = relative(at, area);
                target.fill(x, y, size, color);
            }
            return;
        }
        // The filled part is painted as a border around the track that is left.
        let paint = Paint {
            color: self.track,
            border: self.color,
        };
        self.placement.draw(target, area, |point| {
            let outer = self.placement.to_edge(point);
            self.meter
                .color(&paint, outer, |filled| self.depth(point, filled))
        });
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
        assert_trails_are_clean, build, draw, show,
    };
    use crate::scene::tests::fonts;
    use crate::theme::Theme;
    use crate::{ANIMATION, Scene};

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

    fn reading(value: f64) -> Snapshot {
        let mut group = Group::new("a", GroupKind::Cpu, "A");
        group.number("x", "x", Kind::Load, Some(value));
        Snapshot {
            groups: vec![group],
            diagnostics: vec![],
        }
    }

    #[test]
    fn trails_are_clean() {
        let around = Rect {
            x: 25,
            y: 45,
            width: 70,
            height: 70,
        };
        for degrees in [0, 30, 90] {
            for direction in DIRECTIONS {
                let toml = format!(
                    "type = \"bar\"\nsensor = \"a/x\"\nat = [35, 65]\nsize = [50, 30]\n\
                     color = \"#ff0000\"\ntrack = \"#0000ff\"\ndirection = \"{direction}\"\n\
                     rotation = {degrees}"
                );
                assert_trails_are_clean(&toml, around);
            }
        }
    }

    #[test]
    fn trails_leave_no_marks() {
        for degrees in [0, 30] {
            let elements = format!(
                "[[element]]\ntype = \"rectangle\"\nat = [5, 5]\nsize = [110, 140]\n\
                 radius = 20\ncolor = \"#336699\"\n\
                 [[element]]\ntype = \"bar\"\nsensor = \"a/x\"\nat = [20, 60]\n\
                 size = [80, 14]\ncolor = \"#ff000080\"\ntrack = \"#22273480\"\n\
                 rotation = {degrees}\ntrail = \"both\"\ntrail_rise_color = \"#ffff0080\""
            );
            let values = [0.0, 90.0, 10.0, 100.0, 0.0, 40.0];
            assert_no_marks_after(&elements, &values, Duration::from_secs(1));
        }
    }

    #[test]
    fn a_trail_does_not_shine_through() {
        for degrees in [0, 30] {
            let look = format!("color = \"#ff000080\"\nrotation = {degrees}");
            let toml = |more: &str| {
                format!(
                    "type = \"bar\"\nsensor = \"a/x\"\nat = [20, 60]\nsize = [80, 14]\n\
                     track = \"#0000ff\"\n{look}\n{more}"
                )
            };
            let mut plain = build(&toml(""));
            show(&mut *plain, 30.0);
            let mut trailing = build(&toml("trail = \"both\""));
            show(&mut *trailing, 90.0);
            show(&mut *trailing, 30.0);
            assert!(trailing.next_change().is_some());
            // 10 pixels from the start, and 40, which is in the trail.
            let (sine, cosine) = f64::from(degrees).to_radians().sin_cos();
            let [filled, trail] = [-30.0, 0.0].map(|along| {
                let [x, y] = [60.0 + along * cosine, 67.0 + along * sine];
                [&plain, &trailing].map(|bar| draw(&**bar, SCREEN).pixel(x as u16, y as u16))
            });
            assert_eq!(filled[0], filled[1], "{degrees}");
            assert_ne!(filled[0], [0, 0, 255], "{degrees}");
            assert_eq!(trail, [[0, 0, 255], [235, 238, 245]], "{degrees}");
        }
    }

    #[test]
    fn a_waiting_trail_sends_nothing() {
        let toml = "name = \"T\"\nsize = [120, 160]\nbackground = \"#000000\"\n\
                    [[element]]\ntype = \"bar\"\nsensor = \"a/x\"\nat = [10, 20]\n\
                    size = [100, 10]\ncolor = \"#ff0000\"\ntrail = \"both\"\ntrail_delay = 2";
        let theme = Theme::parse(toml, Path::new(""), &fonts()).unwrap();
        let info = Info {
            size: theme.size,
            format: PixelFormat::Rgb565,
            update: Update::Rects {
                command_cost: 11,
                max_pixels: 1000,
                needs_neighbors: false,
            },
        };
        let mut scene = Scene::new(theme, info).unwrap();
        let start = Instant::now();
        scene.set_values(&reading(80.0), start);
        scene.render(start);
        let change = start + ANIMATION;
        scene.render(change);
        scene.set_values(&reading(30.0), change);

        let mut sent = Vec::new();
        let mut pixels = 0;
        while let Some(now) = scene.next_frame() {
            let patches = scene.render(now);
            pixels += patches
                .iter()
                .map(|patch| patch.rgb.len() / 3)
                .sum::<usize>();
            if !patches.is_empty() {
                sent.push((now - change).as_millis());
            }
        }
        let is_quiet = |millis: &u128| !(400..2000).contains(millis);
        assert!(sent.iter().all(is_quiet), "{sent:?}");
        assert!(*sent.last().unwrap() > 2000, "{sent:?}");
        // The lost piece once in the color of the trail and once in that of the background.
        assert_eq!(pixels, 2 * 50 * 10);
    }
}
