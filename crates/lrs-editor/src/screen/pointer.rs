//! Which picture the mouse gets over a part of the selected element.

use gpui_kit::CursorStyle;

use crate::screen::geometry::{Grip, Point, direction};

/// Angles are degrees clockwise from the right, in steps of [`STEP`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Pointer {
    /// Below 180: opposite directions share a picture.
    Resize(u16),
    /// Below 360: where the corner points.
    Turn(u16),
    OpenHand,
    ClosedHand,
}

const STEP: f64 = 5.0;

impl Pointer {
    pub fn of(grip: Grip, frame: &[Point; 4]) -> Option<Self> {
        let angle = direction(frame, grip)?;
        let within = |full: f64| ((angle / STEP).round() * STEP).rem_euclid(full) as u16;
        Some(match grip {
            Grip::Turn(_) => Self::Turn(within(360.0)),
            _ => Self::Resize(within(180.0)),
        })
    }

    /// For when Windows refuses ours.
    pub fn closest(self) -> CursorStyle {
        match self {
            Self::Resize(angle) => match (f64::from(angle) / 45.0).round() as u16 % 4 {
                0 => CursorStyle::ResizeLeftRight,
                1 => CursorStyle::ResizeUpLeftDownRight,
                2 => CursorStyle::ResizeUpDown,
                _ => CursorStyle::ResizeUpRightDownLeft,
            },
            Self::Turn(_) => CursorStyle::Crosshair,
            Self::OpenHand => CursorStyle::OpenHand,
            Self::ClosedHand => CursorStyle::ClosedHand,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::screen::geometry::tests::selected;

    #[test]
    fn corners_are_diagonal_whatever_the_proportions() {
        for size in [[200, 10], [100, 100], [10, 200]] {
            let frame = selected([50, 50], size, 0.0).corners;
            let resize = [0, 1, 2, 3].map(|corner| Pointer::of(Grip::Corner(corner), &frame));
            assert_eq!(resize, [45, 135, 45, 135].map(|a| Some(Pointer::Resize(a))));
            let turn = [0, 1, 2, 3].map(|corner| Pointer::of(Grip::Turn(corner), &frame));
            assert_eq!(turn, [225, 315, 45, 135].map(|a| Some(Pointer::Turn(a))));
        }
    }

    #[test]
    fn pointers_turn_with_the_element() {
        let frame = selected([50, 50], [200, 10], 32.0).corners;
        let of = |grip| Pointer::of(grip, &frame);
        assert_eq!(of(Grip::Corner(2)), Some(Pointer::Resize(75)));
        assert_eq!(of(Grip::Side(1)), Some(Pointer::Resize(30)));
        assert_eq!(of(Grip::Side(0)), Some(Pointer::Resize(120)));
        assert_eq!(of(Grip::Turn(2)), Some(Pointer::Turn(75)));
        assert_eq!(of(Grip::Body), None);
        assert_eq!(of(Grip::Round(0)), None);
        // 178 rounds to 180, which is 0 again.
        let frame = selected([50, 50], [100, 100], 178.0).corners;
        let side = Pointer::of(Grip::Side(1), &frame);
        assert_eq!(side, Some(Pointer::Resize(0)));
    }

    #[test]
    fn windows_has_four_arrows() {
        for (angle, expected) in [
            (0, CursorStyle::ResizeLeftRight),
            (20, CursorStyle::ResizeLeftRight),
            (45, CursorStyle::ResizeUpLeftDownRight),
            (90, CursorStyle::ResizeUpDown),
            (135, CursorStyle::ResizeUpRightDownLeft),
            (175, CursorStyle::ResizeLeftRight),
        ] {
            assert_eq!(Pointer::Resize(angle).closest(), expected, "{angle}");
        }
    }
}
