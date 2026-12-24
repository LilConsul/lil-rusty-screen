//! The geometry of an arc. Angles without another word are in degrees from its start, in the direction
//! in which its value grows.

use crate::element::Corner;
use crate::placement::Turn;

#[derive(Clone)]
pub(super) struct Arc {
    pub center: [f64; 2],
    pub outer: f64,
    /// 0 for a slice, which has no hole.
    pub inner: f64,
    /// Clockwise from the top.
    start: f64,
    sweep: f64,
    is_clockwise: bool,
    radius: f64,
}

/// Of the rounding at an end, already reduced to what fits.
struct Radii {
    outer: f64,
    inner: f64,
}

impl Arc {
    pub fn new(
        center: [f64; 2],
        outer: f64,
        thickness: f64,
        [start, end]: [f64; 2],
        radius: f64,
    ) -> Self {
        Self {
            center,
            outer,
            inner: (outer - thickness).max(0.0),
            start,
            sweep: (end - start).abs(),
            is_clockwise: end > start,
            radius,
        }
    }

    pub fn sweep(&self) -> f64 {
        self.sweep
    }

    pub fn is_circle(&self) -> bool {
        self.sweep == 360.0
    }

    /// Distance from a point of the screen to the outline of the track, negative inside.
    pub fn to_edge(&self, point: [f64; 2]) -> f32 {
        let (from_center, angle) = self.locate(point);
        let mut edge = from_center - self.outer;
        if self.inner > 0.0 {
            edge = edge.max(self.inner - from_center);
        }
        if !self.is_circle() {
            let inside = angle.min(self.sweep - angle);
            edge = edge.max(self.to_end(from_center, inside, &self.radii(self.sweep)));
        }
        edge as f32
    }

    /// The same for the filled part that ends `filled` degrees from the start, without the two edges
    /// of the ring.
    pub fn to_filled(&self, point: [f64; 2], filled: f64) -> f32 {
        let (from_center, angle) = self.locate(point);
        let inside = if !self.is_circle() {
            // The outline of the track cuts the start. A second edge there would let the track show
            // through.
            filled - angle
        } else if angle <= filled {
            angle.min(filled - angle)
        } else {
            -(angle - filled).min(360.0 - angle)
        };
        self.to_end(from_center, inside, &self.radii(filled)) as f32
    }

    /// The box around the ring between two angles: left, top, right, bottom.
    pub fn around(&self, from: f64, to: f64) -> [f64; 4] {
        let [from, to] = [self.on_screen(from), self.on_screen(to)];
        let (first, last) = (from.min(to), from.max(to));
        // Between its ends an arc is widest where it crosses a quarter of the circle.
        let quarters = (first / 90.0).ceil() as i32..=(last / 90.0).floor() as i32;
        let angles = quarters.map(|quarter| f64::from(quarter) * 90.0);
        box_around(angles.chain([first, last]).flat_map(|angle| {
            let turn = Turn::new(angle);
            [self.inner, self.outer].map(|radius| {
                let [dx, dy] = turn.apply([0.0, -radius]);
                [self.center[0] + dx, self.center[1] + dy]
            })
        }))
    }

    /// How many degrees before its end the filled part may already begin to bend.
    pub fn reach(&self) -> f64 {
        let Radii { outer, inner } = self.radii(360.0);
        let angle = |radius: f64, from_center: f64| {
            if radius > 0.0 {
                (radius / from_center).min(1.0).asin().to_degrees()
            } else {
                0.0
            }
        };
        angle(outer, self.outer - outer).max(angle(inner, self.inner + inner))
    }

    /// The outer and the inner corner of each end.
    pub fn corners(&self) -> Vec<Corner> {
        if self.is_circle() {
            return Vec::new();
        }
        let radii = self.radii(self.sweep);
        let mut corners = Vec::new();
        for (angle, is_start) in [(0.0, true), (self.sweep, false)] {
            let turn = Turn::new(self.on_screen(angle));
            let into_arc = if is_start == self.is_clockwise {
                1.0
            } else {
                -1.0
            };
            let mut add = |edge: f64, toward_center: f64, radius: f64| {
                let [dx, dy] = turn.apply([0.0, -edge]);
                corners.push(Corner {
                    at: [self.center[0] + dx, self.center[1] + dy],
                    inward: turn.apply([into_arc, toward_center]),
                    radius,
                });
            };
            // How far the rounding's center is from the edge along the end, for a radius of 1. Written
            // so that it has a value for a radius of 0 too.
            let along = |edge: f64, center: f64| 2.0 * edge / (edge + center);
            let center = outer_center(self.outer, radii.outer);
            add(self.outer, along(self.outer, center), radii.outer);
            if self.inner > 0.0 {
                let center = inner_center(self.inner, radii.inner);
                add(self.inner, -along(self.inner, center), radii.inner);
            }
        }
        corners
    }

    /// Clockwise from the top.
    pub fn on_screen(&self, angle: f64) -> f64 {
        if self.is_clockwise {
            self.start + angle
        } else {
            self.start - angle
        }
    }

    /// The distance from the center and the angle, which is negative or above the sweep in the half of
    /// the gap that is nearer to that end.
    pub fn locate(&self, point: [f64; 2]) -> (f64, f64) {
        let [dx, dy] = [0, 1].map(|i| point[i] - self.center[i]);
        let clockwise = dx.atan2(-dy).to_degrees() - self.start;
        let angle = if self.is_clockwise {
            clockwise
        } else {
            -clockwise
        };
        let half_gap = (360.0 - self.sweep) / 2.0;
        (
            dx.hypot(dy),
            (angle + half_gap).rem_euclid(360.0) - half_gap,
        )
    }

    /// For a part of `sweep` degrees: both roundings of an edge must fit between its ends, and those of
    /// one end between the edges.
    fn radii(&self, sweep: f64) -> Radii {
        let sine = (sweep.min(180.0) / 2.0).to_radians().sin();
        let most = self.radius.min((self.outer - self.inner) / 2.0);
        Radii {
            outer: most.min(self.outer * sine / (1.0 + sine)),
            inner: if self.inner == 0.0 {
                0.0
            } else if sine < 1.0 {
                most.min(self.inner * sine / (1.0 - sine))
            } else {
                most
            },
        }
    }

    /// The distance to a rounded end from a point `inside` degrees before it.
    fn to_end(&self, from_center: f64, inside: f64, radii: &Radii) -> f64 {
        let inside = inside.max(-180.0);
        if inside >= 90.0 {
            return f64::NEG_INFINITY;
        }
        let (sine, cosine) = inside.to_radians().sin_cos();
        // Along the line of the end and away from it.
        let (along, away) = (from_center * cosine, from_center * sine);
        if inside <= -90.0 {
            return (self.inner - along).hypot(away);
        }
        let to_rounding = |center: f64, radius: f64| {
            let is_before = (along - center) * radius > (away - radius) * center;
            (radius > 0.0 && away < radius && is_before)
                .then(|| (along - center).hypot(away - radius) - radius)
        };
        let center = outer_center(self.outer, radii.outer);
        if along > center
            && let Some(distance) = to_rounding(center, radii.outer)
        {
            return distance;
        }
        let center = inner_center(self.inner, radii.inner);
        if along < center
            && let Some(distance) = to_rounding(center, radii.inner)
        {
            return distance;
        }
        -away
    }
}

/// The box around some points: left, top, right, bottom.
pub(super) fn box_around(points: impl IntoIterator<Item = [f64; 2]>) -> [f64; 4] {
    let nothing = [f64::MAX, f64::MAX, f64::MIN, f64::MIN];
    points
        .into_iter()
        .fold(nothing, |[left, top, right, bottom], [x, y]| {
            [left.min(x), top.min(y), right.max(x), bottom.max(y)]
        })
}

/// How far along the line of an end the center of the rounding is that touches it and the outer edge.
fn outer_center(edge: f64, radius: f64) -> f64 {
    (edge * (edge - 2.0 * radius)).max(0.0).sqrt()
}

/// The same for the inner edge.
fn inner_center(edge: f64, radius: f64) -> f64 {
    (edge * (edge + 2.0 * radius)).sqrt()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_short_filled_part_does_not_reach_over_the_gap() {
        let arc = Arc::new([0.0; 2], 50.0, 45.0, [0.0, 359.0], 0.0);
        let (sine, cosine) = (-1.5_f64).to_radians().sin_cos();
        let before_the_end = [5.2 * sine, -5.2 * cosine];
        assert!(arc.to_edge(before_the_end) < 0.0);
        assert!(arc.to_filled(before_the_end, 1.0) > 0.5);
    }

    #[test]
    fn edges_are_close_to_the_exact_area() {
        const SAMPLES: usize = 8;
        let offsets: [f64; SAMPLES] = std::array::from_fn(|i| (i as f64 + 0.5) / SAMPLES as f64);
        let angles = [
            [-135.0, 135.0],
            [-90.0, 90.0],
            [30.0, 75.0],
            [0.0, 300.0],
            [0.0, 360.0],
        ];
        for (outer, thickness) in [(60.0, 12.0), (58.0, 30.0), (20.0, 5.0)] {
            for ends in angles {
                for radius in [0.0, 3.0, 1000.0] {
                    let arc = Arc::new([outer; 2], outer, thickness, ends, radius);
                    let name = format!("{outer}, {thickness}, {ends:?}, radius {radius}");
                    let mut rough = 0;
                    let side = 2 * outer as u16;
                    for (x, y) in (0..side).flat_map(|y| (0..side).map(move |x| (x, y))) {
                        let (x, y) = (f64::from(x), f64::from(y));
                        let center = arc.to_edge([x + 0.5, y + 0.5]);
                        // Far from the edge the corners tell enough, at a fraction of the time.
                        let points: &[f64] = if center.abs() > 1.5 {
                            &[0.0, 1.0]
                        } else {
                            &offsets
                        };
                        let mut inside = 0_u32;
                        for &down in points {
                            for &right in points {
                                inside += u32::from(arc.to_edge([x + right, y + down]) < 0.0);
                            }
                        }
                        let share = inside as f32 / (points.len() * points.len()) as f32;
                        let error = ((0.5 - center).clamp(0.0, 1.0) - share).abs();
                        assert!(error <= 0.4, "{name}: ({x}, {y}) is off by {error}");
                        rough += u32::from(error > 0.1);
                    }
                    assert!(rough <= 4, "{name}: {rough}");
                }
            }
        }
    }
}
