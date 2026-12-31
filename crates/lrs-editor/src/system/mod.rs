//! What comes from Windows: its fonts, its pointers, which programs run and start with it, the
//! recycle bin.

pub mod autostart;
pub mod fonts;
pub mod pointers;
mod recycle;

use std::sync::{Mutex, PoisonError};

use lrs_control::EDITOR_MUTEX;
use windows::Win32::Foundation::{
    CloseHandle, ERROR_ALREADY_EXISTS, GetLastError, HANDLE, WAIT_OBJECT_0,
};
use windows::Win32::System::Threading::{
    CreateEventW, CreateMutexW, INFINITE, SetEvent, WaitForSingleObject,
};
use windows::Win32::UI::WindowsAndMessaging::{ASFW_ANY, AllowSetForegroundWindow};
use windows::core::{HSTRING, PCWSTR};

pub use recycle::recycle;

/// The installer looks for this mutex, because it cannot see the event.
static OPEN: Mutex<Option<usize>> = Mutex::new(None);

/// Whether this is the only editor in this Windows session. Otherwise the first one is asked to
/// come to the front: it runs `show`, on a thread of its own.
pub fn first_instance(show: impl Fn() + Send + 'static) -> bool {
    let is_first = first(windows::core::w!("Local\\lil-rusty-screen-editor"), show);
    if is_first {
        show_open(true);
    }
    is_first
}

/// Whether other programs see that the editor is open. The end of the process ends it too.
pub fn show_open(is_open: bool) {
    let mut open = OPEN.lock().unwrap_or_else(PoisonError::into_inner);
    if is_open && open.is_none() {
        // SAFETY: the name is valid.
        let mutex = unsafe { CreateMutexW(None, false, &HSTRING::from(EDITOR_MUTEX)) };
        // A number, because a handle does not go to another thread.
        *open = mutex.ok().map(|mutex| mutex.0 as usize);
    } else if !is_open && let Some(mutex) = open.take() {
        // SAFETY: it is open, and nobody else has it.
        let _ = unsafe { CloseHandle(HANDLE(mutex as _)) };
    }
}

fn first(name: PCWSTR, show: impl Fn() + Send + 'static) -> bool {
    // SAFETY: `name` ends with a zero, and nothing comes between the two calls.
    let (event, is_known) = unsafe {
        let event = CreateEventW(None, false, false, name);
        (event, GetLastError() == ERROR_ALREADY_EXISTS)
    };
    // Without the event, a second window is better than none.
    let Ok(event) = event else { return true };
    if is_known {
        // SAFETY: `event` is open. Only the process of the user's last click may let another one
        // come to the front.
        unsafe {
            let _ = AllowSetForegroundWindow(ASFW_ANY);
            let _ = SetEvent(event);
            let _ = CloseHandle(event);
        }
        return false;
    }
    // A number, because a handle does not go to another thread. It is open as long as the process.
    let event = event.0 as usize;
    std::thread::spawn(move || {
        // SAFETY: nothing closes the event.
        while unsafe { WaitForSingleObject(HANDLE(event as _), INFINITE) } == WAIT_OBJECT_0 {
            show();
        }
    });
    true
}

#[cfg(test)]
pub(crate) mod tests {
    use std::sync::mpsc;
    use std::time::Duration;

    use windows::core::Owned;

    use super::*;

    /// Until the result is dropped.
    pub fn hold_mutex(name: &str) -> Owned<HANDLE> {
        // SAFETY: the name is valid, and only `Owned` closes the handle.
        unsafe { Owned::new(CreateMutexW(None, false, &HSTRING::from(name)).unwrap()) }
    }

    #[test]
    fn a_second_start_calls_the_first() {
        let name = HSTRING::from(format!("Local\\lrs-editor-test-{}", std::process::id()));
        let name = PCWSTR(name.as_ptr());
        let (sender, shown) = mpsc::channel();
        assert!(first(name, move || sender.send(()).unwrap()));
        assert!(shown.try_recv().is_err());
        for _ in 0..2 {
            assert!(!first(name, || panic!("the second one must not be shown")));
            shown.recv_timeout(Duration::from_secs(10)).unwrap();
        }
    }
}
