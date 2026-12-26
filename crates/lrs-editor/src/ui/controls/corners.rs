//! One radius for all corners, or one for each.

use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::{Icon, Selectable, Sizable};
use gpui_kit::prelude::*;
use gpui_kit::{Context, IntoElement, Render, div};
use rust_i18n::t;
use toml_edit::Array;

use super::field::NUMBER;
use super::pair::parts;
use super::*;
use crate::screen::gesture::{radii, radii_value};
use crate::theme::document::number_value;
use crate::ui::style::space;

struct Corners {
    one: Built,
    four: Built,
    is_split: bool,
}

/// Four parts, also when all are the same.
fn split(value: &Value) -> Value {
    let radii = radii(value).unwrap_or_default();
    Value::Array(radii.map(number_value).into_iter().collect::<Array>())
}

pub fn build(
    limits: Limits,
    value: &Value,
    setting: Setting,
    window: &mut Window,
    cx: &mut App,
) -> Built {
    let first = |value: &Value| number_value(radii(value).unwrap_or_default()[0]);
    let change = Rc::clone(&setting.change);
    let four = Setting {
        change: Rc::new(move |value, window, cx| {
            let value = radii(&value).map_or(value, radii_value);
            change(value, window, cx)
        }),
        ..setting.clone()
    };
    let one = number::build(limits, &first(value), setting, window, cx);
    let labels = ["↖", "↗", "↘", "↙"];
    let radii = split(value);
    let four = parts(&labels, NUMBER, limits, false, &radii, four, window, cx);
    let view = cx.new(|_| Corners {
        one,
        four,
        is_split: value.is_array(),
    });
    Built {
        view: view.clone().into(),
        number: Some(Box::new({
            let view = view.clone();
            move |cx| {
                let corners = view.read(cx);
                let number = corners.one.number.as_ref().filter(|_| !corners.is_split)?;
                number(cx)
            }
        })),
        show: Box::new(move |value, window, cx| {
            view.update(cx, |corners, cx| {
                (corners.one.show)(&first(value), window, cx);
                (corners.four.show)(&split(value), window, cx);
                if value.is_array() && !corners.is_split {
                    corners.is_split = true;
                    cx.notify();
                }
            });
        }),
    }
}

impl Render for Corners {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let shown = if self.is_split { &self.four } else { &self.one };
        let button = Button::new("split-corners")
            .ghost()
            .small()
            .icon(Icon::empty().path("icons/scan.svg"))
            .tooltip(t!("properties.each-corner").into_owned())
            .selected(self.is_split)
            .on_click(cx.listener(|corners, _, _, cx| {
                corners.is_split = !corners.is_split;
                cx.notify();
            }));
        div()
            .flex()
            .items_start()
            .gap(space::XS)
            .child(div().flex_1().min_w_0().child(shown.view.clone()))
            .child(button)
    }
}
