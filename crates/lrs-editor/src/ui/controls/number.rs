use super::field::{self, NUMBER};
use super::*;

pub fn build(value: &Value, setting: Setting, window: &mut Window, cx: &mut App) -> Built {
    field::build(NUMBER, value, setting, window, cx)
}
