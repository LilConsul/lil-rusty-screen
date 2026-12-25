//! Smooth edges: from distances to an outline to the color of a pixel.

/// Distances in pixels from the center of a pixel, negative inside.
pub(crate) struct Edges {
    pub outer: f32,
    /// Where the border ends and the fill begins.
    pub inner: f32,
}

pub(crate) struct Paint {
    pub color: [u8; 4],
    pub border: [u8; 4],
}

/// A second border between the first one and the fill.
pub(crate) struct Beside {
    pub color: [u8; 4],
    /// Where it ends, like [`Edges::inner`].
    pub inner: f32,
}

impl Paint {
    pub(crate) fn at(&self, edges: Edges) -> [u8; 4] {
        let nothing = Beside {
            color: [0; 4],
            inner: edges.inner,
        };
        self.beside(edges, nothing)
    }

    pub(crate) fn beside(&self, edges: Edges, second: Beside) -> [u8; 4] {
        let opacity = |distance: f32| (0.5 - distance).clamp(0.0, 1.0);
        let alpha = |color: [u8; 4]| f32::from(color[3]) / 255.0;
        let border = (1.0 - opacity(edges.inner)) * alpha(self.border);
        // Only what the first border leaves free, so neither shows through the other.
        let share = (opacity(edges.inner) - opacity(second.inner)).max(0.0);
        let beside = share * alpha(second.color);
        let fill = alpha(self.color) * (1.0 - border - beside);
        let mixed = border + beside + fill;
        // The outer edge fades all at once, or the fill would show through a smoothed border.
        let covered = mixed * opacity(edges.outer);
        if covered == 0.0 {
            return [0; 4];
        }
        let channel = |i: usize| {
            let sum = f32::from(self.border[i]) * border
                + f32::from(second.color[i]) * beside
                + f32::from(self.color[i]) * fill;
            (sum / mixed).round() as u8
        };
        [
            channel(0),
            channel(1),
            channel(2),
            (covered * 255.0).round() as u8,
        ]
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const RED: [u8; 4] = [255, 0, 0, 255];

    #[test]
    fn colors_mix_once() {
        let at = |border, outer, inner| Paint { color: RED, border }.at(Edges { outer, inner });
        let blue = [0, 0, 255, 255];
        assert_eq!(
            at(blue, 0.0, 2.0),
            [0, 0, 255, 128],
            "no fill on the outer edge"
        );
        assert_eq!(
            at(blue, -5.0, 0.0),
            [128, 0, 128, 255],
            "half border, half fill"
        );
        assert_eq!(at(blue, -5.0, -3.0), RED);
        assert_eq!(
            at([0, 0, 255, 128], -1.0, 1.0),
            [127, 0, 128, 255],
            "the fill shows through"
        );
        assert_eq!(at([0; 4], -1.0, 1.0), RED, "no border");
        assert_eq!(at(blue, 0.5, 2.5), [0; 4]);
    }

    #[test]
    fn neighbors_leave_no_gap() {
        let at = |border, color, outer, inner, second| {
            let paint = Paint { color: RED, border };
            let second = Beside {
                color,
                inner: second,
            };
            paint.beside(Edges { outer, inner }, second)
        };
        let (blue, green) = ([0, 0, 255, 255], [0, 255, 0, 255]);
        assert_eq!(at(blue, green, -5.0, 0.0, 3.0), [0, 128, 128, 255]);
        assert_eq!(at(blue, green, 0.0, -3.0, 3.0), [0, 255, 0, 128]);
        assert_eq!(at(blue, green, -5.0, -3.0, 0.0), [128, 128, 0, 255]);
        assert_eq!(at(blue, green, -5.0, -3.0, -3.0), RED);
        let translucent = [0, 0, 255, 128];
        assert_eq!(
            at(translucent, green, -5.0, 3.0, 3.0),
            [127, 0, 128, 255],
            "only the fill is under the first border"
        );
    }
}
