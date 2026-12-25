//! Which of our own pointers the mouse shows. Views ask for one while they are painted; without a
//! wish, GPUI chooses.

use gpui_kit::prelude::*;
use gpui_kit::{App, Global, HitboxBehavior, IntoElement, Window, canvas};
use raw_window_handle::{HasWindowHandle, RawWindowHandle};
use windows::Win32::Foundation::HWND;

use crate::screen::pointer::Pointer;
use crate::system::pointers::Pointers;

#[derive(Default)]
struct Wishes {
    /// Of the frame that is being painted. The last one counts.
    wanted: Option<Pointer>,
    shown: Option<Pointer>,
    /// Made with the first frame, which has the window.
    pointers: Option<Pointers>,
}

impl Global for Wishes {}

pub fn want(pointer: Pointer, cx: &mut App) {
    cx.default_global::<Wishes>().wanted = Some(pointer);
}

/// Fills a `relative` element and asks for `pointer` while the mouse is over it.
pub fn over(pointer: Pointer) -> impl IntoElement {
    canvas(
        |bounds, window, _| window.insert_hitbox(bounds, HitboxBehavior::Normal),
        move |_, hitbox, window, cx| {
            if hitbox.is_hovered(window) {
                want(pointer, cx);
            }
        },
    )
    .absolute()
    .inset_0()
}

/// Asks for `pointer` wherever the mouse is.
pub fn everywhere(pointer: Pointer) -> impl IntoElement {
    canvas(|_, _, _| {}, move |_, _, _, cx| want(pointer, cx))
        .absolute()
        .size_0()
}

/// Shows what the frame asked for. Belongs once into every frame.
pub fn settled() -> impl IntoElement {
    canvas(
        // Before anything is painted.
        |_, _, cx| cx.default_global::<Wishes>().wanted = None,
        // What is dragged is painted after everything else.
        |_, _, window, cx| window.defer(cx, settle),
    )
    .absolute()
    .size_0()
}

fn settle(window: &mut Window, cx: &mut App) {
    let wishes = cx.default_global::<Wishes>();
    let wanted = wishes.wanted;
    wishes.shown = wanted;
    let pointers = wishes.pointers.get_or_insert_with(|| {
        let mut pointers = Pointers::default();
        if let Some(window) = handle(window) {
            pointers.attach(window);
        }
        pointers
    });
    pointers.show(wanted);
}

/// The windows of tests have none.
fn handle(window: &Window) -> Option<HWND> {
    match HasWindowHandle::window_handle(window).ok()?.as_raw() {
        RawWindowHandle::Win32(handle) => Some(HWND(handle.hwnd.get() as _)),
        _ => None,
    }
}

/// What the last frame asked for.
pub fn shown(cx: &App) -> Option<Pointer> {
    cx.try_global::<Wishes>()?.shown
}
