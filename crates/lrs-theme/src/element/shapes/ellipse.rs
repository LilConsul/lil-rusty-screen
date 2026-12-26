use lrs_lcd::Size;

use super::{AT, BORDER, BORDER_WIDTH, Outline, ROTATION, SHAPES, SIZE, fill, shape};
use crate::assets::Assets;
use crate::element::{Element, ElementKind, Values};
use crate::smooth::{Edges, Paint};
use crate::theme::ThemeError;

pub(in crate::element) const KIND: ElementKind = ElementKind {
    key: "ellipse",
    name: "Ellipse",
    properties: &[
        AT,
        SIZE,
        fill(r##""#46a0ff""##),
        BORDER,
        BORDER_WIDTH,
        ROTATION,
    ],
    build,
    check: None,
    group: Some(&SHAPES),
};

pub(super) struct Ellipse {
    /// Half of each side of the box.
    radii: [f32; 2],
    border_width: f32,
}

impl Ellipse {
    pub(super) fn new(size: Size, border_width: f32) -> Self {
        Self {
            radii: [size.width, size.height].map(|side| f32::from(side) / 2.0),
            border_width,
        }
    }
}

fn build(
    values: &Values,
    _assets: &mut Assets,
    screen: Size,
) -> Result<Box<dyn Element>, ThemeError> {
    let paint = Paint {
        color: values.color("color"),
        border: values.color("border"),
    };
    let outline = Ellipse::new(values.size("size"), values.number("border_width") as f32);
    Ok(shape(values, paint, outline, screen))
}

/// An approximation of the distance to an ellipse around zero, close only near its edge.
fn distance([a, b]: [f32; 2], [x, y]: [f32; 2]) -> f32 {
    let k1 = (x / a).hypot(y / b);
    let k2 = (x / (a * a)).hypot(y / (b * b));
    if k2 == 0.0 {
        -a.min(b)
    } else {
        k1 * (k1 - 1.0) / k2
    }
}

impl Outline for Ellipse {
    fn edges(&self, x: f32, y: f32) -> Edges {
        let [a, b] = self.radii;
        let point = [x - a, y - b];
        let inside = self.radii.map(|radius| radius - self.border_width);
        // Not `outer + border_width`: the distance is only good near the edge it was measured to.
        let inner = if inside.iter().all(|&radius| radius > 0.0) {
            distance(inside, point)
        } else {
            f32::INFINITY
        };
        Edges {
            outer: distance(self.radii, point),
            inner,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::super::tests::{BLACK, white};
    use crate::element::tests::{SCREEN, build, draw};

    #[test]
    fn an_ellipse_touches_its_box() {
        let frame = draw(&*white("ellipse", [60, 40], ""), SCREEN);
        for (x, y) in [(40, 10), (40, 49), (10, 30), (69, 30), (40, 30)] {
            assert!(frame.pixel(x, y) != BLACK, "({x}, {y})");
        }
        for (x, y) in [(10, 10), (69, 10), (10, 49), (69, 49)] {
            assert_eq!(frame.pixel(x, y), BLACK, "({x}, {y})");
        }
    }

    #[test]
    fn an_ellipse_keeps_its_border() {
        let ellipse = |border_width: u32| {
            let element = build(&format!(
                "type = \"ellipse\"\nat = [10, 10]\nsize = [60, 40]\ncolor = \"#ff0000\"\n\
                 border = \"#0000ff\"\nborder_width = {border_width}"
            ));
            draw(&*element, SCREEN)
        };
        let frame = ellipse(6);
        for x in 11..=14 {
            assert_eq!(frame.pixel(x, 30), [0, 0, 255], "{x}");
        }
        for x in [17, 40] {
            assert_eq!(frame.pixel(x, 30), [255, 0, 0], "{x}");
        }

        let frame = ellipse(50);
        assert_eq!(frame.pixel(40, 30), [0, 0, 255]);
        for y in 0..SCREEN.height {
            for x in 0..SCREEN.width {
                assert_eq!(frame.pixel(x, y)[0], 0, "({x}, {y})");
            }
        }
    }
}
