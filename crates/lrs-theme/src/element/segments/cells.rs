//! Where the cells are. Points are along and across the direction of growth, from the start of the box.

use crate::element::shapes::to_segment;

pub(super) struct Shape {
    pub count: u16,
    pub gap: f64,
    pub radius: f64,
    /// Degrees.
    pub tilt: f64,
}

pub(super) struct Cells {
    count: u16,
    gap: f64,
    radius: f64,
    thickness: f64,
    /// How far a cell leans along the box for each pixel across it.
    slope: f64,
    cosine: f64,
    lean: f64,
    room: f64,
    is_sharp: bool,
}

impl Cells {
    /// `is_straight`: the sides of the box lie on whole pixels.
    pub fn new([length, thickness]: [f64; 2], shape: &Shape, is_straight: bool) -> Self {
        let count = f64::from(shape.count);
        let slope = shape.tilt.to_radians().tan();
        let lean = (slope.abs() * thickness).min(length / 2.0);
        let slope = (lean / thickness).copysign(slope);
        let length = length - lean;
        let gaps = count - 1.0;
        let gap = if gaps > 0.0 {
            shape.gap.min(((length - count) / gaps).floor().max(0.0))
        } else {
            0.0
        };
        let room = length - gap * gaps;
        Self {
            count: shape.count,
            gap,
            radius: shape.radius,
            thickness,
            slope,
            cosine: 1.0 / slope.hypot(1.0),
            lean,
            room,
            is_sharp: is_straight && slope == 0.0 && room >= count,
        }
    }

    /// The length of all cells without the gaps.
    pub fn room(&self) -> f64 {
        self.room
    }

    /// Where a cell starts, counted without the gaps. The one after the last is the end of the room.
    pub fn edge(&self, cell: u16) -> f64 {
        let edge = self.room * (f64::from(cell) / f64::from(self.count));
        if self.is_sharp { edge.round() } else { edge }
    }

    fn span(&self, cell: u16) -> [f64; 2] {
        let before = self.lean / 2.0 + self.gap * f64::from(cell);
        [cell, cell + 1].map(|edge| before + self.edge(edge))
    }

    /// The place along the box as if the cells had no tilt.
    fn straighten(&self, [along, across]: [f64; 2]) -> f64 {
        along + self.slope * (across - self.thickness / 2.0)
    }

    /// The nearest cell, and its neighbor on the side of the point.
    pub fn near(&self, point: [f64; 2]) -> (u16, Option<u16>) {
        let along = self.straighten(point);
        let last = self.count - 1;
        let pitch = self.room / f64::from(self.count) + self.gap;
        let place = (along - self.lean / 2.0 + self.gap / 2.0) / pitch;
        let mut cell = (place.max(0.0) as u16).min(last);
        // Edges on whole pixels are up to half a pixel away from where `pitch` expects them.
        let middle = |cell: u16| (self.span(cell)[1] + self.span(cell + 1)[0]) / 2.0;
        if cell > 0 && along < middle(cell - 1) {
            cell -= 1;
        } else if cell < last && along > middle(cell) {
            cell += 1;
        }
        let [from, to] = self.span(cell);
        let neighbor = if along < (from + to) / 2.0 {
            cell.checked_sub(1)
        } else {
            (cell < last).then_some(cell + 1)
        };
        (cell, neighbor)
    }

    fn radius(&self, cell: u16) -> f64 {
        let [from, to] = self.span(cell);
        let shorter = ((to - from) * self.cosine).min(self.thickness);
        self.radius.min(shorter / 2.0)
    }

    /// The distance to the outline of a cell, negative inside.
    pub fn to_edge(&self, cell: u16, point: [f64; 2]) -> f32 {
        let [from, to] = self.span(cell);
        let along = self.straighten(point) - (from + to) / 2.0;
        let across = point[1] - self.thickness / 2.0;
        let radius = self.radius(cell);
        // The cell is a smaller sharp one with a rim as wide as the radius.
        let side = (to - from) / 2.0 - radius / self.cosine;
        let end = self.thickness / 2.0 - radius;
        let to_lines = ((along.abs() - side) * self.cosine).max(across.abs() - end);
        if radius == 0.0 || to_lines <= 0.0 {
            return (to_lines - radius) as f32;
        }
        let place = |along: f64, across: f64| [(along - self.slope * across) as f32, across as f32];
        let corners = [
            place(-side, -end),
            place(side, -end),
            place(side, end),
            place(-side, end),
        ];
        let point = place(along, across);
        let distance = (0..4)
            .map(|i| to_segment(point, corners[i], corners[(i + 1) % 4]))
            .fold(f32::INFINITY, f32::min);
        distance - radius as f32
    }

    /// How deep a point lies in the filled part of a cell, negative beyond its end. `filled` counts
    /// without the gaps.
    pub fn to_filled(&self, cell: u16, point: [f64; 2], filled: f64) -> f32 {
        // The end of an empty or a full cell would be smoothed along its outline.
        if filled <= self.edge(cell) {
            f32::NEG_INFINITY
        } else if filled >= self.edge(cell + 1) {
            f32::INFINITY
        } else {
            let end = self.span(cell)[0] + filled - self.edge(cell);
            ((end - self.straighten(point)) * self.cosine) as f32
        }
    }

    /// The part of the box, along it, that changes when the filled part grows or shrinks between two
    /// lengths.
    pub fn reach(&self, from: f64, to: f64) -> [f64; 2] {
        let cells = 0..self.count;
        let first = cells.clone().rfind(|&cell| self.edge(cell) <= from);
        let last = cells.clone().find(|&cell| self.edge(cell + 1) >= to);
        let place = |cell: u16, filled: f64| self.span(cell)[0] + filled - self.edge(cell);
        let margin = self.lean / 2.0 + 0.5 / self.cosine;
        [
            place(first.unwrap_or(0), from) - margin,
            place(last.unwrap_or(self.count - 1), to) + margin,
        ]
    }

    /// Of the first cell: the sharp corner, the way to the center of its rounding, and the radius.
    pub fn corners(&self) -> [([f64; 2], [f64; 2], f64); 4] {
        let [from, to] = self.span(0);
        let half = self.thickness / 2.0;
        [
            (from, -1.0, -1.0),
            (to, 1.0, -1.0),
            (to, 1.0, 1.0),
            (from, -1.0, 1.0),
        ]
        .map(|(along, side, end)| {
            let at = [along - self.slope * end * half, half + end * half];
            let inward = [self.slope * end - side / self.cosine, -end];
            (at, inward, self.radius(0))
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cells(size: [f64; 2], count: u16, gap: f64, radius: f64, tilt: f64) -> Cells {
        let shape = Shape {
            count,
            gap,
            radius,
            tilt,
        };
        Cells::new(size, &shape, true)
    }

    #[test]
    fn straight_cells_lie_on_whole_pixels() {
        let cells = cells([100.0, 20.0], 7, 3.0, 0.0, 0.0);
        let spans: Vec<_> = (0..7).map(|cell| cells.span(cell)).collect();
        assert_eq!((spans[0][0], spans[6][1]), (0.0, 100.0));
        for [from, to] in &spans {
            assert_eq!((from.fract(), to.fract()), (0.0, 0.0));
            // 82 pixels for 7 cells.
            assert!([11.0, 12.0].contains(&(to - from)), "{from} to {to}");
        }
        assert!(spans.windows(2).all(|pair| pair[1][0] - pair[0][1] == 3.0));
    }

    #[test]
    fn tilted_cells_stay_in_the_box() {
        for tilt in [-45.0, -20.0, 20.0, 45.0] {
            let cells = cells([100.0, 20.0], 5, 4.0, 0.0, tilt);
            let along = |cell: u16| {
                let ends = cells
                    .span(cell)
                    .map(|s| [-10.0, 10.0].map(|w| s - cells.slope * w));
                let ends = ends.concat();
                [
                    ends.iter().copied().fold(f64::INFINITY, f64::min),
                    ends.iter().copied().fold(f64::NEG_INFINITY, f64::max),
                ]
            };
            assert!(along(0)[0].abs() < 1e-9, "{tilt}: {:?}", along(0));
            assert!((along(4)[1] - 100.0).abs() < 1e-9, "{tilt}: {:?}", along(4));
        }
    }

    #[test]
    fn what_does_not_fit_is_reduced() {
        let crowded = cells([10.0, 20.0], 6, 50.0, 0.0, 0.0);
        assert_eq!(crowded.gap, 0.0);
        for cell in 0..6 {
            let [from, to] = crowded.span(cell);
            assert!(to - from >= 1.0, "{cell}: {from} to {to}");
        }
        assert!(cells([20.0, 200.0], 3, 0.0, 0.0, 45.0).room() >= 10.0);
        assert_eq!(cells([100.0, 20.0], 10, 0.0, 1000.0, 0.0).radius(0), 5.0);
        assert_eq!(cells([100.0, 6.0], 10, 0.0, 1000.0, 0.0).radius(0), 3.0);
    }

    #[test]
    fn a_fill_skips_gaps() {
        let cells = cells([100.0, 20.0], 5, 5.0, 0.0, 0.0);
        let edge = cells.edge(1);
        // The smooth edges reach half a pixel further.
        assert_eq!(cells.reach(0.0, edge), [-0.5, cells.span(0)[1] + 0.5]);
        let [from, to] = cells.span(1);
        assert_eq!(cells.reach(edge, cells.edge(2)), [from - 0.5, to + 0.5]);
    }
}
