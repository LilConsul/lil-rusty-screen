//! A text field for a value, with the reason under it when the value cannot be used.

use std::rc::Rc;

use gpui_kit::TestSupportExt;
use gpui_kit::component::input::{Input, InputEvent, InputState};
use gpui_kit::component::{ActiveTheme, Icon, Sizable};
use gpui_kit::prelude::*;
use gpui_kit::{
    AnyElement, App, ClickEvent, Context, Div, Entity, Focusable, IntoElement, KeyDownEvent,
    MouseButton, MouseMoveEvent, MouseUpEvent, Pixels, Render, SharedString, Stateful,
    Subscription, Window, canvas, deferred, div, px,
};
use lrs_theme::Lowest;
use rust_i18n::t;
use toml_edit::Value;

use super::{Built, OnChange, Setting};
use crate::screen::pointer::Pointer;
use crate::theme::document::{is_same, number, number_value};
use crate::theme::editing::Editing;
use crate::ui::pointers;
use crate::ui::state::State;
use crate::ui::style::{ROW, round, space};

const ARROW_WIDTH: Pixels = px(14.0);
const ARROW_ICON: Pixels = px(10.0);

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

/// Where a number stops when it is stepped or dragged.
#[derive(Clone, Copy)]
pub struct Limits {
    pub lowest: Lowest,
    pub at_most: f64,
}

impl Limits {
    /// Only what the theme refuses.
    pub const NONE: Self = Self {
        lowest: Lowest::AtLeast(f64::NEG_INFINITY),
        at_most: f64::INFINITY,
    };

    pub const fn up_to(at_most: f64) -> Self {
        Self {
            lowest: Lowest::AtLeast(0.0),
            at_most,
        }
    }

    /// The closest number to `number` that is allowed, on the way from `start`.
    fn nearest(self, number: f64, start: f64) -> f64 {
        let lowest = match self.lowest {
            Lowest::AtLeast(least) => least,
            // The first whole number, unless it began even lower.
            Lowest::Above(least) => start.min(least.floor() + 1.0),
        };
        number.max(lowest).min(self.at_most)
    }
}

/// What makes a field one for numbers.
struct Scale {
    limits: Limits,
    state: Entity<State>,
}

struct Drag {
    /// The number at the press.
    start: f64,
    /// How far it went since, also beyond the limits.
    way: f64,
    /// The last place of the mouse.
    x: f32,
}

/// What one pixel or one step counts.
fn pace(is_large: bool) -> f64 {
    if is_large { 10.0 } else { 1.0 }
}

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
    /// Half a text would do harm.
    is_used_at_end: bool,
    scale: Option<Scale>,
    drag: Option<Drag>,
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
            scale: None,
            drag: None,
            is_used_at_end: false,
        }
    }

    /// Uses the text when the user presses Enter or goes elsewhere, and then explains a bad one.
    pub fn used_at_end(mut self) -> Self {
        self.is_used_at_end = true;
        self
    }

    /// While the value is a number, arrows, keys and dragging change it.
    pub fn with_scale(mut self, limits: Limits, state: Entity<State>) -> Self {
        self.scale = Some(Scale { limits, state });
        self
    }

    /// Before the text. Dragging it changes the number.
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
            InputEvent::Change if self.is_used_at_end => {
                self.problem = None;
                cx.notify();
            }
            InputEvent::Change => self.take_text(window, cx),
            InputEvent::PressEnter { .. } if self.is_used_at_end => self.take_text(window, cx),
            InputEvent::Blur if self.is_used_at_end => {
                if !input.focus_handle(cx).is_focused(window) {
                    self.take_text(window, cx);
                }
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

    fn take_text(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let text = self.input.read(cx).value();
        match (self.syntax.read)(&text) {
            Ok(value) => self.set(value, window, cx),
            Err(problem) => self.problem = Some(problem.into()),
        }
        cx.notify();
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

    /// Changes the number as far as the limits and the theme allow. What was typed instead of a
    /// number is dropped.
    fn set_number(&mut self, number: f64, start: f64, window: &mut Window, cx: &mut Context<Self>) {
        let Some(scale) = &self.scale else { return };
        let value = number_value(scale.limits.nearest(number, start));
        let is_new = !is_same(&self.value, &value);
        if !is_new && self.problem.is_none() {
            return;
        }
        if is_new && (self.change)(value.clone(), window, cx).is_ok() {
            self.value = value;
        }
        self.problem = None;
        let text = (self.syntax.write)(&self.value);
        self.input
            .update(cx, |input, cx| input.set_value(text, window, cx));
        cx.notify();
    }

    fn step(&mut self, by: f64, is_large: bool, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(number) = number(&self.value) {
            self.set_number(number + by * pace(is_large), number, window, cx);
        }
    }

    /// Makes `label` change the field's number while it is dragged.
    pub fn handle(field: &Entity<Self>, label: Stateful<Div>) -> Stateful<Div> {
        let field = field.clone();
        label
            .relative()
            .cursor_ew_resize()
            .child(pointers::over(Pointer::Resize(0)))
            .on_mouse_down(MouseButton::Left, move |event, _, cx| {
                field.update(cx, |field, cx| {
                    field.drag = number(&field.value).map(|start| Drag {
                        start,
                        way: 0.0,
                        x: event.position.x.into(),
                    });
                    field.end_run(cx);
                });
            })
    }

    /// The next change is a new step to undo.
    fn end_run(&self, cx: &mut Context<Self>) {
        if let Some(scale) = &self.scale {
            scale
                .state
                .update(cx, |state, cx| state.edit(cx, Editing::end_run));
        }
        cx.notify();
    }

    fn dragged(&mut self, event: &MouseMoveEvent, window: &mut Window, cx: &mut Context<Self>) {
        let Some(drag) = &mut self.drag else { return };
        if event.pressed_button != Some(MouseButton::Left) {
            // The release went to another window.
            self.drop_drag(cx);
            return;
        }
        let x = f32::from(event.position.x);
        drag.way += f64::from(x - drag.x) * pace(event.modifiers.shift);
        drag.x = x;
        let start = drag.start;
        let number = start + drag.way.round();
        self.set_number(number, start, window, cx);
    }

    fn drop_drag(&mut self, cx: &mut Context<Self>) {
        if self.drag.take().is_some() {
            self.end_run(cx);
        }
    }

    /// Follows the mouse anywhere in the window, until the button is released.
    fn follower(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let field = cx.entity();
        let is_dragged = self.drag.is_some();
        let listener = canvas(
            |_, _, _| {},
            move |_, _, window, _| {
                if is_dragged {
                    window.set_window_cursor_style(Pointer::Resize(0).closest());
                }
                let moved = field.clone();
                window.on_mouse_event(move |event: &MouseMoveEvent, phase, window, cx| {
                    if phase.bubble() {
                        moved.update(cx, |field, cx| field.dragged(event, window, cx));
                    }
                });
                window.on_mouse_event(move |event: &MouseUpEvent, phase, _, cx| {
                    if phase.capture() && event.button == MouseButton::Left {
                        field.update(cx, |field, cx| field.drop_drag(cx));
                    }
                });
            },
        );
        div()
            .absolute()
            .child(listener.absolute().size_0())
            // After everything else that the mouse may be over.
            .when(is_dragged, |follower| {
                follower.child(deferred(pointers::everywhere(Pointer::Resize(0))))
            })
    }

    /// Two arrows, one above the other.
    fn arrows(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let hover = cx.theme().accent;
        let color = cx.theme().muted_foreground;
        let arrow = |part: &str, icon: &'static str, by: f64| {
            div()
                .id(SharedString::from(format!("{}-{part}", self.id)))
                .test_support()
                .flex()
                .items_center()
                .justify_center()
                .w(ARROW_WIDTH)
                // Within the border of the field.
                .h(ROW / 2.0 - px(1.0))
                .rounded(round::S)
                .text_color(color)
                .hover(move |style| style.bg(hover))
                .child(Icon::empty().path(icon).size(ARROW_ICON))
                // The focus stays where it is.
                .on_mouse_down(MouseButton::Left, |_, window, _| window.prevent_default())
                .on_click(cx.listener(move |field, event: &ClickEvent, window, cx| {
                    field.step(by, event.modifiers().shift, window, cx);
                }))
        };
        div()
            .flex()
            .flex_col()
            .flex_none()
            .child(arrow("more", "icons/chevron-up.svg", 1.0))
            .child(arrow("less", "icons/chevron-down.svg", -1.0))
    }
}

impl Render for Field {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let is_number = self.scale.is_some() && number(&self.value).is_some();
        let entity = cx.entity();
        let suffix = self.suffix.clone();
        let suffix = suffix.map(|suffix| suffix(&entity, window, cx));
        let arrows = is_number.then(|| self.arrows(cx).into_any_element());
        let parts: Vec<_> = suffix.into_iter().chain(arrows).collect();
        let label = self.label.clone().map(|label| {
            let label = div()
                .id(SharedString::from(format!("{}-label", self.id)))
                .px(space::XS)
                .text_color(cx.theme().muted_foreground)
                .child(label);
            let label = match is_number {
                true => Self::handle(&entity, label),
                false => label,
            };
            label.test_support()
        });
        let is_tight = is_number && label.is_some();
        let input = Input::new(&self.input)
            .id(self.id.clone())
            .small()
            .when_some(label, Input::prefix)
            .when(!parts.is_empty(), |input| {
                let suffix = div().flex().items_center().children(parts);
                // Closer to the border than the kit puts it.
                input.suffix(suffix.when(is_number, |suffix| suffix.mr(-space::XS)))
            })
            // Two of them share a row, and the label has a distance of its own.
            .when(is_tight, |input| input.pl_0().gap(space::XS));
        div()
            .relative()
            .flex_1()
            .min_w_0()
            .when(is_number, |field| {
                field.child(self.follower(cx)).on_key_down(cx.listener(
                    |field, event: &KeyDownEvent, window, cx| {
                        let is_large = event.keystroke.modifiers.shift;
                        match event.keystroke.key.as_str() {
                            "up" => field.step(1.0, is_large, window, cx),
                            "down" => field.step(-1.0, is_large, window, cx),
                            _ => {}
                        }
                    },
                ))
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
            number: None,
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
