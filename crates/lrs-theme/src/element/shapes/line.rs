use lrs_lcd::Size;

use super::{AT, Outline, ROTATION, SHAPES, SIZE, fill, shape, to_segment};
use crate::assets::Assets;
use crate::element::{Control, Element, ElementKind, Lowest, Property, Role, Values};
use crate::smooth::{Edges, Paint};
use crate::theme::ThemeError;

pub(in crate::element) const KIND: ElementKind = ElementKind {
    key: "line",
    name: "Line",
    properties: &[
        AT,
        SIZE,
        fill(r##""#828ca0""##),
        Property {
            key: "thickness",
            name: "Thickness",
            control: Control::Number {
                lowest: Lowest::Above(0.0),
                at_most: 100.0,
            },
            role: Role::Plain,
            default: Some("2"),
            initial: None,
        },
        Property {
            key: "direction",
            name: "Direction",
            control: Control::Choice(&[("down", "Down"), ("up", "Up")]),
            role: Role::Plain,
            default: Some(r#""down""#),
            initial: None,
        },
        ROTATION,
    ],
    build,
    check: None,
    group: Some(&SHAPES),
};

/// A diagonal of the box with round ends that touch its sides.
pub(super) struct Line {
    start: [f32; 2],
    end: [f32; 2],
    half_width: f32,
}

impl Line {
    pub(super) fn new(size: Size, thickness: f32, direction: &str) -> Self {
        let [width, height] = [size.width, size.height].map(f32::from);
        // Under a pixel a line only gets fainter, which is up to its color.
        let half_width = thickness.clamp(1.0, width.min(height)) / 2.0;
        let (mut top, mut bottom) = (half_width, height - half_width);
        if direction == "up" {
            std::mem::swap(&mut top, &mut bottom);
        }
        Self {
            start: [half_width, top],
            end: [width - half_width, bottom],
            half_width,
        }
    }
}

fn build(
    values: &Values,
    _assets: &mut Assets,
    screen: Size,
) -> Result<Box<dyn Element>, ThemeError> {
    let thickness = values.number("thickness") as f32;
    let mut color = values.color("color");
    color[3] = (f32::from(color[3]) * thickness.min(1.0)).round() as u8;
    let paint = Paint {
        color,
        border: [0; 4],
    };
    let outline = Line::new(values.size("size"), thickness, values.choice("direction"));
    Ok(shape(values, paint, outline, screen))
}

impl Outline for Line {
    fn edges(&self, x: f32, y: f32) -> Edges {
        let outer = to_segment([x, y], self.start, self.end) - self.half_width;
        Edges {
            outer,
            inner: outer,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::super::tests::{BLACK, white};
    use crate::element::tests::{SCREEN, draw};

    #[test]
    fn a_flat_line_is_level() {
        let frame = draw(&*white("line", [100, 2], ""), SCREEN);
        for y in [10, 11] {
            for x in 11..=108 {
                assert_eq!(frame.pixel(x, y), [255; 3], "({x}, {y})");
            }
        }
    }

    #[test]
    fn a_line_goes_down_or_up() {
        let falling = [(12, 12), (67, 47)];
        let rising = [(67, 12), (12, 47)];
        for (direction, lit, dark) in [("down", falling, rising), ("up", rising, falling)] {
            let more = format!("thickness = 4\ndirection = \"{direction}\"");
            let frame = draw(&*white("line", [60, 40], &more), SCREEN);
            for (x, y) in lit {
                assert!(frame.pixel(x, y) != BLACK, "{direction} ({x}, {y})");
            }
            for (x, y) in dark {
                assert_eq!(frame.pixel(x, y), BLACK, "{direction} ({x}, {y})");
            }
        }
    }

    #[test]
    fn a_thin_line_is_faint() {
        let frame = draw(&*white("line", [100, 1], "thickness = 0.25"), SCREEN);
        assert_eq!(frame.pixel(60, 10), [64; 3]);
    }
}
