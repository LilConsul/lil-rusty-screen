//! The elements of the theme from front to back, as a list.

use gpui_kit::TestSupportExt;
use gpui_kit::component::ActiveTheme;
use gpui_kit::prelude::*;
use gpui_kit::{
    Context, Entity, FocusHandle, IntoElement, Pixels, Render, ScrollHandle, SharedString,
    Subscription, Window, div, px, rgb,
};
use rust_i18n::t;

use crate::theme::catalog::detail;
use crate::theme::editing::Editing;
use crate::ui::SELECTION;
use crate::ui::panels::library::kind_name;
use crate::ui::state::State;
use crate::ui::style::{round, space};

pub const ROW_HEIGHT: Pixels = px(28.0);

pub struct Layers {
    state: Entity<State>,
    /// Gets the focus after each click, because its keys act on the selected element.
    canvas: FocusHandle,
    scroll: ScrollHandle,
    /// The element that the list scrolled to last.
    selected: Option<usize>,
    _changes: Subscription,
}

struct Row {
    index: usize,
    kind: SharedString,
    detail: SharedString,
}

/// The front element is the first row.
fn rows(editing: &Editing) -> Vec<Row> {
    let document = editing.document();
    let row = |index| Row {
        index,
        kind: kind_name(document.kind(index)),
        detail: detail(document, index).into(),
    };
    (0..document.len()).rev().map(row).collect()
}

impl Layers {
    pub fn new(state: Entity<State>, canvas: FocusHandle, cx: &mut Context<Self>) -> Self {
        Self {
            _changes: cx.observe(&state, |layers, _, cx| {
                layers.follow(cx);
                cx.notify();
            }),
            state,
            canvas,
            scroll: ScrollHandle::new(),
            selected: None,
        }
    }

    /// Scrolls to the selected element, but only when another one is selected: the state also changes
    /// with every new value of a sensor.
    fn follow(&mut self, cx: &Context<Self>) {
        let Some(editing) = self.state.read(cx).editing() else {
            return;
        };
        let selected = editing.selected();
        if selected != self.selected {
            self.selected = selected;
            if let Some(index) = selected {
                self.scroll
                    .scroll_to_item(editing.document().len() - 1 - index);
            }
        }
    }

    fn row(&self, row: Row, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let theme = cx.theme();
        let (raised, dim) = (theme.secondary_hover, theme.muted_foreground);
        let index = row.index;
        let mark = (self.selected == Some(index)).then(|| {
            div()
                .id("selected-layer")
                .test_support()
                .absolute()
                .left_0()
                .top_0()
                .h_full()
                .w(px(2.0))
                .bg(rgb(SELECTION))
        });
        div()
            .id(SharedString::from(format!("layer-{index}")))
            .test_support()
            .relative()
            .h(ROW_HEIGHT)
            .px(space::S)
            .flex()
            .items_center()
            .gap(space::S)
            .rounded(round::S)
            .overflow_hidden()
            .hover(move |style| style.bg(raised))
            .when(mark.is_some(), |row| row.bg(raised))
            .on_click(cx.listener(move |layers, _, window, cx| {
                layers.state.update(cx, |state, cx| {
                    state.edit(cx, |editing| editing.select(Some(index)));
                });
                window.focus(&layers.canvas, cx);
            }))
            .children(mark)
            .child(div().flex_none().child(row.kind))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .text_ellipsis()
                    .text_color(dim)
                    .child(row.detail),
            )
    }
}

impl Render for Layers {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let rows = self.state.read(cx).editing().map(rows).unwrap_or_default();
        let nothing = rows.is_empty().then(|| {
            div()
                .id("no-layers")
                .test_support()
                .px(space::M)
                .text_color(cx.theme().muted_foreground)
                .child(t!("library.no-layers").into_owned())
        });
        let rows: Vec<_> = rows.into_iter().map(|row| self.row(row, cx)).collect();
        div().size_full().children(nothing).child(
            div()
                .id("layers")
                .test_support()
                .size_full()
                .overflow_y_scroll()
                .track_scroll(&self.scroll)
                .px(space::M)
                .children(rows),
        )
    }
}

#[cfg(test)]
mod tests {
    use gpui_kit::test::TestWindowExt;
    use gpui_kit::{Bounds, ScrollDelta, TestAppContext, point};
    use lrs_theme::element_kinds;

    use super::*;
    use crate::tests::{kind, snapshot};
    use crate::ui::window::tests::{BOX, EMPTY, FAR, Rig};

    fn open_layers(rig: &Rig, cx: &mut TestAppContext) {
        rig.act(cx, |_, window, cx| {
            window.within("library-tabs").click(1usize, cx);
        });
    }

    fn row(index: usize) -> SharedString {
        format!("layer-{index}").into()
    }

    fn bounds(rig: &Rig, id: SharedString, cx: &mut TestAppContext) -> Bounds<Pixels> {
        rig.act(cx, |_, window, _| window.find(id).bounds())
    }

    fn selected(rig: &Rig, cx: &mut TestAppContext) -> Option<usize> {
        rig.read(cx, |editing| editing.selected())
    }

    fn is_in_sight(rig: &Rig, index: usize, cx: &mut TestAppContext) -> bool {
        let [list, row] = ["layers".into(), row(index)].map(|id| bounds(rig, id, cx));
        row.top() >= list.top() && row.bottom() <= list.bottom()
    }

    #[gpui_kit::test]
    async fn the_front_is_the_first_row(cx: &mut TestAppContext) {
        let rig = Rig::open(&[BOX, EMPTY, FAR].concat(), cx).await;
        open_layers(&rig, cx);
        let edits: [fn(&mut Editing); 5] = [
            |_| {},
            |editing| {
                let kind = kind(element_kinds(), "text");
                editing.add_at(kind, Vec::new(), [160.0, 240.0]).unwrap();
            },
            |editing| {
                editing.select(Some(0));
                editing.duplicate_selected();
            },
            Editing::remove_selected,
            |editing| assert!(editing.undo()),
        ];
        for (edit, count) in edits.into_iter().zip([3, 4, 5, 4, 5]) {
            rig.edit(cx, edit);
            let tops = rig.act(cx, |_, window, _| {
                assert!(window.try_find(row(count)).is_none());
                (0..count)
                    .map(|index| window.find(row(index)).bounds().top())
                    .collect::<Vec<_>>()
            });
            assert!(tops.is_sorted_by(|a, b| a > b), "{tops:?}");
        }
    }

    #[gpui_kit::test]
    async fn a_click_selects_a_covered_element(cx: &mut TestAppContext) {
        let rig = Rig::open(&[BOX, BOX].concat(), cx).await;
        open_layers(&rig, cx);
        rig.act(cx, |_, window, cx| window.click(row(0), cx));
        assert_eq!(selected(&rig, cx), Some(0));
    }

    #[gpui_kit::test]
    async fn the_canvas_marks_the_row_and_scrolls_to_it(cx: &mut TestAppContext) {
        let rig = Rig::open(&BOX.repeat(60), cx).await;
        rig.edit(cx, |editing| editing.select(Some(0)));
        rig.act(cx, |_, window, _| {
            assert!(window.try_find("layers").is_none());
        });
        open_layers(&rig, cx);
        for index in [0, 59, 0, 30] {
            rig.edit(cx, |editing| editing.select(Some(index)));
            assert!(is_in_sight(&rig, index, cx), "{index}");
            let marked = rig.act(cx, |_, window, _| {
                let mark = window.find("selected-layer").bounds();
                window.find(row(index)).bounds().contains(&mark.center())
            });
            assert!(marked, "{index}");
        }
        assert!(!is_in_sight(&rig, 59, cx));
    }

    #[gpui_kit::test]
    async fn values_do_not_scroll_the_list(cx: &mut TestAppContext) {
        let rig = Rig::open(&BOX.repeat(60), cx).await;
        open_layers(&rig, cx);
        rig.edit(cx, |editing| editing.select(Some(0)));
        let start = bounds(&rig, row(59), cx).top();
        rig.act(cx, |_, window, cx| {
            window.scroll("layers", ScrollDelta::Pixels(point(px(0.0), px(300.0))), cx);
        });
        let scrolled = bounds(&rig, row(59), cx).top();
        assert!(scrolled > start);
        rig.act(cx, |view, _, cx| {
            let state = view.read(cx).state().clone();
            let values = snapshot("cpu/load/total", 12.0);
            state.update(cx, |state, cx| state.set_values(values, Vec::new(), cx));
        });
        assert_eq!(bounds(&rig, row(59), cx).top(), scrolled);
    }

    #[gpui_kit::test]
    async fn keys_work_after_a_click_in_the_list(cx: &mut TestAppContext) {
        let rig = Rig::open(&[BOX, EMPTY, FAR].concat(), cx).await;
        open_layers(&rig, cx);
        rig.act(cx, |_, window, cx| window.press("tab", cx));
        assert_eq!(selected(&rig, cx), Some(0));

        // The focus leaves a field, too.
        rig.act(cx, |_, window, cx| window.click("at-0", cx));
        rig.act(cx, |_, window, cx| window.click(row(1), cx));
        rig.act(cx, |_, window, cx| window.press("right", cx));
        assert_eq!(rig.at(1, cx), [6, 5]);
        rig.act(cx, |_, window, cx| window.press("]", cx));
        assert_eq!((selected(&rig, cx), rig.at(2, cx)), (Some(2), [6, 5]));
        let count = |cx: &mut TestAppContext| rig.read(cx, |editing| editing.document().len());
        rig.act(cx, |_, window, cx| window.press("ctrl-d", cx));
        assert_eq!((selected(&rig, cx), count(cx)), (Some(3), 4));
        rig.act(cx, |_, window, cx| window.press("delete", cx));
        assert_eq!(count(cx), 3);
    }

    #[gpui_kit::test]
    async fn a_row_is_one_line(cx: &mut TestAppContext) {
        let long = "m".repeat(500);
        let texts = [&*long, "a\\nb", ""]
            .map(|text| EMPTY.replace("text = \"\"", &format!("text = \"{text}\"")));
        let rig = Rig::open(&texts.concat(), cx).await;
        open_layers(&rig, cx);
        let list = bounds(&rig, "layers".into(), cx);
        for index in 0..3 {
            let row = bounds(&rig, row(index), cx);
            assert_eq!(row.size.height, ROW_HEIGHT);
            assert!(row.left() >= list.left() && row.right() <= list.right());
        }
    }

    #[gpui_kit::test]
    async fn a_theme_without_elements_says_so(cx: &mut TestAppContext) {
        let rig = Rig::open("", cx).await;
        open_layers(&rig, cx);
        let is_told = |cx: &mut TestAppContext| {
            rig.act(cx, |_, window, _| window.try_find("no-layers").is_some())
        };
        assert!(is_told(cx));
        rig.act(cx, |_, window, cx| window.click("kind-text", cx));
        assert!(!is_told(cx));
    }
}
