use std::sync::{Condvar, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use lrs_control::OffWhen;

#[derive(Clone, Copy)]
pub enum Reason {
    Suspended,
    MonitorsOff,
    Locked,
    /// By the user.
    TurnedOff,
}

/// Whether the display should be off, and whether it already is.
pub struct Dark {
    state: Mutex<State>,
    confirmed: Condvar,
}

struct State {
    reasons: [bool; 4],
    followed: OffWhen,
    is_confirmed: bool,
}

impl Dark {
    pub(crate) const fn new() -> Self {
        Self {
            state: Mutex::new(State {
                reasons: [false; 4],
                followed: OffWhen {
                    sleep: true,
                    locked: true,
                    monitors_off: true,
                },
                is_confirmed: false,
            }),
            confirmed: Condvar::new(),
        }
    }

    pub fn set(&self, reason: Reason, is_on: bool) {
        self.change(|state| state.reasons[reason as usize] = is_on);
    }

    /// Which reasons count. The others are remembered.
    pub fn follow(&self, followed: OffWhen) {
        self.change(|state| state.followed = followed);
    }

    fn change(&self, change: impl FnOnce(&mut State)) {
        let mut state = self.lock();
        let was_wanted = state.is_wanted();
        change(&mut state);
        if state.is_wanted() != was_wanted {
            state.is_confirmed = false;
            self.confirmed.notify_all();
        }
    }

    pub fn has(&self, reason: Reason) -> bool {
        self.lock().reasons[reason as usize]
    }

    pub fn is_wanted(&self) -> bool {
        self.lock().is_wanted()
    }

    /// The display is off now.
    pub fn confirm(&self) {
        let mut state = self.lock();
        state.is_confirmed = state.is_wanted();
        self.confirmed.notify_all();
    }

    /// Returns whether the display went off within `limit`; at once if it should stay on.
    pub fn wait_confirmed(&self, limit: Duration) -> bool {
        self.confirmed
            .wait_timeout_while(self.lock(), limit, |state| {
                state.is_wanted() && !state.is_confirmed
            })
            .unwrap_or_else(PoisonError::into_inner)
            .0
            .is_confirmed
    }

    fn lock(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

impl State {
    fn is_wanted(&self) -> bool {
        let OffWhen {
            sleep,
            locked,
            monitors_off,
        } = self.followed;
        let [is_suspended, is_monitor_off, is_locked, is_turned_off] = self.reasons;
        is_suspended && sleep
            || is_monitor_off && monitors_off
            || is_locked && locked
            || is_turned_off
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn waking_a_locked_pc_keeps_it_dark() {
        let dark = Dark::new();
        dark.set(Reason::Locked, true);
        dark.set(Reason::Suspended, true);
        dark.set(Reason::Suspended, false);
        assert!(dark.is_wanted());
        dark.set(Reason::Locked, false);
        assert!(!dark.is_wanted());
    }

    #[test]
    fn confirmation_lasts_until_the_light_returns() {
        let dark = Dark::new();
        dark.set(Reason::Locked, true);
        assert!(!dark.wait_confirmed(Duration::ZERO));
        dark.confirm();
        dark.set(Reason::Suspended, true);
        assert!(dark.wait_confirmed(Duration::ZERO));
        dark.set(Reason::Locked, false);
        dark.set(Reason::Suspended, false);
        dark.set(Reason::Locked, true);
        assert!(!dark.wait_confirmed(Duration::ZERO));
    }

    fn off_when(locked: bool) -> OffWhen {
        OffWhen {
            sleep: false,
            locked,
            monitors_off: false,
        }
    }

    #[test]
    fn only_followed_reasons_count() {
        let dark = Dark::new();
        dark.follow(off_when(false));
        dark.set(Reason::Locked, true);
        assert!(!dark.is_wanted());
        dark.follow(off_when(true));
        assert!(dark.is_wanted());
        assert!(!dark.wait_confirmed(Duration::ZERO));
        dark.confirm();
        dark.follow(off_when(false));
        assert!(!dark.is_wanted());
    }

    #[test]
    fn turned_off_ignores_the_switches() {
        let dark = Dark::new();
        dark.follow(off_when(false));
        dark.set(Reason::TurnedOff, true);
        assert!(dark.is_wanted());
        dark.set(Reason::TurnedOff, false);
        assert!(!dark.is_wanted());
    }

    #[test]
    fn nobody_waits_for_a_display_that_stays_on() {
        let dark = Dark::new();
        dark.follow(off_when(false));
        dark.set(Reason::Suspended, true);
        let started = std::time::Instant::now();
        assert!(!dark.wait_confirmed(Duration::from_secs(5)));
        assert!(started.elapsed() < Duration::from_millis(100));
    }

    #[test]
    fn a_reason_can_be_asked_for() {
        let dark = Dark::new();
        dark.set(Reason::Locked, true);
        assert!(!dark.has(Reason::TurnedOff));
        dark.set(Reason::TurnedOff, true);
        assert!(dark.has(Reason::TurnedOff));
    }
}
