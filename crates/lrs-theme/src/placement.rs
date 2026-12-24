//! The place of a turned box on the screen, shared by every kind that can be turned.

use lrs_lcd::{Rect, Size};

use crate::element::{Area, Selection, relative};
use crate::frame::{Frame, clip};

/// A turn around `[0, 0]`, in degrees clockwise on the screen.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Turn {
    sine: f64,
    cosine: f64,
}

impl Turn {
    pub fn new(degrees: f64) -> Self {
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
        Self { sine, cosine }
    }

    /// 0, 360 and -360.
    pub fn is_upright(&self) -> bool {
        self.sine == 0.0 && self.cosine == 1.0
    }

    pub fn apply(&self, [x, y]: [f64; 2]) -> [f64; 2] {
        [
            self.cosine * x - self.sine * y,
            self.sine * x + self.cosine * y,
        ]
    }
}

/// The place of a box on the screen, turned around its center.
pub(crate) struct Placement {
    center: [f64; 2],
    turn: Turn,
    size: [f64; 2],
}

impl Placement {
    pub fn new(at: [i32; 2], size: Size, degrees: f64) -> Self {
        let turn = Turn::new(degrees);
        // On its side, a box with an odd sum of sides would have its edges in the middle of pixels.
        let is_odd = (u32::from(size.width) + u32::from(size.height)) % 2 == 1;
        let nudge = if turn.sine.abs() == 1.0 && is_odd {
            0.5
        } else {
            0.0
        };
        let size = [f64::from(size.width), f64::from(size.height)];
        let center = [0, 1].map(|i| f64::from(at[i]) + size[i] / 2.0 + nudge);
        Self { center, turn, size }
    }

    pub fn is_upright(&self) -> bool {
        self.turn.is_upright()
    }

    /// Distance from a point of the box to its edge, negative inside.
    pub fn to_edge(&self, [x, y]: [f64; 2]) -> f32 {
        let [width, height] = self.size;
        (-x).max(x - width).max(-y).max(y - height) as f32
    }

    pub fn turn(&self, direction: [f64; 2]) -> [f64; 2] {
        self.turn.apply(direction)
    }

    /// From the screen to the box, both in pixels.
    pub fn to_box(&self, x: f64, y: f64) -> [f64; 2] {
        let [dx, dy] = [x - self.center[0], y - self.center[1]];
        let Turn { sine, cosine } = self.turn;
        let [width, height] = self.size;
        [
            cosine * dx + sine * dy + width / 2.0,
            -sine * dx + cosine * dy + height / 2.0,
        ]
    }

    pub fn to_screen(&self, point: [f64; 2]) -> [f64; 2] {
        let turned = self.turn([0, 1].map(|i| point[i] - self.size[i] / 2.0));
        [0, 1].map(|i| self.center[i] + turned[i])
    }

    /// The smallest upright box of whole pixels around the part of the box between two points.
    pub fn around(&self, from: [f64; 2], to: [f64; 2]) -> Area {
        let center = self.to_screen([0, 1].map(|i| (from[i] + to[i]) / 2.0));
        let [width, height] = [0, 1].map(|i| (to[i] - from[i]).abs());
        let (sine, cosine) = (self.turn.sine.abs(), self.turn.cosine.abs());
        let reach = [
            (width * cosine + height * sine) / 2.0,
            (width * sine + height * cosine) / 2.0,
        ];
        let first = [0, 1].map(|i| (center[i] - reach[i]).floor());
        let side = |i: usize| {
            let end = (center[i] + reach[i]).ceil();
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

    /// The smallest upright box of whole pixels around the whole turned one.
    pub fn bounds(&self) -> Area {
        self.around([0.0, 0.0], self.size)
    }

    pub fn selection(&self) -> Selection {
        let [width, height] = self.size;
        let corners = [[0.0, 0.0], [width, 0.0], [width, height], [0.0, height]];
        Selection {
            corners: corners.map(|corner| self.to_screen(corner)),
            pivot: self.center,
        }
    }

    /// Blends into `target`, a frame of just `area`, what `color` gives for the centers of pixels in
    /// the box.
    pub fn draw(&self, target: &mut Frame, area: Rect, color: impl Fn([f64; 2]) -> [u8; 4]) {
        let bounds = self.bounds();
        let [x, y] = relative(bounds.at, area);
        let size = target.size();
        for row in clip(y, bounds.size.height, size.height) {
            for column in clip(x, bounds.size.width, size.width) {
                let point = self.to_box(
                    f64::from(area.x) + column as f64 + 0.5,
                    f64::from(area.y) + row as f64 + 0.5,
                );
                target.blend(column as i32, row as i32, color(point));
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use lrs_lcd::Size;

    use super::*;
    use crate::element::Area;

    const SIZE: Size = Size {
        width: 40,
        height: 10,
    };

    fn placed(degrees: f64) -> Placement {
        Placement::new([10, 20], SIZE, degrees)
    }

    #[test]
    fn a_selection_turns_with_its_box() {
        for (degrees, corners) in [
            (
                0.0,
                [[10.0, 20.0], [50.0, 20.0], [50.0, 30.0], [10.0, 30.0]],
            ),
            (90.0, [[35.0, 5.0], [35.0, 45.0], [25.0, 45.0], [25.0, 5.0]]),
        ] {
            let selection = placed(degrees).selection();
            assert_eq!(selection.corners, corners, "{degrees}");
            assert_eq!(selection.pivot, [30.0, 25.0], "{degrees}");
        }
    }

    #[test]
    fn a_part_of_the_box_has_its_own_bounds() {
        let size = Size {
            width: 10,
            height: 10,
        };
        for (degrees, at) in [(0.0, [10, 20]), (90.0, [25, 5])] {
            let part = placed(degrees).around([0.0, 0.0], [10.0, 10.0]);
            assert_eq!(part, Area { at, size }, "{degrees}");
        }
    }

    #[test]
    fn full_turns_are_upright() {
        for degrees in [0.0, 360.0, -360.0] {
            assert!(placed(degrees).is_upright(), "{degrees}");
        }
        for degrees in [90.0, -90.0, 180.0, 0.5] {
            assert!(!placed(degrees).is_upright(), "{degrees}");
        }
    }

    #[test]
    fn the_distance_to_the_edge_is_negative_inside() {
        for (point, distance) in [
            ([20.0, 5.0], -5.0),
            ([1.0, 5.0], -1.0),
            ([20.0, 9.0], -1.0),
            ([40.0, 5.0], 0.0),
            ([-3.0, 5.0], 3.0),
            ([43.0, 14.0], 4.0),
        ] {
            assert_eq!(placed(30.0).to_edge(point), distance, "{point:?}");
        }
    }
}
