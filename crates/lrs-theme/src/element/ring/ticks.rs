//! Ticks along an arc.

use super::arc::{Arc, box_around};
use crate::element::{Control, Lowest, Property, Role, Values};
use crate::placement::Turn;

pub(super) const TICKS: Property = count("ticks", "Ticks");

pub(super) const LONG_EVERY: Property = count("long_every", "Long tick every");

pub(super) const TICK_LENGTH: Property = number(
    "tick_length",
    "Tick length",
    Lowest::Above(0.0),
    1000.0,
    "5",
);

pub(super) const TICK_WIDTH: Property =
    number("tick_width", "Tick width", Lowest::Above(0.0), 100.0, "1.5");

pub(super) const TICK_GAP: Property = number(
    "tick_gap",
    "Tick gap",
    Lowest::AtLeast(-4096.0),
    4096.0,
    "4",
);

pub(super) const TICK_COLOR: Property = Property {
    key: "tick_color",
    name: "Tick color",
    control: Control::Color,
    role: Role::Plain,
    default: Some(r##""#8a93a8""##),
    initial: None,
};

const fn count(key: &'static str, name: &'static str) -> Property {
    Property {
        key,
        name,
        control: Control::Count { at_most: 360 },
        role: Role::Plain,
        default: Some("0"),
        initial: None,
    }
}

const fn number(
    key: &'static str,
    name: &'static str,
    lowest: Lowest,
    at_most: f64,
    default: &'static str,
) -> Property {
    Property {
        key,
        name,
        control: Control::Number { lowest, at_most },
        role: Role::Plain,
        default: Some(default),
        initial: None,
    }
}

pub(super) struct Ticks {
    arc: Arc,
    /// Into how many parts they divide the arc.
    parts: u32,
    long_every: u32,
    length: f64,
    width: f64,
    /// Where they begin, from the center. They grow toward it.
    far: f64,
}

impl Ticks {
    /// `None` if there is nothing to draw.
    pub fn new(values: &Values, arc: &Arc) -> Option<Self> {
        let parts = values.count(TICKS.key);
        let far = (arc.inner - values.number(TICK_GAP.key)).min(arc.outer);
        (parts > 0 && far > 0.0).then(|| Self {
            arc: arc.clone(),
            parts,
            long_every: values.count(LONG_EVERY.key),
            length: values.number(TICK_LENGTH.key),
            width: values.number(TICK_WIDTH.key),
            far,
        })
    }

    /// How much of a pixel around `point` they cover, from 0 to 1.
    pub fn opacity(&self, point: [f64; 2]) -> f32 {
        let (from_center, angle) = self.arc.locate(point);
        let before = (angle / self.arc.sweep() * f64::from(self.parts)).floor();
        // Of all ticks, only the two around the point can be near enough to matter.
        let distance = [before, before + 1.0]
            .map(|tick| {
                let tick = tick.clamp(0.0, self.parts.into()) as u32;
                let (sine, cosine) = (angle - self.angle(tick)).to_radians().sin_cos();
                let (along, across) = (from_center * cosine, from_center * sine);
                (across.abs() - self.half_width())
                    .max(along - self.far)
                    .max(self.near(tick) - along)
            })
            .into_iter()
            .fold(f64::INFINITY, f64::min);
        ((0.5 - distance).clamp(0.0, 1.0) * self.width.min(1.0)) as f32
    }

    /// The box around all of them: left, top, right, bottom.
    pub fn around(&self) -> [f64; 4] {
        let [x, y] = self.arc.center;
        let half = self.half_width();
        box_around((0..=self.parts).flat_map(|tick| {
            let turn = Turn::new(self.arc.on_screen(self.angle(tick)));
            let (near, far) = (self.near(tick), self.far);
            [[-half, near], [half, near], [-half, far], [half, far]].map(|[across, along]| {
                let [dx, dy] = turn.apply([across, -along]);
                [x + dx, y + dy]
            })
        }))
    }

    fn angle(&self, tick: u32) -> f64 {
        self.arc.sweep() * f64::from(tick) / f64::from(self.parts)
    }

    /// Where a tick ends, from the center.
    fn near(&self, tick: u32) -> f64 {
        // In a full circle the last tick is the first one again.
        let tick = if self.arc.is_circle() {
            tick % self.parts
        } else {
            tick
        };
        let is_long = self.long_every > 0 && tick.is_multiple_of(self.long_every);
        let length = if is_long {
            2.0 * self.length
        } else {
            self.length
        };
        (self.far - length).max(0.0)
    }

    /// Thinner ones are drawn as wide as a pixel, but fainter.
    fn half_width(&self) -> f64 {
        self.width.max(1.0) / 2.0
    }
}

#[cfg(test)]
mod tests {
    use lrs_lcd::Rect;

    use crate::element::Element;
    use crate::element::tests::{SCREEN, assert_leaves_no_marks, build, draw, show};
    use crate::frame::Frame;

    const ARC: [i32; 2] = [-135, 135];
    const CIRCLE: [i32; 2] = [0, 360];
    const BLUE: [u8; 3] = [0, 0, 255];
    const BLACK: [u8; 3] = [0; 3];
    const SEGMENTS: &str = "tick_gap = -10\ntick_length = 10\ntick_width = 4\n\
                            tick_color = \"#000000\"";

    /// An empty ring around (60, 60) on a blue track, 10 thick, with an outer radius of 50.
    fn ring([start, end]: [i32; 2], more: &str) -> Box<dyn Element> {
        build(&format!(
            "type = \"ring\"\nsensor = \"a/x\"\nat = [10, 10]\ndiameter = 100\nthickness = 10\n\
             start = {start}\nend = {end}\ncolor = \"#ff0000\"\ntrack = \"#0000ff\"\n{more}"
        ))
    }

    fn picture(angles: [i32; 2], more: &str) -> Frame {
        let more = format!("tick_color = \"#ffffff\"\n{more}");
        draw(&*ring(angles, &more), SCREEN)
    }

    /// How often the pixels go from dark to light on a round trip `radius` from the center.
    fn count(frame: &Frame, radius: f64) -> usize {
        let is_light = |step: u32| {
            let (sine, cosine) = (f64::from(step) / 10.0).to_radians().sin_cos();
            let [x, y] = [60.0 + radius * sine, 60.0 - radius * cosine];
            frame.pixel(x as u16, y as u16)[1] > 60
        };
        (0..3600)
            .filter(|&step| is_light(step + 1) && !is_light(step))
            .count()
    }

    #[test]
    fn an_arc_has_one_tick_more_than_parts() {
        for (angles, ticks, expected) in [
            (ARC, 10, 11),
            ([135, -135], 10, 11),
            (CIRCLE, 10, 10),
            (ARC, 0, 0),
            (CIRCLE, 0, 0),
        ] {
            let frame = picture(angles, &format!("ticks = {ticks}"));
            assert_eq!(count(&frame, 33.5), expected, "{angles:?}, {ticks} parts");
        }
    }

    #[test]
    fn long_ticks_come_at_even_steps() {
        for (angles, long, all) in [(ARC, 5, 21), (CIRCLE, 4, 20)] {
            let frame = picture(angles, "ticks = 20\nlong_every = 5");
            assert_eq!(count(&frame, 28.5), long, "{angles:?}");
            assert_eq!(count(&frame, 33.5), all, "{angles:?}");
        }
    }

    #[test]
    fn ticks_stand_at_their_angles() {
        let frame = picture([-90, 90], "ticks = 2");
        for (x, y) in [(60, 26), (26, 60), (93, 60)] {
            let [red, green, blue] = frame.pixel(x, y);
            assert!(red > 100 && red == green && red == blue, "({x}, {y})");
        }
        assert_eq!(frame.pixel(40, 40), BLACK);
    }

    #[test]
    fn a_negative_gap_puts_ticks_on_the_arc() {
        let frame = draw(&*ring(ARC, &format!("ticks = 2\n{SEGMENTS}")), SCREEN);
        assert_eq!(frame.pixel(60, 15), BLACK);
        assert_eq!(frame.pixel(15, 45), BLUE);

        let frame = picture(ARC, "ticks = 20\ntick_width = 4\ntick_gap = -4096");
        for (x, y) in (0..SCREEN.height).flat_map(|y| (0..SCREEN.width).map(move |x| (x, y))) {
            let [dx, dy] = [x, y].map(|v| f64::from(v) + 0.5 - 60.0);
            if dx.hypot(dy) > 51.0 {
                assert_eq!(frame.pixel(x, y), BLACK, "({x}, {y})");
            }
        }
    }

    #[test]
    fn segments_stay_clean() {
        let values = [0.0, 90.0, 10.0, 100.0, 40.0];
        let more = format!("radius = 5\nticks = 20\n{SEGMENTS}");
        assert_leaves_no_marks(
            &format!(
                "[[element]]\ntype = \"ring\"\nsensor = \"a/x\"\nat = [10, 10]\ndiameter = 100\n\
                 thickness = 10\nstart = -135\nend = 135\ncolor = \"#ff0000\"\n\
                 track = \"#0000ff\"\n{more}"
            ),
            &values,
        );
        let mut ring = ring(ARC, &more);
        for value in values {
            show(&mut *ring, value);
            let frame = draw(&*ring, SCREEN);
            for (x, y) in (10..20).flat_map(|y| [(59, y), (60, y)]) {
                assert_eq!(frame.pixel(x, y), BLACK, "({x}, {y}) at {value}");
            }
        }
    }

    #[test]
    fn a_tick_at_an_end_is_whole() {
        let ring = ring([-90, 90], "ticks = 2\ntick_width = 4");
        let bounds = ring.bounds().unwrap();
        assert_eq!(bounds.at, [10, 10]);
        assert_eq!([bounds.size.width, bounds.size.height], [100, 52]);
        assert_ne!(draw(&*ring, SCREEN).pixel(26, 61), BLACK);
    }

    #[test]
    fn ticks_of_extreme_sizes_do_not_panic() {
        let part = Rect {
            x: 0,
            y: 0,
            width: 8,
            height: 8,
        };
        for diameter in [1, 4096] {
            for gap in [-4096, 4096] {
                for (length, width) in [(0.01, 0.01), (1000.0, 100.0)] {
                    for at in [[0, 0], [i32::MIN, i32::MAX], [-2048, -2048]] {
                        let ring = build(&format!(
                            "type = \"ring\"\nsensor = \"a/x\"\nat = {at:?}\n\
                             diameter = {diameter}\nthickness = 1\ncolor = \"#ffffff\"\n\
                             ticks = 360\nlong_every = 360\ntick_gap = {gap}\n\
                             tick_length = {length}\ntick_width = {width}"
                        ));
                        assert!(ring.bounds().is_some());
                        draw(&*ring, part);
                    }
                }
            }
        }
    }
}
