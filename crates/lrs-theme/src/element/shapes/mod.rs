//! Shapes. Each one only measures the distance to its outline; turning and coloring are shared.

pub(super) mod rectangle;

use lrs_lcd::{Rect, Size};

use super::{Area, Control, Corner, Element, KindGroup, Lowest, Property, Role, Values, relative};
use crate::frame::{Frame, clip};
use crate::smooth::{Edges, Paint};

const SHAPES: KindGroup = KindGroup {
    key: "shapes",
    name: "Shapes",
};

const MAX_RADIUS: f64 = 1000.0;

const AT: Property = Property {
    key: "at",
    name: "Position",
    control: Control::Position,
    role: Role::Move,
    default: None,
    initial: Some("[20, 20]"),
};

const SIZE: Property = Property {
    key: "size",
    name: "Size",
    control: Control::Size,
    role: Role::Resize,
    default: None,
    initial: Some("[120, 80]"),
};

const fn fill(initial: &'static str) -> Property {
    Property {
        key: "color",
        name: "Color",
        control: Control::Color,
        role: Role::Plain,
        default: None,
        initial: Some(initial),
    }
}

const BORDER: Property = Property {
    key: "border",
    name: "Border",
    control: Control::Color,
    role: Role::Plain,
    default: Some(r##""#00000000""##),
    initial: None,
};

const BORDER_WIDTH: Property = Property {
    key: "border_width",
    name: "Border width",
    control: Control::Number {
        lowest: Lowest::Above(0.0),
        at_most: 100.0,
    },
    role: Role::Plain,
    default: Some("2"),
    initial: None,
};

const ROTATION: Property = Property {
    key: "rotation",
    name: "Rotation",
    control: Control::Number {
        lowest: Lowest::AtLeast(-360.0),
        at_most: 360.0,
    },
    role: Role::Rotate,
    default: Some("0"),
    initial: None,
};

trait Outline: Send {
    /// `x` and `y` are from the top left of the box before turning. A turned shape also asks about
    /// points well outside the box, up to the corners of its bounds.
    fn edges(&self, x: f32, y: f32) -> Edges;

    /// Relative to the box.
    fn corners(&self) -> Vec<Corner> {
        Vec::new()
    }
}

/// The place of a box on the screen, turned around its center.
struct Placement {
    center: [f64; 2],
    sine: f64,
    cosine: f64,
    size: [f64; 2],
}

impl Placement {
    fn new(at: [i32; 2], size: Size, degrees: f64) -> Self {
        // `sin_cos` is slightly off at quarter turns, which would blur straight edges.
        let (sine, cosine) = if degrees % 90.0 == 0.0 {
            match (degrees / 90.0).rem_euclid(4.0) as u8 {
                0 => (0.0, 1.0),
                1 => (1.0, 0.0),
                2 => (0.0, -1.0),
                _ => (-1.0, 0.0),
            }
        } else {
            degrees.to_radians().sin_cos()
        };
        // On its side, a box with an odd sum of sides would have its edges in the middle of pixels.
        let is_odd = (u32::from(size.width) + u32::from(size.height)) % 2 == 1;
        let nudge = if sine.abs() == 1.0 && is_odd {
            0.5
        } else {
            0.0
        };
        let size = [f64::from(size.width), f64::from(size.height)];
        let center = [0, 1].map(|i| f64::from(at[i]) + size[i] / 2.0 + nudge);
        Self {
            center,
            sine,
            cosine,
            size,
        }
    }

    fn turn(&self, [x, y]: [f64; 2]) -> [f64; 2] {
        [
            self.cosine * x - self.sine * y,
            self.sine * x + self.cosine * y,
        ]
    }

    /// From the screen to the box, both in pixels.
    fn to_box(&self, x: f64, y: f64) -> [f64; 2] {
        let [dx, dy] = [x - self.center[0], y - self.center[1]];
        let [width, height] = self.size;
        [
            self.cosine * dx + self.sine * dy + width / 2.0,
            -self.sine * dx + self.cosine * dy + height / 2.0,
        ]
    }

    fn to_screen(&self, point: [f64; 2]) -> [f64; 2] {
        let turned = self.turn([0, 1].map(|i| point[i] - self.size[i] / 2.0));
        [0, 1].map(|i| self.center[i] + turned[i])
    }

    /// The smallest upright box of whole pixels around the turned one.
    fn bounds(&self) -> Area {
        let [width, height] = self.size;
        let (sine, cosine) = (self.sine.abs(), self.cosine.abs());
        let reach = [
            (width * cosine + height * sine) / 2.0,
            (width * sine + height * cosine) / 2.0,
        ];
        let first = [0, 1].map(|i| (self.center[i] - reach[i]).floor());
        let side = |i: usize| {
            let end = (self.center[i] + reach[i]).ceil();
            (end - first[i]).min(f64::from(u16::MAX)) as u16
        };
        Area {
            at: first.map(|edge| edge as i32),
            size: Size {
                width: side(0),
                height: side(1),
            },
        }
    }
}

struct Shape<O> {
    placement: Placement,
    paint: Paint,
    outline: O,
}

/// Places `outline` as the values of `at`, `size` and `rotation` say.
fn shape(values: &Values, paint: Paint, outline: impl Outline + 'static) -> Box<dyn Element> {
    let (at, size) = (values.position("at"), values.size("size"));
    Box::new(Shape {
        placement: Placement::new(at, size, values.number("rotation")),
        paint,
        outline,
    })
}

impl<O: Outline> Element for Shape<O> {
    fn bounds(&self) -> Option<Area> {
        Some(self.placement.bounds())
    }

    fn draw(&self, target: &mut Frame, area: Rect) {
        let bounds = self.placement.bounds();
        let [x, y] = relative(bounds.at, area);
        let size = target.size();
        for row in clip(y, bounds.size.height, size.height) {
            for column in clip(x, bounds.size.width, size.width) {
                let [u, v] = self.placement.to_box(
                    f64::from(area.x) + column as f64 + 0.5,
                    f64::from(area.y) + row as f64 + 0.5,
                );
                let color = self.paint.at(self.outline.edges(u as f32, v as f32));
                target.blend(column as i32, row as i32, color);
            }
        }
    }

    fn corners(&self) -> Vec<Corner> {
        let place = |corner: Corner| Corner {
            at: self.placement.to_screen(corner.at),
            inward: self.placement.turn(corner.inward),
            ..corner
        };
        self.outline.corners().into_iter().map(place).collect()
    }
}

#[cfg(test)]
mod tests {
    use std::time::{Duration, Instant};

    use lrs_lcd::{Info, PixelFormat, Update};
    use lrs_sensors::{Group, GroupKind, Kind, Snapshot};

    use super::rectangle::Rectangle;
    use super::*;
    use crate::element::tests::build;
    use crate::scene::tests::fonts;
    use crate::theme::Theme;
    use crate::{ANIMATION, Scene};

    pub(super) const SCREEN: Rect = Rect {
        x: 0,
        y: 0,
        width: 120,
        height: 160,
    };

    /// Draws the part inside `area` on black.
    pub(super) fn draw(element: &dyn Element, area: Rect) -> Frame {
        let size = Size {
            width: area.width,
            height: area.height,
        };
        let mut frame = Frame::new(size, [0; 3]);
        element.draw(&mut frame, area);
        frame
    }

    /// One of each shape, upright and turned, reaching outside the screen.
    const SAMPLES: &[&str] = &[
        "type = \"rectangle\"\nat = [-7, 100]\nsize = [90, 90]\nradius = [30, 5, 60, 0]\n\
         color = \"#46a0ff80\"\nborder = \"#ff0000\"\nborder_width = 3",
        "type = \"rectangle\"\nat = [-7, 100]\nsize = [90, 90]\nradius = [30, 5, 60, 0]\n\
         color = \"#46a0ff80\"\nborder = \"#ff0000\"\nborder_width = 3\nrotation = 30",
    ];

    fn outlines() -> Vec<(Size, Box<dyn Outline>)> {
        let size = Size {
            width: 60,
            height: 40,
        };
        let radii = [[0.0; 4], [12.0; 4], [40.0, 0.0, 40.0, 0.0], [1000.0; 4]];
        radii
            .map(|radii| {
                let outline: Box<dyn Outline> = Box::new(Rectangle::new(size, radii, 2.0));
                (size, outline)
            })
            .into()
    }

    #[test]
    fn parts_equal_the_whole() {
        for toml in SAMPLES {
            let element = build(toml);
            let whole = draw(&*element, SCREEN);
            assert!(whole != Frame::new(whole.size(), [0; 3]), "{toml}");
            for y in (0..SCREEN.height).step_by(11) {
                for x in (0..SCREEN.width).step_by(7) {
                    let tile = Rect {
                        x,
                        y,
                        width: 7.min(SCREEN.width - x),
                        height: 11.min(SCREEN.height - y),
                    };
                    let part = draw(&*element, tile);
                    assert!(part == whole.crop(tile), "{toml} at ({x}, {y})");
                }
            }
        }
    }

    #[test]
    fn curves_are_close_to_the_exact_area() {
        const SAMPLES_PER_SIDE: usize = 16;
        let step = 1.0 / SAMPLES_PER_SIDE as f64;
        let offsets: [f64; SAMPLES_PER_SIDE] = std::array::from_fn(|i| (i as f64 + 0.5) * step);
        for (index, (size, outline)) in outlines().into_iter().enumerate() {
            for degrees in [0.0, 7.0, 30.0, 45.0] {
                let placement = Placement::new([0, 0], size, degrees);
                let outer = |x, y| {
                    let [x, y] = placement.to_box(x, y);
                    outline.edges(x as f32, y as f32).outer
                };
                let Area {
                    at: [left, top],
                    size,
                } = placement.bounds();
                let mut rough = 0;
                for y in top..top + i32::from(size.height) {
                    for x in left..left + i32::from(size.width) {
                        let (x, y) = (f64::from(x), f64::from(y));
                        let mut inside = 0_u32;
                        for &down in &offsets {
                            for &right in &offsets {
                                inside += u32::from(outer(x + right, y + down) < 0.0);
                            }
                        }
                        let share = inside as f32 * (step * step) as f32;
                        let opacity = (0.5 - outer(x + 0.5, y + 0.5)).clamp(0.0, 1.0);
                        let error = (opacity - share).abs();
                        let place = format!("outline {index}, {degrees} degrees, ({x}, {y})");
                        assert!(error <= 0.3, "{place}: off by {error}");
                        rough += u32::from(error > 0.1);
                    }
                }
                assert!(rough <= 4, "outline {index}, {degrees} degrees: {rough}");
            }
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
        for size in [1, 65535] {
            for [x, y] in [[i32::MIN, i32::MAX], [i32::MAX, i32::MIN], [0, 0]] {
                for rotation in [0, 45] {
                    let element = build(&format!(
                        "type = \"rectangle\"\nat = [{x}, {y}]\nsize = [{size}, {size}]\n\
                         color = \"#ffffff\"\nradius = 1000\nrotation = {rotation}"
                    ));
                    assert!(element.bounds().is_some());
                    assert_eq!(element.corners().len(), 4);
                    draw(&*element, part);
                }
            }
        }
    }

    fn snapshot(value: f64) -> Snapshot {
        let mut group = Group::new("a", GroupKind::Cpu, "A");
        group.number("x", "x", Kind::Load, Some(value));
        Snapshot {
            groups: vec![group],
            diagnostics: vec![],
        }
    }

    #[test]
    fn a_bar_moves_over_a_card_without_seams() {
        // The first bar keeps the card out of the background picture, so it is redrawn in pieces.
        let toml = "name = \"T\"\nsize = [120, 160]\nbackground = \"#000000\"\n\
            [[element]]\ntype = \"bar\"\nsensor = \"a/x\"\nat = [0, 150]\nsize = [100, 4]\n\
            color = \"#ffffff\"\n\
            [[element]]\ntype = \"rectangle\"\nat = [10, 20]\nsize = [100, 100]\nradius = 20\n\
            color = \"#222734\"\nborder = \"#46a0ff\"\nrotation = 5\n\
            [[element]]\ntype = \"bar\"\nsensor = \"a/x\"\nat = [5, 22]\nsize = [110, 12]\n\
            color = \"#ff000080\"\n";
        let scene = || {
            let theme = Theme::parse(toml, std::path::Path::new(""), &fonts()).unwrap();
            let info = Info {
                size: theme.size,
                format: PixelFormat::Rgb565,
                update: Update::Rects {
                    command_cost: 11,
                    max_pixels: 1000,
                },
            };
            Scene::new(theme, info).unwrap()
        };
        let mut moved = scene();
        let mut now = Instant::now();
        for value in [20.0, 80.0] {
            moved.set_values(&snapshot(value), now);
            let end = now + ANIMATION;
            while now < end {
                moved.render(now);
                now += Duration::from_millis(30);
            }
            moved.render(now);
        }
        assert_eq!(moved.next_frame(), None);

        let mut fresh = scene();
        fresh.set_values(&snapshot(80.0), now);
        fresh.render(now);
        fresh.invalidate();
        fresh.render(now + ANIMATION);
        assert!(moved.frame() == fresh.frame());
    }
}
