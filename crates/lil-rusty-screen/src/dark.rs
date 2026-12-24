use std::sync::{Condvar, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use lrs_control::{DarkReason, OffWhen};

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

    pub fn set(&self, reason: DarkReason, is_on: bool) {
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

    pub fn has(&self, reason: DarkReason) -> bool {
        self.lock().reasons[reason as usize]
    }

    pub fn is_wanted(&self) -> bool {
        self.lock().is_wanted()
    }

    /// Those that keep the display off now.
    pub fn reasons(&self) -> Vec<DarkReason> {
        self.lock().reasons()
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
        !self.reasons().is_empty()
    }

    fn reasons(&self) -> Vec<DarkReason> {
        let OffWhen {
            sleep,
            locked,
            monitors_off,
        } = self.followed;
        [
            (DarkReason::Sleep, sleep),
            (DarkReason::MonitorsOff, monitors_off),
            (DarkReason::Locked, locked),
            (DarkReason::TurnedOff, true),
        ]
        .into_iter()
        .filter(|&(reason, is_followed)| is_followed && self.reasons[reason as usize])
        .map(|(reason, _)| reason)
        .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn waking_a_locked_pc_keeps_it_dark() {
        let dark = Dark::new();
        dark.set(DarkReason::Locked, true);
        dark.set(DarkReason::Sleep, true);
        dark.set(DarkReason::Sleep, false);
        assert!(dark.is_wanted());
        dark.set(DarkReason::Locked, false);
        assert!(!dark.is_wanted());
    }

    #[test]
    fn confirmation_lasts_until_the_light_returns() {
        let dark = Dark::new();
        dark.set(DarkReason::Locked, true);
        assert!(!dark.wait_confirmed(Duration::ZERO));
        dark.confirm();
        dark.set(DarkReason::Sleep, true);
        assert!(dark.wait_confirmed(Duration::ZERO));
        dark.set(DarkReason::Locked, false);
        dark.set(DarkReason::Sleep, false);
        dark.set(DarkReason::Locked, true);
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
        dark.set(DarkReason::Locked, true);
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
        dark.set(DarkReason::TurnedOff, true);
        assert!(dark.is_wanted());
        dark.set(DarkReason::TurnedOff, false);
        assert!(!dark.is_wanted());
    }

    #[test]
    fn nobody_waits_for_a_display_that_stays_on() {
        let dark = Dark::new();
        dark.follow(off_when(false));
        dark.set(DarkReason::Sleep, true);
        let started = std::time::Instant::now();
        assert!(!dark.wait_confirmed(Duration::from_secs(5)));
        assert!(started.elapsed() < Duration::from_millis(100));
    }

    #[test]
    fn a_reason_can_be_asked_for() {
        let dark = Dark::new();
        dark.set(DarkReason::Locked, true);
        assert!(!dark.has(DarkReason::TurnedOff));
        dark.set(DarkReason::TurnedOff, true);
        assert!(dark.has(DarkReason::TurnedOff));
    }

    #[test]
    fn only_reasons_that_count_are_told() {
        let dark = Dark::new();
        for reason in [
            DarkReason::Locked,
            DarkReason::MonitorsOff,
            DarkReason::TurnedOff,
        ] {
            dark.set(reason, true);
        }
        dark.follow(off_when(true));
        assert_eq!(dark.reasons(), [DarkReason::Locked, DarkReason::TurnedOff]);
    }
}
