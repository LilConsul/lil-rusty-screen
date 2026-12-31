//! The user's themes, under the name of the open one.

use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::{ActiveTheme, Icon, Sizable};
use gpui_kit::prelude::*;
use gpui_kit::{Context, EventEmitter, IntoElement, Pixels, Render, Window, div, px};

use crate::ui::style::space;

const WIDTH: Pixels = px(260.0);
const HEIGHT: Pixels = px(320.0);

/// The folder of a theme that the user picked.
pub struct Chosen(pub String);

pub struct ThemeList {
    /// The folder and the name of each.
    themes: Vec<(String, String)>,
    /// The folder of the one in the editor.
    open: Option<String>,
}

impl EventEmitter<Chosen> for ThemeList {}

impl ThemeList {
    pub fn new(themes: Vec<(String, String)>, open: Option<String>) -> Self {
        Self { themes, open }
    }
}

impl Render for ThemeList {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let accent = cx.theme().primary;
        let rows = self.themes.iter().map(|(folder, name)| {
            let is_open = self.open.as_ref() == Some(folder);
            let chosen = folder.clone();
            let mark = div()
                .flex_none()
                .size(space::L)
                .text_color(accent)
                .when(is_open, |mark| {
                    mark.child(Icon::empty().path("icons/check.svg").small())
                });
            Button::new(format!("open-{folder}"))
                .small()
                .ghost()
                .flex_none()
                .w_full()
                .accessibility_label(name.clone())
                .child(
                    div()
                        .w_full()
                        .flex()
                        .items_center()
                        .gap(space::S)
                        .child(mark)
                        .child(div().min_w_0().text_ellipsis().child(name.clone())),
                )
                .on_click(cx.listener(move |_, _, _, cx| cx.emit(Chosen(chosen.clone()))))
        });
        div()
            .id("theme-list")
            .w(WIDTH)
            .max_h(HEIGHT)
            .overflow_y_scroll()
            .flex()
            .flex_col()
            .gap(space::XS)
            .children(rows)
    }
}

#[cfg(test)]
mod tests {
    use gpui_kit::TestAppContext;
    use gpui_kit::test::TestWindowExt;

    use crate::tests::theme_text;
    use crate::ui::state::load_config;
    use crate::ui::state::tests::Desk;
    use crate::ui::window::tests::BOX;

    impl Desk {
        fn open_folder(&self, cx: &mut TestAppContext) -> Option<String> {
            self.state(cx, |state, _| state.open_folder().map(str::to_owned))
        }

        fn shows_list(&self, cx: &mut TestAppContext) -> bool {
            self.rig
                .act(cx, |_, window, _| window.try_find("open-b").is_some())
        }
    }

    #[gpui_kit::test]
    async fn a_theme_opens_from_the_list(cx: &mut TestAppContext) {
        let desk = Desk::open("list-opens", cx).await;
        assert!(!desk.shows_list(cx));
        desk.click("theme-name", cx);
        assert!(desk.shows_list(cx));
        desk.click("open-b", cx);
        assert_eq!(desk.open_folder(cx).unwrap(), "b");
        assert!(!desk.shows_list(cx));
        // The display still shows the other one.
        assert_eq!(load_config(&desk.paths).unwrap().theme, "a");
    }

    #[gpui_kit::test]
    async fn unsaved_changes_are_asked_about(cx: &mut TestAppContext) {
        let desk = Desk::open("list-asks", cx).await;
        desk.rename("New", cx);
        // The open one: nothing to ask.
        desk.click("theme-name", cx);
        desk.click("open-a", cx);
        assert!(!cx.has_pending_prompt() && !desk.shows_list(cx));
        desk.click("theme-name", cx);
        desk.click("open-b", cx);
        cx.simulate_prompt_answer("Cancel");
        cx.run_until_parked();
        assert_eq!(desk.open_folder(cx).unwrap(), "a");
        assert!(!desk.state(cx, |state, _| state.is_saved()));
    }

    #[gpui_kit::test]
    async fn another_theme_opens_when_one_is_broken(cx: &mut TestAppContext) {
        let desk = Desk::with("list-broken", "missing", &theme_text(BOX), cx).await;
        assert!(desk.state(cx, |state, _| state.editing().is_none()));
        desk.click("theme-name", cx);
        desk.click("open-b", cx);
        assert!(desk.state(cx, |state, _| state.editing().is_some()));
    }

    #[gpui_kit::test]
    async fn the_keys_work_after_the_list_closes(cx: &mut TestAppContext) {
        let desk = Desk::open("list-keys", cx).await;
        desk.rename("New", cx);
        desk.click("theme-name", cx);
        assert!(desk.shows_list(cx));
        desk.rig.act(cx, |_, window, cx| window.press("escape", cx));
        assert!(!desk.shows_list(cx));
        desk.rig.act(cx, |_, window, cx| window.press("ctrl-z", cx));
        assert!(desk.state(cx, |state, _| state.is_saved()));
    }
}
