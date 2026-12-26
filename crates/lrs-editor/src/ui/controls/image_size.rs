//! A size, or that of the picture itself.

use gpui_kit::component::Sizable;
use gpui_kit::component::checkbox::Checkbox;
use gpui_kit::prelude::*;
use gpui_kit::{Context, IntoElement, Render, div};
use rust_i18n::t;

use super::*;
use crate::theme::document::pair_value;
use crate::ui::style::{ROW, space};

struct ImageSize {
    sides: Option<Built>,
    setting: Setting,
}

pub fn build(value: &Value, setting: Setting, window: &mut Window, cx: &mut App) -> Built {
    let view = cx.new(|_| ImageSize {
        sides: None,
        setting,
    });
    let show = {
        let view = view.clone();
        move |value: &Value, window: &mut Window, cx: &mut App| {
            view.update(cx, |size, cx| size.show(value, window, cx));
        }
    };
    show(value, window, cx);
    Built {
        view: view.into(),
        number: None,
        show: Box::new(show),
    }
}

impl ImageSize {
    fn show(&mut self, value: &Value, window: &mut Window, cx: &mut Context<Self>) {
        match &self.sides {
            _ if !value.is_array() => self.sides = None,
            Some(sides) => (sides.show)(value, window, cx),
            None => {
                let setting = self.setting.clone();
                self.sides = Some(pair::build(["W", "H"], SIDE, value, setting, window, cx));
            }
        }
        cx.notify();
    }

    fn toggle(&mut self, is_own: bool, window: &mut Window, cx: &mut Context<Self>) {
        let value = if is_own {
            Some("auto".into())
        } else {
            // From the size it has now.
            let editing = self.setting.state.read(cx).editing();
            let bounds = editing
                .and_then(|editing| editing.scene().elements()[editing.selected()?].bounds());
            bounds.map(|b| pair_value([b.size.width, b.size.height].map(i64::from)))
        };
        if let Some(value) = value {
            let change = Rc::clone(&self.setting.change);
            // The panel then shows the new value here.
            window.defer(cx, move |window, cx| {
                let _ = change(value, window, cx);
            });
        }
    }
}

impl Render for ImageSize {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let own = Checkbox::new("own-size")
            .small()
            .label(t!("properties.own-size").into_owned())
            .checked(self.sides.is_none())
            .on_click(cx.listener(|size, is_own, window, cx| size.toggle(*is_own, window, cx)));
        div()
            .flex()
            .flex_col()
            .gap(space::XS)
            .child(div().h(ROW).flex().items_center().child(own))
            .children(self.sides.as_ref().map(|sides| sides.view.clone()))
    }
}
