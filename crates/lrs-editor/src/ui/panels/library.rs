//! What can be dragged onto the screen: elements, and the sensors of this PC.

use std::collections::HashSet;

use gpui_kit::TestSupportExt;
use gpui_kit::component::input::{Input, InputEvent, InputState};
use gpui_kit::component::menu::{DropdownMenu, PopupMenuItem};
use gpui_kit::component::resizable::{resizable_panel, v_resizable};
use gpui_kit::component::tab::{Tab, TabBar};
use gpui_kit::component::{ActiveTheme, Icon, Sizable, button::Button};
use gpui_kit::prelude::*;
use gpui_kit::{
    App, Context, Div, Entity, EventEmitter, FocusHandle, IntoElement, Pixels, Render,
    SharedString, Stateful, Subscription, Window, div, px, rgb,
};
use lrs_theme::ElementKind;
use rust_i18n::t;

use crate::i18n::name;
use crate::screen::pointer::Pointer;
use crate::theme::catalog::{self, Item, KindButton, Row, Section};
use crate::ui::panels::layers::Layers;
use crate::ui::pointers;
use crate::ui::state::State;
use crate::ui::style::{ROW, round, space};

const KIND_HEIGHT: Pixels = px(40.0);
/// Enough for two rows of buttons.
const ELEMENTS_HEIGHT: Pixels = px(144.0);

#[derive(Clone, Copy, PartialEq)]
enum Page {
    Sensors,
    Layers,
}

pub struct Library {
    state: Entity<State>,
    canvas: FocusHandle,
    page: Page,
    layers: Entity<Layers>,
    search: Entity<InputState>,
    /// The ids of the groups of sensors that the user opened.
    open: HashSet<String>,
    _changes: [Subscription; 2],
}

/// A click asks for an item on the middle of the screen.
pub struct Picked(pub Item);

impl EventEmitter<Picked> for Library {}

/// What the pointer carries.
pub(super) struct Ghost(pub SharedString);

impl Render for Ghost {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        div()
            .px(space::S)
            .py(space::XS)
            .rounded(round::S)
            .bg(cx.theme().primary)
            .text_color(cx.theme().primary_foreground)
            .text_sm()
            .child(self.0.clone())
            .child(pointers::everywhere(Pointer::ClosedHand))
    }
}

pub fn kind_name(kind: &ElementKind) -> SharedString {
    name(&format!("kind.{}", kind.key), kind.name)
}

impl Library {
    /// `canvas` gets the focus back after a click on a tab.
    pub fn new(
        state: Entity<State>,
        canvas: FocusHandle,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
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
            layers: cx.new(|cx| Layers::new(state.clone(), canvas.clone(), cx)),
            state,
            canvas,
            page: Page::Sensors,
            search,
            open: HashSet::new(),
        }
    }

    fn tabs(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        TabBar::new("library-tabs")
            .underline()
            .small()
            .selected_index(self.page as usize)
            .child(Tab::new().label(t!("library.sensors").into_owned()))
            .child(Tab::new().label(t!("library.layers").into_owned()))
            .on_click(cx.listener(|library, &index, window, cx| {
                library.page = [Page::Sensors, Page::Layers][index];
                window.focus(&library.canvas, cx);
                cx.notify();
            }))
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
        let library = cx.entity();
        div()
            .id(id.into())
            .relative()
            .rounded(round::S)
            .cursor_grab()
            .child(pointers::over(Pointer::OpenHand))
            .hover(move |style| style.bg(hover))
            .on_drag(item, move |_, _, window, cx| {
                // For Escape.
                let canvas = library.read(cx).canvas.clone();
                window.focus(&canvas, cx);
                cx.new(|_| Ghost(name.clone()))
            })
            .on_click(cx.listener(move |_, _, _, cx| cx.emit(Picked(picked.clone()))))
    }

    fn kind_button(&self, button: &KindButton, cx: &mut Context<Self>) -> gpui_kit::AnyElement {
        let theme = cx.theme();
        let (raised, line) = (theme.secondary, theme.border);
        let card = |button: Stateful<Div>, name: SharedString| {
            button
                .h(KIND_HEIGHT)
                .px(space::S)
                .flex()
                .items_center()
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
                    .px(space::S)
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
                .px(space::XS)
                .border_1()
                .border_color(rgb(0x6b5626))
                .text_color(rgb(0xffc24c))
                .rounded(round::S)
                .text_xs()
                .child(t!("library.cost", megabytes = megabytes).into_owned())
        });
        Self::draggable(id, name.clone(), item, cx)
            .flex()
            .gap(space::S)
            .items_center()
            .h(ROW)
            // Under the name of the group, after its arrow.
            .pl(space::XL)
            .pr(space::S)
            .child(div().flex_1().min_w_0().text_ellipsis().child(name))
            .children(cost)
            .when(!row.value.is_empty(), |line| {
                line.child(div().text_color(dim).child(SharedString::from(&row.value)))
            })
            .test_support()
    }

    /// The heading of a group of sensors, which opens and closes it.
    fn section_heading(
        section: &Section,
        is_open: bool,
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        let theme = cx.theme();
        let icon = if is_open {
            "icons/chevron-down.svg"
        } else {
            "icons/chevron-right.svg"
        };
        let hover = theme.secondary_hover;
        let id = section.id.clone();
        div()
            .id(SharedString::from(format!("section-{id}")))
            .flex()
            .items_center()
            .gap(space::XS)
            .h(ROW)
            .mt(space::XS)
            .px(space::S)
            .rounded(round::S)
            .cursor_pointer()
            .hover(move |style| style.bg(hover))
            .text_color(theme.muted_foreground)
            .on_click(cx.listener(move |library, _, _, cx| {
                if !library.open.remove(&id) {
                    library.open.insert(id.clone());
                }
                cx.notify();
            }))
            .child(Icon::empty().path(icon).xsmall())
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .text_ellipsis()
                    .child(SharedString::from(&section.name)),
            )
            .child(div().child(section.rows.len().to_string()))
            .test_support()
    }
}

fn heading(text: impl Into<SharedString>, cx: &App) -> Div {
    div()
        .mb(space::S)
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
            // What the search found is always in sight.
            let is_open = !search.is_empty() || self.open.contains(&section.id);
            list.push(Self::section_heading(&section, is_open, cx).into_any_element());
            if is_open {
                let rows = section.rows.iter();
                list.extend(rows.map(|row| Self::sensor_row(row, cx).into_any_element()));
            }
        }
        let elements = div()
            .id("elements")
            .test_support()
            .size_full()
            .overflow_y_scroll()
            .p(space::M)
            .child(heading(t!("library.elements"), cx))
            .child(div().grid().grid_cols(3).gap(space::S).children(buttons));
        let list = div()
            .id("sensors")
            .test_support()
            .flex_1()
            .min_h_0()
            .overflow_y_scroll()
            .px(space::M)
            .pb(space::M)
            .children(list)
            .when(is_empty, |list| {
                list.child(heading(t!("library.nothing-found"), cx))
            });
        let head = div()
            .flex_none()
            .px(space::M)
            .pt(space::M)
            .pb(space::XS)
            .child(self.tabs(cx));
        let page = div().size_full().flex().flex_col();
        let page = match self.page {
            Page::Sensors => page
                .child(
                    head.flex()
                        .flex_col()
                        .gap(space::S)
                        .child(Input::new(&self.search).id("search").small()),
                )
                .child(list),
            Page::Layers => page.child(head).child(
                div()
                    .flex_1()
                    .min_h_0()
                    .pb(space::S)
                    .child(self.layers.clone()),
            ),
        };
        div().size_full().text_sm().child(
            v_resizable("library")
                .child(
                    resizable_panel()
                        .size(ELEMENTS_HEIGHT)
                        .size_range(px(60.0)..px(400.0))
                        .fixed()
                        .child(elements),
                )
                .child(
                    resizable_panel()
                        .size_range(px(90.0)..Pixels::MAX)
                        .child(page),
                ),
        )
    }
}
