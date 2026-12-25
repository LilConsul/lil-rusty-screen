//! One file for each control of a property. `build` is the only place that knows which is which.

mod choice;
mod color;
mod corners;
mod field;
mod font;
mod image;
mod image_size;
mod number;
mod pair;
mod pick;
mod plain;
mod range;
mod sensor;
mod template;

use std::rc::Rc;

use gpui_kit::{AnyView, App, Entity, SharedString, Window};
use lrs_lcd::Size;
use lrs_theme::{Control, Property};
use toml_edit::Value;

use crate::storage::images::Fit;
use crate::ui::state::State;

/// Changes the theme, or says why it cannot.
pub type OnChange = Rc<dyn Fn(Value, &mut Window, &mut App) -> Result<(), SharedString>>;

pub type Show = Box<dyn Fn(&Value, &mut Window, &mut App)>;

pub struct Built {
    pub view: AnyView,
    /// Shows a value that changed elsewhere, without a change of its own.
    pub show: Show,
}

/// What some controls need besides the value.
#[derive(Clone)]
pub struct Setting {
    pub key: &'static str,
    pub state: Entity<State>,
    pub change: OnChange,
}

/// A picture in the theme's folder.
pub fn picture(value: &Value, fit: fn(Size) -> Fit, setting: Setting, cx: &mut App) -> Built {
    image::build(value, fit, setting, cx)
}

/// A text without sensors.
pub fn text(value: &Value, setting: Setting, window: &mut Window, cx: &mut App) -> Built {
    field::build(field::TEXT, value, setting, window, cx)
}

pub fn build(
    property: &'static Property,
    value: &Value,
    setting: Setting,
    window: &mut Window,
    cx: &mut App,
) -> Built {
    match property.control {
        Control::Template => template::build(value, setting, window, cx),
        Control::Sensor => sensor::build(value, setting, window, cx),
        Control::Range => range::build(value, setting, window, cx),
        Control::Number { .. } | Control::Count { .. } => number::build(value, setting, window, cx),
        Control::Corners { .. } => corners::build(value, setting, window, cx),
        Control::Color => color::build(value, setting, window, cx),
        Control::Choice(choices) => choice::build(choices, value, setting, window, cx),
        Control::Font => font::build(value, setting, window, cx),
        Control::Position => pair::build(["X", "Y"], value, setting, window, cx),
        Control::Size => pair::build(["W", "H"], value, setting, window, cx),
        Control::ImageSize => image_size::build(value, setting, window, cx),
        Control::Image => image::build(value, Fit::Inside, setting, cx),
        // Also for controls that are newer than the editor.
        _ => plain::build(value, setting, window, cx),
    }
}
