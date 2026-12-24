use std::io::{self, Write};

use windows::Win32::System::Console::{
    CONSOLE_MODE, CONSOLE_SCREEN_BUFFER_INFO, ENABLE_VIRTUAL_TERMINAL_PROCESSING, GetConsoleMode,
    GetConsoleScreenBufferInfo, GetStdHandle, STD_OUTPUT_HANDLE, SetConsoleCtrlHandler,
    SetConsoleMode,
};
use windows::core::BOOL;

/// Alternate screen (no scrollback) with the cursor hidden.
const ENTER_ALT_SCREEN: &str = "\x1b[?1049h\x1b[?25l";
const LEAVE_ALT_SCREEN: &str = "\x1b[?25h\x1b[?1049l";

/// The classic Windows 10 console needs this for ANSI escapes. Best effort.
pub fn enable_ansi() {
    // SAFETY: no preconditions; the handle is only borrowed.
    let Ok(handle) = (unsafe { GetStdHandle(STD_OUTPUT_HANDLE) }) else {
        return;
    };
    let mut mode = CONSOLE_MODE::default();
    // SAFETY: `mode` is a valid out-pointer; a non-console handle just fails.
    if unsafe { GetConsoleMode(handle, &mut mode) }.is_err() {
        return;
    }
    // SAFETY: `GetConsoleMode` just confirmed a console handle.
    let _ = unsafe { SetConsoleMode(handle, mode | ENABLE_VIRTUAL_TERMINAL_PROCESSING) };
}

pub fn size() -> Option<(usize, usize)> {
    // SAFETY: no preconditions; the handle is only borrowed.
    let handle = unsafe { GetStdHandle(STD_OUTPUT_HANDLE) }.ok()?;
    let mut info = CONSOLE_SCREEN_BUFFER_INFO::default();
    // SAFETY: `info` is a valid out-pointer; a non-console handle just fails.
    unsafe { GetConsoleScreenBufferInfo(handle, &mut info) }.ok()?;
    // The window rectangle, not the buffer: the buffer can be thousands of rows tall.
    let window = info.srWindow;
    let columns = usize::try_from(window.Right - window.Left + 1).ok()?;
    let rows = usize::try_from(window.Bottom - window.Top + 1).ok()?;
    Some((columns, rows))
}

/// Restored on drop, and by a handler on Ctrl+C or window close, which skip destructors.
pub struct AltScreen(());

impl AltScreen {
    pub fn enter() -> io::Result<Self> {
        // SAFETY: `leave_on_ctrl` is a plain function that lives for the whole program.
        let _ = unsafe { SetConsoleCtrlHandler(Some(leave_on_ctrl), true) };
        let mut out = io::stdout().lock();
        out.write_all(ENTER_ALT_SCREEN.as_bytes())?;
        out.flush()?;
        Ok(Self(()))
    }
}

impl Drop for AltScreen {
    fn drop(&mut self) {
        leave_alt_screen();
    }
}

fn leave_alt_screen() {
    let mut out = io::stdout().lock();
    let _ = out.write_all(LEAVE_ALT_SCREEN.as_bytes());
    let _ = out.flush();
}

unsafe extern "system" fn leave_on_ctrl(_event: u32) -> BOOL {
    leave_alt_screen();
    // Not handled: the default handler still terminates the process.
    false.into()
}

/// Libraries map megabytes read only at start-up; this drops them from the working set
/// that Task Manager shows.
pub fn trim_working_set() {
    use windows::Win32::System::ProcessStatus::EmptyWorkingSet;
    use windows::Win32::System::Threading::GetCurrentProcess;
    // SAFETY: the current-process pseudo-handle is always valid.
    let _ = unsafe { EmptyWorkingSet(GetCurrentProcess()) };
}
