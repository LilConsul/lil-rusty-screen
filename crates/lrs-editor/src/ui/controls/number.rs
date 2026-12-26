use gpui_kit::AppContext as _;

use super::field::{Field, NUMBER};
use super::*;

pub fn build(
    limits: Limits,
    value: &Value,
    setting: Setting,
    window: &mut Window,
    cx: &mut App,
) -> Built {
    let Setting { key, state, change } = setting;
    let field =
        cx.new(|cx| Field::new(key, NUMBER, value, change, window, cx).with_scale(limits, state));
    Built {
        number: Some(Box::new({
            let field = field.clone();
            move |_| Some(field.clone())
        })),
        ..Built::field(field)
    }
}
