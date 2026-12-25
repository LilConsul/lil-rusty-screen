//! A color as `#rrggbb` or `#rrggbbaa`, and a picker.

use gpui_kit::TestSupportExt;
use gpui_kit::component::color_picker::{ColorPicker, ColorPickerEvent, ColorPickerState};
use gpui_kit::component::{ActiveTheme, Sizable};
use gpui_kit::prelude::*;
use gpui_kit::{Context, Hsla, IntoElement, Render, Rgba, Subscription, div};

use super::field::{Field, TEXT};
use super::*;
use crate::ui::style::{ROW, round, space};

struct Color {
    id: SharedString,
    field: Entity<Field>,
    picker: Entity<ColorPickerState>,
    _events: Subscription,
}

/// `None` for anything but `#rrggbb` and `#rrggbbaa`.
fn parse(text: &str) -> Option<[u8; 4]> {
    let digits = text.strip_prefix('#').filter(|digits| digits.is_ascii())?;
    let byte = |at: usize| u8::from_str_radix(digits.get(at..at + 2)?, 16).ok();
    let alpha = match digits.len() {
        6 => 255,
        8 => byte(6)?,
        _ => return None,
    };
    Some([byte(0)?, byte(2)?, byte(4)?, alpha])
}

fn write([red, green, blue, alpha]: [u8; 4]) -> String {
    match alpha {
        255 => format!("#{red:02x}{green:02x}{blue:02x}"),
        _ => format!("#{red:02x}{green:02x}{blue:02x}{alpha:02x}"),
    }
}

fn to_picker(color: [u8; 4]) -> Hsla {
    let [r, g, b, a] = color.map(|byte| f32::from(byte) / 255.0);
    Rgba { r, g, b, a }.into()
}

fn from_picker(color: Hsla) -> [u8; 4] {
    let Rgba { r, g, b, a } = color.into();
    [r, g, b, a].map(|part| (part * 255.0).round().clamp(0.0, 255.0) as u8)
}

pub fn build(value: &Value, setting: Setting, window: &mut Window, cx: &mut App) -> Built {
    let Setting { key, change, .. } = setting;
    let field = cx.new(|cx| Field::new(key, TEXT, value, change, window, cx));
    let view = cx.new(|cx| {
        let picker = cx.new(|cx| ColorPickerState::new(window, cx));
        let picked = |this: &mut Color,
                      _: &Entity<ColorPickerState>,
                      event: &ColorPickerEvent,
                      window: &mut Window,
                      cx: &mut Context<Color>| {
            if let ColorPickerEvent::Change(Some(color)) = event {
                let text = write(from_picker(*color));
                this.field
                    .update(cx, |field, cx| field.replace(text.into(), window, cx));
            }
        };
        Color {
            id: format!("{key}-picker").into(),
            field,
            _events: cx.subscribe_in(&picker, window, picked),
            picker,
        }
    });
    let show = {
        let view = view.clone();
        move |value: &Value, window: &mut Window, cx: &mut App| {
            view.update(cx, |color, cx| color.show(value, window, cx));
        }
    };
    show(value, window, cx);
    Built {
        view: view.into(),
        number: None,
        show: Box::new(show),
    }
}

impl Color {
    fn show(&mut self, value: &Value, window: &mut Window, cx: &mut Context<Self>) {
        self.field
            .update(cx, |field, cx| field.show(value, window, cx));
        let Some(color) = value.as_str().and_then(parse) else {
            return;
        };
        self.picker.update(cx, |picker, cx| {
            // The picker's own change comes back here: rounding would move its sliders.
            if picker.value().map(from_picker) != Some(color) {
                picker.set_value(to_picker(color), window, cx);
            }
        });
    }
}

impl Render for Color {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        div()
            .flex()
            .items_start()
            .gap(space::XS)
            .child(
                div()
                    .id(self.id.clone())
                    .test_support()
                    // Seen through a transparent color.
                    .bg(cx.theme().border)
                    .rounded(round::S)
                    .child(ColorPicker::new(&self.picker).with_size(ROW)),
            )
            .child(self.field.clone())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn colors_survive_the_picker() {
        for byte in 0..=255 {
            for color in [
                [byte, 0, 0, 255],
                [0, byte, 0, 255],
                [0, 0, byte, 255],
                [10, 200, 90, byte],
                [byte, byte, byte, 255],
                [255, byte, 128, 128],
            ] {
                assert_eq!(parse(&write(color)), Some(color));
                assert_eq!(from_picker(to_picker(color)), color);
            }
        }
        assert_eq!(write([1, 2, 3, 255]), "#010203");
        assert_eq!(write([1, 2, 3, 4]), "#01020304");
        for bad in ["", "#12345", "123456", "#12345g", "#ääa"] {
            assert_eq!(parse(bad), None, "{bad}");
        }
    }
}
