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

impl Paint {
    pub(crate) fn at(&self, edges: Edges) -> [u8; 4] {
        let opacity = |distance: f32| (0.5 - distance).clamp(0.0, 1.0);
        let alpha = |color: [u8; 4]| f32::from(color[3]) / 255.0;
        let border = (1.0 - opacity(edges.inner)) * alpha(self.border);
        let fill = alpha(self.color) * (1.0 - border);
        let mixed = border + fill;
        // The outer edge fades both at once, or the fill would show through a smoothed border.
        let covered = mixed * opacity(edges.outer);
        if covered == 0.0 {
            return [0; 4];
        }
        let channel = |i: usize| {
            let sum = f32::from(self.border[i]) * border + f32::from(self.color[i]) * fill;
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
}
