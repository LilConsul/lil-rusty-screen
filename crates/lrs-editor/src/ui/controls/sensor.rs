//! The id of a sensor, and a menu with all of them.

use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::menu::{DropdownMenu, PopupMenuItem};
use gpui_kit::component::{Icon, Sizable};
use gpui_kit::{AnyElement, AppContext as _, IntoElement, px};
use rust_i18n::t;

use super::field::{Field, TEXT};
use super::*;
use crate::theme::catalog;

pub fn build(value: &Value, setting: Setting, window: &mut Window, cx: &mut App) -> Built {
    let Setting { key, state, change } = setting;
    let field = cx
        .new(|cx| Field::new(key, TEXT, value, change, window, cx).with_suffix(suffix(key, state)));
    Built::field(field)
}

/// A button that replaces the field's value with a sensor.
pub fn suffix(
    key: impl Into<SharedString>,
    state: Entity<State>,
) -> impl Fn(&Entity<Field>, &mut Window, &mut App) -> AnyElement {
    let key = key.into();
    move |field, _, _| {
        let field = field.clone();
        menu(key.clone(), &state, move |id, window, cx| {
            field.update(cx, |field, cx| field.replace(id.into(), window, cx));
        })
    }
}

/// A button with the sensors of this PC, each group in a menu of its own.
pub fn menu(
    key: impl Into<SharedString>,
    state: &Entity<State>,
    picked: impl Fn(&str, &mut Window, &mut App) + 'static,
) -> AnyElement {
    let (state, picked) = (state.clone(), Rc::new(picked));
    Button::new(SharedString::from(format!("{}-sensors", key.into())))
        .ghost()
        .xsmall()
        .icon(Icon::empty().path("icons/gauge.svg"))
        .tooltip(t!("properties.sensors").into_owned())
        .dropdown_menu(move |mut menu, window, cx| {
            let sections = {
                let state = state.read(cx);
                catalog::sensors(state.snapshot(), state.offers(), "")
            };
            for section in sections {
                let picked = Rc::clone(&picked);
                menu = menu.submenu(section.name, window, cx, move |menu, _, _| {
                    let rows = section.rows.iter().cloned();
                    rows.fold(menu.max_h(px(420.0)).scrollable(true), |menu, row| {
                        let picked = Rc::clone(&picked);
                        let label = match row.megabytes {
                            Some(megabytes) => {
                                let cost = t!("library.cost", megabytes = megabytes);
                                format!("{}  {cost}", row.name)
                            }
                            None => format!("{}  {}", row.name, row.value),
                        };
                        menu.item(
                            PopupMenuItem::new(label)
                                .on_click(move |_, window, cx| picked(&row.id, window, cx)),
                        )
                    })
                });
            }
            menu
        })
        .into_any_element()
}
