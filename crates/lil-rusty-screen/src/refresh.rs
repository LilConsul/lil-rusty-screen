use std::io;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use lrs_lcd::{Display, Rect, Update};

const COLORS: [[u8; 3]; 5] = [
    [255, 255, 255],
    [0, 0, 0],
    [255, 0, 0],
    [0, 255, 0],
    [0, 0, 255],
];
const HOLD: Duration = Duration::from_millis(500);

/// Cycles solid colors against image retention, then turns the screen off.
/// `pause` may return early once `stop` is set.
pub fn run(
    display: &mut dyn Display,
    duration: Duration,
    stop: &AtomicBool,
    pause: impl Fn(Duration),
) -> io::Result<()> {
    let end = Instant::now() + duration;
    let is_over = || stop.load(Ordering::Acquire) || Instant::now() >= end;
    for color in COLORS.into_iter().cycle() {
        fill(display, color, &is_over)?;
        if is_over() {
            break;
        }
        pause(HOLD);
    }
    display.set_screen(false)
}

fn fill(display: &mut dyn Display, color: [u8; 3], is_over: &impl Fn() -> bool) -> io::Result<()> {
    let info = display.info();
    let (width, height) = (info.size.width, info.size.height);
    let rows = match info.update {
        Update::Rects { max_pixels, .. } => {
            (max_pixels / u32::from(width)).clamp(1, u32::from(height)) as u16
        }
        Update::FullFrame => height,
    };
    let rgb = color.repeat(usize::from(width) * usize::from(rows));
    for y in (0..height).step_by(usize::from(rows)) {
        if is_over() {
            break;
        }
        let rect = Rect {
            x: 0,
            y,
            width,
            height: rows.min(height - y),
        };
        let length = usize::from(width) * usize::from(rect.height) * 3;
        display.draw(rect, &rgb[..length])?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use lrs_lcd::{Info, PixelFormat, Size};

    use super::*;

    const LONG: Duration = Duration::from_secs(3600);

    struct Fake<'a> {
        update: Update,
        draws: Vec<(Rect, [u8; 3])>,
        is_on: bool,
        stop: &'a AtomicBool,
        stop_after: usize,
    }

    impl<'a> Fake<'a> {
        fn new(update: Update, stop: &'a AtomicBool, stop_after: usize) -> Self {
            Self {
                update,
                draws: Vec::new(),
                is_on: true,
                stop,
                stop_after,
            }
        }
    }

    impl Display for Fake<'_> {
        fn info(&self) -> Info {
            Info {
                size: Size {
                    width: 10,
                    height: 25,
                },
                format: PixelFormat::Rgb565,
                update: self.update,
            }
        }

        fn set_brightness(&mut self, _: u8) -> io::Result<()> {
            Ok(())
        }

        fn set_screen(&mut self, on: bool) -> io::Result<()> {
            self.is_on = on;
            Ok(())
        }

        fn draw(&mut self, rect: Rect, rgb: &[u8]) -> io::Result<()> {
            let pixels = usize::from(rect.width) * usize::from(rect.height);
            assert_eq!(rgb.len(), pixels * 3);
            self.draws.push((rect, [rgb[0], rgb[1], rgb[2]]));
            if self.draws.len() == self.stop_after {
                self.stop.store(true, Ordering::Release);
            }
            Ok(())
        }
    }

    const STRIPS: Update = Update::Rects {
        command_cost: 11,
        max_pixels: 100,
    };

    #[test]
    fn every_color_covers_the_screen() {
        let stop = AtomicBool::new(false);
        let mut display = Fake::new(STRIPS, &stop, 15);
        run(&mut display, LONG, &stop, |_| ()).unwrap();
        for (strips, color) in display.draws.chunks(3).zip(COLORS) {
            let rows: Vec<_> = strips.iter().map(|(r, _)| (r.y, r.height)).collect();
            assert_eq!(rows, [(0, 10), (10, 10), (20, 5)]);
            assert!(strips.iter().all(|(_, drawn)| *drawn == color));
        }
        assert_eq!(display.draws.len(), 15);
        assert!(!display.is_on);
    }

    #[test]
    fn full_frame_displays_get_whole_frames() {
        let stop = AtomicBool::new(false);
        let mut display = Fake::new(Update::FullFrame, &stop, 1);
        run(&mut display, LONG, &stop, |_| ()).unwrap();
        assert_eq!(display.draws[0].0.height, 25);
    }

    #[test]
    fn stop_ends_after_the_current_strip() {
        let stop = AtomicBool::new(false);
        let mut display = Fake::new(STRIPS, &stop, 2);
        run(&mut display, LONG, &stop, |_| ()).unwrap();
        assert_eq!(display.draws.len(), 2);
        assert!(!display.is_on);
    }

    #[test]
    fn ends_when_the_time_is_up() {
        let stop = AtomicBool::new(false);
        let mut display = Fake::new(STRIPS, &stop, usize::MAX);
        run(&mut display, Duration::from_millis(20), &stop, |_| ()).unwrap();
        assert!(!display.is_on);
    }
}
