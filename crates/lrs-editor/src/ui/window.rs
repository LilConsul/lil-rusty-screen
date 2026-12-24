//! The window: its bar, and the screen and the side column under it.

use gpui_kit::component::{ActiveTheme, TitleBar};
use gpui_kit::prelude::*;
use gpui_kit::{Context, IntoElement, Render, TestSupportExt, Window, div};
use rust_i18n::t;

use crate::Options;
use crate::ui::SIDE_WIDTH;

pub struct EditorWindow {}

impl EditorWindow {
    pub fn new(_options: &Options, _window: &mut Window, _cx: &mut Context<Self>) -> Self {
        Self {}
    }
}

impl Render for EditorWindow {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.theme();
        let side = div()
            .id("side")
            .test_support()
            .flex_none()
            .w(SIDE_WIDTH)
            .h_full()
            .bg(theme.sidebar)
            .border_l_1()
            .border_color(theme.sidebar_border);
        let stage = div().id("stage").test_support().flex_1().min_w_0().h_full();
        div()
            .size_full()
            .flex()
            .flex_col()
            .bg(theme.background)
            .text_color(theme.foreground)
            .child(TitleBar::new().child(t!("window.title").into_owned()))
            .child(div().flex_1().min_h_0().flex().child(stage).child(side))
    }
}

#[cfg(test)]
mod tests {
    use gpui_kit::test::TestWindowExt;
    use gpui_kit::{TestAppContext, WindowOptions, px, size};
    use lrs_control::Paths;

    use super::*;
    use crate::ui::{self, SIDE_WIDTH, SMALLEST};

    #[gpui_kit::test]
    async fn the_window_shows_the_editor(cx: &mut TestAppContext) {
        let options = Options {
            paths: Paths::at("no such folder"),
            fake: true,
        };
        let opened = cx.update(|cx| {
            ui::init(cx);
            gpui_kit::open_window(WindowOptions::default(), cx, move |window, cx| {
                cx.new(|cx| EditorWindow::new(&options, window, cx))
            })
        });
        let (window, _) = opened.await.unwrap();
        cx.simulate_window_resize(window, SMALLEST);
        cx.update_window(window, |_, window, cx| {
            window.render_frame(cx);
            let [stage, side] = ["stage", "side"].map(|id| window.find(id).bounds());
            assert_eq!(side.size.width, SIDE_WIDTH);
            assert_eq!(stage.right(), side.left());
            assert_eq!(side.right(), SMALLEST.width);
            assert_eq!(side.bottom(), SMALLEST.height);
            assert!(stage.size.height > px(400.0));
        })
        .unwrap();
        assert_eq!(SMALLEST, size(px(900.0), px(620.0)));
    }
}
