use std::sync::{Condvar, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

#[derive(Clone, Copy)]
pub enum Reason {
    Suspended,
    MonitorsOff,
    Locked,
}

/// Whether the display should be off, and whether it already is.
pub struct Dark {
    state: Mutex<State>,
    confirmed: Condvar,
}

struct State {
    reasons: [bool; 3],
    is_confirmed: bool,
}

impl Dark {
    pub const fn new() -> Self {
        Self {
            state: Mutex::new(State {
                reasons: [false; 3],
                is_confirmed: false,
            }),
            confirmed: Condvar::new(),
        }
    }

    pub fn set(&self, reason: Reason, is_on: bool) {
        let mut state = self.lock();
        let was_wanted = state.is_wanted();
        state.reasons[reason as usize] = is_on;
        if state.is_wanted() != was_wanted {
            state.is_confirmed = false;
        }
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

    /// Returns whether the display went off within `limit`.
    pub fn wait_confirmed(&self, limit: Duration) -> bool {
        self.confirmed
            .wait_timeout_while(self.lock(), limit, |state| !state.is_confirmed)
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
        self.reasons.contains(&true)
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
}
