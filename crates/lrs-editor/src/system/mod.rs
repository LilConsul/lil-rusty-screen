//! What comes from Windows: its fonts, its pointers, which programs run and start with it, and the
//! recycle bin.

pub mod autostart;
pub mod fonts;
pub mod pointers;

use std::io;
use std::path::Path;

use windows::Win32::Foundation::{
    CloseHandle, ERROR_ALREADY_EXISTS, ERROR_CANCELLED, GetLastError, HANDLE, WAIT_OBJECT_0,
};
use windows::Win32::System::Com::{
    CLSCTX_ALL, COINIT_APARTMENTTHREADED, CoCreateInstance, CoInitializeEx, CoUninitialize,
};
use windows::Win32::System::Threading::{
    CreateEventW, INFINITE, OpenMutexW, SYNCHRONIZATION_SYNCHRONIZE, SetEvent, WaitForSingleObject,
};
use windows::Win32::UI::Shell::{
    FOF_ALLOWUNDO, FOF_NOCONFIRMATION, FOF_NOERRORUI, FOF_SILENT, FOF_WANTNUKEWARNING,
    FOFX_EARLYFAILURE, FOFX_RECYCLEONDELETE, FileOperation, IFileOperation, IShellItem,
    SHCreateItemFromParsingName,
};
use windows::Win32::UI::WindowsAndMessaging::{ASFW_ANY, AllowSetForegroundWindow};
use windows::core::{HSTRING, PCWSTR};

/// Whether this is the only editor in this Windows session. Otherwise the first one is asked to
/// come to the front: it runs `show`, on a thread of its own.
pub fn first_instance(show: impl Fn() + Send + 'static) -> bool {
    first(windows::core::w!("Local\\lil-rusty-screen-editor"), show)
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

/// Whether some program holds the mutex.
pub fn has_mutex(name: &str) -> bool {
    let name = HSTRING::from(name);
    // SAFETY: `name` is valid, and the handle is closed once.
    unsafe {
        let mutex = OpenMutexW(SYNCHRONIZATION_SYNCHRONIZE, false, &name);
        mutex.map(|mutex| CloseHandle(mutex)).is_ok()
    }
}

/// Moves the folder to the recycle bin. Where there is none, Windows asks before it deletes.
pub fn recycle(folder: &Path) -> io::Result<()> {
    let folder = HSTRING::from(std::path::absolute(folder)?.as_os_str());
    // The shell needs a thread with a COM of its own kind.
    let thread = std::thread::spawn(move || {
        // SAFETY: each success is paired with `CoUninitialize`, after the last COM object is gone.
        unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED) }.ok()?;
        let result = move_to_bin(&folder);
        // SAFETY: as above.
        unsafe { CoUninitialize() };
        result
    });
    let result = thread.join();
    Ok(result.unwrap_or_else(|_| Err(windows::Win32::Foundation::E_UNEXPECTED.into()))?)
}

fn move_to_bin(folder: &HSTRING) -> windows::core::Result<()> {
    // SAFETY: COM is ready on this thread, and all objects end here.
    unsafe {
        let operation: IFileOperation = CoCreateInstance(&FileOperation, None, CLSCTX_ALL)?;
        operation.SetOperationFlags(
            FOF_ALLOWUNDO
                | FOF_NOCONFIRMATION
                | FOF_NOERRORUI
                | FOF_SILENT
                | FOF_WANTNUKEWARNING
                | FOFX_EARLYFAILURE
                | FOFX_RECYCLEONDELETE,
        )?;
        let item: IShellItem = SHCreateItemFromParsingName(folder, None)?;
        operation.DeleteItem(&item, None)?;
        operation.PerformOperations()?;
        match operation.GetAnyOperationsAborted()?.as_bool() {
            true => Err(ERROR_CANCELLED.into()),
            false => Ok(()),
        }
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use std::sync::mpsc;
    use std::time::Duration;

    use windows::Win32::System::Threading::CreateMutexW;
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
