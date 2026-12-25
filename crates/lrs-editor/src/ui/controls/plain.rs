//! The value as TOML, for controls that the editor does not know.

use super::field::{self, TOML};
use super::*;

pub fn build(value: &Value, setting: Setting, window: &mut Window, cx: &mut App) -> Built {
    field::build(TOML, value, setting, window, cx)
}
