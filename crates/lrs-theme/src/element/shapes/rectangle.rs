use lrs_lcd::Size;

use super::{AT, BORDER, BORDER_WIDTH, MAX_RADIUS, Outline, ROTATION, SHAPES, SIZE, fill, shape};
use crate::assets::Assets;
use crate::element::{Control, Corner, Element, ElementKind, Property, Role, Values};
use crate::smooth::{Edges, Paint};
use crate::theme::ThemeError;

pub(in crate::element) const KIND: ElementKind = ElementKind {
    key: "rectangle",
    name: "Rectangle",
    properties: &[
        AT,
        SIZE,
        fill(r##""#222734""##),
        Property {
            key: "radius",
            name: "Corners",
            control: Control::Corners {
                at_most: MAX_RADIUS,
            },
            role: Role::Round,
            default: Some("0"),
            initial: Some("12"),
        },
        BORDER,
        BORDER_WIDTH,
        ROTATION,
    ],
    build,
    group: Some(&SHAPES),
};

/// Radii and corners go clockwise from the top left.
pub(super) struct Rectangle {
    size: Size,
    radii: [f64; 4],
    border_width: f32,
}

impl Rectangle {
    pub(super) fn new(size: Size, radii: [f64; 4], border_width: f32) -> Self {
        let [width, height] = [f64::from(size.width), f64::from(size.height)];
        let [top_left, top_right, bottom_right, bottom_left] = radii;
        // As in CSS, all radii shrink together until the two on every side fit it.
        let fit = [
            (width, top_left + top_right),
            (height, top_right + bottom_right),
            (width, bottom_right + bottom_left),
            (height, bottom_left + top_left),
        ]
        .into_iter()
        .filter(|&(_, sum)| sum > 0.0)
        .fold(1.0_f64, |fit, (side, sum)| fit.min(side / sum));
        Self {
            size,
            radii: radii.map(|radius| radius * fit),
            border_width,
        }
    }
}

fn build(
    values: &Values,
    _assets: &mut Assets,
    _screen: Size,
) -> Result<Box<dyn Element>, ThemeError> {
    let paint = Paint {
        color: values.color("color"),
        border: values.color("border"),
    };
    let outline = Rectangle::new(
        values.size("size"),
        values.corners("radius"),
        values.number("border_width") as f32,
    );
    Ok(shape(values, paint, outline))
}

impl Outline for Rectangle {
    fn edges(&self, x: f32, y: f32) -> Edges {
        let (left, top) = (x, y);
        let right = f32::from(self.size.width) - x;
        let bottom = f32::from(self.size.height) - y;
        let sides = [[left, top], [right, top], [right, bottom], [left, bottom]];
        let mut outer = -left.min(top).min(right).min(bottom);
        for ([u, v], radius) in sides.into_iter().zip(self.radii) {
            let radius = radius as f32;
            if u < radius && v < radius {
                // Large radii of opposite corners reach over the same pixels.
                outer = outer.max((radius - u).hypot(radius - v) - radius);
            }
        }
        Edges {
            outer,
            inner: outer + self.border_width,
        }
    }

    fn corners(&self) -> Vec<Corner> {
        let [width, height] = [f64::from(self.size.width), f64::from(self.size.height)];
        let corners = [
            ([0.0, 0.0], [1.0, 1.0]),
            ([width, 0.0], [-1.0, 1.0]),
            ([width, height], [-1.0, -1.0]),
            ([0.0, height], [1.0, -1.0]),
        ];
        corners
            .into_iter()
            .zip(self.radii)
            .map(|((at, inward), radius)| Corner { at, inward, radius })
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use lrs_lcd::{Rect, Size};

    use super::super::tests::{SCREEN, draw};
    use super::*;
    use crate::element::Area;
    use crate::element::tests::build;
    use crate::frame::Frame;

    const BLACK: [u8; 3] = [0; 3];
    const WHITE: [u8; 4] = [255; 4];

    fn rectangle(at: [i32; 2], size: [u16; 2], more: &str) -> Box<dyn Element> {
        build(&format!(
            "type = \"rectangle\"\nat = {at:?}\nsize = {size:?}\ncolor = \"#ffffff\"\n{more}"
        ))
    }

    fn filled(at: [i32; 2], [width, height]: [u16; 2], color: [u8; 4]) -> Frame {
        let screen = Size {
            width: SCREEN.width,
            height: SCREEN.height,
        };
        let mut frame = Frame::new(screen, BLACK);
        frame.fill(at[0], at[1], Size { width, height }, color);
        frame
    }

    #[test]
    fn a_sharp_rectangle_is_a_filled_box() {
        let element =
            build("type = \"rectangle\"\nat = [-5, 10]\nsize = [40, 30]\ncolor = \"#46a0ff80\"");
        let expected = filled([-5, 10], [40, 30], [70, 160, 255, 128]);
        assert!(draw(&*element, SCREEN) == expected);
    }

    #[test]
    fn each_corner_has_its_own_radius() {
        let corners = [(10, 10), (69, 10), (69, 49), (10, 49)];
        for (rounded, radius) in [
            "[20, 0, 0, 0]",
            "[0, 20, 0, 0]",
            "[0, 0, 20, 0]",
            "[0, 0, 0, 20]",
        ]
        .into_iter()
        .enumerate()
        {
            let element = rectangle([10, 10], [60, 40], &format!("radius = {radius}"));
            let frame = draw(&*element, SCREEN);
            for (corner, (x, y)) in corners.into_iter().enumerate() {
                let expected = if corner == rounded { BLACK } else { [255; 3] };
                assert_eq!(frame.pixel(x, y), expected, "{radius} ({x}, {y})");
            }
        }
    }

    #[test]
    fn radii_are_reduced_until_they_fit() {
        for (size, radius, expected) in [
            ([60, 40], "1000", [20.0; 4]),
            ([40, 60], "[30, 30, 0, 0]", [20.0, 20.0, 0.0, 0.0]),
            ([60, 40], "[40, 0, 40, 0]", [40.0, 0.0, 40.0, 0.0]),
        ] {
            let element = rectangle([0, 0], size, &format!("radius = {radius}"));
            let radii: Vec<f64> = element.corners().iter().map(|c| c.radius).collect();
            assert_eq!(radii, expected, "{radius}");
        }
    }

    #[test]
    fn handles_stand_in_the_centers_of_the_rounding() {
        let element = rectangle([5, 6], [100, 60], "radius = [10, 0, 20, 0]");
        let centers: Vec<[f64; 2]> = element
            .corners()
            .iter()
            .map(|c| [0, 1].map(|i| c.at[i] + c.inward[i] * c.radius))
            .collect();
        assert_eq!(
            centers,
            [[15.0, 16.0], [105.0, 6.0], [85.0, 46.0], [5.0, 66.0]]
        );
    }

    #[test]
    fn a_quarter_turn_stays_sharp() {
        let turned = |degrees: i32| {
            let element = rectangle([10, 20], [40, 11], &format!("rotation = {degrees}"));
            draw(&*element, SCREEN)
        };
        assert!(turned(90) == filled([25, 6], [11, 40], WHITE));
        for degrees in [0, 180, 360, -360] {
            assert!(
                turned(degrees) == filled([10, 20], [40, 11], WHITE),
                "{degrees}"
            );
        }
        assert!(turned(-90) == turned(270));
    }

    #[test]
    fn handles_turn_with_the_shape() {
        let element = rectangle([10, 20], [40, 20], "radius = 4\nrotation = 90");
        let expected = [
            ([40.0, 10.0], [-1.0, 1.0]),
            ([40.0, 50.0], [-1.0, -1.0]),
            ([20.0, 50.0], [1.0, -1.0]),
            ([20.0, 10.0], [1.0, 1.0]),
        ];
        let corners = element.corners();
        assert_eq!(corners.len(), 4);
        for (corner, (at, inward)) in corners.into_iter().zip(expected) {
            for i in 0..2 {
                assert!((corner.at[i] - at[i]).abs() < 1e-9, "{corner:?}");
                assert!((corner.inward[i] - inward[i]).abs() < 1e-9, "{corner:?}");
            }
        }
    }

    #[test]
    fn bounds_hold_a_turned_shape() {
        for (rotation, at, [width, height]) in [(90, [35, 45], [40, 30]), (45, [30, 35], [50, 50])]
        {
            let element = rectangle([40, 40], [30, 40], &format!("rotation = {rotation}"));
            let size = Size { width, height };
            assert_eq!(element.bounds(), Some(Area { at, size }), "{rotation}");

            let frame = draw(&*element, SCREEN);
            let columns = at[0]..at[0] + i32::from(width);
            let rows = at[1]..at[1] + i32::from(height);
            for y in 0..SCREEN.height {
                for x in 0..SCREEN.width {
                    let inside = columns.contains(&x.into()) && rows.contains(&y.into());
                    assert!(
                        inside || frame.pixel(x, y) == BLACK,
                        "{rotation} ({x}, {y})"
                    );
                }
            }
        }
    }

    #[test]
    fn a_thick_border_fills_the_shape() {
        let element = build(
            "type = \"rectangle\"\nat = [0, 0]\nsize = [20, 10]\ncolor = \"#ff0000\"\n\
             border = \"#0000ff\"\nborder_width = 50",
        );
        let area = Rect {
            x: 0,
            y: 0,
            width: 20,
            height: 10,
        };
        let frame = draw(&*element, area);
        assert_eq!(frame.pixel(10, 5), [0, 0, 255]);
        for y in 0..10 {
            for x in 0..20 {
                assert_eq!(frame.pixel(x, y)[0], 0, "({x}, {y})");
            }
        }
    }
}
