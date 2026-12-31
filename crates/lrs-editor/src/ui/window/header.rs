//! The two rows at the top: the program in the title bar, and the open theme under it.

use std::borrow::Cow;

use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::{ActiveTheme, Disableable, Icon, Selectable, Sizable};
use gpui_kit::prelude::*;
use gpui_kit::{App, Context, Div, IntoElement, Pixels, SharedString, TestSupportExt, div, px};
use rust_i18n::t;

use super::EditorWindow;
use crate::monitor::label::Label;
use crate::monitor::link::{Connection, Order};
use crate::theme::editing::Editing;
use crate::ui::pages::Page;
use crate::ui::style::space;

const HEIGHT: Pixels = px(36.0);

impl EditorWindow {
    /// The same on every page.
    pub(super) fn title(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        div()
            .flex_1()
            .min_w_0()
            .pr(space::S)
            .flex()
            .items_center()
            .gap(space::S)
            // The row is the caption, where Windows moves the window and keeps the release of the
            // mouse button. The buttons are cut out of it.
            .child(buttons().occlude().children(self.tabs(cx)))
            .child(div().flex_1())
            .child(self.status(cx))
    }

    /// What acts on the open theme.
    pub(super) fn tools(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let state = self.state.read(cx);
        let is_connected = matches!(state.news().connection, Connection::Connected(_));
        let is_saved = state.is_saved();
        let editing = state.editing();
        let has_theme = editing.is_some();
        let [can_undo, can_redo] =
            [Editing::can_undo, Editing::can_redo].map(|can| editing.is_some_and(can));
        let button = |id: &'static str, icon: &'static str, tooltip: String| {
            Button::new(id)
                .small()
                .icon(Icon::empty().path(icon))
                .tooltip(tooltip)
        };
        let theme = cx.theme();
        let (color, line) = (theme.title_bar, theme.title_bar_border);
        div()
            .id("tools")
            .test_support()
            .flex_none()
            .h(HEIGHT)
            .px(space::M)
            .flex()
            .items_center()
            .gap(space::S)
            .bg(color)
            .border_b_1()
            .border_color(line)
            .child(
                buttons()
                    .child(
                        button("undo", "icons/undo-2.svg", t!("bar.undo").into_owned())
                            .disabled(!can_undo)
                            .on_click(cx.listener(|this, _, _, cx| this.step(Editing::undo, cx))),
                    )
                    .child(
                        button("redo", "icons/redo-2.svg", t!("bar.redo").into_owned())
                            .disabled(!can_redo)
                            .on_click(cx.listener(|this, _, _, cx| this.step(Editing::redo, cx))),
                    ),
            )
            .child(div().flex_none().w(px(1.0)).h(space::L).bg(line))
            .child(self.theme_name(cx))
            .child(
                buttons()
                    .child(
                        Button::new("reset")
                            .small()
                            .label(t!("bar.reset").into_owned())
                            .tooltip(t!("bar.reset-tooltip").into_owned())
                            .disabled(!is_connected)
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.state.read(cx).send(Order::Redraw);
                            })),
                    )
                    .child(
                        Button::new("save")
                            .small()
                            .label(t!("bar.save").into_owned())
                            .tooltip(t!("bar.save-tooltip").into_owned())
                            .disabled(is_saved)
                            .on_click(cx.listener(|this, _, window, cx| {
                                this.save(window, cx);
                            })),
                    )
                    .child(
                        Button::new("show")
                            .small()
                            .primary()
                            .label(t!("bar.show").into_owned())
                            .disabled(!has_theme)
                            .on_click(cx.listener(|this, _, _, cx| this.show_on_display(cx))),
                    ),
            )
    }

    /// Takes the room that the buttons leave.
    fn theme_name(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let state = self.state.read(cx);
        let name = state.editing().map(|editing| {
            let name = editing.document().head("name");
            let name = name.as_ref().and_then(|name| name.as_str());
            SharedString::from(name.unwrap_or_default().to_owned())
        });
        let is_changed = name.is_some() && !state.is_saved();
        let name = name.unwrap_or_else(|| t!("bar.no-theme").into_owned().into());
        let warning = cx.theme().warning;
        div()
            .flex_1()
            .min_w_0()
            .flex()
            .items_center()
            .gap(space::S)
            .text_sm()
            .child(
                div()
                    .id("theme-name")
                    .test_support()
                    .min_w_0()
                    .text_ellipsis()
                    .child(name),
            )
            .when(is_changed, |row| {
                row.child(div().flex_none().size(space::S).rounded_full().bg(warning))
            })
    }

    /// What the display shows, as a colored dot and a text.
    fn status(&self, cx: &App) -> impl IntoElement + use<> {
        let label = self.state.read(cx).label();
        let theme = cx.theme();
        let color = match label {
            Label::UpToDate => theme.success,
            Label::Older | Label::NotShown | Label::Sending | Label::Changing => theme.warning,
            Label::Problem(_) | Label::OtherFolder | Label::OtherVersion(_) => theme.danger,
            Label::Dark | Label::NotRunning => theme.muted_foreground,
        };
        div()
            .id("status")
            .test_support()
            .min_w_0()
            .flex()
            .items_center()
            .gap(space::S)
            .text_sm()
            .text_color(theme.muted_foreground)
            .child(div().flex_none().size(space::S).rounded_full().bg(color))
            .child(div().min_w_0().text_ellipsis().child(label.text()))
    }

    fn tabs(&self, cx: &mut Context<Self>) -> Vec<Button> {
        let pages = [
            ("page-editor", Page::Editor, t!("bar.editor")),
            ("page-themes", Page::Themes, t!("bar.themes")),
            ("page-settings", Page::Settings, t!("bar.settings")),
        ];
        let tab = |(id, page, label): (&'static str, Page, Cow<'static, str>)| {
            Button::new(id)
                .small()
                .ghost()
                .selected(self.page == page)
                .label(label.into_owned())
                .on_click(cx.listener(move |this, _, window, cx| this.go(page, window, cx)))
        };
        pages.map(tab).into()
    }
}

fn buttons() -> Div {
    div().flex_none().flex().items_center().gap(space::S)
}
