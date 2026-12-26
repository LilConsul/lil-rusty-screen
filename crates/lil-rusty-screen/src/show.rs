use std::io;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant, SystemTime};

use lrs_control::DisplayStatus;
use lrs_lcd::Display;
use lrs_sensors::{Collector, Sensors};
use lrs_theme::{Patch, Scene, first_step};

use crate::WARM_UP;
use crate::dark::Dark;
use crate::setup::{Connected, Link, missing_warning};

const SHIFT_EVERY: Duration = Duration::from_secs(3 * 60);
/// The collectors run at the same moments, but not all are equally fast. Their values are drawn together.
const SETTLE: Duration = Duration::from_millis(15);

/// What the display should show, and how to reach it.
pub struct Wanted {
    /// Higher than that of every earlier state.
    pub number: u64,
    pub scene: Scene,
    pub link: Link,
    pub brightness: u8,
    /// Its step counts only when the picture did not move before.
    pub shift: Option<Shift>,
    pub collectors: Vec<Box<dyn Collector>>,
}

/// Holds only the latest state and the latest redraw. Whoever fills it must also wake the sensors.
#[derive(Default)]
pub struct Inbox(Mutex<Orders>);

#[derive(Default)]
pub(crate) struct Orders {
    pub wanted: Option<Wanted>,
    pub redraw: Option<u64>,
}

impl Inbox {
    pub fn put(&self, wanted: Wanted) {
        self.lock().wanted = Some(wanted);
    }

    /// Sends every pixel again. The same picture gets the new `number`.
    pub fn redraw(&self, number: u64) {
        self.lock().redraw = Some(number);
    }

    pub(crate) fn take(&self) -> Orders {
        std::mem::take(&mut self.lock())
    }

    fn lock(&self) -> MutexGuard<'_, Orders> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

/// What the loop knows about the display.
#[derive(Debug, Clone, PartialEq)]
pub struct Report {
    pub display: DisplayStatus,
    /// The number of the last state whose pixels are all on the display.
    pub shown: Option<u64>,
}

pub type Connection = io::Result<Connected>;

pub struct Show<'a> {
    pub sensors: &'a Sensors,
    pub inbox: &'a Inbox,
    /// Opens the display and sets orientation, brightness and screen on.
    pub connect: &'a mut dyn FnMut(&Link, u8) -> Connection,
    pub stop: &'a AtomicBool,
    pub dark: &'a Dark,
    pub log: &'a mut dyn FnMut(&str),
    /// Gets every change, starting from [`DisplayStatus::Waiting`] and no number.
    pub report: &'a mut dyn FnMut(Report),
    pub retry: Duration,
}

struct Shown {
    scene: Scene,
    link: Link,
    brightness: u8,
}

/// Moves the whole picture by a pixel now and then, so that a still one leaves fewer traces.
#[derive(Clone, Copy)]
pub struct Shift {
    pub every: Duration,
    /// Where the walk starts.
    pub step: u64,
}

impl Shift {
    pub fn now() -> Self {
        let now = SystemTime::now()
            .duration_since(SystemTime::UNIX_EPOCH)
            .unwrap_or_default();
        Self {
            every: SHIFT_EVERY,
            step: first_step(now, SHIFT_EVERY),
        }
    }
}

impl Show<'_> {
    /// Returns when `stop` is set. Whoever changes `stop` or `dark` must also wake `sensors`.
    pub fn run(self) {
        let Self {
            sensors,
            inbox,
            connect,
            stop,
            dark,
            log,
            report,
            retry,
        } = self;
        let mut shown: Option<Shown> = None;
        let mut display: Option<Box<dyn Display>> = None;
        // Its model and port, or what is wrong with it.
        let mut status = DisplayStatus::Waiting;
        // The status of a new connection until it has taken a strip: a hung display still opens, at
        // every attempt.
        let mut opened = None;
        let mut number = 0;
        let mut complete = None;
        let mut retry_at = Instant::now();
        let mut check_missing_at = None;
        let mut warned = Vec::new();
        // The walk and its next step.
        let mut shift: Option<(Shift, Instant)> = None;
        // Whether this connection has completed a send.
        let mut proven = false;
        // Everything logged since the last completed send.
        let mut logged = Vec::new();
        let mut reported = Report {
            display: DisplayStatus::Waiting,
            shown: None,
        };
        let mut generation = 0;
        // When to draw new values, `None` without any.
        let mut values_due = None;
        let mut brightness_changed = false;

        while !stop.load(Ordering::Acquire) {
            let orders = inbox.take();
            if let Some(wanted) = orders.wanted {
                let Wanted {
                    number: wanted_number,
                    mut scene,
                    link,
                    brightness,
                    shift: wanted_shift,
                    collectors,
                } = wanted;
                number = wanted_number;
                sensors.update(collectors);
                let now = Instant::now();
                match shown.take() {
                    Some(old) if old.link.is_same(&link) => {
                        scene.take_over(old.scene, &sensors.snapshot(), now);
                        brightness_changed |= brightness != old.brightness;
                    }
                    _ => {
                        if let Some(mut screen) = display.take() {
                            let _ = screen.set_screen(false);
                        }
                        retry_at = now;
                    }
                }
                shift = wanted_shift.map(|new| shift.unwrap_or((new, now + new.every)));
                match shift {
                    Some((shift, _)) => scene.shift(shift.step),
                    None => scene.unshift(),
                }
                values_due = Some(now);
                check_missing_at = Some(now + WARM_UP);
                shown = Some(Shown {
                    scene,
                    link,
                    brightness,
                });
            }

            if let Some(redraw) = orders.redraw {
                number = number.max(redraw);
                values_due = Some(Instant::now());
                if let Some(Shown { scene, .. }) = &mut shown {
                    scene.invalidate();
                }
            }

            let reasons = dark.reasons();
            let is_dark = !reasons.is_empty();
            if is_dark {
                if let Some(mut screen) = display.take() {
                    let _ = screen.set_screen(false);
                }
                dark.confirm();
                retry_at = Instant::now();
            }

            let mut problem = None;
            let mut next_step = None;
            if let Some(Shown {
                scene,
                link,
                brightness,
            }) = &mut shown
            {
                if check_missing_at.is_some_and(|due| due <= Instant::now()) {
                    check_missing_at = None;
                    let snapshot = sensors.snapshot();
                    let missing = scene.missing(&snapshot);
                    if missing != warned {
                        if let Some(warning) = missing_warning(&missing) {
                            log(&warning);
                        }
                        warned = missing.into_iter().map(str::to_owned).collect();
                    }
                }

                if !is_dark && display.is_none() && retry_at <= Instant::now() {
                    match connect(link, *brightness) {
                        Ok(connected) => {
                            display = Some(connected.display);
                            opened = Some(DisplayStatus::Connected {
                                model: link.model.name.into(),
                                port: connected.port,
                            });
                            proven = false;
                            scene.invalidate();
                            values_due = Some(Instant::now());
                            brightness_changed = false;
                        }
                        Err(error) => {
                            retry_at = Instant::now() + retry;
                            problem = Some(error);
                        }
                    }
                }
                if let Some(screen) = &mut display {
                    let now = Instant::now();
                    let values_are_due = values_due.is_some_and(|due| due <= now);
                    if values_are_due {
                        values_due = None;
                        scene.set_values(&sensors.snapshot(), now);
                    }
                    let mut shift_is_due = false;
                    if let Some((shift, due)) = shift.as_mut().filter(|(_, due)| *due <= now) {
                        shift_is_due = true;
                        shift.step += 1;
                        scene.shift(shift.step);
                        *due = now + shift.every;
                    }
                    let frame_is_due = scene.next_frame().is_some_and(|due| due <= now);
                    if values_are_due || shift_is_due || frame_is_due {
                        let interrupted = || stop.load(Ordering::Acquire) || dark.is_wanted();
                        let dimmed = match std::mem::take(&mut brightness_changed) {
                            true => screen.set_brightness(*brightness),
                            false => Ok(()),
                        };
                        let taken = || {
                            if let Some(connected) = opened.take() {
                                status = connected;
                            }
                            if reported.display != status {
                                reported = Report {
                                    display: status.clone(),
                                    shown: None,
                                };
                                report(reported.clone());
                            }
                        };
                        let sent = dimmed.and_then(|()| {
                            send(screen.as_mut(), &scene.render(now), interrupted, taken)
                        });
                        match sent {
                            Ok(is_complete) => {
                                // A stop or the dark may come before the first strip.
                                if opened.is_none() {
                                    proven = true;
                                    logged.clear();
                                }
                                complete = is_complete.then_some(number);
                                if !is_complete {
                                    scene.invalidate();
                                }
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

                // While disconnected, a moving bar's next frame, a due shift and new values stay in the past.
                next_step = match display {
                    Some(_) => {
                        let shift_at = shift.map(|(_, due)| due);
                        let dues = [scene.next_frame(), shift_at, values_due];
                        dues.into_iter().flatten().min()
                    }
                    None if is_dark => None,
                    None => Some(retry_at),
                };
            }

            // A display that was lost just now keeps its status; the next attempt tells more.
            if let Some(error) = problem {
                status = describe(&error);
                let message = status.to_string();
                if !logged.contains(&message) {
                    log(&message);
                    logged.push(message);
                }
            }
            if display.is_none() {
                complete = None;
            }
            let new_report = Report {
                display: match is_dark {
                    true => DisplayStatus::Dark { reasons },
                    false => status.clone(),
                },
                shown: complete,
            };
            if new_report != reported {
                report(new_report.clone());
                reported = new_report;
            }

            let due = next_step.into_iter().chain(check_missing_at).min();
            let timeout = due.map(|due| due.saturating_duration_since(Instant::now()));
            // Known before the next snapshot, so a change after that snapshot ends the next wait.
            let current = sensors.wait(generation, timeout);
            if current != generation {
                values_due.get_or_insert_with(|| Instant::now() + SETTLE);
            }
            generation = current;
        }

        if let Some(mut display) = display {
            let _ = display.set_screen(false);
        }
    }
}

/// Returns whether all `patches` were sent. Calls `taken` after each.
fn send(
    display: &mut dyn Display,
    patches: &[Patch],
    interrupted: impl Fn() -> bool,
    mut taken: impl FnMut(),
) -> io::Result<bool> {
    for patch in patches {
        if interrupted() {
            return Ok(false);
        }
        display.draw(patch.rect, &patch.rgb)?;
        taken();
    }
    Ok(true)
}

pub fn describe(error: &io::Error) -> DisplayStatus {
    let message = error.to_string();
    match error.kind() {
        io::ErrorKind::NotFound => DisplayStatus::NotFound,
        io::ErrorKind::TimedOut => DisplayStatus::NotResponding,
        io::ErrorKind::PermissionDenied => DisplayStatus::Busy { message },
        _ => DisplayStatus::Failed { message },
    }
}

#[cfg(test)]
mod tests {
    use std::cell::RefCell;
    use std::path::Path;
    use std::rc::Rc;
    use std::sync::Arc;
    use std::thread;

    use lrs_lcd::{Info, PixelFormat, Rect, Size, Update};
    use lrs_sensors::{CollectorError, GroupKind, Kind, Output};
    use lrs_theme::Theme;
    use windows::Win32::Foundation::FILETIME;
    use windows::Win32::System::Threading::{GetCurrentThread, GetThreadTimes};

    use super::*;
    use lrs_control::DarkReason;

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
            needs_neighbors: false,
        },
    };
    const COLOR: [u8; 3] = [255, 255, 255];
    const TRACK: [u8; 3] = [0, 0, 255];
    const SENSOR: &str = "cpu/load";
    const SOON: Duration = Duration::from_millis(50);
    const NEVER: Duration = Duration::from_secs(3600);
    /// A brightness that the fake display refuses.
    const REFUSED: u8 = 13;
    /// Only a broken loop takes this long.
    const PATIENCE: Duration = Duration::from_secs(30);

    #[derive(Debug, Clone, Copy, PartialEq)]
    enum Call {
        Connect,
        Draw(Rect),
        Screen(bool),
        Brightness(u8),
    }

    #[derive(Default)]
    struct Record {
        calls: Vec<(Call, Instant)>,
        messages: Vec<(String, Instant)>,
        reports: Vec<Report>,
        /// The port and the brightness of every connect.
        links: Vec<(Option<String>, u8)>,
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

        /// Where the color of a bar in the top row ends.
        fn fill_end(&self) -> usize {
            let is_filled = |pixel: &&Option<[u8; 3]>| **pixel == Some(COLOR);
            self.pixels.iter().take_while(is_filled).count()
        }

        /// The last reported number.
        fn shown(&self) -> Option<u64> {
            self.reports.last().and_then(|report| report.shown)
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

        fn set_brightness(&mut self, percent: u8) -> io::Result<()> {
            self.record.lock().unwrap().add(Call::Brightness(percent));
            match percent {
                REFUSED => Err(io::Error::other("refused")),
                _ => Ok(()),
            }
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

    /// One bar along the top, filled with `color` over `TRACK`.
    fn scene(sensor: &str, color: &str) -> Scene {
        let toml = format!(
            "name = \"Test\"\nsize = [{SIDE}, {SIDE}]\nbackground = \"#000000\"\n\
             [[element]]\ntype = \"bar\"\nsensor = \"{sensor}\"\nat = [0, 0]\n\
             size = [{SIDE}, 4]\ncolor = \"{color}\"\ntrack = \"#0000ff\"\n"
        );
        let nowhere = Path::new("");
        Scene::new(Theme::parse(&toml, nowhere, nowhere).unwrap(), INFO).unwrap()
    }

    struct Rig {
        sensors: Sensors,
        inbox: Inbox,
        value: Arc<Mutex<Option<f64>>>,
        stop: Arc<AtomicBool>,
        dark: Arc<Dark>,
        record: Arc<Mutex<Record>>,
        /// Whether the dark ends as soon as the loop reports its health.
        ends_dark: AtomicBool,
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
                inbox: Inbox::default(),
                stop: Arc::default(),
                dark: Arc::new(Dark::new()),
                record: Arc::default(),
                ends_dark: AtomicBool::new(false),
            }
        }

        /// Runs the loop until `script`, on another thread, is over.
        /// The callbacks get the number of earlier connects and draws.
        fn run(
            &self,
            sensor: &str,
            retry: Duration,
            on_connect: impl FnMut(usize) -> io::Result<()>,
            on_draw: impl FnMut(usize) -> io::Result<()> + 'static,
            script: impl FnOnce() + Send,
        ) {
            self.run_shifting(None, sensor, retry, on_connect, on_draw, script);
        }

        fn run_shifting(
            &self,
            shift: Option<Shift>,
            sensor: &str,
            retry: Duration,
            on_connect: impl FnMut(usize) -> io::Result<()>,
            on_draw: impl FnMut(usize) -> io::Result<()> + 'static,
            script: impl FnOnce() + Send,
        ) {
            self.inbox.put(Wanted {
                shift,
                ..self.wanted(sensor, "#ffffff")
            });
            self.run_empty(retry, on_connect, on_draw, script);
        }

        /// Has the number 1.
        fn wanted(&self, sensor: &str, color: &str) -> Wanted {
            Wanted {
                number: 1,
                scene: scene(sensor, color),
                link: Link {
                    model: &lrs_lcd::models()[0],
                    port: None,
                    landscape: false,
                },
                brightness: 20,
                shift: None,
                collectors: vec![Box::new(Load(Arc::clone(&self.value)))],
            }
        }

        fn want(&self, wanted: Wanted) {
            self.inbox.put(wanted);
            self.sensors.waker().wake();
        }

        /// With nothing wanted at first.
        fn run_empty(
            &self,
            retry: Duration,
            mut on_connect: impl FnMut(usize) -> io::Result<()>,
            on_draw: impl FnMut(usize) -> io::Result<()> + 'static,
            script: impl FnOnce() + Send,
        ) {
            let on_draw: OnDraw = Rc::new(RefCell::new(on_draw));
            let mut connect = |link: &Link, brightness: u8| -> Connection {
                let index = {
                    let mut record = self.record.lock().unwrap();
                    record.add(Call::Connect);
                    record.links.push((link.port.clone(), brightness));
                    record.pixels = vec![None; usize::from(SIDE) * usize::from(SIDE)];
                    record.connects().len() - 1
                };
                on_connect(index)?;
                Ok(Connected {
                    display: Box::new(FakeDisplay {
                        record: Arc::clone(&self.record),
                        on_draw: Rc::clone(&on_draw),
                    }),
                    port: link.port.clone().unwrap_or_else(|| "COM1".into()),
                })
            };
            let mut log = |message: &str| {
                let mut record = self.record.lock().unwrap();
                record.messages.push((message.to_owned(), Instant::now()));
            };
            let mut report = |report: Report| {
                {
                    let mut record = self.record.lock().unwrap();
                    assert!(report.shown.is_none() || record.is_covered());
                    record.reports.push(report);
                }
                if self.ends_dark.load(Ordering::Acquire) {
                    self.set_dark(false);
                }
            };
            thread::scope(|scope| {
                scope.spawn(|| {
                    let _stop = StopOnDrop(self);
                    script();
                });
                Show {
                    sensors: &self.sensors,
                    inbox: &self.inbox,
                    connect: &mut connect,
                    stop: &self.stop,
                    dark: &self.dark,
                    log: &mut log,
                    report: &mut report,
                    retry,
                }
                .run();
            });
        }

        fn set_dark(&self, is_on: bool) {
            self.dark.set(DarkReason::Locked, is_on);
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
            rig.wait_for("recovery", |record| record.connects().len() >= 4);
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
                dark.set(DarkReason::Sleep, true);
                waker.wake();
            }
            Ok(())
        };
        rig.run(SENSOR, NEVER, works, darkens, || {
            rig.wait_for("the dark", |_| rig.dark.is_wanted());
            assert!(rig.dark.wait_confirmed(PATIENCE));
        });
        let record = rig.record();
        assert_eq!(record.draws(), 2);
        assert_eq!(record.calls.last().unwrap().0, Call::Screen(false));
    }

    /// Starts in the middle row, at its left or right end.
    fn shift(every: Duration) -> Shift {
        Shift { every, step: 36 }
    }

    #[test]
    fn the_picture_moves_from_end_to_end() {
        let rig = Rig::new(50.0);
        rig.run_shifting(Some(shift(SOON)), SENSOR, NEVER, works, works, || {
            let middle = usize::from(SIDE) / 2;
            for end in [middle - 4, middle + 4] {
                rig.wait_for("a moved bar", |record| record.fill_end() == end);
            }
        });
        let record = rig.record();
        assert_eq!(record.connects().len(), 1);
        let pixels = |call: &(Call, Instant)| match call.0 {
            Call::Draw(rect) => u32::from(rect.width) * u32::from(rect.height),
            _ => 0,
        };
        let sent: u32 = record.calls.iter().map(pixels).sum();
        assert!(sent < 2 * u32::from(SIDE) * u32::from(SIDE), "{sent}");
    }

    #[test]
    fn the_picture_does_not_move_before_its_time() {
        let rig = Rig::new(0.0);
        rig.run_shifting(Some(shift(NEVER)), SENSOR, NEVER, works, works, || {
            rig.wait_for("full frame", Record::is_covered);
            thread::sleep(Duration::from_millis(200));
        });
        assert_eq!(rig.record().draws(), STRIPS);
    }

    #[test]
    fn a_due_shift_waits_for_the_light() {
        let rig = Rig::new(50.0);
        let before = thread_cpu_time();
        rig.run_shifting(Some(shift(SOON)), SENSOR, NEVER, works, works, || {
            rig.wait_for("full frame", Record::is_covered);
            rig.set_dark(true);
            assert!(rig.dark.wait_confirmed(PATIENCE));
            let calls = rig.record().calls.len();
            thread::sleep(Duration::from_millis(500));
            assert_eq!(rig.record().calls.len(), calls);
            rig.set_dark(false);
            rig.wait_for("a moved bar", |record| {
                record.connects().len() == 2
                    && record.is_covered()
                    && record.fill_end() > usize::from(SIDE) / 2 - 4
            });
        });
        assert!(thread_cpu_time() - before < Duration::from_millis(250));
    }

    #[test]
    fn a_due_shift_does_not_spin_while_disconnected() {
        let rig = Rig::new(0.0);
        let before = thread_cpu_time();
        let missing = |_| Err(io::ErrorKind::NotFound.into());
        rig.run_shifting(Some(shift(SOON)), SENSOR, NEVER, missing, works, || {
            thread::sleep(Duration::from_millis(500));
        });
        assert!(thread_cpu_time() - before < Duration::from_millis(250));
        assert_eq!(rig.record().connects().len(), 1);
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

    #[test]
    fn a_new_scene_sends_only_the_difference() {
        let rig = Rig::new(100.0);
        rig.run(SENSOR, NEVER, works, works, || {
            rig.wait_for("full bar", |record| record.bar_end() == Some(COLOR));
            let draws = rig.record().draws();
            rig.want(rig.wanted(SENSOR, "#00ff00"));
            rig.wait_for("green bar", |record| record.bar_end() == Some([0, 255, 0]));
            thread::sleep(Duration::from_millis(100));
            let record = rig.record();
            let rects = record.calls.iter().filter_map(|call| match call.0 {
                Call::Draw(rect) => Some(rect),
                _ => None,
            });
            for rect in rects.skip(draws) {
                assert!(rect.y + rect.height <= 4, "{rect:?}");
            }
        });
        assert_eq!(rig.record().connects().len(), 1);
    }

    #[test]
    fn another_link_reconnects() {
        let rig = Rig::new(0.0);
        rig.run(SENSOR, NEVER, works, works, || {
            rig.wait_for("full frame", Record::is_covered);
            let mut wanted = rig.wanted(SENSOR, "#ffffff");
            wanted.link.port = Some("COM9".into());
            wanted.brightness = 70;
            rig.want(wanted);
            rig.wait_for("second full frame", |record| {
                record.links.len() == 2 && record.is_covered()
            });
        });
        let record = rig.record();
        assert_eq!(record.links, [(None, 20), (Some("COM9".into()), 70)]);
        let off = record.calls[1 + STRIPS].0;
        assert_eq!(off, Call::Screen(false));
        assert!(
            !record
                .calls
                .iter()
                .any(|call| matches!(call.0, Call::Brightness(_)))
        );
    }

    #[test]
    fn brightness_is_set_on_the_open_display() {
        let rig = Rig::new(0.0);
        rig.run(SENSOR, NEVER, works, works, || {
            rig.wait_for("full frame", Record::is_covered);
            rig.want(Wanted {
                brightness: 70,
                ..rig.wanted(SENSOR, "#ffffff")
            });
            rig.wait_for("brightness", |record| {
                record.calls.last().unwrap().0 == Call::Brightness(70)
            });
            thread::sleep(Duration::from_millis(100));
        });
        let record = rig.record();
        let calls = 1 + STRIPS + 1;
        assert_eq!(record.calls.len(), calls + 1);
        assert_eq!(record.calls[calls].0, Call::Screen(false));
    }

    #[test]
    fn a_failed_brightness_is_a_failed_send() {
        let rig = Rig::new(0.0);
        rig.run(SENSOR, SOON, works, works, || {
            rig.wait_for("full frame", Record::is_covered);
            rig.want(Wanted {
                brightness: REFUSED,
                ..rig.wanted(SENSOR, "#ffffff")
            });
            rig.wait_for("second full frame", |record| {
                record.links.len() == 2 && record.is_covered()
            });
        });
        assert_eq!(rig.record().links[1], (None, REFUSED));
        assert!(rig.record().messages().is_empty());
    }

    #[test]
    fn a_scene_that_arrives_in_the_dark_is_drawn_in_the_light() {
        let rig = Rig::new(100.0);
        rig.run(SENSOR, NEVER, works, works, || {
            rig.wait_for("full bar", |record| record.bar_end() == Some(COLOR));
            rig.set_dark(true);
            assert!(rig.dark.wait_confirmed(PATIENCE));
            let calls = rig.record().calls.len();
            rig.want(rig.wanted(SENSOR, "#00ff00"));
            thread::sleep(Duration::from_millis(100));
            assert_eq!(rig.record().calls.len(), calls);
            rig.set_dark(false);
            rig.wait_for("green picture", |record| {
                record.is_covered() && record.bar_end() == Some([0, 255, 0])
            });
        });
        assert_eq!(rig.record().connects().len(), 2);
    }

    #[test]
    fn nothing_wanted_means_no_connection() {
        let rig = Rig::new(0.0);
        let before = thread_cpu_time();
        rig.run_empty(SOON, works, works, || {
            thread::sleep(Duration::from_millis(200));
            assert!(rig.record().calls.is_empty());
            // Sleep must not wait for a display that is not there.
            rig.set_dark(true);
            assert!(rig.dark.wait_confirmed(PATIENCE));
        });
        assert!(thread_cpu_time() - before < Duration::from_millis(100));
        assert!(rig.record().calls.is_empty());
    }

    #[test]
    fn the_latest_state_wins() {
        let rig = Rig::new(100.0);
        rig.run_empty(NEVER, works, works, || {
            rig.inbox.put(rig.wanted(SENSOR, "#ff0000"));
            rig.want(rig.wanted(SENSOR, "#00ff00"));
            rig.wait_for("green bar", |record| {
                assert_ne!(record.pixels.first(), Some(&Some([255, 0, 0])));
                record.bar_end() == Some([0, 255, 0])
            });
        });
        assert_eq!(rig.record().connects().len(), 1);
    }

    #[test]
    fn reports_come_once_per_change() {
        let rig = Rig::new(0.0);
        let third_works = |index| match index {
            0 | 1 => Err(io::ErrorKind::NotFound.into()),
            _ => Ok(()),
        };
        rig.run(SENSOR, SOON, third_works, works, || {
            rig.wait_for("full frame", Record::is_covered);
            rig.set(Some(100.0));
            rig.wait_for("full bar", |record| record.bar_end() == Some(COLOR));
            rig.set_dark(true);
            assert!(rig.dark.wait_confirmed(PATIENCE));
            rig.set_dark(false);
            rig.wait_for("sixth report", |record| record.reports.len() == 6);
        });
        let report = |display, shown| Report { display, shown };
        assert_eq!(
            rig.record().reports,
            [
                report(DisplayStatus::NotFound, None),
                report(connected("COM1"), None),
                report(connected("COM1"), Some(1)),
                report(dark(&[DarkReason::Locked]), None),
                report(connected("COM1"), None),
                report(connected("COM1"), Some(1)),
            ]
        );
    }

    #[test]
    fn a_display_that_takes_nothing_never_counts_as_connected() {
        let rig = Rig::new(0.0);
        let hangs = |_| Err(io::ErrorKind::TimedOut.into());
        rig.run(SENSOR, Duration::from_millis(5), works, hangs, || {
            rig.wait_for("fourth attempt", |record| record.connects().len() >= 4);
        });
        let report = Report {
            display: DisplayStatus::NotResponding,
            shown: None,
        };
        assert_eq!(rig.record().reports, [report]);
    }

    #[test]
    fn a_stop_before_the_first_strip_does_not_count_as_connected() {
        let rig = Rig::new(0.0);
        let stops = |index| {
            rig.stop.store(index == 1, Ordering::Release);
            Ok(())
        };
        let hangs = |_| Err(io::ErrorKind::TimedOut.into());
        rig.run(SENSOR, Duration::from_millis(5), stops, hangs, || {
            rig.wait_for("second attempt", |record| record.connects().len() == 2);
        });
        let report = Report {
            display: DisplayStatus::NotResponding,
            shown: None,
        };
        assert_eq!(rig.record().reports, [report]);
    }

    #[test]
    fn a_new_scene_keeps_the_shift() {
        let rig = Rig::new(50.0);
        let with_shift = |every: Option<Duration>| Wanted {
            shift: every.map(shift),
            ..rig.wanted(SENSOR, "#ffffff")
        };
        rig.run_shifting(Some(shift(NEVER)), SENSOR, NEVER, works, works, || {
            let middle = usize::from(SIDE) / 2;
            let start = |record: &Record| record.fill_end().abs_diff(middle) == 4;
            rig.wait_for("a moved bar", start);
            let mut wanted = with_shift(Some(NEVER));
            // Only the first one starts a walk.
            wanted.shift.as_mut().unwrap().step += 4;
            rig.want(wanted);
            thread::sleep(Duration::from_millis(100));
            assert!(start(&rig.record()));

            rig.want(with_shift(None));
            rig.wait_for("a bar in its place", |record| record.fill_end() == middle);
            rig.want(with_shift(Some(NEVER)));
            rig.wait_for("a moved bar", start);
        });
        assert_eq!(rig.record().connects().len(), 1);
    }

    #[test]
    fn a_flash_of_dark_during_a_frame_loses_no_pixels() {
        let rig = Rig::new(0.0);
        rig.ends_dark.store(true, Ordering::Release);
        let dark = Arc::clone(&rig.dark);
        let darkens = move |index| {
            if index == STRIPS + 1 {
                dark.set(DarkReason::Locked, true);
            }
            Ok(())
        };
        rig.run(SENSOR, NEVER, works, darkens, || {
            rig.wait_for("the first number", |record| record.shown() == Some(1));
            rig.record().pixels.fill(None);
            rig.inbox.redraw(2);
            rig.sensors.waker().wake();
            // The rig checks that no number comes before the last strip.
            rig.wait_for("the second number", |record| record.shown() == Some(2));
        });
        let record = rig.record();
        assert_eq!(record.connects().len(), 1);
        assert_eq!(record.draws(), STRIPS + 2 + STRIPS);
        let shown: Vec<_> = record.reports.iter().map(|report| report.shown).collect();
        assert_eq!(shown, [None, Some(1), None, Some(2)]);
    }

    fn connected(port: &str) -> DisplayStatus {
        DisplayStatus::Connected {
            model: lrs_lcd::models()[0].name.into(),
            port: port.into(),
        }
    }

    fn dark(reasons: &[DarkReason]) -> DisplayStatus {
        DisplayStatus::Dark {
            reasons: reasons.to_vec(),
        }
    }

    fn numbered(number: u64, wanted: Wanted) -> Wanted {
        Wanted { number, ..wanted }
    }

    #[test]
    fn a_number_counts_only_when_it_is_on_the_display() {
        let rig = Rig::new(100.0);
        let fails_once = |index| match index {
            1 => Err(io::ErrorKind::NotFound.into()),
            _ => Ok(()),
        };
        // The rig checks that no number comes before the last strip.
        rig.run(SENSOR, SOON, fails_once, works, || {
            // Without a reading, the bar of the second scene would still grow when its number comes.
            rig.wait_for("full bar", |record| {
                record.bar_end() == Some(COLOR) && record.shown() == Some(1)
            });
            rig.set_dark(true);
            rig.wait_for("the dark", |record| record.shown().is_none());
            rig.want(numbered(2, rig.wanted(SENSOR, "#00ff00")));
            thread::sleep(Duration::from_millis(50));
            assert_eq!(
                rig.record().reports.last().unwrap().display,
                dark(&[DarkReason::Locked])
            );
            rig.set_dark(false);
            rig.wait_for("the second number", |record| record.shown() == Some(2));
            assert_eq!(rig.record().bar_end(), Some([0, 255, 0]));
        });
        let record = rig.record();
        let missing = record
            .reports
            .iter()
            .find(|report| report.display == DisplayStatus::NotFound);
        assert_eq!(missing.unwrap().shown, None);
    }

    #[test]
    fn a_redraw_sends_the_whole_frame_again() {
        let rig = Rig::new(100.0);
        rig.run(SENSOR, NEVER, works, works, || {
            rig.wait_for("full bar", |record| {
                record.bar_end() == Some(COLOR) && record.shown() == Some(1)
            });
            let calls = {
                let mut record = rig.record();
                record.pixels.fill(None);
                record.calls.len()
            };
            rig.inbox.redraw(2);
            rig.sensors.waker().wake();
            rig.wait_for("the number of the redraw", |record| {
                record.shown() == Some(2)
            });
            let record = rig.record();
            assert!(record.is_covered());
            let draws = &record.calls[calls..];
            assert!(draws.iter().all(|call| matches!(call.0, Call::Draw(_))));
            assert_eq!(draws.len(), STRIPS);
        });
    }

    #[test]
    fn a_redraw_and_a_new_scene_together() {
        for redraw_is_last in [true, false] {
            let rig = Rig::new(100.0);
            rig.run(SENSOR, NEVER, works, works, || {
                rig.wait_for("full bar", |record| {
                    record.bar_end() == Some(COLOR) && record.shown() == Some(1)
                });
                let draws = rig.record().draws();
                let scene = |number| {
                    rig.inbox
                        .put(numbered(number, rig.wanted(SENSOR, "#00ff00")))
                };
                if redraw_is_last {
                    scene(2);
                    rig.inbox.redraw(3);
                } else {
                    rig.inbox.redraw(2);
                    scene(3);
                }
                rig.sensors.waker().wake();
                rig.wait_for("the higher number", |record| record.shown() == Some(3));
                let record = rig.record();
                assert_eq!(record.bar_end(), Some([0, 255, 0]));
                assert_eq!(record.draws(), draws + STRIPS);
            });
        }
    }

    #[test]
    fn a_redraw_without_a_display_waits() {
        let rig = Rig::new(0.0);
        let before = thread_cpu_time();
        let missing = |_| Err(io::ErrorKind::NotFound.into());
        rig.run(SENSOR, NEVER, missing, works, || {
            rig.wait_for("message", |record| !record.messages.is_empty());
            rig.inbox.redraw(2);
            rig.sensors.waker().wake();
            thread::sleep(Duration::from_millis(300));
        });
        assert!(thread_cpu_time() - before < Duration::from_millis(150));
        assert_eq!(rig.record().connects().len(), 1);
    }

    #[test]
    fn the_same_scene_again_sends_nothing() {
        let rig = Rig::new(100.0);
        rig.run(SENSOR, NEVER, works, works, || {
            rig.wait_for("full bar", |record| {
                record.bar_end() == Some(COLOR) && record.shown() == Some(1)
            });
            let draws = rig.record().draws();
            rig.want(numbered(2, rig.wanted(SENSOR, "#ffffff")));
            rig.wait_for("the second number", |record| record.shown() == Some(2));
            assert_eq!(rig.record().draws(), draws);
        });
    }

    #[test]
    fn the_port_and_the_reasons_are_reported() {
        let rig = Rig::new(0.0);
        let shows = |display: DisplayStatus| {
            rig.wait_for("the report", |record| {
                record
                    .reports
                    .last()
                    .is_some_and(|report| report.display == display)
            });
        };
        rig.run_empty(NEVER, works, works, || {
            let mut wanted = rig.wanted(SENSOR, "#ffffff");
            wanted.link.port = Some("COM9".into());
            rig.want(wanted);
            shows(connected("COM9"));
            rig.dark.set(DarkReason::TurnedOff, true);
            rig.set_dark(true);
            shows(dark(&[DarkReason::Locked, DarkReason::TurnedOff]));
            rig.set_dark(false);
            shows(dark(&[DarkReason::TurnedOff]));
        });
    }

    #[test]
    fn the_same_missing_sensors_are_one_warning() {
        let rig = Rig::new(0.0);
        rig.run("cpu/nope", NEVER, works, works, || {
            rig.wait_for("a warning", |record| record.messages.len() == 1);
            rig.want(rig.wanted("cpu/nope", "#00ff00"));
            thread::sleep(WARM_UP + Duration::from_millis(500));
            assert_eq!(rig.record().messages.len(), 1);
            rig.want(rig.wanted("cpu/neither", "#00ff00"));
            rig.wait_for("another warning", |record| record.messages.len() == 2);
        });
        assert_eq!(
            rig.record().messages()[1],
            "warning: no such sensor: cpu/neither"
        );
    }

    #[test]
    fn a_busy_port_is_told_apart() {
        let busy = io::Error::new(io::ErrorKind::PermissionDenied, "COM4 is used");
        let message = "COM4 is used".to_owned();
        assert_eq!(describe(&busy), DisplayStatus::Busy { message });
        let hung = io::Error::from(io::ErrorKind::TimedOut);
        assert_eq!(describe(&hung), DisplayStatus::NotResponding);
        let other = io::Error::other("x");
        let message = "x".to_owned();
        assert_eq!(describe(&other), DisplayStatus::Failed { message });
    }
}
