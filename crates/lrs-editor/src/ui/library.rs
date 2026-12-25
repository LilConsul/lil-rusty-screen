//! What can be dragged onto the screen: elements, and the sensors of this PC.

use gpui_kit::TestSupportExt;
use gpui_kit::component::input::{Input, InputEvent, InputState};
use gpui_kit::component::menu::{DropdownMenu, PopupMenuItem};
use gpui_kit::component::{ActiveTheme, Sizable, button::Button};
use gpui_kit::prelude::*;
use gpui_kit::{
    App, Context, Div, Entity, EventEmitter, IntoElement, Pixels, Render, SharedString, Stateful,
    Subscription, Window, div, px, rgb,
};
use lrs_theme::ElementKind;
use rust_i18n::t;

use crate::catalog::{self, Item, KindButton, Row};
use crate::i18n::name;
use crate::ui::state::State;

const KIND_HEIGHT: Pixels = px(40.0);

pub struct Library {
    state: Entity<State>,
    search: Entity<InputState>,
    _changes: [Subscription; 2],
}

/// A click asks for an item on the middle of the screen.
pub struct Picked(pub Item);

impl EventEmitter<Picked> for Library {}

/// What the pointer carries.
struct Ghost(SharedString);

impl Render for Ghost {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        div()
            .px_2()
            .py_1()
            .rounded_md()
            .bg(cx.theme().primary)
            .text_color(cx.theme().primary_foreground)
            .text_sm()
            .child(self.0.clone())
    }
}

pub fn kind_name(kind: &ElementKind) -> SharedString {
    name(&format!("kind.{}", kind.key), kind.name)
}

impl Library {
    pub fn new(state: Entity<State>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let search = cx.new(|cx| {
            InputState::new(window, cx)
                .placeholder(t!("library.search"))
                .clean_on_escape()
        });
        let typed =
            |_: &mut Self, _: Entity<InputState>, event: &InputEvent, cx: &mut Context<_>| {
                if matches!(event, InputEvent::Change) {
                    cx.notify();
                }
            };
        Self {
            _changes: [
                cx.observe(&state, |_, _, cx| cx.notify()),
                cx.subscribe(&search, typed),
            ],
            state,
            search,
        }
    }

    /// Something that can be dragged, or added with a click.
    fn draggable(
        id: impl Into<SharedString>,
        name: SharedString,
        item: Item,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        let picked = item.clone();
        let hover = cx.theme().secondary_hover;
        div()
            .id(id.into())
            .rounded_md()
            .cursor_grab()
            .hover(move |style| style.bg(hover))
            .on_drag(item, move |_, _, _, cx| cx.new(|_| Ghost(name.clone())))
            .on_click(cx.listener(move |_, _, _, cx| cx.emit(Picked(picked.clone()))))
    }

    fn kind_button(&self, button: &KindButton, cx: &mut Context<Self>) -> gpui_kit::AnyElement {
        let theme = cx.theme();
        let (raised, line) = (theme.secondary, theme.border);
        let card = |button: Stateful<Div>, name: SharedString| {
            button
                .h(KIND_HEIGHT)
                .px_2()
                .flex()
                .items_center()
                .justify_center()
                .border_1()
                .border_color(line)
                .bg(raised)
                .child(div().min_w_0().text_ellipsis().child(name))
                .test_support()
        };
        match button {
            KindButton::One(kind) => {
                let name = kind_name(kind);
                let id = format!("kind-{}", kind.key);
                let item = Item::Kind(kind);
                card(Self::draggable(id, name.clone(), item, cx), name).into_any_element()
            }
            KindButton::Group(group, kinds) => {
                let library = cx.entity();
                let kinds = kinds.clone();
                Button::new(SharedString::from(format!("group-{}", group.key)))
                    .label(name(&format!("group.{}", group.key), group.name))
                    .dropdown_caret(true)
                    .h(KIND_HEIGHT)
                    .dropdown_menu(move |menu, _, _| {
                        kinds.iter().fold(menu, |menu, &kind| {
                            let library = library.clone();
                            menu.item(PopupMenuItem::new(kind_name(kind)).on_click(
                                move |_, _, cx| {
                                    library.update(cx, |_, cx| cx.emit(Picked(Item::Kind(kind))));
                                },
                            ))
                        })
                    })
                    .into_any_element()
            }
        }
    }

    fn sensor_row(row: &Row, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let dim = cx.theme().muted_foreground;
        let item = Item::Sensor(row.id.clone());
        let name = SharedString::from(&row.name);
        let id = format!("sensor-{}", row.id);
        let cost = row.megabytes.map(|megabytes| {
            div()
                .px_1()
                .border_1()
                .border_color(rgb(0x6b5626))
                .text_color(rgb(0xffc24c))
                .rounded_sm()
                .text_xs()
                .child(t!("library.cost", megabytes = megabytes).into_owned())
        });
        Self::draggable(id, name.clone(), item, cx)
            .flex()
            .gap_2()
            .items_center()
            .px_2()
            .py_1()
            .child(div().flex_1().min_w_0().text_ellipsis().child(name))
            .children(cost)
            .child(div().text_color(dim).child(SharedString::from(&row.value)))
            .test_support()
    }
}

fn heading(text: impl Into<SharedString>, cx: &App) -> Div {
    div()
        .mt_3()
        .mb_1()
        .text_sm()
        .text_color(cx.theme().muted_foreground)
        .child(text.into())
}

impl Render for Library {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let state = self.state.read(cx);
        let kinds = state
            .editing()
            .map(|editing| catalog::kinds(editing.kinds()));
        let search = self.search.read(cx).value();
        let sections = catalog::sensors(state.snapshot(), state.offers(), &search);

        let buttons: Vec<_> = kinds.iter().flatten().collect();
        let buttons: Vec<_> = buttons
            .into_iter()
            .map(|button| self.kind_button(button, cx))
            .collect();
        let is_empty = sections.is_empty() && !search.is_empty();
        let mut list = Vec::new();
        for section in sections {
            list.push(heading(section.name, cx).into_any_element());
            let rows = section.rows.iter();
            list.extend(rows.map(|row| Self::sensor_row(row, cx).into_any_element()));
        }
        div()
            .id("library")
            .test_support()
            .size_full()
            .overflow_y_scroll()
            .p_3()
            .text_sm()
            .child(heading(t!("library.elements"), cx).mt_0())
            .child(div().grid().grid_cols(3).gap(px(6.0)).children(buttons))
            .child(heading(t!("library.sensors"), cx))
            .child(Input::new(&self.search).id("search").small())
            .children(list)
            .when(is_empty, |list| {
                list.child(heading(t!("library.nothing-found"), cx))
            })
    }
}
