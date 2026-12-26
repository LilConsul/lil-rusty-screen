//! The name of a picture in the theme's folder, and a button that brings another one there.

use gpui_kit::component::Sizable;
use gpui_kit::component::button::Button;
use gpui_kit::prelude::*;
use gpui_kit::{Context, IntoElement, Render};
use lrs_lcd::Size;
use rust_i18n::t;

use super::*;
use crate::storage::images::Fit;
use crate::ui::state;

struct Image {
    /// `None` as long as there is no picture, such as for a colored background.
    file: Option<SharedString>,
    fit: fn(Size) -> Fit,
    setting: Setting,
}

pub fn build(value: &Value, fit: fn(Size) -> Fit, setting: Setting, cx: &mut App) -> Built {
    let view = cx.new(|_| Image {
        file: file(value),
        fit,
        setting,
    });
    Built {
        view: view.clone().into(),
        number: None,
        show: Box::new(move |value, _, cx| {
            view.update(cx, |image, cx| {
                image.file = file(value);
                cx.notify();
            });
        }),
    }
}

fn file(value: &Value) -> Option<SharedString> {
    let text = value.as_str().filter(|text| !text.starts_with('#'))?;
    Some(text.to_owned().into())
}

impl Image {
    fn choose(&self, window: &mut Window, cx: &mut Context<Self>) {
        let Setting { state, change, .. } = self.setting.clone();
        let Some(editing) = state.read(cx).editing() else {
            return;
        };
        let fit = (self.fit)(editing.scene().frame().size());
        window
            .spawn(cx, async move |cx| {
                let Some(name) = state::ask_for_picture(&state, fit, cx).await else {
                    return;
                };
                let _ = cx.update(|window, cx| {
                    if let Err(problem) = change(name.into(), window, cx) {
                        state.update(cx, |state, cx| state.tell(problem, cx));
                    }
                });
            })
            .detach();
    }
}

impl Render for Image {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let choose = || t!("properties.choose-picture").into_owned().into();
        Button::new(SharedString::from(format!("{}-file", self.setting.key)))
            .small()
            .label(self.file.clone().unwrap_or_else(choose))
            .on_click(cx.listener(|image, _, window, cx| image.choose(window, cx)))
    }
}
