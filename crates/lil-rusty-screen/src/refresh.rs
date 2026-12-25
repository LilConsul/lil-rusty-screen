use std::io;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use lrs_lcd::{Display, Rect, Update};

use lil_rusty_screen::RECONNECT;
use lil_rusty_screen::show::describe;

const COLORS: [[u8; 3]; 5] = [
    [255, 255, 255],
    [0, 0, 0],
    [255, 0, 0],
    [0, 255, 0],
    [0, 0, 255],
];
const HOLD: Duration = Duration::from_millis(500);

/// Cycles solid colors against image retention, then turns the screen off.
/// Replaces a failed display through `connect` until the time is up.
/// `pause` may return early once `stop` is set.
pub fn run(
    display: Box<dyn Display>,
    connect: &mut dyn FnMut() -> io::Result<Box<dyn Display>>,
    duration: Duration,
    stop: &AtomicBool,
    log: &mut dyn FnMut(&str),
    pause: impl Fn(Duration),
) {
    let end = Instant::now() + duration;
    let is_over = || stop.load(Ordering::Acquire) || Instant::now() >= end;
    let mut display = Some(display);
    // Everything logged since the last filled screen.
    let mut logged = Vec::new();
    for color in COLORS.into_iter().cycle() {
        if is_over() {
            break;
        }
        // On an error the display is dropped, which closes its port before the next attempt.
        let filled = display
            .take()
            .map_or_else(&mut *connect, Ok)
            .and_then(|mut display| {
                fill(display.as_mut(), color, &is_over)?;
                Ok(display)
            });
        match filled {
            Ok(working) => {
                display = Some(working);
                if !logged.is_empty() {
                    log("the display works again");
                    logged.clear();
                }
                pause(HOLD);
            }
            Err(error) => {
                let message = describe(&error).to_string();
                if !logged.contains(&message) {
                    log(&message);
                    logged.push(message);
                }
                pause(RECONNECT);
            }
        }
    }
    if let Some(Err(error)) = display.map(|mut display| display.set_screen(false)) {
        log(&describe(&error).to_string());
    }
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
    use std::cell::{Cell, RefCell};
    use std::rc::Rc;

    use lrs_lcd::{Info, PixelFormat, Size};

    use super::*;

    const LONG: Duration = Duration::from_secs(3600);
    const STRIPS: Update = Update::Rects {
        command_cost: 11,
        max_pixels: 100,
        needs_neighbors: false,
    };

    /// What happened on every display of one run.
    struct Rig {
        update: Update,
        draws: RefCell<Vec<(Rect, [u8; 3])>>,
        is_on: Cell<bool>,
        is_open: Cell<bool>,
        stop: AtomicBool,
        stop_after: usize,
        /// The numbers of the draws that fail, counted from 1.
        broken: Vec<usize>,
    }

    impl Rig {
        fn new(update: Update, stop_after: usize, broken: &[usize]) -> Rc<Self> {
            Rc::new(Self {
                update,
                draws: RefCell::default(),
                is_on: Cell::new(false),
                is_open: Cell::new(false),
                stop: AtomicBool::new(false),
                stop_after,
                broken: broken.to_vec(),
            })
        }

        fn connect(self: &Rc<Self>) -> Box<dyn Display> {
            assert!(!self.is_open.replace(true), "the old port is still open");
            self.is_on.set(true);
            Box::new(Fake(Rc::clone(self)))
        }

        /// Returns the log. The first `absent` reconnects do not find the display.
        fn run(self: &Rc<Self>, duration: Duration, mut absent: usize) -> Vec<String> {
            let mut logged = Vec::new();
            let mut connect = || {
                if absent > 0 {
                    absent -= 1;
                    return Err(io::ErrorKind::NotFound.into());
                }
                Ok(self.connect())
            };
            let mut log = |message: &str| logged.push(message.to_owned());
            let first = self.connect();
            run(first, &mut connect, duration, &self.stop, &mut log, |_| ());
            logged
        }
    }

    struct Fake(Rc<Rig>);

    impl Drop for Fake {
        fn drop(&mut self) {
            self.0.is_open.set(false);
        }
    }

    impl Display for Fake {
        fn info(&self) -> Info {
            Info {
                size: Size {
                    width: 10,
                    height: 25,
                },
                format: PixelFormat::Rgb565,
                update: self.0.update,
            }
        }

        fn set_brightness(&mut self, _: u8) -> io::Result<()> {
            Ok(())
        }

        fn set_screen(&mut self, on: bool) -> io::Result<()> {
            self.0.is_on.set(on);
            Ok(())
        }

        fn draw(&mut self, rect: Rect, rgb: &[u8]) -> io::Result<()> {
            let pixels = usize::from(rect.width) * usize::from(rect.height);
            assert_eq!(rgb.len(), pixels * 3);
            let mut draws = self.0.draws.borrow_mut();
            draws.push((rect, [rgb[0], rgb[1], rgb[2]]));
            if draws.len() == self.0.stop_after {
                self.0.stop.store(true, Ordering::Release);
            }
            if self.0.broken.contains(&draws.len()) {
                return Err(io::Error::other("broken"));
            }
            Ok(())
        }
    }

    #[test]
    fn every_color_covers_the_screen() {
        let rig = Rig::new(STRIPS, 15, &[]);
        assert!(rig.run(LONG, 0).is_empty());
        let draws = rig.draws.borrow();
        for (strips, color) in draws.chunks(3).zip(COLORS) {
            let rows: Vec<_> = strips.iter().map(|(r, _)| (r.y, r.height)).collect();
            assert_eq!(rows, [(0, 10), (10, 10), (20, 5)]);
            assert!(strips.iter().all(|(_, drawn)| *drawn == color));
        }
        assert_eq!(draws.len(), 15);
        assert!(!rig.is_on.get());
    }

    #[test]
    fn full_frame_displays_get_whole_frames() {
        let rig = Rig::new(Update::FullFrame, 1, &[]);
        rig.run(LONG, 0);
        assert_eq!(rig.draws.borrow()[0].0.height, 25);
    }

    #[test]
    fn stop_ends_after_the_current_strip() {
        let rig = Rig::new(STRIPS, 2, &[]);
        rig.run(LONG, 0);
        assert_eq!(rig.draws.borrow().len(), 2);
        assert!(!rig.is_on.get());
    }

    #[test]
    fn ends_when_the_time_is_up() {
        let rig = Rig::new(STRIPS, usize::MAX, &[]);
        rig.run(Duration::from_millis(20), 0);
        assert!(!rig.is_on.get());
    }

    #[test]
    fn a_failed_display_is_replaced_and_the_colors_go_on() {
        let rig = Rig::new(STRIPS, 12, &[2, 7]);
        let logged = rig.run(LONG, 3);
        let waiting = "display not found, waiting for it";
        let works = "the display works again";
        assert_eq!(logged, ["broken", waiting, works, "broken", works]);
        // After each failure a whole screen is drawn, from the top.
        let rows: Vec<_> = rig.draws.borrow().iter().map(|(r, _)| r.y).collect();
        assert_eq!(rows, [0, 10, 0, 10, 20, 0, 10, 0, 10, 20, 0, 10]);
        assert!(!rig.is_on.get());
    }

    #[test]
    fn the_time_also_ends_a_search_for_the_display() {
        let rig = Rig::new(STRIPS, usize::MAX, &[1]);
        let logged = rig.run(Duration::from_millis(20), usize::MAX);
        assert_eq!(logged, ["broken", "display not found, waiting for it"]);
    }
}
