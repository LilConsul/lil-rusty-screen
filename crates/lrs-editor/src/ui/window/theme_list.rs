//! The user's themes, under the name of the open one.

use gpui_kit::TestSupportExt;
use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::input::{Input, InputEvent, InputState};
use gpui_kit::component::{ActiveTheme, Icon, Sizable};
use gpui_kit::prelude::*;
use gpui_kit::{
    Context, Entity, EventEmitter, IntoElement, Pixels, Render, Subscription, Window, div, px,
};
use rust_i18n::t;

use crate::search::Search;
use crate::ui::style::space;

const WIDTH: Pixels = px(260.0);
const HEIGHT: Pixels = px(320.0);
/// So many themes get a search field.
const MANY: usize = 10;

/// The folder of a theme that the user picked.
pub struct Chosen(pub String);

pub struct ThemeList {
    /// The folder and the name of each.
    themes: Vec<(String, String)>,
    /// The folder of the one in the editor.
    open: Option<String>,
    search: Search,
    /// Only in a long list.
    field: Option<(Entity<InputState>, Subscription)>,
}

impl EventEmitter<Chosen> for ThemeList {}

impl ThemeList {
    pub fn new(
        themes: Vec<(String, String)>,
        open: Option<String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let field = (themes.len() >= MANY).then(|| {
            let field = cx.new(|cx| InputState::new(window, cx).placeholder(t!("themes.search")));
            let typed = cx.subscribe(&field, |this, field, event: &InputEvent, cx| {
                if matches!(event, InputEvent::Change) {
                    this.search = Search::new(&field.read(cx).value());
                    cx.notify();
                }
            });
            // The popover takes the focus when it opens.
            let input = field.clone();
            window.defer(cx, move |window, cx| {
                input.update(cx, |input, cx| input.focus(window, cx));
            });
            (field, typed)
        });
        Self {
            themes,
            open,
            search: Search::default(),
            field,
        }
    }
}

impl Render for ThemeList {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let accent = cx.theme().primary;
        let dim = cx.theme().muted_foreground;
        let found = self.themes.iter();
        let found = found.filter(|(folder, name)| self.search.finds(&[name, folder]));
        let rows: Vec<_> = found
            .map(|(folder, name)| {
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
            })
            .collect();
        let nothing = (rows.is_empty() && !self.search.is_empty()).then(|| {
            let line = div().id("nothing-in-list").test_support().text_sm();
            line.text_color(dim)
                .child(t!("themes.nothing-found").into_owned())
        });
        let field = self.field.as_ref();
        let field = field.map(|(field, _)| Input::new(field).id("search-list").small());
        let list = div()
            .id("theme-list")
            .max_h(HEIGHT)
            .overflow_y_scroll()
            .flex()
            .flex_col()
            .gap(space::XS)
            .children(rows);
        div()
            .w(WIDTH)
            .flex()
            .flex_col()
            .gap(space::XS)
            .children(field)
            .children(nothing)
            .child(list)
    }
}

#[cfg(test)]
mod tests {
    use std::fs;

    use gpui_kit::TestAppContext;
    use gpui_kit::test::TestWindowExt;

    use crate::storage::themes::FILE;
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
    async fn a_long_list_can_be_searched(cx: &mut TestAppContext) {
        let desk = Desk::open("list-search", cx).await;
        let sees = |id: &'static str, cx: &mut TestAppContext| {
            desk.rig
                .act(cx, |_, window, _| window.try_find(id).is_some())
        };
        let add = |number: usize| {
            let folder = desk.paths.theme(&format!("t{number}"));
            fs::create_dir_all(&folder).unwrap();
            fs::write(folder.join(FILE), theme_text(BOX)).unwrap();
        };
        // With `a` and `b` these are 9.
        (1..8).for_each(add);
        desk.click("theme-name", cx);
        assert!(sees("open-t7", cx) && !sees("search-list", cx));
        desk.click("theme-name", cx);

        add(8);
        desk.click("theme-name", cx);
        assert!(sees("search-list", cx) && sees("open-t1", cx));
        // The field has the focus.
        desk.rig.act(cx, |_, window, cx| window.input("7", cx));
        assert!(sees("open-t7", cx) && !sees("open-t1", cx) && !desk.shows_list(cx));
        desk.rig.act(cx, |_, window, cx| window.input("x", cx));
        assert!(sees("nothing-in-list", cx) && !sees("open-t7", cx));
        desk.rig
            .act(cx, |_, window, cx| window.press("backspace", cx));
        desk.rig.act(cx, |_, window, cx| window.press("escape", cx));
        assert!(!sees("search-list", cx));
        desk.click("theme-name", cx);
        desk.rig.act(cx, |_, window, cx| window.input("7", cx));
        desk.click("open-t7", cx);
        assert_eq!(desk.open_folder(cx).unwrap(), "t7");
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
