//! What the window shows under its bar, besides the editor itself.

pub mod gallery;
pub mod settings;
pub mod themes;

use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::{ActiveTheme, Icon, Sizable};
use gpui_kit::prelude::*;
use gpui_kit::{App, IntoElement, SharedString, TestSupportExt, div};
use lrs_theme::About;
use rust_i18n::t;

use crate::search::Search;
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

fn is_found(search: &Search, names: &[&str], about: Option<&About>) -> bool {
    let about = about.map(|about| [&about.description, &about.author]);
    let about = about.into_iter().flatten().filter_map(Option::as_deref);
    let texts: Vec<_> = names.iter().copied().chain(about).collect();
    search.finds(&texts)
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
