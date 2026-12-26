//! Shapes. Each one only measures the distance to its outline; turning and coloring are shared.

pub(super) mod ellipse;
pub(super) mod line;
pub(super) mod rectangle;
pub(super) mod triangle;

use std::ops::Range;

use lrs_lcd::{Rect, Size};

use super::property::ROTATION;
use super::{
    Area, Control, Corner, Element, KindGroup, Lowest, Property, Role, Selection, Values,
    on_screen, relative,
};
use crate::frame::{Frame, clip};
use crate::placement::Placement;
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

trait Outline: Send {
    /// `x` and `y` are from the top left of the box before turning. A turned shape also asks about
    /// points well outside the box, up to the corners of its bounds.
    fn edges(&self, x: f32, y: f32) -> Edges;

    /// Relative to the box.
    fn corners(&self) -> Vec<Corner> {
        Vec::new()
    }
}

/// The distance from a point to the segment between two others, which may be the same point.
pub(super) fn to_segment([x, y]: [f32; 2], from: [f32; 2], to: [f32; 2]) -> f32 {
    let [dx, dy] = [to[0] - from[0], to[1] - from[1]];
    let (px, py) = (x - from[0], y - from[1]);
    let length_squared = dx * dx + dy * dy;
    let along = if length_squared > 0.0 {
        ((px * dx + py * dy) / length_squared).clamp(0.0, 1.0)
    } else {
        0.0
    };
    (px - dx * along).hypot(py - dy * along)
}

struct Shape<O> {
    placement: Placement,
    paint: Paint,
    outline: O,
    /// The first row of the screen that it covers, and for each row from there the columns with nothing
    /// but the fill color. Measuring every pixel of a large card would be most of the work of a frame.
    solid: (u16, Vec<Range<u16>>),
}

/// Places `outline` as the values of `at`, `size` and `rotation` say.
fn shape(
    values: &Values,
    paint: Paint,
    outline: impl Outline + 'static,
    screen: Size,
) -> Box<dyn Element> {
    let (at, size) = (values.position("at"), values.size("size"));
    let mut shape = Shape {
        placement: Placement::new(at, size, values.number("rotation")),
        paint,
        outline,
        solid: (0, Vec::new()),
    };
    shape.solid = shape.solid(screen);
    Box::new(shape)
}

impl<O: Outline> Shape<O> {
    /// The color far from the outline.
    fn inside(&self) -> [u8; 4] {
        match self.paint.color {
            [.., 0] => [0; 4],
            color => color,
        }
    }

    fn color(&self, x: u16, y: u16) -> [u8; 4] {
        let [u, v] = self
            .placement
            .to_box(f64::from(x) + 0.5, f64::from(y) + 0.5);
        self.paint.at(self.outline.edges(u as f32, v as f32))
    }

    fn solid(&self, screen: Size) -> (u16, Vec<Range<u16>>) {
        let Area { at, size } = self.placement.bounds();
        let Some(visible) = on_screen(at, size, screen) else {
            return (0, Vec::new());
        };
        let row = |y| {
            let mut columns = visible.x..visible.x + visible.width;
            let is_solid = |&x: &u16| self.color(x, y) == self.inside();
            let start = columns.find(is_solid).unwrap_or(columns.end);
            start..columns.find(|x| !is_solid(x)).unwrap_or(columns.end)
        };
        let rows = visible.y..visible.y + visible.height;
        (visible.y, rows.map(row).collect())
    }
}

impl<O: Outline> Element for Shape<O> {
    fn bounds(&self) -> Option<Area> {
        Some(self.placement.bounds())
    }

    fn draw(&self, target: &mut Frame, area: Rect) {
        let Area { at, size } = self.placement.bounds();
        let [x, y] = relative(at, area);
        let columns = clip(x, size.width, area.width);
        let (first, solid) = &self.solid;
        for row in clip(y, size.height, area.height) {
            let screen_row = area.y + row as u16;
            let solid = screen_row
                .checked_sub(*first)
                .and_then(|row| solid.get(usize::from(row)));
            let inside = |x: u16| {
                let column = usize::from(x.saturating_sub(area.x));
                column.clamp(columns.start, columns.end)
            };
            let solid = solid.map_or(columns.end..columns.end, |solid| {
                inside(solid.start)..inside(solid.end)
            });
            for column in (columns.start..solid.start).chain(solid.end..columns.end) {
                let color = self.color(area.x + column as u16, screen_row);
                target.blend(column as i32, row as i32, color);
            }
            target.blend_row(solid, row, self.inside());
        }
    }

    fn selection(&self) -> Option<Selection> {
        Some(self.placement.selection())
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
    use lrs_lcd::Size;

    use super::ellipse::Ellipse;
    use super::line::Line;
    use super::rectangle::Rectangle;
    use super::triangle::Triangle;
    use super::*;
    use crate::element::tests::{
        assert_leaves_no_marks, assert_parts_equal_the_whole, build, draw,
    };

    pub(super) const BLACK: [u8; 3] = [0; 3];

    /// A white shape at `[10, 10]`.
    pub(super) fn white(kind: &str, size: [u16; 2], more: &str) -> Box<dyn Element> {
        build(&format!(
            "type = \"{kind}\"\nat = [10, 10]\nsize = {size:?}\ncolor = \"#ffffff\"\n{more}"
        ))
    }

    /// One of each shape, upright and turned, reaching outside the screen.
    const SAMPLES: &[&str] = &[
        "type = \"rectangle\"\nat = [-7, 100]\nsize = [90, 90]\nradius = [30, 5, 60, 0]\n\
         color = \"#46a0ff80\"\nborder = \"#ff0000\"\nborder_width = 3",
        "type = \"rectangle\"\nat = [-7, 100]\nsize = [90, 90]\nradius = [30, 5, 60, 0]\n\
         color = \"#46a0ff80\"\nborder = \"#ff0000\"\nborder_width = 3\nrotation = 30",
        "type = \"ellipse\"\nat = [-7, 100]\nsize = [60, 60]\ncolor = \"#46a0ff80\"\n\
         border = \"#ff0000\"\nborder_width = 3",
        "type = \"ellipse\"\nat = [30, 50]\nsize = [120, 12]\ncolor = \"#46a0ff\"\nrotation = 30",
        "type = \"ellipse\"\nat = [-3, -2]\nsize = [9, 5]\ncolor = \"#46a0ff\"\n\
         border = \"#ff0000\"\nrotation = 45",
        "type = \"line\"\nat = [-7, 100]\nsize = [90, 90]\ncolor = \"#46a0ff80\"",
        "type = \"line\"\nat = [50, -10]\nsize = [90, 40]\ncolor = \"#46a0ff\"\nthickness = 7\n\
         direction = \"up\"\nrotation = 7",
        "type = \"triangle\"\nat = [-7, 100]\nsize = [90, 90]\ncolor = \"#46a0ff80\"\n\
         border = \"#ff0000\"\nborder_width = 3",
        "type = \"triangle\"\nat = [70, -10]\nsize = [60, 40]\ncolor = \"#46a0ff\"\n\
         direction = \"right\"\nradius = 6\nrotation = 7",
        "type = \"triangle\"\nat = [-20, 20]\nsize = [60, 40]\ncolor = \"#46a0ff\"\n\
         direction = \"down\"\nradius = 1000\nrotation = 30",
        "type = \"triangle\"\nat = [90, 130]\nsize = [60, 40]\ncolor = \"#46a0ff\"\n\
         direction = \"left\"\nradius = 6\nborder = \"#ff0000\"",
    ];

    fn outlines() -> Vec<(Size, Box<dyn Outline>)> {
        let size = Size {
            width: 60,
            height: 40,
        };
        let radii = [[0.0; 4], [12.0; 4], [40.0, 0.0, 40.0, 0.0], [1000.0; 4]];
        let mut outlines: Vec<(Size, Box<dyn Outline>)> = Vec::new();
        for radii in radii {
            outlines.push((size, Box::new(Rectangle::new(size, radii, 2.0))));
        }
        for [width, height] in [[60, 60], [120, 12], [9, 5]] {
            let size = Size { width, height };
            outlines.push((size, Box::new(Ellipse::new(size, 2.0))));
        }
        for thickness in [2.0, 7.0] {
            for direction in ["down", "up"] {
                outlines.push((size, Box::new(Line::new(size, thickness, direction))));
            }
        }
        for radius in [0.0, 6.0, 1000.0] {
            for direction in ["up", "right", "down", "left"] {
                let triangle = Triangle::new(size, direction, radius, 2.0);
                outlines.push((size, Box::new(triangle)));
            }
        }
        outlines
    }

    #[test]
    fn parts_equal_the_whole() {
        for toml in SAMPLES {
            assert_parts_equal_the_whole(&*build(toml), toml);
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
                        let center = outer(x + 0.5, y + 0.5);
                        // Far from the edge the corners tell enough, at a fraction of the time.
                        let points: &[f64] = if center.abs() > 2.0 {
                            &[0.0, 1.0]
                        } else {
                            &offsets
                        };
                        let mut inside = 0_u32;
                        for &down in points {
                            for &right in points {
                                inside += u32::from(outer(x + right, y + down) < 0.0);
                            }
                        }
                        let share = inside as f32 / (points.len() * points.len()) as f32;
                        let opacity = (0.5 - center).clamp(0.0, 1.0);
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
        let kinds = [
            ("rectangle", "radius = 1000", 4),
            ("ellipse", "border_width = 100", 0),
            ("line", "thickness = 100", 0),
            ("triangle", "radius = 1000", 3),
        ];
        for (kind, more, corners) in kinds {
            for size in [1, 65535] {
                for [x, y] in [[i32::MIN, i32::MAX], [i32::MAX, i32::MIN], [0, 0]] {
                    for rotation in [0, 45] {
                        let element = build(&format!(
                            "type = \"{kind}\"\nat = [{x}, {y}]\nsize = [{size}, {size}]\n\
                             color = \"#ffffff\"\n{more}\nrotation = {rotation}"
                        ));
                        assert!(element.bounds().is_some());
                        assert_eq!(element.corners().len(), corners);
                        draw(&*element, part);
                    }
                }
            }
        }
    }

    #[test]
    fn a_bar_moves_over_a_card_without_seams() {
        let elements = "[[element]]\ntype = \"rectangle\"\nat = [10, 20]\nsize = [100, 100]\n\
            radius = 20\ncolor = \"#222734\"\nborder = \"#46a0ff\"\nrotation = 5\n\
            [[element]]\ntype = \"bar\"\nsensor = \"a/x\"\nat = [5, 22]\nsize = [110, 12]\n\
            color = \"#ff000080\"\n";
        assert_leaves_no_marks(elements, &[20.0, 80.0]);
    }
}
