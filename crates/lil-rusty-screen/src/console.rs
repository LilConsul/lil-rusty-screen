//! Console setup the live view needs on Windows.

use std::io::{self, Write};

use windows::Win32::System::Console::{
    CONSOLE_MODE, CONSOLE_SCREEN_BUFFER_INFO, ENABLE_VIRTUAL_TERMINAL_PROCESSING, GetConsoleMode,
    GetConsoleScreenBufferInfo, GetStdHandle, STD_OUTPUT_HANDLE, SetConsoleCtrlHandler,
    SetConsoleMode,
};
use windows::core::BOOL;

/// Switches to the alternate screen (no scrollback, like `less` or `htop`) and hides
/// the cursor.
const ENTER_ALT_SCREEN: &str = "\x1b[?1049h\x1b[?25l";
/// Shows the cursor again and returns to the normal screen with its old contents.
const LEAVE_ALT_SCREEN: &str = "\x1b[?25h\x1b[?1049l";

/// Turns on ANSI escape handling for stdout, so the escapes below work in the
/// classic Windows 10 console host too (Windows Terminal has it on already).
///
/// Best effort: when stdout is not a console (redirected to a file or a pipe) or the
/// console refuses, nothing changes and the escapes are simply written as text.
pub fn enable_ansi() {
    // SAFETY: `GetStdHandle` has no preconditions; it returns the process's handle,
    // which we only borrow and never close.
    let Ok(handle) = (unsafe { GetStdHandle(STD_OUTPUT_HANDLE) }) else {
        return;
    };
    let mut mode = CONSOLE_MODE::default();
    // SAFETY: `handle` came from `GetStdHandle` and `mode` is a valid out-pointer; the
    // call fails harmlessly when the handle is null or not a console.
    if unsafe { GetConsoleMode(handle, &mut mode) }.is_err() {
        return;
    }
    // SAFETY: `handle` is a console output handle, as `GetConsoleMode` just confirmed.
    // Failure (a console without VT support) is ignored on purpose.
    let _ = unsafe { SetConsoleMode(handle, mode | ENABLE_VIRTUAL_TERMINAL_PROCESSING) };
}

/// Visible size of the console window as `(columns, rows)`, or `None` when stdout is
/// not a console.
pub fn size() -> Option<(usize, usize)> {
    // SAFETY: as in `enable_ansi`: no preconditions, the handle is only borrowed.
    let handle = unsafe { GetStdHandle(STD_OUTPUT_HANDLE) }.ok()?;
    let mut info = CONSOLE_SCREEN_BUFFER_INFO::default();
    // SAFETY: `info` is a valid out-pointer; the call fails harmlessly on a handle
    // that is not a console screen buffer.
    unsafe { GetConsoleScreenBufferInfo(handle, &mut info) }.ok()?;
    // The window rectangle, not the buffer size: the buffer can be thousands of rows tall.
    let window = info.srWindow;
    let columns = usize::try_from(window.Right - window.Left + 1).ok()?;
    let rows = usize::try_from(window.Bottom - window.Top + 1).ok()?;
    Some((columns, rows))
}

/// The live view's screen: while it exists, output goes to the alternate screen, so
/// redraws never scroll and the user's console comes back untouched afterwards.
///
/// Leaving happens on drop and on Ctrl+C / closing the window, which end the process
/// without running destructors.
pub struct AltScreen(());

impl AltScreen {
    /// Enters the alternate screen.
    pub fn enter() -> io::Result<Self> {
        // SAFETY: `leave_on_ctrl` is a plain `extern "system"` function that lives for
        // the whole program, as the handler list requires. Failure only means Ctrl+C
        // would leave the alternate screen active, so it is ignored.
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
    // Best effort: there is nobody left to report a failed write to.
    let _ = out.write_all(LEAVE_ALT_SCREEN.as_bytes());
    let _ = out.flush();
}

/// Runs on a separate system thread when the user presses Ctrl+C or closes the window.
unsafe extern "system" fn leave_on_ctrl(_event: u32) -> BOOL {
    leave_alt_screen();
    // Not handled: let the default handler terminate the process as usual.
    false.into()
}

/// Hands the pages the process is not touching back to the OS.
///
/// Loading the Windows and vendor libraries maps megabytes that are read once at
/// start-up; without this they stay in the working set that Task Manager shows.
/// Pages that are needed again are simply faulted back in.
pub fn trim_working_set() {
    use windows::Win32::System::ProcessStatus::EmptyWorkingSet;
    use windows::Win32::System::Threading::GetCurrentProcess;
    // SAFETY: the pseudo-handle of the current process is always valid.
    // Failing only means the memory stays resident, so the result is ignored.
    let _ = unsafe { EmptyWorkingSet(GetCurrentProcess()) };
}
