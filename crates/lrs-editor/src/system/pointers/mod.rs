//! Pointers that Windows or GPUI do not have, as real pointers of Windows.

pub mod drawing;

use std::cell::Cell;
use std::collections::HashMap;

use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, POINT, WPARAM};
use windows::Win32::Graphics::Gdi::{
    BITMAPINFO, BITMAPINFOHEADER, CreateBitmap, CreateDIBSection, DIB_RGB_COLORS, DeleteObject,
};
use windows::Win32::UI::HiDpi::{GetDpiForWindow, GetSystemMetricsForDpi};
use windows::Win32::UI::Input::KeyboardAndMouse::GetCapture;
use windows::Win32::UI::Shell::{DefSubclassProc, RemoveWindowSubclass, SetWindowSubclass};
use windows::Win32::UI::WindowsAndMessaging::{
    CreateIconIndirect, DestroyCursor, GetCursorPos, HCURSOR, HTCLIENT, ICONINFO, PostMessageW,
    SM_CXCURSOR, SetCursor, WM_MOUSEMOVE, WM_SETCURSOR, WindowFromPoint,
};

use crate::screen::pointer::Pointer;

const SUBCLASS: usize = 1;

#[derive(Default)]
pub struct Pointers {
    window: Option<HWND>,
    /// What the window answers when Windows asks for a pointer. In a box, because the window keeps
    /// its address.
    answer: Box<Cell<Option<HCURSOR>>>,
    /// By the side in pixels too, which depends on the monitor.
    made: HashMap<(Pointer, u32), Option<HCURSOR>>,
}

impl Pointers {
    /// From now on, `show` acts on this window. It must belong to this thread.
    pub fn attach(&mut self, window: HWND) {
        let answer = std::ptr::from_ref(&*self.answer) as usize;
        // SAFETY: `answer` stays at its address until `drop`, which removes the subclass first.
        let is_attached =
            unsafe { SetWindowSubclass(window, Some(on_message), SUBCLASS, answer) }.as_bool();
        self.window = is_attached.then_some(window);
    }

    /// Shows our pointer over the window, or the one of GPUI again.
    pub fn show(&mut self, pointer: Option<Pointer>) {
        let Some(window) = self.window else { return };
        let handle = pointer.and_then(|pointer| {
            // SAFETY: plain questions about a window of ours.
            let side = unsafe { GetSystemMetricsForDpi(SM_CXCURSOR, GetDpiForWindow(window)) };
            self.handle(pointer, u32::try_from(side).ok().filter(|&side| side > 0)?)
        });
        if self.answer.replace(handle) == handle || !has_mouse(window) {
            return;
        }
        // Windows asks only when the mouse moves, and not at all during a drag.
        // SAFETY: the handle lives as long as `self`, and the message has no pointers.
        unsafe {
            match handle {
                Some(_) => {
                    SetCursor(handle);
                }
                None => {
                    let what = LPARAM((WM_MOUSEMOVE << 16 | HTCLIENT) as isize);
                    let _ =
                        PostMessageW(Some(window), WM_SETCURSOR, WPARAM(window.0 as usize), what);
                }
            }
        }
    }

    /// The pointer of Windows with this picture; `None` if Windows refuses it.
    fn handle(&mut self, pointer: Pointer, side: u32) -> Option<HCURSOR> {
        let made = self.made.entry((pointer, side));
        *made.or_insert_with(|| make(&drawing::draw(pointer, side), side))
    }
}

impl Drop for Pointers {
    fn drop(&mut self) {
        // SAFETY: the subclass is ours, and nobody uses the handles after it. A window that is gone
        // is only an error.
        unsafe {
            if let Some(window) = self.window {
                let _ = RemoveWindowSubclass(window, Some(on_message), SUBCLASS);
            }
            for handle in self.made.values().flatten() {
                let _ = DestroyCursor(*handle);
            }
        }
    }
}

/// Whether the pointer over `window` is ours to choose.
fn has_mouse(window: HWND) -> bool {
    let mut at = POINT::default();
    // SAFETY: `at` is valid during the call.
    unsafe {
        GetCapture() == window || (GetCursorPos(&mut at).is_ok() && WindowFromPoint(at) == window)
    }
}

/// Answers before GPUI does.
extern "system" fn on_message(
    window: HWND,
    message: u32,
    wparam: WPARAM,
    lparam: LPARAM,
    _: usize,
    answer: usize,
) -> LRESULT {
    if message == WM_SETCURSOR && lparam.0 as u32 & 0xffff == HTCLIENT {
        // SAFETY: `attach` gave this address, and it is valid as long as the subclass.
        let answer = unsafe { &*(answer as *const Cell<Option<HCURSOR>>) }.get();
        if answer.is_some() {
            // SAFETY: the handle is destroyed only after the subclass is removed.
            unsafe { SetCursor(answer) };
            return LRESULT(1);
        }
    }
    // SAFETY: the message goes on as it came.
    unsafe { DefSubclassProc(window, message, wparam, lparam) }
}

/// A pointer whose hot spot is in the middle.
fn make(picture: &[[u8; 4]], side: u32) -> Option<HCURSOR> {
    let length = i32::try_from(side).ok()?;
    let info = BITMAPINFO {
        bmiHeader: BITMAPINFOHEADER {
            biSize: size_of::<BITMAPINFOHEADER>() as u32,
            biWidth: length,
            // Negative: the first row is at the top.
            biHeight: -length,
            biPlanes: 1,
            biBitCount: 32,
            ..Default::default()
        },
        ..Default::default()
    };
    // One bit for each pixel, in rows of whole words. Windows ignores it because of the alpha.
    let mask = vec![0u8; (side.div_ceil(16) * 2 * side) as usize];
    let mut pixels = std::ptr::null_mut();
    // SAFETY: `info` and `mask` are as large as they say, `pixels` has room for `side * side` pixels
    // of four bytes, and Windows copies both bitmaps before they are deleted.
    unsafe {
        let color = CreateDIBSection(None, &info, DIB_RGB_COLORS, &mut pixels, None, 0).ok()?;
        let pixels = std::slice::from_raw_parts_mut(pixels.cast::<[u8; 4]>(), picture.len());
        for (pixel, &[red, green, blue, alpha]) in pixels.iter_mut().zip(picture) {
            *pixel = [blue, green, red, alpha];
        }
        let mask = CreateBitmap(length, length, 1, 1, Some(mask.as_ptr().cast()));
        let icon = CreateIconIndirect(&ICONINFO {
            fIcon: false.into(),
            xHotspot: side / 2,
            yHotspot: side / 2,
            hbmMask: mask,
            hbmColor: color,
        });
        let _ = DeleteObject(color.into());
        let _ = DeleteObject(mask.into());
        icon.ok().map(|icon| HCURSOR(icon.0))
    }
}

#[cfg(test)]
mod tests {
    use windows::Win32::Graphics::Gdi::DeleteObject;
    use windows::Win32::UI::WindowsAndMessaging::{GetIconInfo, HICON, ICONINFO};

    use super::drawing::tests::ALL;
    use super::*;

    #[test]
    fn windows_takes_every_pointer() {
        let mut pointers = Pointers::default();
        for side in [32, 48] {
            for pointer in ALL {
                let handle = pointers.handle(pointer, side).unwrap();
                let mut info = ICONINFO::default();
                // SAFETY: the handle lives as long as `pointers`; the bitmaps are ours to delete.
                unsafe {
                    GetIconInfo(HICON(handle.0), &mut info).unwrap();
                    let _ = DeleteObject(info.hbmColor.into());
                    let _ = DeleteObject(info.hbmMask.into());
                }
                assert!(!info.fIcon.as_bool());
                assert_eq!([info.xHotspot, info.yHotspot], [side / 2; 2]);
                assert_eq!(pointers.handle(pointer, side), Some(handle));
            }
        }
        let [small, large] = [32, 48].map(|side| pointers.handle(Pointer::OpenHand, side));
        assert_ne!(small, large);
    }
}
