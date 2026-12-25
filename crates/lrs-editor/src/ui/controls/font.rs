//! Fonts by their full names. The theme keeps the file's name.

use super::pick::{self, Choice};
use super::*;

pub fn build(value: &Value, setting: Setting, window: &mut Window, cx: &mut App) -> Built {
    let fonts = setting.state.read(cx).fonts().iter().map(|font| Choice {
        value: font.file.clone().into(),
        name: font.name.clone().into(),
    });
    pick::build(fonts.collect(), value, setting, window, cx)
}
