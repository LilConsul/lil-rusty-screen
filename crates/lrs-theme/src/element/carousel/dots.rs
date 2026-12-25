//! The row of dots that shows which page is on.

use lrs_lcd::{Rect, Size};

use crate::element::{Area, blend_each};
use crate::frame::Frame;
use crate::smooth::{Edges, Paint};

/// Of a dot, and between two dots.
const SIDE: u16 = 6;
/// Below the dots.
const MARGIN: u16 = 4;

pub(super) struct Dots {
    count: u16,
    side: u16,
    /// The top left of the first dot.
    at: [i32; 2],
    color: [u8; 4],
    track: [u8; 4],
}

impl Dots {
    /// `None` if there is nothing to choose from or no room. Without room for the usual size they are
    /// smaller.
    pub fn new(pages: usize, frame: Size, color: [u8; 4], track: [u8; 4]) -> Option<Self> {
        let count = u16::try_from(pages).ok().filter(|&count| count > 1)?;
        let sides = 2 * count - 1;
        let side = SIDE.min(frame.width / sides).min(frame.height);
        if side == 0 {
            return None;
        }
        let below = MARGIN.min(frame.height - side);
        Some(Self {
            count,
            side,
            at: [
                ((frame.width - side * sides) / 2).into(),
                (frame.height - side - below).into(),
            ],
            color,
            track,
        })
    }

    /// `area` is relative to the frame of the carousel.
    pub fn draw(&self, current: usize, target: &mut Frame, area: Rect) {
        let radius = f64::from(self.side) / 2.0;
        for i in 0..self.count {
            let at = [self.at[0] + i32::from(2 * i * self.side), self.at[1]];
            let center = at.map(|edge| f64::from(edge) + radius);
            let paint = Paint {
                color: if usize::from(i) == current {
                    self.color
                } else {
                    self.track
                },
                border: [0; 4],
            };
            let bounds = Area {
                at,
                size: Size {
                    width: self.side,
                    height: self.side,
                },
            };
            blend_each(target, area, bounds, |[x, y]| {
                let outer = ((x - center[0]).hypot(y - center[1]) - radius) as f32;
                paint.at(Edges {
                    outer,
                    inner: outer,
                })
            });
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const RED: [u8; 4] = [255, 0, 0, 255];
    const BLUE: [u8; 4] = [0, 0, 255, 255];

    fn drawn(pages: usize, size: Size, current: usize) -> Frame {
        let area = Rect {
            x: 0,
            y: 0,
            width: size.width,
            height: size.height,
        };
        let mut frame = Frame::new(size, [0; 3]);
        if let Some(dots) = Dots::new(pages, size, RED, BLUE) {
            dots.draw(current, &mut frame, area);
        }
        frame
    }

    #[test]
    fn only_the_dot_of_the_page_is_lit() {
        let size = Size {
            width: 50,
            height: 20,
        };
        for current in 0..3 {
            let frame = drawn(3, size, current);
            // 30 wide in the middle of 50, and 4 above the bottom.
            for (i, x) in [13, 25, 37].into_iter().enumerate() {
                let [r, g, b, _] = if i == current { RED } else { BLUE };
                for (x, y) in [(x - 1, 12), (x, 13)] {
                    assert_eq!(frame.pixel(x, y), [r, g, b], "dot {i} of page {current}");
                }
                assert_eq!(frame.pixel(x + 5, 13), [0; 3], "beside dot {i}");
            }
            for x in 0..size.width {
                assert_eq!([frame.pixel(x, 9), frame.pixel(x, 16)], [[0; 3]; 2]);
            }
        }
    }

    #[test]
    fn dots_without_room_are_smaller() {
        for (width, height, side) in [
            (200, 100, Some(6)),
            (46, 100, Some(2)),
            (23, 1, Some(1)),
            (22, 100, None),
            (200, 3, Some(3)),
            (u16::MAX, u16::MAX, Some(6)),
        ] {
            let size = Size { width, height };
            let dots = Dots::new(12, size, RED, BLUE);
            assert_eq!(dots.as_ref().map(|dots| dots.side), side, "{size:?}");
            if let Some(Dots { at, side, .. }) = dots {
                let [right, bottom] = [at[0] + 23 * i32::from(side), at[1] + i32::from(side)];
                assert!(at[0] >= 0 && right <= width.into(), "{size:?}");
                assert!(at[1] >= 0 && bottom <= height.into(), "{size:?}");
            }
        }
    }

    #[test]
    fn a_single_page_has_no_dots() {
        let size = Size {
            width: 50,
            height: 20,
        };
        assert!(drawn(1, size, 0) == Frame::new(size, [0; 3]));
    }
}
