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

use gpui_kit::prelude::*;
use gpui_kit::{AnyView, App, Entity, SharedString, Window};
use lrs_lcd::Size;
use lrs_theme::{Control, Lowest, Property};
use toml_edit::Value;

pub use self::field::Field;
use self::field::Limits;
pub use self::pick::Choice;
use crate::storage::images::Fit;
use crate::ui::state::State;

/// Changes the theme, or says why it cannot.
pub type OnChange = Rc<dyn Fn(Value, &mut Window, &mut App) -> Result<(), SharedString>>;

pub type NumberField = Box<dyn Fn(&App) -> Option<Entity<Field>>>;

pub type Show = Box<dyn Fn(&Value, &mut Window, &mut App)>;

pub struct Built {
    pub view: AnyView,
    /// The field that dragging the row's name changes.
    pub number: Option<NumberField>,
    /// Shows a value that changed elsewhere, without a change of its own.
    pub show: Show,
}

/// Of a width or a height.
const SIDE: Limits = Limits {
    lowest: Lowest::AtLeast(1.0),
    at_most: u16::MAX as f64,
};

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

/// A text that is used when the user presses Enter or goes elsewhere.
pub fn line(
    value: &Value,
    read: fn(&str) -> Result<Value, String>,
    setting: Setting,
    window: &mut Window,
    cx: &mut App,
) -> Built {
    let Setting { key, change, .. } = setting;
    let syntax = field::Syntax {
        read,
        ..field::TEXT
    };
    let field = cx.new(|cx| Field::new(key, syntax, value, change, window, cx).used_at_end());
    Built::field(field)
}

/// One of the choices, whose values are texts.
pub fn pick(
    choices: Vec<Choice>,
    value: &Value,
    setting: Setting,
    window: &mut Window,
    cx: &mut App,
) -> Built {
    pick::build(choices, value, setting, window, cx)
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
        Control::Number { lowest, at_most } => {
            let limits = Limits { lowest, at_most };
            number::build(limits, value, setting, window, cx)
        }
        Control::Count { at_most } => {
            number::build(Limits::up_to(at_most.into()), value, setting, window, cx)
        }
        Control::Corners { at_most } => {
            corners::build(Limits::up_to(at_most), value, setting, window, cx)
        }
        Control::Color => color::build(value, setting, window, cx),
        Control::Choice(choices) => choice::build(choices, value, setting, window, cx),
        Control::Font => font::build(value, setting, window, cx),
        Control::Position => pair::build(["X", "Y"], Limits::NONE, value, setting, window, cx),
        Control::Size => pair::build(["W", "H"], SIDE, value, setting, window, cx),
        Control::ImageSize => image_size::build(value, setting, window, cx),
        Control::Image => image::build(value, Fit::Inside, setting, cx),
        // Also for controls that are newer than the editor.
        _ => plain::build(value, setting, window, cx),
    }
}
