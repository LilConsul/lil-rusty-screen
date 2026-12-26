use lrs_lcd::Size;

use super::{
    AT, BORDER, BORDER_WIDTH, MAX_RADIUS, Outline, ROTATION, SHAPES, SIZE, fill, shape, to_segment,
};
use crate::assets::Assets;
use crate::element::{Control, Corner, Element, ElementKind, Lowest, Property, Role, Values};
use crate::smooth::{Edges, Paint};
use crate::theme::ThemeError;

pub(in crate::element) const KIND: ElementKind = ElementKind {
    key: "triangle",
    name: "Triangle",
    properties: &[
        AT,
        SIZE,
        fill(r##""#46a0ff""##),
        Property {
            key: "direction",
            name: "Direction",
            control: Control::Choice(&[
                ("up", "Up"),
                ("right", "Right"),
                ("down", "Down"),
                ("left", "Left"),
            ]),
            role: Role::Plain,
            default: Some(r#""up""#),
            initial: None,
        },
        Property {
            key: "radius",
            name: "Corners",
            control: Control::Number {
                lowest: Lowest::AtLeast(0.0),
                at_most: MAX_RADIUS,
            },
            role: Role::Round,
            default: Some("0"),
            initial: None,
        },
        BORDER,
        BORDER_WIDTH,
        ROTATION,
    ],
    build,
    check: None,
    group: Some(&SHAPES),
};

/// A rounded triangle is a smaller sharp one, grown by the radius.
pub(super) struct Triangle {
    shrunk: [[f32; 2]; 3],
    corners: [Corner; 3],
    radius: f32,
    border_width: f32,
}

impl Triangle {
    pub(super) fn new(size: Size, direction: &str, radius: f64, border_width: f32) -> Self {
        let [width, height] = [size.width, size.height].map(f64::from);
        // The two ends of the base, then the tip.
        let points = match direction {
            "up" => [[0.0, height], [width, height], [width / 2.0, 0.0]],
            "right" => [[0.0, 0.0], [0.0, height], [width, height / 2.0]],
            "down" => [[0.0, 0.0], [width, 0.0], [width / 2.0, height]],
            _ => [[width, 0.0], [width, height], [0.0, height / 2.0]],
        };
        let between = |a: [f64; 2], b: [f64; 2]| (b[0] - a[0]).hypot(b[1] - a[1]);
        let [a, b, c] = points;
        let opposite = [between(b, c), between(c, a), between(a, b)];
        let perimeter: f64 = opposite.iter().sum();
        // The center and radius of the inscribed circle, which is as round as it gets.
        let center =
            [0, 1].map(|i| (0..3).map(|k| opposite[k] * points[k][i]).sum::<f64>() / perimeter);
        let inscribed = width * height / perimeter;
        let radius = radius.min(inscribed);
        let kept = 1.0 - radius / inscribed;
        Self {
            shrunk: points
                .map(|point| [0, 1].map(|i| (center[i] + (point[i] - center[i]) * kept) as f32)),
            corners: points.map(|at| Corner {
                at,
                inward: [0, 1].map(|i| (center[i] - at[i]) / inscribed),
                radius,
            }),
            radius: radius as f32,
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
    let outline = Triangle::new(
        values.size("size"),
        values.choice("direction"),
        values.number("radius"),
        values.number("border_width") as f32,
    );
    Ok(shape(values, paint, outline, screen))
}

impl Outline for Triangle {
    fn edges(&self, x: f32, y: f32) -> Edges {
        let mut nearest = f32::INFINITY;
        let mut sides = [0.0; 3];
        for (i, side) in sides.iter_mut().enumerate() {
            let [from, to] = [self.shrunk[i], self.shrunk[(i + 1) % 3]];
            // Fully rounded, the sharp triangle is a point, and no side of it is inside.
            nearest = nearest.min(to_segment([x, y], from, to));
            *side = (to[0] - from[0]) * (y - from[1]) - (to[1] - from[1]) * (x - from[0]);
        }
        let is_inside = sides.iter().all(|&s| s > 0.0) || sides.iter().all(|&s| s < 0.0);
        let outer = if is_inside { -nearest } else { nearest } - self.radius;
        Edges {
            outer,
            inner: outer + self.border_width,
        }
    }

    fn corners(&self) -> Vec<Corner> {
        self.corners.to_vec()
    }
}

#[cfg(test)]
mod tests {
    use super::super::tests::{BLACK, white};
    use super::Corner;
    use crate::element::tests::{SCREEN, draw};
    use crate::frame::Frame;

    fn pointing(direction: &str, more: &str) -> Frame {
        let more = format!("direction = \"{direction}\"\n{more}");
        draw(&*white("triangle", [40, 40], &more), SCREEN)
    }

    #[test]
    fn a_triangle_points_in_its_direction() {
        // Lit: the middle of the base and the tip. Dark: the corners beside the tip.
        for (direction, lit, dark) in [
            ("up", [(30, 47), (30, 14)], [(12, 12), (47, 12)]),
            ("right", [(12, 30), (45, 30)], [(47, 12), (47, 47)]),
            ("down", [(30, 12), (30, 45)], [(12, 47), (47, 47)]),
            ("left", [(47, 30), (14, 30)], [(12, 12), (12, 47)]),
        ] {
            let frame = pointing(direction, "");
            for (x, y) in lit {
                assert!(frame.pixel(x, y) != BLACK, "{direction} ({x}, {y})");
            }
            for (x, y) in dark {
                assert_eq!(frame.pixel(x, y), BLACK, "{direction} ({x}, {y})");
            }
        }

        let turned = pointing("up", "rotation = 90");
        let right = pointing("right", "");
        for y in 0..SCREEN.height {
            for x in 0..SCREEN.width {
                let [a, b] = [turned.pixel(x, y), right.pixel(x, y)];
                let is_same = (0..3).all(|i| a[i].abs_diff(b[i]) <= 1);
                assert!(is_same, "({x}, {y}): {a:?} and {b:?}");
            }
        }
    }

    /// The distance from `point` to the line through `from` and `to`.
    fn distance(point: [f64; 2], from: [f64; 2], to: [f64; 2]) -> f64 {
        let [dx, dy] = [to[0] - from[0], to[1] - from[1]];
        let cross = dx * (point[1] - from[1]) - dy * (point[0] - from[0]);
        cross.abs() / dx.hypot(dy)
    }

    fn center(corner: &Corner) -> [f64; 2] {
        [0, 1].map(|i| corner.at[i] + corner.inward[i] * corner.radius)
    }

    #[test]
    fn handles_stand_in_the_centers_of_the_rounding() {
        let corners = white("triangle", [60, 40], "radius = 6").corners();
        assert_eq!(corners.len(), 3);
        for i in 0..3 {
            let handle = center(&corners[i]);
            for other in [corners[(i + 1) % 3], corners[(i + 2) % 3]] {
                let distance = distance(handle, corners[i].at, other.at);
                assert!((distance - 6.0).abs() < 1e-3, "{i}: {distance}");
            }
        }

        let corners = white("triangle", [60, 40], "radius = 1000").corners();
        assert_eq!(corners.len(), 3);
        for corner in corners {
            assert!((corner.radius - 15.0).abs() < 1e-3, "{corner:?}");
            let [x, y] = center(&corner);
            assert!(
                (x - 40.0).abs() < 1e-3 && (y - 35.0).abs() < 1e-3,
                "{corner:?}"
            );
        }
    }
}
