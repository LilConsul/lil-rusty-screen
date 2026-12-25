//! A text with sensors, and a button that inserts one at the cursor.

use gpui_kit::AppContext as _;

use super::field::{Field, TEXT};
use super::sensor::menu;
use super::*;

pub fn build(value: &Value, setting: Setting, window: &mut Window, cx: &mut App) -> Built {
    let Setting { key, state, change } = setting;
    let field = cx.new(|cx| {
        Field::new(key, TEXT, value, change, window, cx).with_suffix(move |field, _, _| {
            let field = field.clone();
            menu(key, &state, move |id, window, cx| {
                let input = field.read(cx).input().clone();
                input.update(cx, |input, cx| {
                    input.insert(format!("{{{id}}}"), window, cx);
                    input.focus(window, cx);
                });
            })
        })
    });
    Built::field(field)
}
