//! Where the screen of the display is in the window, and how large.

use gpui_kit::{Bounds, Pixels, Point, point, px, size};
use lrs_lcd::{Rect, Size};

/// Around the screen, for its bezel.
const MARGIN: Pixels = px(28.0);
/// How much of the screen always stays in sight.
const IN_SIGHT: Pixels = px(48.0);
const SMALLEST: f32 = 0.5;
const LARGEST: f32 = 16.0;
/// How much larger the screen becomes with one notch of the wheel.
const NOTCH: f32 = 1.2;

/// What the user chose to look at instead of the whole screen.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Look {
    /// Pixels of the PC's screen for one of the display, before `whole`.
    zoom: f32,
    /// What is in the middle of the room, in pixels of the display.
    center: [f64; 2],
}

/// Where the screen of the display is in the window.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct View {
    /// The whole area around the screen.
    pub room: Bounds<Pixels>,
    pub screen: Bounds<Pixels>,
    theme: Size,
    /// As the user left it, so that small steps add up.
    chosen: f32,
    /// Pixels of the PC's screen for one of the display.
    zoom: f32,
    scale_factor: f32,
}

impl View {
    /// Without a `look`, the whole screen as large as it fits.
    pub fn new(theme: Size, room: Bounds<Pixels>, scale_factor: f32, look: Option<Look>) -> Self {
        let chosen = look.map_or_else(|| fit(theme, room, scale_factor), |look| look.zoom);
        let zoom = whole(chosen);
        let pixel = zoom / scale_factor;
        let screen = size(theme.width, theme.height).map(|side| px(f32::from(side) * pixel));
        let middle = [theme.width, theme.height].map(|side| f64::from(side) / 2.0);
        let [x, y] = look.map_or(middle, |look| look.center);
        // On a whole pixel, or the picture is blurred.
        let snap = |v: Pixels| px((f32::from(v) * scale_factor).round() / scale_factor);
        let start = |from: Pixels, room: Pixels, side: Pixels, center: f64| {
            let start = room / 2.0 - px(center as f32 * pixel);
            let start = match look {
                Some(_) => {
                    let [first, last] = [IN_SIGHT - side, room - IN_SIGHT];
                    start.max(first).min(last.max(first))
                }
                None => start.max(px(0.0)),
            };
            snap(from + start)
        };
        let origin = point(
            start(room.origin.x, room.size.width, screen.width, x),
            start(room.origin.y, room.size.height, screen.height, y),
        );
        Self {
            room,
            screen: Bounds::new(origin, screen),
            theme,
            chosen,
            zoom,
            scale_factor,
        }
    }

    /// Pixels of the window for one of the display.
    pub fn pixel(self) -> f64 {
        f64::from(self.zoom) / f64::from(self.scale_factor)
    }

    pub fn percent(self) -> u32 {
        (self.zoom * 100.0).round() as u32
    }

    /// How often `picture::enlarge` has to repeat a pixel. GPUI makes the rest smaller.
    pub fn repeat(self) -> u16 {
        self.zoom.ceil() as u16
    }

    pub fn to_theme(self, at: Point<Pixels>) -> [f64; 2] {
        let way = at - self.screen.origin;
        [way.x, way.y].map(|v| f64::from(f32::from(v)) / self.pixel())
    }

    pub fn to_window(self, at: [f64; 2]) -> Point<Pixels> {
        let [x, y] = at.map(|v| px((v * self.pixel()) as f32));
        self.screen.origin + point(x, y)
    }

    /// The part of the screen that can be seen, in whole pixels of the display.
    pub fn visible(self) -> Rect {
        let seen = self.room.intersect(&self.screen);
        let [from, to] = [seen.origin, seen.bottom_right()].map(|at| self.to_theme(at));
        let side = |axis: usize, side: u16| {
            let [from, to] = [from[axis].floor(), to[axis].ceil()];
            let [from, to] = [from, to].map(|v| v.clamp(0.0, side.into()) as u16);
            (from, to.saturating_sub(from))
        };
        let (x, width) = side(0, self.theme.width);
        let (y, height) = side(1, self.theme.height);
        Rect {
            x,
            y,
            width,
            height,
        }
    }

    pub fn bounds(self, part: Rect) -> Bounds<Pixels> {
        let [x, y] = [part.x, part.y].map(f64::from);
        let [width, height] = [part.width, part.height].map(f64::from);
        Bounds::from_corners(
            self.to_window([x, y]),
            self.to_window([x + width, y + height]),
        )
    }

    /// The same size, with `place` of the display at `at`.
    pub fn moved(self, place: [f64; 2], at: Point<Pixels>) -> Look {
        self.look(self.chosen, place, at)
    }

    /// Larger by so many notches of the wheel, around `at`.
    pub fn zoomed(self, notches: f32, at: Point<Pixels>) -> Look {
        let zoom = (self.chosen * NOTCH.powf(notches)).clamp(SMALLEST, LARGEST);
        self.look(zoom, self.to_theme(at), at)
    }

    fn look(self, zoom: f32, place: [f64; 2], at: Point<Pixels>) -> Look {
        let pixel = f64::from(whole(zoom)) / f64::from(self.scale_factor);
        let way = self.room.center() - at;
        let [x, y] = [way.x, way.y].map(|v| f64::from(f32::from(v)) / pixel);
        Look {
            zoom,
            center: [place[0] + x, place[1] + y],
        }
    }
}

fn fit(theme: Size, room: Bounds<Pixels>, scale_factor: f32) -> f32 {
    let fit =
        |room: Pixels, side: u16| f32::from(room - MARGIN * 2.0) * scale_factor / f32::from(side);
    let fit = fit(room.size.width, theme.width).min(fit(room.size.height, theme.height));
    // Beyond 8, a pixel is only a tile.
    fit.floor().clamp(1.0, 8.0)
}

/// Pixels are sharp only at whole sizes, so one that is close becomes whole.
fn whole(zoom: f32) -> f32 {
    let whole = zoom.round().max(1.0);
    if (zoom / whole - 1.0).abs() < 0.04 {
        whole
    } else {
        zoom
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const THEME: Size = Size {
        width: 320,
        height: 480,
    };

    fn room(width: f32, height: f32) -> Bounds<Pixels> {
        Bounds::new(point(px(10.0), px(34.0)), size(px(width), px(height)))
    }

    fn close(a: [f64; 2], b: [f64; 2]) -> bool {
        (0..2).all(|axis| (a[axis] - b[axis]).abs() < 1.0)
    }

    #[test]
    fn the_whole_screen_fits_with_whole_pixels() {
        let zoom = |width: f32, height: f32, scale| {
            View::new(THEME, room(width + 56.0, height + 56.0), scale, None).zoom
        };
        assert_eq!(zoom(850.0, 960.0, 1.0), 2.0);
        assert_eq!(zoom(850.0, 959.0, 1.0), 1.0);
        assert_eq!(zoom(850.0, 768.0, 1.25), 2.0);
        assert_eq!(zoom(850.0, 960.0, 1.5), 3.0);
        assert_eq!(zoom(479.0, 960.0, 2.0), 2.0);
        assert_eq!(zoom(10.0, 0.0, 1.0), 1.0);
    }

    #[test]
    fn the_place_under_the_pointer_stays() {
        for scale in [1.0, 1.25, 1.5] {
            let room = room(850.0, 800.0);
            let mut view = View::new(THEME, room, scale, None);
            let at = view.to_window([100.0, 333.0]);
            for notches in [1.0, 1.0, 0.3, 4.0, -2.0, -0.1] {
                view = View::new(THEME, room, scale, Some(view.zoomed(notches, at)));
                assert!(close(view.to_theme(at), [100.0, 333.0]), "{view:?}");
            }
            let to = at + point(px(-70.0), px(41.0));
            view = View::new(THEME, room, scale, Some(view.moved([100.0, 333.0], to)));
            assert!(close(view.to_theme(to), [100.0, 333.0]), "{view:?}");
        }
    }

    #[test]
    fn small_steps_add_up_and_sizes_become_whole() {
        let room = room(850.0, 800.0);
        let zoomed = |view: View, notches| {
            let look = view.zoomed(notches, room.center());
            View::new(THEME, room, 1.0, Some(look))
        };
        let mut view = View::new(THEME, room, 1.0, None);
        assert_eq!(view.percent(), 100);
        let mut seen = Vec::new();
        for _ in 0..100 {
            view = zoomed(view, 0.05);
            seen.push(view.percent());
        }
        assert!(seen.contains(&100) && seen.contains(&200));
        assert!(seen.iter().any(|percent| (140..160).contains(percent)));
        assert!(seen.is_sorted() && view.percent() > 200, "{seen:?}");
        assert_eq!(zoomed(view, 99.0).percent(), 1600);
        assert_eq!(zoomed(view, -99.0).percent(), 50);
    }

    #[test]
    fn the_screen_cannot_get_lost() {
        let room = room(850.0, 800.0);
        let view = View::new(THEME, room, 1.0, None);
        for (x, y) in [(-9e4, 9e4), (9e4, -9e4)] {
            let look = view.moved([0.0; 2], point(px(x), px(y)));
            let view = View::new(THEME, room, 1.0, Some(look));
            let seen = room.intersect(&view.screen).size;
            assert_eq!(seen, size(IN_SIGHT, IN_SIGHT));
            // What the wheel does next starts from there.
            let again = View::new(
                THEME,
                room,
                1.0,
                Some(view.moved([0.0; 2], view.screen.origin)),
            );
            assert_eq!(again.screen, view.screen);
        }
    }

    #[test]
    fn only_the_part_in_sight_is_drawn() {
        let room = room(850.0, 800.0);
        let view = View::new(THEME, room, 1.0, None);
        let all = Rect {
            x: 0,
            y: 0,
            width: 320,
            height: 480,
        };
        assert_eq!(view.visible(), all);
        assert_eq!(view.bounds(all), view.screen);
        let look = view.zoomed(99.0, view.to_window([160.0, 240.0]));
        let view = View::new(THEME, room, 1.0, Some(look));
        let part = view.visible();
        assert!(
            part.width <= 850 / 16 + 2 && part.height <= 800 / 16 + 2,
            "{part:?}"
        );
        let drawn = view.bounds(part);
        assert_eq!(drawn.intersect(&room), room, "it fills the room");
    }
}
