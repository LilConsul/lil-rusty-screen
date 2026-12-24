use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Condvar, Mutex, OnceLock, PoisonError};
use std::time::Duration;

use lrs_sensors::Waker;
use windows::Win32::System::Console::{CTRL_BREAK_EVENT, CTRL_C_EVENT, SetConsoleCtrlHandler};
use windows::core::BOOL;

/// Windows allows 5 s after a close event.
const CLOSE_LIMIT: Duration = Duration::from_secs(4);

static STOP: AtomicBool = AtomicBool::new(false);
static WAKER: OnceLock<Waker> = OnceLock::new();
static FINISHED: Latch = Latch::new();

/// The returned flag is set, and `waker` woken, on Ctrl+C or when the console closes.
pub fn install(waker: Waker) -> &'static AtomicBool {
    let _ = WAKER.set(waker);
    // SAFETY: `on_event` is a plain function that lives for the whole program.
    if let Err(error) = unsafe { SetConsoleCtrlHandler(Some(on_event), true) } {
        crate::log::line(&format!(
            "warning: the display will stay on after Ctrl+C: {error}"
        ));
    }
    &STOP
}

/// Lets a pending console close proceed.
pub fn finished() {
    FINISHED.open();
}

pub fn wake() {
    if let Some(waker) = WAKER.get() {
        waker.wake();
    }
}

pub(crate) fn request() {
    STOP.store(true, Ordering::Release);
    wake();
}

/// Returns when the display is off, or when Windows is about to lose patience.
pub fn stop_and_wait() {
    request();
    FINISHED.wait(CLOSE_LIMIT);
}

unsafe extern "system" fn on_event(event: u32) -> BOOL {
    if [CTRL_C_EVENT, CTRL_BREAK_EVENT].contains(&event) {
        request();
    } else {
        // Windows ends the process as soon as this returns.
        stop_and_wait();
    }
    true.into()
}

struct Latch {
    is_open: Mutex<bool>,
    opened: Condvar,
}

impl Latch {
    const fn new() -> Self {
        Self {
            is_open: Mutex::new(false),
            opened: Condvar::new(),
        }
    }

    fn open(&self) {
        *self.is_open.lock().unwrap_or_else(PoisonError::into_inner) = true;
        self.opened.notify_all();
    }

    /// Returns whether it opened within `limit`.
    fn wait(&self, limit: Duration) -> bool {
        let is_open = self.is_open.lock().unwrap_or_else(PoisonError::into_inner);
        *self
            .opened
            .wait_timeout_while(is_open, limit, |is_open| !*is_open)
            .unwrap_or_else(PoisonError::into_inner)
            .0
    }
}

#[cfg(test)]
mod tests {
    use std::thread;

    use lrs_sensors::Sensors;

    use super::*;

    #[test]
    fn close_waits_for_the_latch() {
        let latch = Latch::new();
        assert!(!latch.wait(Duration::from_millis(1)));
        thread::scope(|scope| {
            let waiting = scope.spawn(|| latch.wait(Duration::from_secs(60)));
            latch.open();
            assert!(waiting.join().unwrap());
        });
    }

    #[test]
    fn events_set_the_flag_and_wake() {
        let sensors = Sensors::start(Vec::new());
        WAKER.set(sensors.waker()).unwrap();
        // SAFETY: the handler has no preconditions.
        assert!(unsafe { on_event(CTRL_C_EVENT) }.as_bool());
        assert!(STOP.load(Ordering::Acquire));
        assert_eq!(sensors.wait(0, Some(Duration::ZERO)), 1);
    }
}
