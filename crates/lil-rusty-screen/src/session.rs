//! Learns from Windows about sleep, monitors turned off, locking and shutdown.

use std::sync::{OnceLock, mpsc};
use std::thread;
use std::time::Duration;

use lrs_control::{DarkReason, OffWhen};
use windows::Win32::Foundation::{HANDLE, HWND, LPARAM, LRESULT, WPARAM};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::Power::{POWERBROADCAST_SETTING, RegisterPowerSettingNotification};
use windows::Win32::System::RemoteDesktop::{
    NOTIFY_FOR_THIS_SESSION, WTSRegisterSessionNotification,
};
use windows::Win32::System::SystemServices::GUID_CONSOLE_DISPLAY_STATE;
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DEVICE_NOTIFY_WINDOW_HANDLE, DefWindowProcW, DispatchMessageW, GetMessageW,
    MSG, PBT_APMRESUMEAUTOMATIC, PBT_APMSUSPEND, PBT_POWERSETTINGCHANGE, RegisterClassW,
    WM_ENDSESSION, WM_POWERBROADCAST, WM_WTSSESSION_CHANGE, WNDCLASSW, WS_OVERLAPPED,
    WTS_SESSION_LOCK, WTS_SESSION_UNLOCK,
};
use windows::core::w;

use crate::dark::Dark;
use crate::{log, stop, tray};

/// Windows suspends after about 2 s, whether we are ready or not.
const SUSPEND_LIMIT: Duration = Duration::from_millis(1800);

static DARK: Dark = Dark::new();
static WINDOW: OnceLock<isize> = OnceLock::new();

/// Needs `stop::install` first: it shares the waker.
pub fn watch(off_when: OffWhen) -> &'static Dark {
    DARK.follow(off_when);
    let window = start_window().inspect(|&window| {
        let _ = WINDOW.set(window);
    });
    if let Err(error) = window.and_then(follow_monitors) {
        log::line(&format!(
            "warning: the display may not follow sleep, locking and shutdown: {error}"
        ));
    }
    &DARK
}

/// The handle of the hidden window, if `watch` could create it.
pub fn window() -> Option<isize> {
    WINDOW.get().copied()
}

pub(crate) fn is_turned_off() -> bool {
    DARK.has(DarkReason::TurnedOff)
}

/// Returns the window's handle as a number, because `HWND` cannot leave its thread.
fn start_window() -> windows::core::Result<isize> {
    let (sender, receiver) = mpsc::channel();
    thread::Builder::new()
        .name("session".into())
        .spawn(move || {
            let window = create_window();
            let is_created = window.is_ok();
            let _ = sender.send(window.map(|window| window.0 as isize));
            if is_created {
                run_messages();
            }
        })?;
    receiver.recv().expect("the thread always answers")
}

fn create_window() -> windows::core::Result<HWND> {
    let class = w!("lil-rusty-screen session");
    // SAFETY: the class name and the procedure live for the whole program.
    unsafe {
        let instance = GetModuleHandleW(None)?.into();
        RegisterClassW(&WNDCLASSW {
            lpfnWndProc: Some(on_message),
            hInstance: instance,
            lpszClassName: class,
            ..Default::default()
        });
        // Never shown. A message-only window would not get power and shutdown messages.
        let window = CreateWindowExW(
            Default::default(),
            class,
            class,
            WS_OVERLAPPED,
            0,
            0,
            0,
            0,
            None,
            None,
            Some(instance),
            None,
        )?;
        // The window is still good for the rest.
        if let Err(error) = WTSRegisterSessionNotification(window, NOTIFY_FOR_THIS_SESSION) {
            log::line(&format!(
                "warning: the display may not follow locking: {error}"
            ));
        }
        Ok(window)
    }
}

/// Windows answers with the current state at once, then reports every change.
fn follow_monitors(window: isize) -> windows::core::Result<()> {
    let window = HANDLE(window as *mut _);
    // SAFETY: the window lives as long as the process.
    unsafe {
        RegisterPowerSettingNotification(
            window,
            &GUID_CONSOLE_DISPLAY_STATE,
            DEVICE_NOTIFY_WINDOW_HANDLE,
        )?;
    }
    Ok(())
}

fn run_messages() {
    let mut message = MSG::default();
    // SAFETY: `message` outlives the calls.
    unsafe {
        while GetMessageW(&mut message, None, 0, 0).0 > 0 {
            DispatchMessageW(&message);
        }
    }
}

unsafe extern "system" fn on_message(
    window: HWND,
    message: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    match (message, wparam.0 as u32) {
        (WM_POWERBROADCAST, PBT_APMSUSPEND) => {
            set(DarkReason::Sleep, true);
            DARK.wait_confirmed(SUSPEND_LIMIT);
        }
        (WM_POWERBROADCAST, PBT_APMRESUMEAUTOMATIC) => set(DarkReason::Sleep, false),
        (WM_POWERBROADCAST, PBT_POWERSETTINGCHANGE) => {
            // SAFETY: with this event `lparam` points to the setting. Only the monitors' state is
            // registered: 0 is off, 1 on, 2 dimmed.
            let state = unsafe { (*(lparam.0 as *const POWERBROADCAST_SETTING)).Data[0] };
            set(DarkReason::MonitorsOff, state == 0);
        }
        (WM_WTSSESSION_CHANGE, WTS_SESSION_LOCK) => set(DarkReason::Locked, true),
        (WM_WTSSESSION_CHANGE, WTS_SESSION_UNLOCK) => set(DarkReason::Locked, false),
        // Windows may end the process as soon as this returns.
        (WM_ENDSESSION, 1..) => stop::stop_and_wait(),
        _ => tray::on_message(window, message, wparam, lparam),
    }
    // SAFETY: these are the arguments Windows passed in.
    unsafe { DefWindowProcW(window, message, wparam, lparam) }
}

pub(crate) fn set(reason: DarkReason, is_on: bool) {
    DARK.set(reason, is_on);
    stop::wake();
}

#[cfg(test)]
mod tests {
    use std::time::Instant;

    use windows::Win32::UI::WindowsAndMessaging::SendMessageW;

    use super::*;

    #[test]
    fn windows_messages_switch_the_dark() {
        let window = start_window().unwrap();
        let send = |message, event: u32| {
            let window = HWND(window as *mut _);
            // SAFETY: the window lives as long as the process.
            unsafe { SendMessageW(window, message, Some(WPARAM(event as usize)), None) };
        };
        send(WM_WTSSESSION_CHANGE, WTS_SESSION_LOCK);
        assert!(DARK.is_wanted());
        send(WM_WTSSESSION_CHANGE, WTS_SESSION_UNLOCK);
        assert!(!DARK.is_wanted());

        thread::scope(|scope| {
            scope.spawn(|| {
                while !DARK.is_wanted() {
                    thread::sleep(Duration::from_millis(1));
                }
                thread::sleep(Duration::from_millis(100));
                DARK.confirm();
            });
            let started = Instant::now();
            send(WM_POWERBROADCAST, PBT_APMSUSPEND);
            assert!(started.elapsed() >= Duration::from_millis(100));
        });
        assert!(DARK.is_wanted());
        send(WM_POWERBROADCAST, PBT_APMRESUMEAUTOMATIC);
        assert!(!DARK.is_wanted());

        let monitors = |state: u8| {
            let setting = POWERBROADCAST_SETTING {
                PowerSetting: GUID_CONSOLE_DISPLAY_STATE,
                DataLength: 4,
                Data: [state],
            };
            let window = HWND(window as *mut _);
            let event = WPARAM(PBT_POWERSETTINGCHANGE as usize);
            let setting = LPARAM(&raw const setting as isize);
            // SAFETY: the window lives as long as the process, `setting` longer than the call.
            unsafe { SendMessageW(window, WM_POWERBROADCAST, Some(event), Some(setting)) };
        };
        monitors(0);
        assert!(DARK.is_wanted());
        monitors(1);
        assert!(!DARK.is_wanted());
        // Dimmed monitors still show a picture.
        monitors(2);
        assert!(!DARK.is_wanted());

        DARK.follow(OffWhen {
            sleep: false,
            locked: false,
            monitors_off: false,
        });
        send(WM_WTSSESSION_CHANGE, WTS_SESSION_LOCK);
        assert!(!DARK.is_wanted());
        // An unwanted reason does not delay sleep.
        let started = Instant::now();
        send(WM_POWERBROADCAST, PBT_APMSUSPEND);
        assert!(started.elapsed() < Duration::from_millis(100));
        assert!(!DARK.is_wanted());
    }
}
