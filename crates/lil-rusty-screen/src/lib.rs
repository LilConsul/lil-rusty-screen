//! What the console tool and the monitor share.

use std::time::Duration;

pub mod dark;
pub mod log;
pub mod session;
pub mod setup;
pub mod show;
pub mod stop;

/// Rates need two samples, and the slowest such collector (`processes`) samples every 2 s.
pub const WARM_UP: Duration = Duration::from_secs(3);
/// The pause between two attempts to open the display.
pub const RECONNECT: Duration = Duration::from_secs(2);
