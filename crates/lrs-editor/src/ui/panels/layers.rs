//! The elements of the theme from front to back, as a list.

use gpui_kit::TestSupportExt;
use gpui_kit::component::ActiveTheme;
use gpui_kit::prelude::*;
use gpui_kit::{
    App, Context, DragMoveEvent, Entity, FocusHandle, IntoElement, Pixels, Render, ScrollHandle,
    SharedString, Subscription, Window, div, px, rgb,
};
use rust_i18n::t;

use crate::theme::catalog::detail;
use crate::theme::editing::Editing;
use crate::ui::SELECTION;
use crate::ui::panels::library::{Ghost, kind_name};
use crate::ui::state::State;
use crate::ui::style::{round, space};

pub const ROW_HEIGHT: Pixels = px(28.0);
/// So near its edge, the list scrolls during a drag, by so much per frame.
const EDGE: Pixels = px(20.0);
const CREEP: Pixels = px(6.0);
/// The height of the line that shows where a layer would land.
const LINE: Pixels = px(2.0);

pub struct Layers {
    state: Entity<State>,
    /// Gets the focus after each click, because its keys act on the selected element.
    canvas: FocusHandle,
    scroll: ScrollHandle,
    /// The element that the list scrolled to last.
    selected: Option<usize>,
    /// The element that is being dragged, and the theme when that began.
    dragged: Option<(usize, String)>,
    is_creeping: bool,
    _changes: Subscription,
}

struct Row {
    index: usize,
    kind: SharedString,
    detail: SharedString,
}

/// What the pointer carries. A type of its own, so that the canvas does not accept it.
struct Layer;

/// Where a layer would land.
struct Landing {
    from: usize,
    to: usize,
    gap: usize,
}

/// The gap between rows that is nearest to `y`, counted from the top of the first row.
fn gap(y: Pixels, rows: usize) -> usize {
    ((y / ROW_HEIGHT).round().max(0.0) as usize).min(rows)
}

/// The new place in the theme of the element `from`, dropped into `gap`. The first row is the last
/// element.
fn place(from: usize, gap: usize, rows: usize) -> usize {
    let row = rows - 1 - from;
    rows - 1 - (gap - usize::from(gap > row))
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
            dragged: None,
            is_creeping: false,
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

    fn begin_drag(&mut self, index: usize, window: &mut Window, cx: &mut Context<Self>) {
        let editing = self.state.read(cx).editing();
        self.dragged = editing.map(|editing| (index, editing.document().text()));
        // For Escape.
        window.focus(&self.canvas, cx);
    }

    /// `None` where a drop would change nothing, and if the theme is another one than when the drag
    /// began: then the index may belong to another element.
    fn landing(&self, window: &Window, cx: &App) -> Option<Landing> {
        let (from, text) = self.dragged.as_ref()?;
        let document = self.state.read(cx).editing()?.document();
        let (at, list) = (window.mouse_position(), self.scroll.bounds());
        if !list.contains(&at) || document.text() != *text {
            return None;
        }
        let y = at.y - list.top() - self.scroll.offset().y;
        let gap = gap(y, document.len());
        let to = place(*from, gap, document.len());
        let from = *from;
        (from != to).then_some(Landing { from, to, gap })
    }

    fn drop(&mut self, window: &Window, cx: &mut Context<Self>) {
        if let Some(Landing { from, to, .. }) = self.landing(window, cx) {
            self.state.update(cx, |state, cx| {
                state.edit(cx, |editing| editing.restack(from, to));
            });
        }
        self.dragged = None;
    }

    /// Scrolls as long as a layer is held near an edge, also without moving it.
    fn creep(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let (at, list) = (window.mouse_position(), self.scroll.bounds());
        let by = if !list.contains(&at) {
            return;
        } else if at.y < list.top() + EDGE {
            CREEP
        } else if at.y > list.bottom() - EDGE {
            -CREEP
        } else {
            return;
        };
        let mut offset = self.scroll.offset();
        let y = (offset.y + by).clamp(-self.scroll.max_offset().y, px(0.0));
        if y == offset.y || self.is_creeping {
            return;
        }
        offset.y = y;
        self.is_creeping = true;
        cx.on_next_frame(window, move |layers, window, cx| {
            layers.is_creeping = false;
            if layers.dragged.is_some() && cx.has_active_drag() {
                layers.scroll.set_offset(offset);
                cx.notify();
                layers.creep(window, cx);
            }
        });
    }

    fn row(&self, row: Row, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let theme = cx.theme();
        let (raised, dim) = (theme.secondary_hover, theme.muted_foreground);
        let index = row.index;
        let (layers, name) = (cx.entity(), row.kind.clone());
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
            .on_drag(Layer, move |_, _, window, cx| {
                layers.update(cx, |layers, cx| layers.begin_drag(index, window, cx));
                cx.new(|_| Ghost(name.clone()))
            })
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
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        // The window is drawn again after each drag, so an old layer never meets the next drag.
        if !cx.has_active_drag() {
            self.dragged = None;
        }
        let line = self.landing(window, cx).map(|Landing { gap, .. }| {
            let y = ROW_HEIGHT * gap as f32 + self.scroll.offset().y - LINE / 2.0;
            let lowest = self.scroll.bounds().size.height - LINE;
            div()
                .id("drop-line")
                .test_support()
                .absolute()
                .left(space::M)
                .right(space::M)
                .top(y.min(lowest).max(px(0.0)))
                .h(LINE)
                .bg(rgb(SELECTION))
        });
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
        div()
            .relative()
            .size_full()
            .overflow_hidden()
            .children(nothing)
            .child(
                div()
                    .id("layers")
                    .test_support()
                    .size_full()
                    .overflow_y_scroll()
                    .track_scroll(&self.scroll)
                    .px(space::M)
                    .on_drag_move(cx.listener(|layers, _: &DragMoveEvent<Layer>, window, cx| {
                        layers.creep(window, cx);
                    }))
                    .on_drop(cx.listener(|layers, _: &Layer, window, cx| layers.drop(window, cx)))
                    .children(rows),
            )
            .children(line)
    }
}

#[cfg(test)]
mod tests {
    use gpui_kit::test::{TestEventExt, TestWindowExt};
    use gpui_kit::{Bounds, MouseButton, Point, ScrollDelta, TestAppContext, point};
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

    /// In the middle of a row, at `part` of its height.
    fn on_row(rig: &Rig, index: usize, part: f32, cx: &mut TestAppContext) -> Point<Pixels> {
        let row = bounds(rig, row(index), cx);
        point(row.center().x, row.top() + row.size.height * part)
    }

    /// Leaves the button pressed.
    fn hold(rig: &Rig, index: usize, to: Point<Pixels>, cx: &mut TestAppContext) {
        let from = on_row(rig, index, 0.5, cx);
        rig.act(cx, |_, window, cx| {
            window.pointer_down(from, MouseButton::Left, cx);
            window.pointer_move(from + point(px(9.0), px(0.0)), Some(MouseButton::Left), cx);
            window.pointer_move(to, Some(MouseButton::Left), cx);
        });
    }

    fn release(rig: &Rig, at: Point<Pixels>, cx: &mut TestAppContext) {
        rig.act(cx, |_, window, cx| {
            window.pointer_up(at, MouseButton::Left, cx);
        });
    }

    fn kinds(rig: &Rig, cx: &mut TestAppContext) -> Vec<&'static str> {
        rig.read(cx, |editing| {
            let document = editing.document();
            let keys = (0..document.len()).map(|index| document.kind(index).key);
            keys.collect()
        })
    }

    fn line(rig: &Rig, cx: &mut TestAppContext) -> Option<Bounds<Pixels>> {
        rig.act(cx, |_, window, _| {
            window.try_find("drop-line").map(|line| line.bounds())
        })
    }

    #[test]
    fn gaps_and_places() {
        for (y, expected) in [(-5.0, 0), (13.0, 0), (15.0, 1), (43.0, 2), (500.0, 3)] {
            assert_eq!(gap(px(y), 3), expected, "{y}");
        }
        for from in 0..4 {
            for gap in 0..=4 {
                let mut rows: Vec<_> = (0..4).rev().map(Some).collect();
                let row = rows.iter().position(|&row| row == Some(from)).unwrap();
                rows.insert(gap, Some(9));
                rows.remove(row + usize::from(gap <= row));
                let expected = rows.iter().rev().position(|&row| row == Some(9)).unwrap();
                assert_eq!(place(from, gap, 4), expected, "{from} {gap}");
            }
        }
    }

    #[gpui_kit::test]
    async fn a_dropped_row_changes_the_order_in_one_step(cx: &mut TestAppContext) {
        let rig = Rig::open(&[BOX, EMPTY, FAR].concat(), cx).await;
        open_layers(&rig, cx);
        let start = rig.text(cx);
        let to = on_row(&rig, 2, 0.2, cx);
        hold(&rig, 0, to, cx);
        release(&rig, to, cx);
        assert_eq!(kinds(&rig, cx), ["text", "rectangle", "rectangle"]);
        assert_eq!((selected(&rig, cx), rig.at(2, cx)), (Some(2), [100, 100]));
        rig.act(cx, |_, window, cx| window.press("ctrl-z", cx));
        assert_eq!(rig.text(cx), start);
        assert!(!rig.read(cx, Editing::can_undo));

        let below = on_row(&rig, 0, 2.5, cx);
        hold(&rig, 2, below, cx);
        release(&rig, below, cx);
        assert_eq!((selected(&rig, cx), rig.at(0, cx)), (Some(0), [-500, 0]));
    }

    #[gpui_kit::test]
    async fn a_drag_to_nowhere_changes_nothing(cx: &mut TestAppContext) {
        let rig = Rig::open(&[BOX, EMPTY, FAR].concat(), cx).await;
        open_layers(&rig, cx);
        rig.edit(cx, |editing| editing.select(Some(1)));
        let start = rig.text(cx);
        let elsewhere = on_row(&rig, 2, 0.2, cx);
        let places = [
            on_row(&rig, 0, 0.2, cx),
            on_row(&rig, 0, 0.8, cx),
            rig.on_screen([150.0, 140.0], cx),
            elsewhere,
        ];
        for to in places {
            hold(&rig, 0, to, cx);
            if to == elsewhere {
                assert!(line(&rig, cx).is_some());
                rig.act(cx, |_, window, cx| window.press("escape", cx));
            }
            assert!(line(&rig, cx).is_none());
            release(&rig, to, cx);
            assert_eq!(rig.text(cx), start);
            assert_eq!(selected(&rig, cx), Some(1));
            assert!(!rig.read(cx, Editing::can_undo));
        }
    }

    #[gpui_kit::test]
    async fn a_drop_after_a_change_does_nothing(cx: &mut TestAppContext) {
        let rig = Rig::open(&[BOX, FAR].concat(), cx).await;
        open_layers(&rig, cx);
        let start = rig.text(cx);
        rig.edit(cx, |editing| {
            editing.select(Some(1));
            editing.duplicate_selected();
        });
        let to = on_row(&rig, 0, 0.8, cx);
        hold(&rig, 2, to, cx);
        rig.edit(cx, |editing| assert!(editing.undo()));
        assert!(line(&rig, cx).is_none());
        release(&rig, to, cx);
        assert_eq!(rig.text(cx), start);
    }

    #[gpui_kit::test]
    async fn other_drags_leave_the_layers_alone(cx: &mut TestAppContext) {
        let rig = Rig::open(&[BOX, EMPTY, FAR].concat(), cx).await;
        open_layers(&rig, cx);
        let beside = rig.on_screen([150.0, 140.0], cx);
        hold(&rig, 0, beside, cx);
        release(&rig, beside, cx);
        let start = rig.text(cx);
        let to = on_row(&rig, 2, 0.2, cx);
        rig.act(cx, |_, window, cx| {
            let from = window.find("kind-text").bounds().center();
            window.pointer_down(from, MouseButton::Left, cx);
            window.pointer_move(from + point(px(9.0), px(0.0)), Some(MouseButton::Left), cx);
            window.pointer_move(to, Some(MouseButton::Left), cx);
        });
        assert!(line(&rig, cx).is_none());
        release(&rig, to, cx);
        assert_eq!(rig.text(cx), start);
    }

    #[gpui_kit::test]
    async fn the_line_shows_the_gap(cx: &mut TestAppContext) {
        let rig = Rig::open(&[BOX, EMPTY, FAR].concat(), cx).await;
        open_layers(&rig, cx);
        let to = on_row(&rig, 1, 0.2, cx);
        let top = bounds(&rig, row(1), cx).top();
        assert!(line(&rig, cx).is_none());
        hold(&rig, 0, to, cx);
        let shown = line(&rig, cx).unwrap();
        assert!((shown.center().y - top).abs() <= px(2.0), "{shown:?}");
        release(&rig, to, cx);
        assert!(line(&rig, cx).is_none());
    }

    #[gpui_kit::test]
    async fn the_line_stays_inside_a_scrolled_list(cx: &mut TestAppContext) {
        let rig = Rig::open(&BOX.repeat(60), cx).await;
        open_layers(&rig, cx);
        rig.act(cx, |_, window, cx| {
            window.scroll(
                "layers",
                ScrollDelta::Pixels(point(px(0.0), px(-9000.0))),
                cx,
            );
        });
        let list = bounds(&rig, "layers".into(), cx);
        let to = on_row(&rig, 0, 0.8, cx);
        hold(&rig, 3, to, cx);
        let shown = line(&rig, cx).unwrap();
        assert!(shown.bottom() <= list.bottom(), "{shown:?} {list:?}");
        release(&rig, to, cx);
        assert_eq!(selected(&rig, cx), Some(0));
    }

    #[gpui_kit::test]
    async fn the_edge_scrolls_a_long_list(cx: &mut TestAppContext) {
        let rig = Rig::open(&[&BOX.repeat(59), FAR].concat(), cx).await;
        open_layers(&rig, cx);
        let list = bounds(&rig, "layers".into(), cx);
        let start = bounds(&rig, row(59), cx).top();
        let to = point(list.center().x, list.bottom() - px(5.0));
        hold(&rig, 59, to, cx);
        for _ in 0..20 {
            rig.act(cx, |_, window, cx| {
                window.simulate_next_frame(cx);
            });
        }
        assert!(bounds(&rig, row(59), cx).top() < start - ROW_HEIGHT * 2.0);
        release(&rig, to, cx);
        let index = selected(&rig, cx).unwrap();
        assert_eq!(rig.at(index, cx), [-500, 0]);
        let dropped = bounds(&rig, row(index), cx);
        assert!((dropped.center().y - to.y).abs() <= ROW_HEIGHT * 1.5);
        // Nothing scrolls on.
        for _ in 0..3 {
            rig.act(cx, |_, window, cx| {
                window.simulate_next_frame(cx);
            });
        }
        assert_eq!(bounds(&rig, row(index), cx), dropped);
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
