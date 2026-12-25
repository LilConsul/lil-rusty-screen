use super::pick::{self, Choice};
use super::*;
use crate::i18n::name;

pub fn build(
    choices: &'static [(&'static str, &'static str)],
    value: &Value,
    setting: Setting,
    window: &mut Window,
    cx: &mut App,
) -> Built {
    let choices = choices.iter().map(|&(key, english)| Choice {
        value: key.into(),
        name: name(&format!("choice.{key}"), english),
    });
    pick::build(choices.collect(), value, setting, window, cx)
}
