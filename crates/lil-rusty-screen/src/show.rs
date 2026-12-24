use std::io;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use lrs_lcd::Display;
use lrs_sensors::Sensors;
use lrs_theme::{Patch, Scene};

use crate::dark::Dark;
use crate::{WARM_UP, warn_missing};

pub struct Show<'a> {
    pub sensors: &'a Sensors,
    pub scene: Scene,
    /// Opens the display and sets orientation, brightness and screen on.
    pub connect: &'a mut dyn FnMut() -> io::Result<Box<dyn Display>>,
    pub stop: &'a AtomicBool,
    pub dark: &'a Dark,
    pub log: &'a mut dyn FnMut(&str),
    pub retry: Duration,
}

impl Show<'_> {
    /// Returns when `stop` is set. Whoever changes `stop` or `dark` must also wake `sensors`.
    pub fn run(self) {
        let Self {
            sensors,
            mut scene,
            connect,
            stop,
            dark,
            log,
            retry,
        } = self;
        let mut display: Option<Box<dyn Display>> = None;
        let mut retry_at = Instant::now();
        let mut check_missing_at = Some(Instant::now() + WARM_UP);
        // Whether this connection has completed a send.
        let mut proven = false;
        // Everything logged since the last completed send.
        let mut logged = Vec::new();
        let mut generation = 0;
        let mut values_changed = false;

        while !stop.load(Ordering::Acquire) {
            if check_missing_at.is_some_and(|due| due <= Instant::now()) {
                check_missing_at = None;
                warn_missing(&scene, &sensors.snapshot(), log);
            }

            let is_dark = dark.is_wanted();
            if is_dark {
                if let Some(mut screen) = display.take() {
                    let _ = screen.set_screen(false);
                }
                dark.confirm();
                retry_at = Instant::now();
            }

            let mut problem = None;
            if !is_dark && display.is_none() && retry_at <= Instant::now() {
                match connect() {
                    Ok(connected) => {
                        display = Some(connected);
                        proven = false;
                        scene.invalidate();
                        values_changed = true;
                    }
                    Err(error) => {
                        retry_at = Instant::now() + retry;
                        problem = Some(error);
                    }
                }
            }
            if let Some(screen) = &mut display {
                let now = Instant::now();
                if values_changed {
                    scene.set_values(&sensors.snapshot(), now);
                }
                if values_changed || scene.next_frame().is_some_and(|due| due <= now) {
                    let interrupted = || stop.load(Ordering::Acquire) || dark.is_wanted();
                    match send(screen.as_mut(), &scene.render(now), interrupted) {
                        Ok(()) => {
                            proven = true;
                            logged.clear();
                        }
                        Err(error) => {
                            display = None;
                            retry_at = Instant::now() + retry;
                            // An unplugged display can look like a hung one here;
                            // the next attempt tells which it is.
                            if !proven {
                                problem = Some(error);
                            }
                        }
                    }
                }
            }
            if let Some(error) = problem {
                let message = describe(&error);
                if !logged.contains(&message) {
                    log(&message);
                    logged.push(message);
                }
            }

            // While disconnected, a moving bar's next frame stays in the past.
            let next_step = match display {
                Some(_) => scene.next_frame(),
                None if is_dark => None,
                None => Some(retry_at),
            };
            let due = next_step.into_iter().chain(check_missing_at).min();
            let timeout = due.map(|due| due.saturating_duration_since(Instant::now()));
            // Known before the next snapshot, so a change after that snapshot ends the next wait.
            let current = sensors.wait(generation, timeout);
            values_changed = current != generation;
            generation = current;
        }

        if let Some(mut display) = display {
            let _ = display.set_screen(false);
        }
    }
}

fn send(
    display: &mut dyn Display,
    patches: &[Patch],
    interrupted: impl Fn() -> bool,
) -> io::Result<()> {
    for patch in patches {
        if interrupted() {
            break;
        }
        display.draw(patch.rect, &patch.rgb)?;
    }
    Ok(())
}

pub fn describe(error: &io::Error) -> String {
    match error.kind() {
        io::ErrorKind::NotFound => "display not found, waiting for it".into(),
        io::ErrorKind::TimedOut => {
            "the display stopped responding: unplug it and plug it in again".into()
        }
        _ => error.to_string(),
    }
}

#[cfg(test)]
mod tests {
    use std::cell::RefCell;
    use std::rc::Rc;
    use std::sync::{Arc, Mutex};
    use std::thread;

    use lrs_lcd::{Info, PixelFormat, Rect, Size, Update};
    use lrs_sensors::{Collector, CollectorError, GroupKind, Kind, Output};
    use lrs_theme::{Background, Bar, Direction, Element, Limit, Theme};
    use windows::Win32::Foundation::FILETIME;
    use windows::Win32::System::Threading::{GetCurrentThread, GetThreadTimes};

    use super::*;
    use crate::dark::Reason;

    const SIDE: u16 = 40;
    const STRIPS: usize = 4;
    const INFO: Info = Info {
        size: Size {
            width: SIDE,
            height: SIDE,
        },
        format: PixelFormat::Rgb565,
        update: Update::Rects {
            command_cost: 11,
            max_pixels: 400,
        },
    };
    const COLOR: [u8; 3] = [255, 255, 255];
    const TRACK: [u8; 3] = [0, 0, 255];
    const SENSOR: &str = "cpu/load";
    const SOON: Duration = Duration::from_millis(50);
    const NEVER: Duration = Duration::from_secs(3600);
    /// Only a broken loop takes this long.
    const PATIENCE: Duration = Duration::from_secs(30);

    #[derive(Debug, Clone, Copy, PartialEq)]
    enum Call {
        Connect,
        Draw(Rect),
        Screen(bool),
    }

    #[derive(Default)]
    struct Record {
        calls: Vec<(Call, Instant)>,
        messages: Vec<(String, Instant)>,
        /// What the display shows, `None` where nothing was drawn since it connected.
        pixels: Vec<Option<[u8; 3]>>,
    }

    impl Record {
        fn add(&mut self, call: Call) {
            self.calls.push((call, Instant::now()));
        }

        fn draws(&self) -> usize {
            let is_draw = |call: &&(Call, Instant)| matches!(call.0, Call::Draw(_));
            self.calls.iter().filter(is_draw).count()
        }

        fn connects(&self) -> Vec<Instant> {
            let connects = self.calls.iter().filter(|call| call.0 == Call::Connect);
            connects.map(|call| call.1).collect()
        }

        fn is_covered(&self) -> bool {
            !self.pixels.is_empty() && self.pixels.iter().all(Option::is_some)
        }

        /// The right end of the bar, reached only by a full one.
        fn bar_end(&self) -> Option<[u8; 3]> {
            self.pixels
                .get(usize::from(SIDE) - 1)
                .copied()
                .unwrap_or_default()
        }

        fn messages(&self) -> Vec<&str> {
            self.messages.iter().map(|(text, _)| &**text).collect()
        }
    }

    type OnDraw = Rc<RefCell<dyn FnMut(usize) -> io::Result<()>>>;

    struct FakeDisplay {
        record: Arc<Mutex<Record>>,
        on_draw: OnDraw,
    }

    impl Display for FakeDisplay {
        fn info(&self) -> Info {
            INFO
        }

        fn set_brightness(&mut self, _percent: u8) -> io::Result<()> {
            Ok(())
        }

        fn set_screen(&mut self, on: bool) -> io::Result<()> {
            self.record.lock().unwrap().add(Call::Screen(on));
            Ok(())
        }

        fn draw(&mut self, rect: Rect, rgb: &[u8]) -> io::Result<()> {
            let mut record = self.record.lock().unwrap();
            let index = record.draws();
            record.add(Call::Draw(rect));
            (self.on_draw.borrow_mut())(index)?;
            let columns = usize::from(rect.x)..usize::from(rect.x + rect.width);
            let rows = usize::from(rect.y)..usize::from(rect.y + rect.height);
            let places = rows.flat_map(|y| columns.clone().map(move |x| (x, y)));
            for ((x, y), pixel) in places.zip(rgb.as_chunks::<3>().0) {
                record.pixels[y * usize::from(SIDE) + x] = Some(*pixel);
            }
            Ok(())
        }
    }

    struct Load(Arc<Mutex<Option<f64>>>);

    impl Collector for Load {
        fn name(&self) -> &'static str {
            "load"
        }

        fn interval(&self) -> Duration {
            Duration::from_millis(10)
        }

        fn may_provide(&self, _id: &str) -> bool {
            true
        }

        fn discover(&mut self) -> Result<(), CollectorError> {
            Ok(())
        }

        fn collect(&mut self, out: &mut Output) {
            let value = *self.0.lock().unwrap();
            out.group("cpu", GroupKind::Cpu, "CPU")
                .number("load", "Load", Kind::Load, value);
        }
    }

    fn scene(sensor: &str) -> Scene {
        let opaque = |[r, g, b]: [u8; 3]| [r, g, b, 255];
        let bar = Bar {
            sensor: sensor.into(),
            at: [0, 0],
            size: Size {
                width: SIDE,
                height: 4,
            },
            range: [Limit::Number(0.0), Limit::Number(100.0)],
            color: opaque(COLOR),
            track: opaque(TRACK),
            direction: Direction::Right,
        };
        let theme = Theme {
            name: "Test".into(),
            size: INFO.size,
            background: Background::Color([0, 0, 0, 255]),
            elements: vec![Element::Bar(bar)],
        };
        Scene::new(theme, INFO).unwrap()
    }

    struct Rig {
        sensors: Sensors,
        value: Arc<Mutex<Option<f64>>>,
        stop: Arc<AtomicBool>,
        dark: Arc<Dark>,
        record: Arc<Mutex<Record>>,
    }

    /// Stops the loop even when a check panics, so that a failure is not a hang.
    struct StopOnDrop<'a>(&'a Rig);

    impl Drop for StopOnDrop<'_> {
        fn drop(&mut self) {
            self.0.stop.store(true, Ordering::Release);
            self.0.sensors.waker().wake();
        }
    }

    impl Rig {
        fn new(value: f64) -> Self {
            let value = Arc::new(Mutex::new(Some(value)));
            Self {
                sensors: Sensors::start(vec![Box::new(Load(Arc::clone(&value)))]),
                value,
                stop: Arc::default(),
                dark: Arc::new(Dark::new()),
                record: Arc::default(),
            }
        }

        /// Runs the loop until `script`, on another thread, is over.
        /// The callbacks get the number of earlier connects and draws.
        fn run(
            &self,
            sensor: &str,
            retry: Duration,
            mut on_connect: impl FnMut(usize) -> io::Result<()>,
            on_draw: impl FnMut(usize) -> io::Result<()> + 'static,
            script: impl FnOnce() + Send,
        ) {
            let on_draw: OnDraw = Rc::new(RefCell::new(on_draw));
            let mut connect = || -> io::Result<Box<dyn Display>> {
                let index = {
                    let mut record = self.record.lock().unwrap();
                    record.add(Call::Connect);
                    record.pixels = vec![None; usize::from(SIDE) * usize::from(SIDE)];
                    record.connects().len() - 1
                };
                on_connect(index)?;
                Ok(Box::new(FakeDisplay {
                    record: Arc::clone(&self.record),
                    on_draw: Rc::clone(&on_draw),
                }))
            };
            let mut log = |message: &str| {
                let mut record = self.record.lock().unwrap();
                record.messages.push((message.to_owned(), Instant::now()));
            };
            thread::scope(|scope| {
                scope.spawn(|| {
                    let _stop = StopOnDrop(self);
                    script();
                });
                Show {
                    sensors: &self.sensors,
                    scene: scene(sensor),
                    connect: &mut connect,
                    stop: &self.stop,
                    dark: &self.dark,
                    log: &mut log,
                    retry,
                }
                .run();
            });
        }

        fn set_dark(&self, is_on: bool) {
            self.dark.set(Reason::Locked, is_on);
            self.sensors.waker().wake();
        }

        fn set(&self, value: Option<f64>) {
            *self.value.lock().unwrap() = value;
        }

        fn wait_for(&self, what: &str, condition: impl Fn(&Record) -> bool) {
            let deadline = Instant::now() + PATIENCE;
            while !condition(&self.record.lock().unwrap()) {
                assert!(Instant::now() < deadline, "no {what}");
                thread::sleep(Duration::from_millis(2));
            }
        }

        fn record(&self) -> std::sync::MutexGuard<'_, Record> {
            self.record.lock().unwrap()
        }
    }

    fn works(_: usize) -> io::Result<()> {
        Ok(())
    }

    /// The first one after the full frame.
    fn fifth_draw_fails(index: usize) -> io::Result<()> {
        match index {
            STRIPS => Err(io::ErrorKind::TimedOut.into()),
            _ => Ok(()),
        }
    }

    fn thread_cpu_time() -> Duration {
        let [mut created, mut exited, mut kernel, mut user] = [FILETIME::default(); 4];
        // SAFETY: the pseudo-handle is always valid, and the out-pointers outlive the call.
        unsafe {
            GetThreadTimes(
                GetCurrentThread(),
                &mut created,
                &mut exited,
                &mut kernel,
                &mut user,
            )
        }
        .unwrap();
        let ticks =
            |time: FILETIME| (u64::from(time.dwHighDateTime) << 32) | u64::from(time.dwLowDateTime);
        Duration::from_nanos((ticks(kernel) + ticks(user)) * 100)
    }

    #[test]
    fn draws_then_sleeps() {
        let rig = Rig::new(0.0);
        let before = thread_cpu_time();
        rig.run(SENSOR, NEVER, works, works, || {
            rig.wait_for("full frame", |record| record.draws() == STRIPS);
            thread::sleep(Duration::from_millis(500));
        });
        assert!(thread_cpu_time() - before < Duration::from_millis(250));
        let record = rig.record();
        assert_eq!(record.draws(), STRIPS);
        assert!(record.is_covered());
    }

    #[test]
    fn changed_value_is_drawn() {
        let rig = Rig::new(0.0);
        rig.run(SENSOR, NEVER, works, works, || {
            rig.wait_for("full frame", Record::is_covered);
            rig.set(Some(100.0));
            rig.wait_for("full bar", |record| record.bar_end() == Some(COLOR));
        });
    }

    #[test]
    fn lost_value_is_drawn() {
        let rig = Rig::new(100.0);
        rig.run(SENSOR, NEVER, works, works, || {
            rig.wait_for("full bar", |record| record.bar_end() == Some(COLOR));
            rig.set(None);
            rig.wait_for("empty bar", |record| record.bar_end() == Some(TRACK));
        });
    }

    #[test]
    fn reconnects_and_redraws_everything() {
        let rig = Rig::new(0.0);
        let third_fails = |index| match index {
            2 => Err(io::Error::other("unplugged")),
            _ => Ok(()),
        };
        rig.run(SENSOR, SOON, works, third_fails, || {
            rig.wait_for("second full frame", |record| {
                record.connects().len() == 2 && record.is_covered()
            });
        });
        let record = rig.record();
        let failed_at = record.calls[3].1;
        assert!(record.connects()[1] - failed_at >= SOON);
        assert_eq!(record.messages(), ["unplugged"]);
    }

    #[test]
    fn moving_bar_does_not_spin_while_disconnected() {
        let rig = Rig::new(100.0);
        let before = thread_cpu_time();
        rig.run(SENSOR, NEVER, works, fifth_draw_fails, || {
            rig.wait_for("failure", |record| record.draws() == STRIPS + 1);
            thread::sleep(Duration::from_millis(500));
        });
        assert!(thread_cpu_time() - before < Duration::from_millis(250));
        assert_eq!(rig.record().connects().len(), 1);
    }

    #[test]
    fn repeated_failures_log_once() {
        let rig = Rig::new(0.0);
        let sixth_works = |index| match index {
            0..5 => Err(io::ErrorKind::NotFound.into()),
            _ => Ok(()),
        };
        rig.run(SENSOR, SOON, sixth_works, works, || {
            rig.wait_for("full frame", Record::is_covered);
        });
        let record = rig.record();
        assert_eq!(record.connects().len(), 6);
        assert_eq!(record.messages(), ["display not found, waiting for it"]);
    }

    #[test]
    fn display_that_connects_but_never_draws_logs_once() {
        let rig = Rig::new(0.0);
        let hangs = |_| Err(io::ErrorKind::TimedOut.into());
        rig.run(SENSOR, SOON, works, hangs, || {
            rig.wait_for("third connect", |record| record.connects().len() == 3);
        });
        assert_eq!(
            rig.record().messages(),
            ["the display stopped responding: unplug it and plug it in again"]
        );
    }

    #[test]
    fn unplugging_logs_only_the_connect_error() {
        let rig = Rig::new(0.0);
        let sixth_works = |index| match index {
            1..5 => Err(io::ErrorKind::NotFound.into()),
            _ => Ok(()),
        };
        rig.run(SENSOR, SOON, sixth_works, fifth_draw_fails, || {
            rig.wait_for("full frame", Record::is_covered);
            rig.set(Some(100.0));
            rig.wait_for("recovery", |record| {
                record.connects().len() == 6 && record.is_covered()
            });
        });
        assert_eq!(
            rig.record().messages(),
            ["display not found, waiting for it"]
        );
    }

    #[test]
    fn failure_fixed_by_the_first_retry_is_not_logged() {
        let rig = Rig::new(0.0);
        rig.run(SENSOR, SOON, works, fifth_draw_fails, || {
            rig.wait_for("full frame", Record::is_covered);
            rig.set(Some(100.0));
            rig.wait_for("recovery", |record| {
                record.connects().len() == 2 && record.is_covered()
            });
        });
        assert!(rig.record().messages().is_empty());
    }

    #[test]
    fn failed_first_send_after_a_reconnect_is_logged_once() {
        let rig = Rig::new(0.0);
        let fails_after_the_full_frame = |index| match index {
            STRIPS..7 => Err(io::ErrorKind::TimedOut.into()),
            _ => Ok(()),
        };
        rig.run(SENSOR, SOON, works, fails_after_the_full_frame, || {
            rig.wait_for("full frame", Record::is_covered);
            rig.set(Some(100.0));
            rig.wait_for("recovery", |record| {
                record.connects().len() == 4 && record.is_covered()
            });
        });
        assert_eq!(
            rig.record().messages(),
            ["the display stopped responding: unplug it and plug it in again"]
        );
    }

    #[test]
    fn alternating_failures_log_once_each() {
        let rig = Rig::new(0.0);
        let seventh_works = |index| match index {
            0 | 2 | 4 => Err(io::ErrorKind::NotFound.into()),
            1 | 3 | 5 => Err(io::Error::other("busy")),
            _ => Ok(()),
        };
        rig.run(SENSOR, SOON, seventh_works, works, || {
            rig.wait_for("full frame", |record| {
                record.connects().len() == 7 && record.is_covered()
            });
        });
        assert_eq!(
            rig.record().messages(),
            ["display not found, waiting for it", "busy"]
        );
    }

    #[test]
    fn second_outage_is_logged_again() {
        let rig = Rig::new(0.0);
        let odd_connects_work = |index| match index % 2 {
            0 => Err(io::ErrorKind::NotFound.into()),
            _ => Ok(()),
        };
        rig.run(SENSOR, SOON, odd_connects_work, fifth_draw_fails, || {
            rig.wait_for("full frame", Record::is_covered);
            rig.set(Some(100.0));
            rig.wait_for("recovery", |record| record.connects().len() == 4);
        });
        assert_eq!(
            rig.record().messages(),
            ["display not found, waiting for it"; 2]
        );
    }

    #[test]
    fn stop_during_a_frame_finishes_the_strip() {
        let rig = Rig::new(0.0);
        let stop = Arc::clone(&rig.stop);
        let stops = move |index| {
            if index == 1 {
                stop.store(true, Ordering::Release);
            }
            Ok(())
        };
        rig.run(SENSOR, NEVER, works, stops, || {
            rig.wait_for("screen off", |record| {
                matches!(record.calls.last(), Some((Call::Screen(false), _)))
            });
        });
        let record = rig.record();
        assert_eq!(record.draws(), 2);
        assert_eq!(record.calls.len(), 4);
    }

    #[test]
    fn dark_turns_the_screen_off_until_the_light_returns() {
        let rig = Rig::new(0.0);
        let before = thread_cpu_time();
        rig.run(SENSOR, NEVER, works, works, || {
            rig.wait_for("full frame", Record::is_covered);
            rig.set_dark(true);
            assert!(rig.dark.wait_confirmed(PATIENCE));
            rig.set(Some(100.0));
            thread::sleep(Duration::from_millis(300));
            {
                let record = rig.record();
                assert_eq!(record.calls.last().unwrap().0, Call::Screen(false));
                assert_eq!((record.connects().len(), record.draws()), (1, STRIPS));
            }
            rig.set_dark(false);
            rig.wait_for("current picture", |record| {
                record.is_covered() && record.bar_end() == Some(COLOR)
            });
        });
        assert!(thread_cpu_time() - before < Duration::from_millis(250));
        assert_eq!(rig.record().connects().len(), 2);
    }

    #[test]
    fn dark_during_a_frame_finishes_the_strip() {
        let rig = Rig::new(0.0);
        let dark = Arc::clone(&rig.dark);
        let waker = rig.sensors.waker();
        let darkens = move |index| {
            if index == 1 {
                dark.set(Reason::Suspended, true);
                waker.wake();
            }
            Ok(())
        };
        rig.run(SENSOR, NEVER, works, darkens, || {
            assert!(rig.dark.wait_confirmed(PATIENCE));
        });
        let record = rig.record();
        assert_eq!(record.draws(), 2);
        assert_eq!(record.calls.last().unwrap().0, Call::Screen(false));
    }

    #[test]
    fn stop_while_disconnected_returns_promptly() {
        let rig = Rig::new(0.0);
        let stopped_at = Mutex::new(None);
        let missing = |_| Err(io::ErrorKind::NotFound.into());
        rig.run(SENSOR, NEVER, missing, works, || {
            rig.wait_for("message", |record| !record.messages.is_empty());
            thread::sleep(Duration::from_millis(100));
            *stopped_at.lock().unwrap() = Some(Instant::now());
        });
        let stopped_at = stopped_at.into_inner().unwrap().unwrap();
        // Far below the retry time, far above what a slow machine needs.
        assert!(stopped_at.elapsed() < Duration::from_secs(10));
    }

    #[test]
    fn missing_sensor_warns_once() {
        let rig = Rig::new(0.0);
        let started = Instant::now();
        rig.run("cpu/nope", NEVER, works, works, || {
            rig.wait_for("warning", |record| !record.messages.is_empty());
            rig.set(Some(50.0));
            thread::sleep(Duration::from_millis(200));
        });
        let record = rig.record();
        assert_eq!(record.messages(), ["warning: no such sensor: cpu/nope"]);
        assert!(record.messages[0].1 - started >= WARM_UP);
    }
}
