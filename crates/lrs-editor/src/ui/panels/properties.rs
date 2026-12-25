//! The properties of the selected element, or of the theme.

use std::rc::Rc;

use gpui_kit::TestSupportExt;
use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::menu::{DropdownMenu, PopupMenuItem};
use gpui_kit::component::{ActiveTheme, Icon, Sizable};
use gpui_kit::prelude::*;
use gpui_kit::{
    App, Context, Div, Entity, IntoElement, Pixels, Render, SharedString, Subscription, Window,
    div, px,
};
use lrs_theme::{Control, ElementKind, Property, Role};
use rust_i18n::t;
use toml_edit::Value;

use crate::i18n::name;
use crate::screen::gesture::turn_to;
use crate::storage::images::Fit;
use crate::theme::catalog::{is_number, other_kinds};
use crate::theme::editing::{Editing, Run};
use crate::theme::edits::Restack;
use crate::ui::controls::{self, Built, OnChange, Setting};
use crate::ui::panels::library::kind_name;
use crate::ui::state::State;
use crate::ui::style::{ROW, space};

const LABEL_WIDTH: Pixels = px(96.0);

const NAME: Property = head("name", "Name", Control::Template);
const BACKGROUND: Property = head("background", "Background", Control::Color);
/// Of the same key: a background is a color or a picture.
const PICTURE: Property = head("background", "Picture", Control::Image);
/// Of the theme itself. Its name has no sensors, so it gets a plain field.
static HEAD: [&Property; 3] = [&NAME, &BACKGROUND, &PICTURE];

const fn head(key: &'static str, name: &'static str, control: Control) -> Property {
    Property {
        key,
        name,
        control,
        role: Role::Plain,
        default: None,
        initial: None,
    }
}

pub struct Properties {
    state: Entity<State>,
    /// What the rows are for.
    subject: Option<Subject>,
    rows: Vec<PropertyRow>,
    _changes: Subscription,
}

#[derive(Clone, Copy, PartialEq)]
enum Subject {
    Theme,
    Element {
        index: usize,
        kind: &'static str,
        /// Moves on when elements are added, removed or restacked.
        count: usize,
    },
}

struct PropertyRow {
    property: &'static Property,
    built: Built,
}

impl Properties {
    pub fn new(state: Entity<State>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let mut properties = Self {
            _changes: cx.observe_in(&state, window, |this, _, window, cx| {
                this.follow(window, cx);
            }),
            state,
            subject: None,
            rows: Vec::new(),
        };
        properties.follow(window, cx);
        properties
    }

    /// Shows the current values, in the same fields as long as the subject is the same.
    fn follow(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let state = self.state.read(cx);
        let Some(editing) = state.editing() else {
            return;
        };
        let subject = subject(editing);
        let values: Vec<_> = match subject {
            Subject::Theme => HEAD
                .iter()
                .filter_map(|&property| Some((property, editing.document().head(property.key)?)))
                .collect(),
            Subject::Element { index, .. } => editing
                .document()
                .kind(index)
                .properties
                .iter()
                .map(|property| {
                    let value = editing.document().get(index, property);
                    // Loaded, so only a missing key without a default has none.
                    (property, value.unwrap_or_else(|| "".into()))
                })
                .collect(),
        };
        if self.subject == Some(subject) {
            for (row, (_, value)) in self.rows.iter().zip(&values) {
                (row.built.show)(value, window, cx);
            }
        } else {
            self.subject = Some(subject);
            self.rows = values
                .into_iter()
                .map(|(property, value)| self.row(subject, property, &value, window, cx))
                .collect();
        }
        cx.notify();
    }

    fn row(
        &self,
        subject: Subject,
        property: &'static Property,
        value: &Value,
        window: &mut Window,
        cx: &mut App,
    ) -> PropertyRow {
        let state = self.state.clone();
        let key = property.key;
        let change: OnChange = Rc::new(move |value, _, cx| {
            state.update(cx, |state, cx| {
                let result = state.edit(cx, |editing| match subject {
                    Subject::Theme => {
                        let run = Some(Run::Head(key));
                        editing.change(run, |document| document.set_head(key, value))
                    }
                    // An answer may come after the element is gone, such as a large picture.
                    Subject::Element { index, kind, count }
                        if editing.document().len() != count
                            || editing.document().kind(index).key != kind =>
                    {
                        Ok(())
                    }
                    Subject::Element { index, .. } => {
                        let run = Run::Property { index, key };
                        if property.role == Role::Rotate {
                            return turn_to(editing, index, key, value, run);
                        }
                        editing.change(Some(run), |document| document.set(index, key, value))
                    }
                });
                match result {
                    Some(Err(error)) => Err(SharedString::from(error.reason().to_owned())),
                    _ => Ok(()),
                }
            })
        });
        let setting = Setting {
            key,
            state: self.state.clone(),
            change,
        };
        let built = match property.control {
            Control::Template if subject == Subject::Theme => {
                controls::text(value, setting, window, cx)
            }
            Control::Image if subject == Subject::Theme => {
                controls::picture(value, Fit::Fill, setting, cx)
            }
            _ => controls::build(property, value, setting, window, cx),
        };
        PropertyRow { property, built }
    }

    fn edit(&self, cx: &mut Context<Self>, edit: impl FnOnce(&mut Editing)) {
        self.state.update(cx, |state, cx| state.edit(cx, edit));
    }

    fn actions(&self, cx: &mut Context<Self>) -> Option<Div> {
        let state = self.state.read(cx);
        let editing = state.editing()?;
        let index = editing.selected()?;
        let sensor = editing.document().sensor(index);
        let sensor = sensor.as_deref().map(|id| {
            let is_number = is_number(state.snapshot(), state.offers(), id);
            (id, is_number)
        });
        let kinds = other_kinds(editing.kinds(), editing.document().kind(index), sensor);

        let button = |id: &'static str, icon: &'static str, tooltip: String| {
            Button::new(id)
                .small()
                .icon(Icon::empty().path(icon))
                .tooltip(tooltip)
        };
        let forward = t!("properties.forward").into_owned();
        let back = t!("properties.back").into_owned();
        let duplicate = t!("properties.duplicate").into_owned();
        let delete = t!("properties.delete").into_owned();
        let turn = (!kinds.is_empty()).then(|| {
            let state = self.state.clone();
            Button::new("turn-into")
                .small()
                .label(t!("properties.turn-into").into_owned())
                .dropdown_caret(true)
                .dropdown_menu(move |menu, _, _| {
                    kinds.iter().fold(menu, |menu, &kind| {
                        let state = state.clone();
                        menu.item(
                            PopupMenuItem::new(kind_name(kind))
                                .on_click(move |_, _, cx| turn_into(&state, kind, cx)),
                        )
                    })
                })
        });
        let actions =
            div()
                .flex()
                .flex_wrap()
                .gap(space::XS)
                .pt(space::XS)
                .child(
                    button("forward", "icons/bring-to-front.svg", forward).on_click(cx.listener(
                        |this, _, _, cx| {
                            this.edit(cx, |editing| editing.restack_selected(Restack::Forward))
                        },
                    )),
                )
                .child(
                    button("back", "icons/send-to-back.svg", back).on_click(cx.listener(
                        |this, _, _, cx| {
                            this.edit(cx, |editing| editing.restack_selected(Restack::Back));
                        },
                    )),
                )
                .child(button("duplicate", "icons/copy.svg", duplicate).on_click(
                    cx.listener(|this, _, _, cx| this.edit(cx, Editing::duplicate_selected)),
                ))
                .child(
                    button("delete", "icons/trash.svg", delete)
                        .ghost()
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.edit(cx, Editing::remove_selected);
                        })),
                )
                .children(turn);
        Some(actions)
    }
}

fn turn_into(state: &Entity<State>, kind: &'static ElementKind, cx: &mut App) {
    state.update(cx, |state, cx| {
        state.edit(cx, |editing| {
            let _ = editing.turn_selected_into(kind);
        });
    });
}

fn subject(editing: &Editing) -> Subject {
    editing
        .selected()
        .map_or(Subject::Theme, |index| Subject::Element {
            index,
            kind: editing.document().kind(index).key,
            count: editing.document().len(),
        })
}

impl Render for Properties {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let title = match self.state.read(cx).editing() {
            Some(editing) => match editing.selected() {
                Some(index) => kind_name(editing.document().kind(index)),
                None => t!("properties.theme").into_owned().into(),
            },
            None => SharedString::default(),
        };
        let dim = cx.theme().muted_foreground;
        let rows = self.rows.iter().map(|row| {
            let label = name(&format!("property.{}", row.property.key), row.property.name);
            div()
                .flex()
                .gap(space::S)
                .child(
                    div()
                        .id(SharedString::from(format!("row-{}", row.property.name)))
                        .test_support()
                        .flex_none()
                        .flex()
                        .items_center()
                        .w(LABEL_WIDTH)
                        .h(ROW)
                        .text_color(dim)
                        .child(label),
                )
                .child(div().flex_1().min_w_0().child(row.built.view.clone()))
        });
        div()
            .id("properties")
            .test_support()
            .size_full()
            .overflow_y_scroll()
            .p(space::M)
            .flex()
            .flex_col()
            .gap(space::S)
            .text_sm()
            .child(div().text_color(dim).child(title))
            .children(rows)
            .children(self.actions(cx))
    }
}

#[cfg(test)]
mod tests {
    use gpui_kit::test::{TestEventExt, TestWindowExt};
    use gpui_kit::{Modifiers, MouseButton, TestAppContext, point};
    use lrs_theme::element_kinds;

    use super::*;
    use crate::tests::{kind, theme_text};
    use crate::theme::document::number_value;
    use crate::ui::window::tests::{BOX, Rig};

    /// Writes over what is in the field `id`.
    fn fill(rig: &Rig, id: &'static str, text: &str, cx: &mut TestAppContext) {
        rig.act(cx, |_, window, cx| {
            window.click(id, cx);
            window.press("ctrl-a", cx);
            window.input(text, cx);
        });
    }

    fn value(rig: &Rig, id: &'static str, cx: &mut TestAppContext) -> String {
        rig.act(cx, |_, window, _| {
            window.find(id).value().unwrap_or_default().to_string()
        })
    }

    const TEXT: &str = "[[element]]\ntype = \"text\"\ntext = \"Hello\"\nat = [5, 5]\nfont = \"segoeui.ttf\"\nfont_size = 20\ncolor = \"#ffffff\"\n";

    #[gpui_kit::test]
    async fn the_rotation_field_keeps_the_center(cx: &mut TestAppContext) {
        let rig = Rig::open(&TEXT.replace("[5, 5]", "[60, 200]"), cx).await;
        rig.edit(cx, |editing| editing.select(Some(0)));
        let center = |cx: &mut TestAppContext| {
            rig.read(cx, |editing| {
                let selection = editing.scene().elements()[0].selection().unwrap();
                [0, 1].map(|i| (selection.corners[0][i] + selection.corners[2][i]) / 2.0)
            })
        };
        let before = center(cx);
        fill(&rig, "rotation", "90", cx);
        assert!(rig.text(cx).contains("rotation = 90"));
        let after = center(cx);
        // Each of the two digits rounds to a whole pixel.
        let off = (after[0] - before[0]).hypot(after[1] - before[1]);
        assert!(off < 1.5, "{before:?} {after:?}");
        rig.act(cx, |_, window, cx| window.click("undo", cx));
        assert_eq!(center(cx), before);
    }

    #[gpui_kit::test]
    async fn the_parts_of_a_row_stand_on_one_line(cx: &mut TestAppContext) {
        let rig = Rig::open(&format!("{TEXT}{BOX}"), cx).await;
        for (index, rows) in [
            (
                0,
                &[
                    &["row-Color", "color-picker", "color"] as &[_],
                    &["row-Position", "at-0", "at-1"],
                    &["row-Font", "font"],
                    &["row-Size", "font_size"],
                ] as &[&[&'static str]],
            ),
            (1, &[&["row-Corners", "radius", "split-corners"]]),
        ] {
            rig.edit(cx, |editing| editing.select(Some(index)));
            rig.act(cx, |_, window, _| {
                for row in rows {
                    let places = row.iter().map(|&id| {
                        let place = window.find(id).bounds();
                        (id, place.top(), place.size.height)
                    });
                    let places: Vec<_> = places.collect();
                    let is_even = places.iter().all(|place| place.1 == places[0].1);
                    let is_high = places.iter().all(|place| place.2 == ROW);
                    assert!(is_even && is_high, "{places:?}");
                }
            });
        }
    }

    #[gpui_kit::test]
    async fn a_value_typed_into_a_field_changes_the_theme(cx: &mut TestAppContext) {
        let rig = Rig::open(TEXT, cx).await;
        rig.edit(cx, |editing| editing.select(Some(0)));
        fill(&rig, "font_size", "33", cx);
        assert!(rig.text(cx).contains("font_size = 33"));
        fill(&rig, "at-1", "77", cx);
        assert_eq!(rig.at(0, cx), [5, 77]);
        fill(&rig, "color", "#102030", cx);
        assert!(rig.text(cx).contains("color = \"#102030\""));
        // Typing in one field is one step.
        rig.edit(cx, |editing| assert!(editing.undo() && editing.undo()));
        assert_eq!(rig.at(0, cx), [5, 5]);
        assert!(rig.text(cx).contains("font_size = 33"));
    }

    #[gpui_kit::test]
    async fn a_bad_value_is_explained_and_the_picture_stays(cx: &mut TestAppContext) {
        let rig = Rig::open(TEXT, cx).await;
        rig.edit(cx, |editing| editing.select(Some(0)));
        let picture = rig.read(cx, |editing| editing.scene().frame().clone());
        let text = rig.text(cx);
        fill(&rig, "color", "red", cx);
        rig.act(cx, |_, window, _| {
            assert!(window.try_find("color-problem").is_some());
        });
        assert_eq!(rig.text(cx), text);
        assert!(rig.read(cx, |editing| *editing.scene().frame() == picture));
        // Leaving the field brings the last good value back.
        rig.act(cx, |_, window, cx| window.click("font_size", cx));
        assert_eq!(value(&rig, "color", cx), "#ffffff");
        rig.act(cx, |_, window, _| {
            assert!(window.try_find("color-problem").is_none());
        });
    }

    #[gpui_kit::test]
    async fn a_half_written_sensor_is_explained(cx: &mut TestAppContext) {
        let rig = Rig::open(TEXT, cx).await;
        rig.edit(cx, |editing| editing.select(Some(0)));
        let text = rig.text(cx);
        fill(&rig, "text", "{", cx);
        rig.act(cx, |_, window, _| {
            assert!(window.try_find("text-problem").is_some());
        });
        assert_eq!(rig.text(cx), text);
    }

    #[gpui_kit::test]
    async fn the_panel_follows_a_drag_and_undo(cx: &mut TestAppContext) {
        let rig = Rig::open(BOX, cx).await;
        rig.edit(cx, |editing| editing.select(Some(0)));
        let [from, to] = [[150.0, 140.0], [177.0, 190.0]].map(|at| rig.on_screen(at, cx));
        rig.act(cx, |_, window, cx| {
            window.change_modifiers(Modifiers::alt(), cx);
            window.drag(from, to, cx);
            window.change_modifiers(Modifiers::none(), cx);
        });
        assert_eq!(value(&rig, "at-0", cx), "127");
        rig.act(cx, |_, window, cx| window.press("ctrl-z", cx));
        assert_eq!(value(&rig, "at-0", cx), "100");

        // A field that is being edited keeps its text, cursor and focus.
        fill(&rig, "size-0", "12", cx);
        rig.edit(cx, |editing| {
            editing.set_values(Default::default(), std::time::Instant::now())
        });
        rig.act(cx, |_, window, cx| window.input("5", cx));
        assert_eq!(value(&rig, "size-0", cx), "125");
        assert!(rig.text(cx).contains("size = [125, 80]"));
    }

    #[gpui_kit::test]
    async fn numbers_step_and_follow_their_label(cx: &mut TestAppContext) {
        let rig = Rig::open(BOX, cx).await;
        rig.edit(cx, |editing| editing.select(Some(0)));
        rig.act(cx, |_, window, cx| {
            window.click("at-0", cx);
            window.press("up", cx);
            window.press("shift-up", cx);
            window.press("down", cx);
        });
        assert_eq!(rig.at(0, cx), [110, 100]);
        rig.act(cx, |_, window, cx| {
            let from = window.find("at-1-label").bounds().center();
            window.pointer_down(from, MouseButton::Left, cx);
            window.pointer_move(
                from + point(px(-25.0), px(3.0)),
                Some(MouseButton::Left),
                cx,
            );
            window.pointer_up(from, MouseButton::Left, cx);
            window.pointer_move(from, None, cx);
        });
        assert_eq!(rig.at(0, cx), [110, 75]);
    }

    #[gpui_kit::test]
    async fn every_property_has_a_control(cx: &mut TestAppContext) {
        for kind in element_kinds() {
            if kind.properties.iter().any(|p| p.control == Control::Image) {
                continue;
            }
            let rig = Rig::open("", cx).await;
            rig.edit(cx, |editing| {
                let sensor = crate::theme::document::for_sensor(kind, "cpu/load/total");
                let given = sensor.into_iter().collect();
                editing.add_at(kind, given, [160.0, 240.0]).unwrap();
            });
            let text = rig.text(cx);
            rig.act(cx, |_, _, _| {});
            // Filling the fields changes nothing.
            assert_eq!(rig.text(cx), text, "{}", kind.key);
            let count = cx.update(|cx| {
                let panel = rig.view.read(cx).properties().read(cx);
                panel.rows.len()
            });
            assert_eq!(count, kind.properties.len());
        }
    }

    #[gpui_kit::test]
    async fn a_kind_of_the_test_gets_its_panel(cx: &mut TestAppContext) {
        let rectangle = kind(element_kinds(), "rectangle");
        let mood = Property {
            key: "mood",
            name: "Mood",
            control: Control::Count { at_most: 9 },
            role: Role::Plain,
            default: Some("3"),
            initial: None,
        };
        let properties = rectangle
            .properties
            .iter()
            .map(|property| Property { ..*property });
        let kinds = Vec::leak(vec![ElementKind {
            key: "invented",
            name: "Invented",
            properties: Vec::leak(properties.chain([mood]).collect()),
            build: |values, assets, screen| {
                (kind(element_kinds(), "rectangle").build)(values, assets, screen)
            },
            check: None,
            group: None,
        }]);
        let theme = Editing::open(".".into(), &theme_text(""), kinds);
        let rig = Rig::with(theme.map_err(|error| error.to_string()), cx).await;
        rig.act(cx, |_, window, cx| window.click("kind-invented", cx));
        assert!(rig.text(cx).contains("type = \"invented\""));
        assert_eq!(value(&rig, "mood", cx), "3");
        fill(&rig, "mood", "7", cx);
        assert!(rig.text(cx).contains("mood = 7"));
    }

    #[gpui_kit::test]
    async fn nothing_selected_shows_the_theme(cx: &mut TestAppContext) {
        let rig = Rig::open(BOX, cx).await;
        assert_eq!(value(&rig, "name", cx), "Test");
        fill(&rig, "name", "{Mine", cx);
        fill(&rig, "background", "#010203", cx);
        let expected = theme_text(BOX)
            .replace("\"Test\"", "\"{Mine\"")
            .replace("#000000", "#010203");
        assert_eq!(rig.text(cx), expected);
    }

    #[gpui_kit::test]
    async fn brackets_can_be_typed(cx: &mut TestAppContext) {
        let rig = Rig::open(&[BOX, TEXT].concat(), cx).await;
        fill(&rig, "name", "a]х", cx);
        let expected = theme_text(&[BOX, TEXT].concat()).replace("\"Test\"", "\"a]х\"");
        assert_eq!(rig.text(cx), expected);
    }

    #[gpui_kit::test]
    async fn buttons_change_the_selected_element(cx: &mut TestAppContext) {
        let rig = Rig::open(&[BOX, TEXT].concat(), cx).await;
        let kinds = |cx: &mut TestAppContext| {
            rig.read(cx, |editing| {
                let document = editing.document();
                let keys = (0..document.len()).map(|index| document.kind(index).key);
                (keys.collect::<Vec<_>>(), editing.selected())
            })
        };
        rig.edit(cx, |editing| editing.select(Some(0)));
        rig.act(cx, |_, window, cx| window.click("forward", cx));
        assert_eq!(kinds(cx), (vec!["text", "rectangle"], Some(1)));
        rig.act(cx, |_, window, cx| window.click("back", cx));
        assert_eq!(kinds(cx), (vec!["rectangle", "text"], Some(0)));
        rig.act(cx, |_, window, cx| window.click("duplicate", cx));
        assert_eq!(kinds(cx).1, Some(1));
        rig.act(cx, |_, window, cx| window.click("delete", cx));
        assert_eq!(kinds(cx), (vec!["rectangle", "text"], None));
    }

    #[gpui_kit::test]
    async fn one_radius_becomes_four(cx: &mut TestAppContext) {
        let rig = Rig::open(BOX, cx).await;
        rig.edit(cx, |editing| editing.select(Some(0)));
        fill(&rig, "radius", "8", cx);
        assert!(rig.text(cx).contains("radius = 8"));
        rig.act(cx, |_, window, cx| window.click("split-corners", cx));
        fill(&rig, "radius-2", "3", cx);
        assert!(rig.text(cx).contains("radius = [8, 8, 3, 8]"));
        fill(&rig, "radius-2", "8", cx);
        assert!(rig.text(cx).contains("radius = 8\n"));
        rig.edit(cx, |editing| {
            let rectangle = kind(element_kinds(), "rectangle");
            let radius = rectangle
                .properties
                .iter()
                .find(|p| p.key == "radius")
                .unwrap();
            editing
                .change(None, |document| {
                    document.set(0, radius.key, number_value(5.0))
                })
                .unwrap();
        });
        assert_eq!(value(&rig, "radius-0", cx), "5");
    }
}
