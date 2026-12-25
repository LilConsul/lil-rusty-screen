//! Digits made of parts that are lit or not: seven segments, or a matrix of dots.
//! Points are in pixels from the top left corner of a place.

use std::f64::consts::SQRT_2;

pub(super) enum Lamps {
    /// Clockwise from the top, the middle one last, as they are usually lettered.
    Segments(Box<[Segment; 7]>),
    /// Rows of five, from the top.
    Dots { pitch: [f64; 2], radius: f64 },
}

/// A bar with pointed ends.
pub(super) struct Segment {
    center: [f64; 2],
    is_upright: bool,
    /// From the center to a tip.
    reach: f64,
    half_thickness: f64,
}

const COLUMNS: u32 = 5;
const ROWS: u32 = 7;
/// For each pixel from row to row.
pub(super) const DOT_RADIUS: f64 = 0.43;

impl Lamps {
    /// Of a segment, in whole pixels.
    pub fn thickness(height: f64) -> f64 {
        (height * 0.125).round().max(1.0)
    }

    pub fn segments(height: f64) -> Self {
        let width = Self::segments_width(height);
        let half_thickness = Self::thickness(height) / 2.0;
        // Whole pixels, so that also the middle segment is sharp.
        let middle = (height / 2.0 - half_thickness).floor() + half_thickness;
        let [left, right] = [half_thickness, width - half_thickness];
        let [top, bottom] = [half_thickness, height - half_thickness];
        let inset = (height * 0.015).max(0.5);
        let segment = |from: [f64; 2], to: [f64; 2]| Segment {
            center: [0, 1].map(|i| (from[i] + to[i]) / 2.0),
            is_upright: from[0] == to[0],
            reach: (to[0] - from[0] + to[1] - from[1]) / 2.0 - inset,
            half_thickness,
        };
        Self::Segments(Box::new([
            segment([left, top], [right, top]),
            segment([right, top], [right, middle]),
            segment([right, middle], [right, bottom]),
            segment([left, bottom], [right, bottom]),
            segment([left, middle], [left, bottom]),
            segment([left, top], [left, middle]),
            segment([left, middle], [right, middle]),
        ]))
    }

    pub fn segments_width(height: f64) -> f64 {
        (height * 0.56).round()
    }

    pub fn dots(height: f64) -> Self {
        let width = Self::dots_width(height);
        let row = Self::dots_pitch(height);
        Self::Dots {
            pitch: [width / f64::from(COLUMNS), row],
            radius: row * DOT_RADIUS,
        }
    }

    /// From row to row.
    pub fn dots_pitch(height: f64) -> f64 {
        height / f64::from(ROWS)
    }

    pub fn dots_width(height: f64) -> f64 {
        (height * f64::from(COLUMNS) / f64::from(ROWS)).round()
    }

    /// A bit for each part that is lit, 0 for a character that cannot be shown.
    pub fn pattern(&self, character: char) -> u64 {
        match self {
            Self::Segments(_) => segments_of(character).into(),
            Self::Dots { .. } => {
                let rows = dots_of(character).into_iter().enumerate();
                rows.fold(0, |pattern, (row, dots)| {
                    let dots = u64::from(dots.reverse_bits() >> (8 - COLUMNS));
                    pattern | dots << (row as u32 * COLUMNS)
                })
            }
        }
    }

    /// The bit of the nearest part and the distance to it, negative inside.
    pub fn nearest(&self, point: [f64; 2]) -> (u32, f32) {
        match self {
            Self::Segments(segments) => (0..)
                .zip(segments.iter())
                .map(|(part, segment)| (part, segment.to_edge(point) as f32))
                .min_by(|(_, a), (_, b)| a.total_cmp(b))
                .expect("there are seven"),
            Self::Dots { pitch, radius } => {
                let last = [COLUMNS - 1, ROWS - 1];
                let place = [0, 1].map(|i| ((point[i] / pitch[i]) as u32).min(last[i]));
                let [x, y] = [0, 1].map(|i| point[i] - (f64::from(place[i]) + 0.5) * pitch[i]);
                let [column, row] = place;
                (row * COLUMNS + column, (x.hypot(y) - radius) as f32)
            }
        }
    }
}

impl Segment {
    fn to_edge(&self, point: [f64; 2]) -> f64 {
        let [x, y] = [0, 1].map(|i| (point[i] - self.center[i]).abs());
        let (along, across) = if self.is_upright { (y, x) } else { (x, y) };
        let to_tip = (along + across - self.reach) / SQRT_2;
        to_tip.max(across - self.half_thickness)
    }
}

fn segments_of(character: char) -> u8 {
    match character {
        '0' => 0b011_1111,
        '1' => 0b000_0110,
        '2' => 0b101_1011,
        '3' => 0b100_1111,
        '4' => 0b110_0110,
        '5' => 0b110_1101,
        '6' => 0b111_1101,
        '7' => 0b000_0111,
        '8' => 0b111_1111,
        '9' => 0b110_1111,
        '-' => 0b100_0000,
        '°' => 0b110_0011,
        'C' => 0b011_1001,
        'F' => 0b111_0001,
        _ => 0,
    }
}

/// Rows from the top, as they look.
#[rustfmt::skip]
fn dots_of(character: char) -> [u8; ROWS as usize] {
    match character {
        '0' => [0b01110, 0b10001, 0b10001, 0b10001, 0b10001, 0b10001, 0b01110],
        '1' => [0b00100, 0b01100, 0b00100, 0b00100, 0b00100, 0b00100, 0b01110],
        '2' => [0b01110, 0b10001, 0b00001, 0b00010, 0b00100, 0b01000, 0b11111],
        '3' => [0b11111, 0b00010, 0b00100, 0b00010, 0b00001, 0b10001, 0b01110],
        '4' => [0b00010, 0b00110, 0b01010, 0b10010, 0b11111, 0b00010, 0b00010],
        '5' => [0b11111, 0b10000, 0b11110, 0b00001, 0b00001, 0b10001, 0b01110],
        '6' => [0b00110, 0b01000, 0b10000, 0b11110, 0b10001, 0b10001, 0b01110],
        '7' => [0b11111, 0b00001, 0b00010, 0b00100, 0b01000, 0b01000, 0b01000],
        '8' => [0b01110, 0b10001, 0b10001, 0b01110, 0b10001, 0b10001, 0b01110],
        '9' => [0b01110, 0b10001, 0b10001, 0b01111, 0b00001, 0b00010, 0b01100],
        '-' => [0, 0, 0, 0b11111, 0, 0, 0],
        '%' => [0b11000, 0b11001, 0b00010, 0b00100, 0b01000, 0b10011, 0b00011],
        '°' => [0b01100, 0b10010, 0b10010, 0b01100, 0, 0, 0],
        'C' => [0b01110, 0b10001, 0b10000, 0b10000, 0b10000, 0b10001, 0b01110],
        'F' => [0b11111, 0b10000, 0b10000, 0b11110, 0b10000, 0b10000, 0b10000],
        _ => [0; ROWS as usize],
    }
}

#[cfg(test)]
mod tests {
    use std::collections::HashSet;

    use super::*;

    #[test]
    fn characters_differ() {
        for (lamps, characters) in [
            (Lamps::segments(40.0), "0123456789-°CF "),
            (Lamps::dots(40.0), "0123456789-%°CF "),
        ] {
            let patterns: HashSet<_> = characters.chars().map(|c| lamps.pattern(c)).collect();
            assert_eq!(patterns.len(), characters.chars().count());
            assert_eq!(lamps.pattern('?'), 0);
        }
    }

    #[test]
    fn dots_are_not_mirrored() {
        let lamps = Lamps::dots(70.0);
        let four = lamps.pattern('4');
        let is_lit = |x: f64, y: f64| {
            let (part, distance) = lamps.nearest([x, y]);
            assert!(distance < 0.0, "({x}, {y}) is between the dots");
            four >> part & 1 == 1
        };
        assert!(is_lit(5.0, 45.0) && is_lit(35.0, 5.0));
        assert!(!is_lit(5.0, 5.0) && !is_lit(15.0, 5.0));
    }

    #[test]
    fn segments_do_not_touch() {
        for height in [8.0, 16.0, 47.0, 200.0, 480.0] {
            let Lamps::Segments(segments) = Lamps::segments(height) else {
                unreachable!()
            };
            let width = Lamps::segments_width(height);
            for (row, column) in (0..height as u32 * 2)
                .flat_map(|row| (0..width as u32 * 2).map(move |column| (row, column)))
            {
                let point = [f64::from(column) / 2.0, f64::from(row) / 2.0];
                let inside = segments.iter().filter(|s| s.to_edge(point) < 0.0);
                assert!(inside.count() <= 1, "{height}: {point:?}");
            }
        }
    }
}
