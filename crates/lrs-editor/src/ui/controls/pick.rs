//! A button with the current choice and a list, with a search if it is long.

use gpui_kit::component::IndexPath;
use gpui_kit::component::Sizable;
use gpui_kit::component::searchable_list::{SearchableListItem, SearchableVec};
use gpui_kit::component::select::{Select, SelectEvent, SelectState};
use gpui_kit::prelude::*;
use gpui_kit::{Context, IntoElement, Render, Subscription};

use super::*;

/// From this many on, the list has a search.
const MANY: usize = 12;

#[derive(Clone, PartialEq)]
pub struct Choice {
    pub value: SharedString,
    pub name: SharedString,
}

impl SearchableListItem for Choice {
    type Value = SharedString;

    fn title(&self) -> SharedString {
        self.name.clone()
    }

    fn value(&self) -> &SharedString {
        &self.value
    }
}

type Choices = SearchableVec<Choice>;

struct Pick {
    key: &'static str,
    select: Entity<SelectState<Choices>>,
    choices: Vec<Choice>,
    _events: Subscription,
}

pub fn build(
    choices: Vec<Choice>,
    value: &Value,
    setting: Setting,
    window: &mut Window,
    cx: &mut App,
) -> Built {
    let Setting { key, state, change } = setting;
    let view = cx.new(|cx| {
        let select = cx.new(|cx| {
            let is_long = choices.len() > MANY;
            SelectState::new(SearchableVec::new(choices.clone()), None, window, cx)
                .searchable(is_long)
        });
        let picked = move |_: &mut Pick,
                           _: &Entity<SelectState<Choices>>,
                           event: &SelectEvent<Choices>,
                           window: &mut Window,
                           cx: &mut Context<Pick>| {
            let SelectEvent::Confirm(Some(value)) = event else {
                return;
            };
            if let Err(problem) = change(Value::from(value.as_str()), window, cx) {
                state.update(cx, |state, cx| state.tell(problem, cx));
            }
        };
        let mut pick = Pick {
            key,
            _events: cx.subscribe_in(&select, window, picked),
            select,
            choices,
        };
        pick.show(value, window, cx);
        pick
    });
    Built {
        view: view.clone().into(),
        number: None,
        show: Box::new(move |value, window, cx| {
            view.update(cx, |pick, cx| pick.show(value, window, cx));
        }),
    }
}

impl Pick {
    fn show(&mut self, value: &Value, window: &mut Window, cx: &mut Context<Self>) {
        let value = SharedString::from(value.as_str().unwrap_or_default().to_owned());
        let position = |choices: &[Choice]| choices.iter().position(|c| c.value == value);
        // One that is not in the list is shown as it is written.
        if position(&self.choices).is_none() {
            let name = value.clone();
            self.choices.insert(
                0,
                Choice {
                    value: value.clone(),
                    name,
                },
            );
            let items = SearchableVec::new(self.choices.clone());
            self.select
                .update(cx, |select, cx| select.set_items(items, window, cx));
        }
        let row = position(&self.choices).map(|row| IndexPath::default().row(row));
        self.select.update(cx, |select, cx| {
            // Not its index: that is the highlighted row while the list is open.
            if select.selected_value() != Some(&value) {
                select.set_selected_index(row, window, cx);
            }
        });
    }
}

impl Render for Pick {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        Select::new(&self.select).id(self.key).small()
    }
}
