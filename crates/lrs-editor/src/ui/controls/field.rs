//! A text field for a value, with the reason under it when the value cannot be used.

use std::rc::Rc;

use gpui_kit::TestSupportExt;
use gpui_kit::component::input::{Input, InputEvent, InputState};
use gpui_kit::component::{ActiveTheme, Sizable};
use gpui_kit::prelude::*;
use gpui_kit::{
    AnyElement, App, Context, Entity, Focusable, IntoElement, KeyDownEvent, MouseButton,
    MouseMoveEvent, Render, SharedString, Subscription, Window, div,
};
use rust_i18n::t;
use toml_edit::Value;

use super::{Built, OnChange, Setting};
use crate::theme::document::{is_same, number, number_value};
use crate::ui::style::space;

/// How a value looks in a field, and back.
#[derive(Clone, Copy)]
pub struct Syntax {
    pub write: fn(&Value) -> String,
    pub read: fn(&str) -> Result<Value, String>,
}

/// The value as in the file.
pub const TOML: Syntax = Syntax {
    write: |value| value.to_string().trim().to_owned(),
    read: |text| {
        text.trim()
            .parse()
            .map_err(|_| t!("field.no-toml").into_owned())
    },
};

pub const TEXT: Syntax = Syntax {
    write: |value| value.as_str().unwrap_or_default().to_owned(),
    read: |text| Ok(text.into()),
};

pub const NUMBER: Syntax = Syntax {
    write: TOML.write,
    read: |text| {
        let number: f64 = text.trim().replace(',', ".").parse().unwrap_or(f64::NAN);
        match number.is_finite() {
            true => Ok(number_value(number)),
            false => Err(t!("field.no-number").into_owned()),
        }
    },
};

type Suffix = Rc<dyn Fn(&Entity<Field>, &mut Window, &mut App) -> AnyElement>;

pub struct Field {
    id: SharedString,
    input: Entity<InputState>,
    syntax: Syntax,
    /// The last value that was shown or that the theme took.
    value: Value,
    change: OnChange,
    problem: Option<SharedString>,
    label: Option<SharedString>,
    suffix: Option<Suffix>,
    /// Where dragging the label began, and the number there.
    dragged: Option<(f32, f64)>,
    _events: Subscription,
}

impl Field {
    pub fn new(
        id: impl Into<SharedString>,
        syntax: Syntax,
        value: &Value,
        change: OnChange,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let text = (syntax.write)(value);
        let input = cx.new(|cx| InputState::new(window, cx).default_value(text));
        Self {
            id: id.into(),
            _events: cx.subscribe_in(&input, window, Self::typed),
            input,
            syntax,
            value: value.clone(),
            change,
            problem: None,
            label: None,
            suffix: None,
            dragged: None,
        }
    }

    /// Dragging the label changes the number.
    pub fn with_label(mut self, label: impl Into<SharedString>) -> Self {
        self.label = Some(label.into());
        self
    }

    pub fn with_suffix(
        mut self,
        suffix: impl Fn(&Entity<Self>, &mut Window, &mut App) -> AnyElement + 'static,
    ) -> Self {
        self.suffix = Some(Rc::new(suffix));
        self
    }

    pub fn input(&self) -> &Entity<InputState> {
        &self.input
    }

    /// Shows a value that changed elsewhere.
    pub fn show(&mut self, value: &Value, window: &mut Window, cx: &mut Context<Self>) {
        // The user's own change comes back here too: what they typed stays, with its cursor.
        if !is_same(&self.value, value) {
            self.value = value.clone();
            self.problem = None;
            let text = (self.syntax.write)(value);
            // `set_value` reports no change.
            self.input
                .update(cx, |input, cx| input.set_value(text, window, cx));
            cx.notify();
        }
    }

    fn typed(
        &mut self,
        input: &Entity<InputState>,
        event: &InputEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match event {
            InputEvent::Change => {
                let text = input.read(cx).value();
                match (self.syntax.read)(&text) {
                    Ok(value) => self.set(value, window, cx),
                    Err(problem) => self.problem = Some(problem.into()),
                }
                cx.notify();
            }
            // Back to a value that the theme has. While another program is in front, the field keeps
            // the focus and what was typed.
            InputEvent::Blur
                if !input.focus_handle(cx).is_focused(window) && self.problem.is_some() =>
            {
                self.problem = None;
                let text = (self.syntax.write)(&self.value);
                input.update(cx, |input, cx| input.set_value(text, window, cx));
                cx.notify();
            }
            _ => {}
        }
    }

    fn set(&mut self, value: Value, window: &mut Window, cx: &mut Context<Self>) {
        self.problem = (self.change)(value.clone(), window, cx).err();
        if self.problem.is_none() {
            self.value = value;
        }
    }

    /// Changes the value and the text.
    pub fn replace(&mut self, value: Value, window: &mut Window, cx: &mut Context<Self>) {
        self.set(value, window, cx);
        if self.problem.is_none() {
            let text = (self.syntax.write)(&self.value);
            self.input
                .update(cx, |input, cx| input.set_value(text, window, cx));
        }
        cx.notify();
    }

    fn step(&mut self, by: f64, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(number) = number(&self.value) {
            self.replace(number_value(number + by), window, cx);
        }
    }

    fn label(&self, label: SharedString, cx: &mut Context<Self>) -> impl IntoElement {
        let field = cx.entity();
        div()
            .id(SharedString::from(format!("{}-label", self.id)))
            .test_support()
            .px(space::XS)
            .cursor_ew_resize()
            .text_color(cx.theme().muted_foreground)
            .child(label)
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|field, event: &gpui_kit::MouseDownEvent, _, _| {
                    let start = f32::from(event.position.x);
                    field.dragged = number(&field.value).map(|number| (start, number));
                }),
            )
            // Anywhere in the window, until the button is released.
            .child(
                gpui_kit::canvas(
                    |_, _, _| {},
                    move |_, _, window, _| {
                        window.on_mouse_event(move |event: &MouseMoveEvent, phase, window, cx| {
                            if !phase.bubble() {
                                return;
                            }
                            field.update(cx, |field, cx| {
                                if event.pressed_button != Some(MouseButton::Left) {
                                    field.dragged = None;
                                }
                                if let Some((start, number)) = field.dragged {
                                    let way = f32::from(event.position.x) - start;
                                    let value = number_value(number + f64::from(way.round()));
                                    field.replace(value, window, cx);
                                }
                            });
                        });
                    },
                )
                .absolute()
                .size_0(),
            )
    }
}

impl Render for Field {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let is_number = number(&self.value).is_some();
        let entity = cx.entity();
        let suffix = self.suffix.clone();
        let suffix = suffix.map(|suffix| suffix(&entity, window, cx));
        let label = self.label.clone().map(|label| self.label(label, cx));
        let input = Input::new(&self.input)
            .id(self.id.clone())
            .small()
            .when_some(label, Input::prefix)
            .when_some(suffix, Input::suffix);
        div()
            .flex_1()
            .min_w_0()
            .when(is_number, |field| {
                field.on_key_down(cx.listener(|field, event: &KeyDownEvent, window, cx| {
                    let by = if event.keystroke.modifiers.shift {
                        10.0
                    } else {
                        1.0
                    };
                    match event.keystroke.key.as_str() {
                        "up" => field.step(by, window, cx),
                        "down" => field.step(-by, window, cx),
                        _ => {}
                    }
                }))
            })
            .child(input)
            .children(self.problem.clone().map(|problem| {
                div()
                    .id(SharedString::from(format!("{}-problem", self.id)))
                    .test_support()
                    .pt(space::XS)
                    .text_xs()
                    .text_color(cx.theme().danger)
                    .child(problem)
            }))
    }
}

impl Built {
    pub fn field(field: Entity<Field>) -> Self {
        Self {
            view: field.clone().into(),
            show: Box::new(move |value, window, cx| {
                field.update(cx, |field, cx| field.show(value, window, cx));
            }),
        }
    }
}

/// One field for the whole value.
pub fn build(
    syntax: Syntax,
    value: &Value,
    setting: Setting,
    window: &mut Window,
    cx: &mut App,
) -> Built {
    let Setting { key, change, .. } = setting;
    Built::field(cx.new(|cx| Field::new(key, syntax, value, change, window, cx)))
}
