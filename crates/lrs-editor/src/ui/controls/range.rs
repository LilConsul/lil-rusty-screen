//! Two limits: numbers or sensors.

use super::field::{NUMBER, Syntax, TEXT};
use super::*;

const LIMIT: Syntax = Syntax {
    write: |value| match value.is_str() {
        true => (TEXT.write)(value),
        false => (NUMBER.write)(value),
    },
    read: |text| (NUMBER.read)(text).or_else(|_| (TEXT.read)(text)),
};

pub fn build(value: &Value, setting: Setting, window: &mut Window, cx: &mut App) -> Built {
    pair::parts(
        &["↦", "⇥"],
        LIMIT,
        Limits::NONE,
        true,
        value,
        setting,
        window,
        cx,
    )
}
