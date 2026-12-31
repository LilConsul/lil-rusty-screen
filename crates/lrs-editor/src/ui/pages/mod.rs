//! What the window shows under its bar, besides the editor itself.

pub mod gallery;
pub mod settings;
pub mod themes;

use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::{ActiveTheme, Icon, Sizable};
use gpui_kit::prelude::*;
use gpui_kit::{App, IntoElement, SharedString, TestSupportExt, div};
use rust_i18n::t;

use crate::storage::settings::Part;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Page {
    Editor,
    Themes,
    Settings,
}

/// Opens and closes a part of the page *Themes*.
fn arrow(part: &Part, is_open: bool) -> Button {
    let (icon, tooltip) = if is_open {
        ("icons/chevron-down.svg", t!("themes.collapse"))
    } else {
        ("icons/chevron-right.svg", t!("themes.expand"))
    };
    Button::new(SharedString::from(format!("collapse-{part}")))
        .small()
        .ghost()
        .icon(Icon::empty().path(icon))
        .tooltip(tooltip.into_owned())
}

/// The number of themes in a heading.
fn count(part: &Part, number: usize, cx: &App) -> impl IntoElement + use<> {
    div()
        .id(SharedString::from(format!("count-{part}")))
        .test_support()
        .text_sm()
        .text_color(cx.theme().muted_foreground)
        .child(number.to_string())
}
