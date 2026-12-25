//! Several fields for the parts of an array.

use gpui_kit::prelude::*;
use gpui_kit::{Context, IntoElement, Render, div};
use toml_edit::Array;

use super::field::{Field, NUMBER, Syntax};
use super::*;

pub fn build(
    labels: [&'static str; 2],
    value: &Value,
    setting: Setting,
    window: &mut Window,
    cx: &mut App,
) -> Built {
    parts(&labels, NUMBER, false, value, setting, window, cx)
}

struct Parts {
    fields: Vec<Entity<Field>>,
}

impl Render for Parts {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        let is_wide = self.fields.len() > 2;
        let grid = div().grid().gap_1();
        let grid = grid.grid_cols(2).when(is_wide, |grid| grid.gap_1());
        grid.children(self.fields.iter().cloned())
    }
}

/// A field for each part. The others keep the value that the theme has.
pub fn parts(
    labels: &[&'static str],
    syntax: Syntax,
    has_sensors: bool,
    value: &Value,
    setting: Setting,
    window: &mut Window,
    cx: &mut App,
) -> Built {
    let Setting { key, state, change } = setting;
    let shown = Rc::new(std::cell::RefCell::new(as_array(value)));
    let fields: Vec<_> = labels
        .iter()
        .enumerate()
        .filter_map(|(index, &label)| {
            let part = shown.borrow().get(index)?.clone();
            let (whole, change) = (Rc::clone(&shown), Rc::clone(&change));
            let set: OnChange = Rc::new(move |part, window, cx| {
                let mut array = whole.borrow().clone();
                array.replace(index, part);
                change(Value::Array(array.clone()), window, cx)?;
                *whole.borrow_mut() = array;
                Ok(())
            });
            let id = SharedString::from(format!("{key}-{index}"));
            let sensors = has_sensors.then(|| super::sensor::suffix(id.clone(), state.clone()));
            Some(cx.new(|cx| {
                let field = Field::new(id, syntax, &part, set, window, cx).with_label(label);
                match sensors {
                    Some(sensors) => field.with_suffix(sensors),
                    None => field,
                }
            }))
        })
        .collect();
    let view = cx.new(|_| Parts {
        fields: fields.clone(),
    });
    Built {
        view: view.into(),
        show: Box::new(move |value, window, cx| {
            let array = as_array(value);
            for (field, part) in fields.iter().zip(&array) {
                field.update(cx, |field, cx| field.show(part, window, cx));
            }
            *shown.borrow_mut() = array;
        }),
    }
}

fn as_array(value: &Value) -> Array {
    let mut array = value.as_array().cloned().unwrap_or_default();
    for part in array.iter_mut() {
        part.decor_mut().clear();
    }
    array
}
