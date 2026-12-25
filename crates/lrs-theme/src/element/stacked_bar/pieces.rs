//! Where the parts and the rest lie, in pixels along the bar.

#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) struct Piece {
    pub from: f64,
    pub to: f64,
    /// Already reduced to what fits.
    pub radius: f64,
}

pub(super) struct Shape {
    pub length: u16,
    pub thickness: u16,
    pub gap: u16,
    pub radius: f64,
}

impl Shape {
    /// One piece for each part and one for the rest, `None` if it is not visible. `ends` are the
    /// ends of the parts as rising shares of the whole.
    pub fn pieces(&self, ends: &[f64]) -> Vec<Option<Piece>> {
        let length = f64::from(self.length);
        let ends = ends.iter().copied().chain([1.0]);
        let starts = [0.0].into_iter().chain(ends.clone());
        let sizes: Vec<f64> = starts
            .zip(ends.clone())
            .map(|(start, end)| (end - start) * length)
            .collect();
        // On a bar of one or two pixels every piece may be shorter than half a pixel.
        let visible_from = sizes.iter().copied().fold(0.0, f64::max).min(0.5);
        let is_visible = |size: f64| size >= visible_from;

        let count = sizes.iter().filter(|&&size| is_visible(size)).count() as u16;
        let gaps = count - 1;
        let gap = match gaps {
            0 => 0,
            _ => self.gap.min(self.length.saturating_sub(count) / gaps),
        };
        let room = self.length - gap * gaps;

        let mut from = 0;
        let mut before = 0;
        let place = |(end, size): (f64, f64)| {
            if !is_visible(size) {
                return None;
            }
            // Every visible piece has a pixel, and the last one reaches the end of the bar.
            let after = gaps - before;
            let highest = room.saturating_sub(after);
            let to = if after == 0 {
                room
            } else {
                let end = (end * f64::from(room)).round() as u16;
                end.min(highest).max((from + 1).min(room))
            };
            let [start, end] = [from, to].map(|edge| f64::from(edge + gap * before));
            from = to;
            before += 1;
            let shorter = (end - start).min(self.thickness.into());
            (start < end).then(|| Piece {
                from: start,
                to: end,
                radius: self.radius.min(shorter / 2.0),
            })
        };
        ends.zip(sizes.iter().copied()).map(place).collect()
    }
}

/// The part of the bar that looks different, from the first change to the last one.
pub(super) fn change(old: &[Option<Piece>], new: &[Option<Piece>]) -> Option<[f64; 2]> {
    old.iter()
        .zip(new)
        .filter_map(|pair| match pair {
            (Some(old), Some(new)) => moved(old, new),
            (Some(piece), None) | (None, Some(piece)) => Some([piece.from, piece.to]),
            (None, None) => None,
        })
        .reduce(|[from, to], [other_from, other_to]| [from.min(other_from), to.max(other_to)])
}

fn moved(old: &Piece, new: &Piece) -> Option<[f64; 2]> {
    if old == new {
        return None;
    }
    let is_reshaped = old.radius != new.radius;
    // An end that stays keeps its look up to the rounding of the other end.
    let from = if is_reshaped || old.from != new.from {
        old.from.min(new.from)
    } else {
        old.to.min(new.to) - new.radius
    };
    let to = if is_reshaped || old.to != new.to {
        old.to.max(new.to)
    } else {
        old.from.max(new.from) + new.radius
    };
    Some([from, to])
}

#[cfg(test)]
mod tests {
    use super::*;

    fn shape(length: u16, gap: u16, radius: f64) -> Shape {
        Shape {
            length,
            thickness: 20,
            gap,
            radius,
        }
    }

    fn spans(shape: &Shape, ends: &[f64]) -> Vec<Option<[f64; 2]>> {
        let pieces = shape.pieces(ends);
        let span = |piece: Piece| [piece.from, piece.to];
        pieces.into_iter().map(|piece| piece.map(span)).collect()
    }

    #[test]
    fn parts_share_the_length_without_gaps() {
        // 200 pixels for 4 pieces.
        let spans = spans(&shape(206, 2, 0.0), &[0.25, 0.5, 0.75]);
        let expected = [[0.0, 50.0], [52.0, 102.0], [104.0, 154.0], [156.0, 206.0]];
        assert_eq!(spans, expected.map(Some));
    }

    #[test]
    fn invisible_parts_take_no_gap() {
        let shape = shape(100, 4, 0.0);
        assert_eq!(spans(&shape, &[0.0, 0.0]), [None, None, Some([0.0, 100.0])]);
        assert_eq!(spans(&shape, &[1.0, 1.0]), [Some([0.0, 100.0]), None, None]);
        assert_eq!(
            spans(&shape, &[0.0, 0.5]),
            [None, Some([0.0, 48.0]), Some([52.0, 100.0])]
        );
        assert_eq!(
            spans(&shape, &[0.5, 0.5]),
            [Some([0.0, 48.0]), None, Some([52.0, 100.0])]
        );
        // The third part of a pixel at the end belongs to the part before it.
        assert_eq!(
            spans(&shape, &[0.5, 0.997]),
            [Some([0.0, 48.0]), Some([52.0, 100.0]), None]
        );
    }

    #[test]
    fn small_parts_have_a_pixel() {
        let spans = spans(&shape(100, 0, 0.0), &[0.005, 0.01, 0.99, 0.995]);
        let expected = [
            [0.0, 1.0],
            [1.0, 2.0],
            [2.0, 98.0],
            [98.0, 99.0],
            [99.0, 100.0],
        ];
        assert_eq!(spans, expected.map(Some));
    }

    #[test]
    fn what_does_not_fit_is_reduced() {
        let ends = [0.2, 0.4, 0.6, 0.8];
        // 10 - 4 * 1 leaves 6 pixels for 5 pieces.
        let crowded = spans(&shape(10, 100, 0.0), &ends);
        for pair in crowded.windows(2) {
            let [Some(one), Some(next)] = pair else {
                panic!("{crowded:?}");
            };
            assert!(
                one[1] > one[0] && next[0] == one[1] + 1.0,
                "{one:?} {next:?}"
            );
        }
        for length in 1..=6 {
            let spans = spans(&shape(length, 100, 0.0), &ends);
            let visible: Vec<_> = spans.into_iter().flatten().collect();
            assert_eq!(visible[0][0], 0.0, "{length}");
            assert_eq!(visible.last().unwrap()[1], f64::from(length), "{length}");
            assert!(visible.iter().all(|[from, to]| from < to), "{length}");
        }

        let radii = |radius| {
            let pieces = shape(100, 0, radius).pieces(&[0.06, 0.16]);
            pieces.into_iter().map(|piece| piece.unwrap().radius)
        };
        assert!(radii(4.0).eq([3.0, 4.0, 4.0]));
        assert!(radii(1000.0).eq([3.0, 5.0, 10.0]));
    }

    #[test]
    fn only_moved_ends_change() {
        let shape = shape(100, 0, 4.0);
        let change = |old: [f64; 2], new: [f64; 2]| {
            let [old, new] = [old, new].map(|ends| shape.pieces(&ends));
            assert_eq!(super::change(&old, &new), super::change(&new, &old));
            super::change(&old, &new)
        };
        assert_eq!(change([0.3, 0.6], [0.3, 0.6]), None);
        assert_eq!(change([0.3, 0.6], [0.3, 0.7]), Some([56.0, 74.0]));
        assert_eq!(change([0.3, 0.6], [0.4, 0.6]), Some([26.0, 44.0]));
        assert_eq!(change([0.3, 0.6], [0.4, 0.7]), Some([26.0, 74.0]));
        assert_eq!(change([0.3, 1.0], [0.3, 0.9]), Some([86.0, 100.0]));
    }

    #[test]
    fn a_changed_radius_changes_both_ends() {
        let shape = shape(100, 0, 4.0);
        let [old, new] = [[0.5, 0.56], [0.5, 0.57]].map(|ends| shape.pieces(&ends));
        assert_eq!(change(&old, &new), Some([50.0, 61.0]));
    }
}
