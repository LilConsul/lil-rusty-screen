//! The window: its header and the page under it. The editor is the screen and the side column.

use std::borrow::Cow;
use std::io;
use std::path::{Path, PathBuf};
use std::time::Duration;

use gpui_kit::TestSupportExt;
use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::resizable::{h_resizable, resizable_panel, v_resizable};
use gpui_kit::component::{ActiveTheme, Icon, Sizable, TitleBar};
use gpui_kit::prelude::*;
use gpui_kit::{
    AnyElement, App, Context, Entity, FocusHandle, Focusable, IntoElement, KeyBinding, Pixels,
    PromptButton, PromptLevel, Render, Subscription, Window, actions, div, px,
};
use rust_i18n::t;

use crate::monitor::link::{Connection, Order};
use crate::storage::files::Theirs;
use crate::storage::themes;
use crate::system;
use crate::theme::editing::Editing;
use crate::ui::SIDE_WIDTH;
use crate::ui::pages::Page;
use crate::ui::pages::settings::SettingsPage;
use crate::ui::pages::themes::{ThemesPage, Wish, is_active};
use crate::ui::panels::canvas::Canvas;
use crate::ui::panels::library::{Library, Picked};
use crate::ui::panels::properties::Properties;
use crate::ui::pointers;
use crate::ui::state::State;
use crate::ui::style::space;
use crate::ui::updates::{Ready, Updates};
use crate::updating::Offer;
use theme_list::{Chosen, ThemeList};

mod header;
mod theme_list;

const CONTEXT: &str = "Editor";
/// The two parts of the side column share a higher or lower window in this proportion.
const LIBRARY_HEIGHT: Pixels = px(440.0);
const PROPERTIES_HEIGHT: Pixels = px(386.0);

actions!(editor, [Undo, Redo, Save]);

/// How often to look at files that other programs may change.
const LOOK: Duration = Duration::from_secs(1);

pub fn init(cx: &mut App) {
    let on = Some(CONTEXT);
    // A text field takes these keys for itself.
    cx.bind_keys([
        KeyBinding::new("ctrl-z", Undo, on),
        KeyBinding::new("ctrl-y", Redo, on),
        KeyBinding::new("ctrl-shift-z", Redo, on),
        KeyBinding::new("ctrl-s", Save, on),
    ]);
}

pub struct EditorWindow {
    state: Entity<State>,
    canvas: Entity<Canvas>,
    library: Entity<Library>,
    properties: Entity<Properties>,
    themes: Entity<ThemesPage>,
    settings: Entity<SettingsPage>,
    updates: Entity<Updates>,
    /// The unsaved text that the user gave up for an update.
    given_up: Option<String>,
    /// While it is open.
    theme_list: Option<(Entity<ThemeList>, Subscription)>,
    page: Page,
    /// Keeps the keys of the window working on a page without a focus of its own.
    focus: FocusHandle,
    /// A question is open, or its answer is being carried out.
    is_asking: bool,
    recycle: fn(&Path) -> io::Result<()>,
    _events: [Subscription; 7],
}

impl EditorWindow {
    pub fn new(
        theme: Result<Editing, String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let state = cx.new(|_| State::new(theme));
        let canvas = cx.new(|cx| Canvas::new(state.clone(), window, cx));
        let focus = canvas.read(cx).focus_handle(cx);
        let library = cx.new(|cx| Library::new(state.clone(), focus.clone(), window, cx));
        let properties = cx.new(|cx| Properties::new(state.clone(), window, cx));
        let themes = cx.new(|cx| ThemesPage::new(state.clone(), window, cx));
        let updates = cx.new(|_| Updates::new(state.clone()));
        let settings = cx.new(|cx| SettingsPage::new(state.clone(), updates.clone(), window, cx));
        window.focus(&focus, cx);
        let view = cx.weak_entity();
        window.on_window_should_close(cx, move |window, cx| {
            let may_close = view.update(cx, |this, cx| this.may_close(window, cx));
            may_close.unwrap_or(true)
        });
        Self {
            _events: [
                cx.observe(&updates, |_, _, cx| cx.notify()),
                cx.subscribe_in(&updates, window, |this, _, Ready(setup), window, cx| {
                    this.install_update(setup.clone(), window, cx);
                }),
                // The monitor may have found a new version meanwhile.
                cx.observe_window_activation(window, |this, window, cx| {
                    if window.is_window_active() {
                        this.updates.update(cx, |updates, cx| updates.read(cx));
                    }
                }),
                cx.observe(&state, |_, _, cx| cx.notify()),
                cx.subscribe_in(&library, window, |this, _, Picked(item), window, cx| {
                    this.focus_page(window, cx);
                    this.canvas
                        .update(cx, |canvas, cx| canvas.add(item, None, cx));
                }),
                // A field is gone when another element is selected, and no keys would work.
                cx.on_focus_lost(window, Self::focus_page),
                cx.subscribe_in(&themes, window, |this, _, wish, window, cx| match wish {
                    Wish::Open(folder) => this.open_theme(folder.clone(), window, cx),
                    Wish::Delete { folder, name } => {
                        this.delete_theme(folder.clone(), name, window, cx);
                    }
                }),
            ],
            state,
            canvas,
            library,
            properties,
            themes,
            settings,
            updates,
            given_up: None,
            theme_list: None,
            page: Page::Editor,
            focus: cx.focus_handle(),
            is_asking: false,
            recycle: system::recycle,
        }
    }

    fn focus_page(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let focus = match self.page {
            Page::Editor => self.canvas.read(cx).focus_handle(cx),
            Page::Themes | Page::Settings => self.focus.clone(),
        };
        window.focus(&focus, cx);
    }

    fn go(&mut self, page: Page, window: &mut Window, cx: &mut Context<Self>) {
        // A gesture goes on where it began.
        if page == self.page || self.canvas.read(cx).is_busy() {
            return;
        }
        self.page = page;
        self.themes.update(cx, |themes, cx| match page {
            Page::Themes => themes.show(window, cx),
            _ => themes.hide(window, cx),
        });
        self.settings.update(cx, |settings, cx| match page {
            Page::Settings => settings.show(window, cx),
            _ => settings.hide(),
        });
        self.focus_page(window, cx);
        cx.notify();
    }

    fn show_theme_list(&mut self, is_open: bool, window: &mut Window, cx: &mut Context<Self>) {
        self.theme_list = is_open.then(|| {
            let state = self.state.read(cx);
            let themes = state.paths().map(themes::names).unwrap_or_default();
            let open = state.open_folder().map(str::to_owned);
            let list = cx.new(|cx| ThemeList::new(themes, open, window, cx));
            let chosen = cx.subscribe_in(&list, window, |this, _, Chosen(folder), window, cx| {
                let folder = folder.clone();
                this.show_theme_list(false, window, cx);
                this.open_theme(folder, window, cx);
            });
            (list, chosen)
        });
        if !is_open {
            self.focus_page(window, cx);
        }
        cx.notify();
    }

    /// Shows the theme in the editor. Asks first if the open one has unsaved changes.
    fn open_theme(&mut self, folder: String, window: &mut Window, cx: &mut Context<Self>) {
        let state = self.state.read(cx);
        if self.is_asking {
            return;
        }
        if state.open_folder() == Some(&folder) {
            self.go(Page::Editor, window, cx);
        } else if state.is_saved() {
            self.replace_theme(&folder, window, cx);
        } else {
            self.ask_to_leave(window, cx, move |this, window, cx| {
                this.replace_theme(&folder, window, cx);
            });
        }
    }

    fn replace_theme(&mut self, folder: &str, window: &mut Window, cx: &mut Context<Self>) {
        if self.state.update(cx, |state, cx| state.open(folder, cx)) {
            self.canvas.update(cx, |canvas, cx| canvas.reset(cx));
            self.go(Page::Editor, window, cx);
        }
    }

    fn delete_theme(
        &mut self,
        folder: String,
        name: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.is_asking {
            return;
        }
        let question = [
            t!("themes.delete-question", name = name),
            t!("themes.delete-detail"),
        ];
        let answers = [t!("themes.delete"), t!("themes.cancel")];
        self.ask(
            question,
            &answers,
            window,
            cx,
            move |this, answer, window, cx| {
                // The settings may have changed while the question was open.
                this.state
                    .update(cx, |state, cx| state.look_at_settings(cx));
                if answer == 0 && !is_active(this.state.read(cx), &folder) {
                    this.recycle_theme(folder, window, cx);
                }
            },
        );
    }

    fn recycle_theme(&mut self, folder: String, window: &mut Window, cx: &mut Context<Self>) {
        let Some(path) = self
            .state
            .read(cx)
            .paths()
            .map(|paths| paths.theme(&folder))
        else {
            return;
        };
        self.is_asking = true;
        let recycle = self.recycle;
        let recycling = cx.background_executor().spawn({
            let path = path.clone();
            async move { recycle(&path) }
        });
        cx.spawn_in(window, async move |this, cx| {
            let result = recycling.await;
            let _ = this.update_in(cx, |this, window, cx| {
                this.is_asking = false;
                let state = this.state.clone();
                match result {
                    Ok(()) if state.read(cx).open_folder() == Some(&folder) => {
                        state.update(cx, |state, cx| state.open_active(cx));
                        this.canvas.update(cx, |canvas, cx| canvas.reset(cx));
                    }
                    Ok(()) => {}
                    Err(error) => {
                        let problem = format!("{}: {error}", path.display());
                        state.update(cx, |state, cx| state.tell(problem, cx));
                    }
                }
                if this.page == Page::Themes {
                    this.themes.update(cx, |themes, cx| themes.show(window, cx));
                }
            });
        })
        .detach();
    }

    /// Notices changes that other programs make.
    pub fn watch_files(&self, window: &Window, cx: &mut Context<Self>) {
        cx.spawn_in(window, async move |this, cx| {
            loop {
                cx.background_executor().timer(LOOK).await;
                let looked = this.update_in(cx, |this, window, cx| this.look(window, cx));
                if looked.is_err() {
                    break;
                }
            }
        })
        .detach();
    }

    pub fn look(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        // A gesture goes on with the element that it began with.
        if !self.is_asking && !self.canvas.read(cx).is_busy() {
            let state = &self.state;
            let theirs = state.update(cx, |state, cx| state.look_at_files(false, cx));
            if let Some(theirs) = theirs {
                self.ask_which(theirs, false, window, cx);
            }
        }
    }

    /// Whether everything is saved now. Asks first if another program changed the file.
    fn save(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        if self.is_asking || self.canvas.read(cx).is_busy() {
            return false;
        }
        let state = &self.state;
        let theirs = state.update(cx, |state, cx| state.look_at_files(true, cx));
        if let Some(theirs) = theirs {
            self.ask_which(theirs, true, window, cx);
            return false;
        }
        self.state
            .update(cx, |state, cx| state.is_saved() || state.save(cx))
    }

    fn ask_which(
        &mut self,
        theirs: Theirs,
        is_saving: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let question = [t!("files.changed"), t!("files.changed-detail")];
        let answers = [t!("files.load"), t!("files.keep"), t!("files.cancel")];
        self.ask(
            question,
            &answers,
            window,
            cx,
            move |this, answer, _, cx| {
                this.state.update(cx, |state, cx| match answer {
                    0 => state.reload(theirs, cx),
                    1 => {
                        state.keep_mine(theirs, cx);
                        if is_saving {
                            state.save(cx);
                        }
                    }
                    _ => state.put_off(theirs),
                });
            },
        );
    }

    /// What the button about a new version does.
    fn update_clicked(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.is_asking {
            return;
        }
        match self.updates.read(cx).offer() {
            Offer::Update(_) => self.start_update(window, cx),
            Offer::Get(_) => cx.open_url(&self.updates.read(cx).page()),
            Offer::Failed(reason) => {
                let question = [t!("update.failed"), reason.into()];
                let answers = [t!("update.again"), t!("update.page"), t!("update.cancel")];
                self.ask(
                    question,
                    &answers,
                    window,
                    cx,
                    |this, answer, window, cx| match answer {
                        0 => this.start_update(window, cx),
                        1 => cx.open_url(&this.updates.read(cx).page()),
                        _ => {}
                    },
                );
            }
            Offer::Nothing | Offer::Downloading(_) | Offer::Installing => {}
        }
    }

    /// The editor closes at the end, so it asks about unsaved changes first.
    fn start_update(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.given_up = None;
        let download = |this: &mut Self, _: &mut Window, cx: &mut Context<Self>| {
            this.given_up = this.unsaved(cx);
            this.updates.update(cx, |updates, cx| updates.download(cx));
        };
        if self.unsaved(cx).is_none() {
            download(self, window, cx);
        } else {
            self.ask_to_leave(window, cx, download);
        }
    }

    /// Asks again if there are other unsaved changes than before the download.
    fn install_update(&mut self, setup: PathBuf, window: &mut Window, cx: &mut Context<Self>) {
        // The button is there for another try.
        if self.is_asking {
            return;
        }
        let install = move |this: &mut Self, window: &mut Window, cx: &mut Context<Self>| {
            let updates = this.updates.clone();
            if updates.update(cx, |updates, cx| updates.install(&setup, cx)) {
                this.state.update(cx, |state, _| state.close());
                window.remove_window();
            }
        };
        let unsaved = self.unsaved(cx);
        if unsaved.is_none() || unsaved == self.given_up {
            install(self, window, cx);
        } else {
            self.ask_to_leave(window, cx, install);
        }
    }

    fn unsaved(&self, cx: &App) -> Option<String> {
        let state = self.state.read(cx);
        let editing = state.editing().filter(|_| !state.is_saved())?;
        Some(editing.document().text())
    }

    /// `false` if the window closes later, after a question about unsaved changes.
    fn may_close(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        if self.is_asking {
            return false;
        }
        if self.state.read(cx).is_saved() {
            self.state.update(cx, |state, _| state.close());
            return true;
        }
        self.ask_to_leave(window, cx, |this, window, cx| {
            this.state.update(cx, |state, _| state.close());
            window.remove_window();
        });
        false
    }

    /// Asks what to do with unsaved changes, and calls `then` unless the user cancels.
    fn ask_to_leave(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
        then: impl FnOnce(&mut Self, &mut Window, &mut Context<Self>) + 'static,
    ) {
        let question = [t!("close.question"), t!("close.detail")];
        let answers = [t!("close.save"), t!("close.discard"), t!("close.cancel")];
        self.ask(
            question,
            &answers,
            window,
            cx,
            move |this, answer, window, cx| {
                let is_done = match answer {
                    0 => this.save(window, cx),
                    1 => true,
                    _ => false,
                };
                if is_done {
                    then(this, window, cx);
                }
            },
        );
    }

    /// Asks a question and calls `then` with the number of the answer. The last one is also that of
    /// Escape.
    fn ask(
        &mut self,
        [question, detail]: [Cow<'static, str>; 2],
        answers: &[Cow<'static, str>],
        window: &mut Window,
        cx: &mut Context<Self>,
        then: impl FnOnce(&mut Self, usize, &mut Window, &mut Context<Self>) + 'static,
    ) {
        self.is_asking = true;
        let last = answers.len() - 1;
        let button = |(index, answer): (usize, &Cow<'static, str>)| {
            let answer = answer.clone().into_owned();
            if index == last {
                PromptButton::cancel(answer)
            } else {
                PromptButton::new(answer)
            }
        };
        let buttons: Vec<_> = answers.iter().enumerate().map(button).collect();
        let answer = window.prompt(PromptLevel::Warning, &question, Some(&detail), &buttons, cx);
        cx.spawn_in(window, async move |this, cx| {
            let answer = answer.await.unwrap_or(last);
            let _ = this.update_in(cx, |this, window, cx| {
                this.is_asking = false;
                then(this, answer, window, cx);
            });
        })
        .detach();
    }

    pub fn state(&self) -> &Entity<State> {
        &self.state
    }

    pub fn properties(&self) -> &Entity<Properties> {
        &self.properties
    }

    pub fn updates(&self) -> &Entity<Updates> {
        &self.updates
    }

    pub fn settings(&self) -> &Entity<SettingsPage> {
        &self.settings
    }

    pub fn themes(&self) -> &Entity<ThemesPage> {
        &self.themes
    }

    #[cfg(test)]
    pub fn set_recycle(&mut self, recycle: fn(&Path) -> io::Result<()>) {
        self.recycle = recycle;
    }

    pub fn canvas(&self) -> &Entity<Canvas> {
        &self.canvas
    }

    fn step(&mut self, step: fn(&mut Editing) -> bool, cx: &mut Context<Self>) {
        if self.page == Page::Editor && !self.canvas.read(cx).is_busy() {
            self.state.update(cx, |state, cx| state.edit(cx, step));
        }
    }

    fn show_on_display(&self, cx: &App) {
        let state = self.state.read(cx);
        state.show_on_display();
        if matches!(state.news().connection, Connection::OtherVersion(_)) {
            // The new one shows the draft when it runs.
            state.send(Order::Restart);
        }
    }
}

impl EditorWindow {
    /// The screen and the side column.
    fn editor(&self, cx: &App) -> impl IntoElement + use<> {
        let side = div()
            .id("side")
            .test_support()
            .size_full()
            .bg(cx.theme().sidebar)
            .child(
                v_resizable("side-panels")
                    .child(
                        resizable_panel()
                            .size(LIBRARY_HEIGHT)
                            .size_range(px(160.0)..Pixels::MAX)
                            .child(self.library.clone()),
                    )
                    .child(
                        resizable_panel()
                            .size(PROPERTIES_HEIGHT)
                            .size_range(px(80.0)..Pixels::MAX)
                            .child(self.properties.clone()),
                    ),
            );
        h_resizable("columns")
            .child(
                resizable_panel()
                    .size_range(px(300.0)..Pixels::MAX)
                    .child(self.canvas.clone()),
            )
            .child(
                resizable_panel()
                    .size(SIDE_WIDTH)
                    .size_range(px(240.0)..px(700.0))
                    .fixed()
                    .child(side),
            )
    }

    fn notice(&self, cx: &mut Context<Self>) -> Option<impl IntoElement + use<>> {
        let theme = cx.theme();
        let notice = self.state.read(cx).notice().cloned()?;
        Some(
            div()
                .id("notice")
                .test_support()
                .flex_none()
                .flex()
                .items_center()
                .gap(space::S)
                .px(space::M)
                .py(space::S)
                .border_t_1()
                .border_color(theme.border)
                .text_sm()
                .text_color(theme.danger)
                .child(div().flex_1().min_w_0().child(notice))
                .child(
                    Button::new("close-notice")
                        .xsmall()
                        .ghost()
                        .icon(Icon::empty().path("icons/x.svg"))
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.state.update(cx, |state, cx| state.forget_notice(cx));
                        })),
                ),
        )
    }
}

impl Render for EditorWindow {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let title = self.title(cx);
        let tools = (self.page == Page::Editor).then(|| self.tools(cx));
        let page: AnyElement = match self.page {
            Page::Editor => self.editor(cx).into_any_element(),
            Page::Themes => self.themes.clone().into_any_element(),
            Page::Settings => self.settings.clone().into_any_element(),
        };
        let notice = self.notice(cx);
        let theme = cx.theme();
        div()
            .key_context(CONTEXT)
            // On the editor page, a click beside the fields would take the keys from the canvas.
            .when(self.page != Page::Editor, |root| {
                root.track_focus(&self.focus)
            })
            .on_action(cx.listener(|this, _: &Undo, _, cx| this.step(Editing::undo, cx)))
            .on_action(cx.listener(|this, _: &Redo, _, cx| this.step(Editing::redo, cx)))
            .on_action(cx.listener(|this, _: &Save, window, cx| {
                this.save(window, cx);
            }))
            .size_full()
            .flex()
            .flex_col()
            .bg(theme.background)
            .text_color(theme.foreground)
            .child(TitleBar::new().child(title))
            .children(tools)
            .child(div().flex_1().min_h_0().child(page))
            .children(notice)
            .child(pointers::settled())
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use gpui_kit::test::{TestEventExt, TestWindowExt};
    use gpui_kit::{
        AnyWindowHandle, CursorHideMode, Modifiers, MouseButton, Point, ScrollDelta,
        TestAppContext, VisualTestContext, WindowOptions, point, size,
    };
    use lrs_theme::element_kinds;

    use super::*;
    use crate::screen::gesture::place;
    use crate::screen::pointer::Pointer;
    use crate::tests::{snapshot, theme_text};
    use crate::theme::document::pair;
    use crate::ui::{self, SMALLEST};

    /// The window with a theme of `elements`, without sensors.
    pub struct Rig {
        pub window: AnyWindowHandle,
        pub view: Entity<EditorWindow>,
    }

    impl Rig {
        pub async fn open(elements: &str, cx: &mut TestAppContext) -> Self {
            let theme = Editing::open(".".into(), &theme_text(elements), element_kinds());
            Self::with(theme.map_err(|error| error.to_string()), cx).await
        }

        pub async fn with(theme: Result<Editing, String>, cx: &mut TestAppContext) -> Self {
            let opened = cx.update(|cx| {
                ui::init(cx);
                gpui_kit::open_window(WindowOptions::default(), cx, move |window, cx| {
                    cx.new(|cx| EditorWindow::new(theme, window, cx))
                })
            });
            let (window, view) = opened.await.unwrap();
            cx.simulate_window_resize(window, size(px(1180.0), px(860.0)));
            let rig = Self { window, view };
            // Only an active window tells its fields that they lost the focus.
            rig.act(cx, |_, window, _| window.activate_window());
            rig.act(cx, |_, _, _| {});
            rig
        }

        /// Runs `act` on a drawn window and draws the result.
        pub fn act<T>(
            &self,
            cx: &mut TestAppContext,
            act: impl FnOnce(&Entity<EditorWindow>, &mut Window, &mut App) -> T,
        ) -> T {
            let result = cx
                .update_window(self.window, |_, window, cx| {
                    window.render_frame(cx);
                    let result = act(&self.view, window, cx);
                    window.render_frame(cx);
                    result
                })
                .unwrap();
            cx.run_until_parked();
            result
        }

        /// Follows a drag, which waits for the next frame. A test window has none of its own.
        pub fn next_frame(&self, cx: &mut TestAppContext) {
            self.act(cx, |view, _, cx| {
                let canvas = view.read(cx).canvas().clone();
                canvas.update(cx, |canvas, cx| canvas.follow(cx));
            });
        }

        pub fn read<T>(&self, cx: &mut TestAppContext, read: impl FnOnce(&Editing) -> T) -> T {
            cx.update(|cx| read(self.view.read(cx).state().read(cx).editing().unwrap()))
        }

        pub fn edit(&self, cx: &mut TestAppContext, edit: impl FnOnce(&mut Editing)) {
            self.act(cx, |view, _, cx| {
                let state = view.read(cx).state().clone();
                state.update(cx, |state, cx| state.edit(cx, edit));
            });
        }

        pub fn at(&self, index: usize, cx: &mut TestAppContext) -> [i64; 2] {
            self.read(cx, |editing| {
                let property = place(editing, index).unwrap();
                pair(&editing.document().get(index, property).unwrap()).unwrap()
            })
        }

        pub fn text(&self, cx: &mut TestAppContext) -> String {
            self.read(cx, |editing| editing.document().text())
        }

        /// A place on the display, in the window.
        pub fn on_screen(&self, at: [f64; 2], cx: &mut TestAppContext) -> Point<Pixels> {
            let canvas = cx.update(|cx| self.view.read(cx).canvas().clone());
            canvas.read_with(cx, |canvas, _| canvas.view().unwrap().to_window(at))
        }
    }

    pub const BOX: &str = "[[element]]\ntype = \"rectangle\"\nat = [100, 100]\nsize = [100, 80]\ncolor = \"#ffffff\"\n";
    pub const FAR: &str =
        "[[element]]\ntype = \"rectangle\"\nat = [-500, 0]\nsize = [10, 10]\ncolor = \"#ffffff\"\n";
    pub const EMPTY: &str = "[[element]]\ntype = \"text\"\ntext = \"\"\nat = [5, 5]\nfont = \"segoeui.ttf\"\nfont_size = 20\ncolor = \"#ffffff\"\n";

    #[gpui_kit::test]
    async fn the_window_shows_the_editor(cx: &mut TestAppContext) {
        let rig = Rig::open("", cx).await;
        cx.simulate_window_resize(rig.window, SMALLEST);
        rig.act(cx, |_, window, _| {
            let [stage, side] = ["stage", "side"].map(|id| window.find(id).bounds());
            assert_eq!(side.size.width, SIDE_WIDTH);
            assert_eq!(stage.right(), side.left());
            assert_eq!(side.right(), SMALLEST.width);
            assert_eq!(side.bottom(), SMALLEST.height);
            assert!(stage.size.height > px(400.0));
        });
        assert_eq!(SMALLEST, size(px(900.0), px(620.0)));
    }

    #[gpui_kit::test]
    async fn a_theme_that_does_not_open_says_why(cx: &mut TestAppContext) {
        let rig = Rig::with(Err("theme.toml:3: no".into()), cx).await;
        rig.act(cx, |view, window, cx| {
            window.press("tab", cx);
            window.press("ctrl-z", cx);
            let state = view.read(cx).state().read(cx);
            assert_eq!(state.problem().unwrap(), "theme.toml:3: no");
        });
    }

    #[gpui_kit::test]
    async fn dropping_a_sensor_adds_it_where_it_was_dropped(cx: &mut TestAppContext) {
        let rig = Rig::open("", cx).await;
        let to = rig.on_screen([200.0, 300.0], cx);
        rig.act(cx, |view, _, cx| {
            let state = view.read(cx).state().clone();
            let values = snapshot("cpu/load/total", 12.0);
            state.update(cx, |state, cx| state.set_values(values, Vec::new(), cx));
        });
        rig.act(cx, |_, window, cx| {
            assert!(window.try_find("sensor-cpu/load/total").is_none());
            window.click("section-cpu", cx);
        });
        rig.act(cx, |_, window, cx| {
            let from = window.find("sensor-cpu/load/total").bounds().center();
            window.drag(from, to, cx);
        });
        assert!(rig.text(cx).contains("text = \"{cpu/load/total}\""));
        let bounds = rig.read(cx, |editing| {
            assert_eq!(editing.selected(), Some(0));
            editing.scene().elements()[0].bounds().unwrap()
        });
        let middle = f64::from(bounds.at[0]) + f64::from(bounds.size.width) / 2.0;
        assert!((middle - 200.0).abs() <= 1.0, "{bounds:?}");
        rig.act(cx, |_, window, cx| window.click("undo", cx));
        assert_eq!(rig.text(cx), theme_text(""));
    }

    #[gpui_kit::test]
    async fn escape_ends_the_drag_of_a_found_sensor(cx: &mut TestAppContext) {
        let rig = Rig::open("", cx).await;
        let to = rig.on_screen([200.0, 300.0], cx);
        rig.act(cx, |view, _, cx| {
            let state = view.read(cx).state().clone();
            let values = snapshot("cpu/load/total", 12.0);
            state.update(cx, |state, cx| state.set_values(values, Vec::new(), cx));
        });
        rig.act(cx, |_, window, cx| {
            window.click("search", cx);
            window.input("load", cx);
        });
        rig.act(cx, |_, window, cx| {
            let from = window.find("sensor-cpu/load/total").bounds().center();
            window.pointer_down(from, MouseButton::Left, cx);
            window.pointer_move(from + point(px(9.0), px(0.0)), Some(MouseButton::Left), cx);
            window.pointer_move(to, Some(MouseButton::Left), cx);
        });
        rig.act(cx, |_, window, cx| window.press("escape", cx));
        rig.act(cx, |_, window, cx| {
            window.pointer_up(to, MouseButton::Left, cx);
            assert!(window.try_find("sensor-cpu/load/total").is_some());
        });
        assert_eq!(rig.text(cx), theme_text(""));
    }

    #[gpui_kit::test]
    async fn dropping_beside_the_screen_adds_nothing(cx: &mut TestAppContext) {
        let rig = Rig::open("", cx).await;
        let beside = rig.on_screen([-15.0, 300.0], cx);
        rig.act(cx, |_, window, cx| {
            let from = window.find("kind-text").bounds().center();
            window.drag(from, beside, cx);
        });
        assert_eq!(rig.text(cx), theme_text(""));
        // A click adds it to the middle.
        rig.act(cx, |_, window, cx| window.click("kind-text", cx));
        assert_eq!(rig.read(cx, |editing| editing.selected()), Some(0));
    }

    #[gpui_kit::test]
    async fn a_drag_on_the_screen_moves_an_element(cx: &mut TestAppContext) {
        let rig = Rig::open(BOX, cx).await;
        let [from, to] = [[150.0, 140.0], [177.0, 190.0]].map(|at| rig.on_screen(at, cx));
        rig.act(cx, |_, window, cx| {
            window.change_modifiers(Modifiers::alt(), cx);
            window.drag(from, to, cx);
        });
        assert_eq!(rig.at(0, cx), [127, 150]);
        // Escape puts it back while the button is still down.
        rig.act(cx, |_, window, cx| {
            window.pointer_down(to, MouseButton::Left, cx);
            window.pointer_move(from, Some(MouseButton::Left), cx);
            window.press("delete", cx);
            window.press("escape", cx);
            window.pointer_up(from, MouseButton::Left, cx);
        });
        assert_eq!(rig.at(0, cx), [127, 150]);
        rig.act(cx, |_, window, cx| window.press("ctrl-z", cx));
        assert_eq!(rig.at(0, cx), [100, 100]);
    }

    #[gpui_kit::test]
    async fn tab_reaches_every_element(cx: &mut TestAppContext) {
        let rig = Rig::open(&[BOX, EMPTY, FAR].concat(), cx).await;
        let mut seen = Vec::new();
        for key in ["tab", "tab", "tab", "tab", "shift-tab"] {
            rig.act(cx, |_, window, cx| window.press(key, cx));
            seen.push(rig.read(cx, |editing| editing.selected()).unwrap());
        }
        assert_eq!(seen, [0, 1, 2, 0, 2]);
        rig.act(cx, |_, window, cx| window.press("shift-right", cx));
        assert_eq!(rig.at(2, cx), [-490, 0]);
        for _ in 0..2 {
            rig.act(cx, |_, window, cx| {
                window.press("delete", cx);
                window.press("shift-tab", cx);
            });
        }
        assert_eq!(rig.read(cx, |editing| editing.document().len()), 1);
    }

    #[gpui_kit::test]
    async fn keys_act_on_the_canvas_but_not_in_a_field(cx: &mut TestAppContext) {
        let rig = Rig::open(BOX, cx).await;
        rig.act(cx, |_, window, cx| {
            window.press("tab", cx);
            window.press("right", cx);
            window.press("shift-down", cx);
        });
        assert_eq!(rig.at(0, cx), [101, 110]);
        rig.act(cx, |_, window, cx| window.press("ctrl-d", cx));
        assert_eq!(rig.at(1, cx), [111, 120]);
        rig.act(cx, |_, window, cx| window.press("ctrl-z", cx));
        assert_eq!(rig.read(cx, |editing| editing.document().len()), 1);
        rig.act(cx, |_, window, cx| window.press("ctrl-y", cx));
        assert_eq!(rig.read(cx, |editing| editing.document().len()), 2);

        let text = rig.text(cx);
        rig.act(cx, |_, window, cx| {
            window.click("search", cx);
            window.input("ab", cx);
            for key in ["left", "delete", "ctrl-d", "ctrl-z", "backspace"] {
                window.press(key, cx);
            }
        });
        assert_eq!(rig.text(cx), text);
    }

    #[gpui_kit::test]
    async fn brackets_restack_the_selected_element(cx: &mut TestAppContext) {
        let rig = Rig::open(&[BOX, EMPTY, FAR].concat(), cx).await;
        rig.edit(cx, |editing| editing.select(Some(0)));
        // Ukrainian and Russian layouts have letters on these keys.
        for (key, place) in [
            ("ctrl-]", 1),
            ("]", 2),
            ("ctrl-[", 1),
            ("[", 0),
            ("ctrl-ї", 1),
            ("ї", 2),
            ("ctrl-х", 1),
            ("х", 0),
            ("ctrl-ъ", 1),
            ("ъ", 2),
        ] {
            rig.act(cx, |_, window, cx| window.press(key, cx));
            let selected = rig.read(cx, |editing| editing.selected());
            assert_eq!(selected, Some(place), "{key}");
            assert_eq!(rig.at(place, cx), [100, 100], "{key}");
        }
        let text = rig.text(cx);
        rig.act(cx, |_, window, cx| {
            window.click("search", cx);
            for key in ["[", "ctrl-[", "х", "ctrl-ї"] {
                window.press(key, cx);
            }
        });
        assert_eq!(rig.text(cx), text);
    }

    #[gpui_kit::test]
    async fn keys_act_on_the_canvas_after_a_click_in_the_panels(cx: &mut TestAppContext) {
        let rig = Rig::open(BOX, cx).await;
        rig.act(cx, |_, window, cx| window.press("tab", cx));
        rig.act(cx, |_, window, cx| window.click("at-0", cx));
        rig.act(cx, |_, window, cx| window.click("duplicate", cx));
        let [x, y] = rig.at(1, cx);
        rig.act(cx, |_, window, cx| window.press("right", cx));
        assert_eq!(rig.at(1, cx), [x + 1, y]);

        // Nothing there takes the keys.
        rig.act(cx, |_, window, cx| {
            let place = window.find("properties").bounds().size;
            let corner = point(place.width - px(2.0), place.height - px(2.0));
            window.click_at("properties", corner, cx);
        });
        rig.act(cx, |_, window, cx| window.press("right", cx));
        assert_eq!(rig.at(1, cx), [x + 2, y]);

        rig.act(cx, |_, window, cx| window.click("search", cx));
        rig.act(cx, |_, window, cx| window.click("kind-text", cx));
        let count = |cx: &mut TestAppContext| rig.read(cx, |editing| editing.document().len());
        assert_eq!(count(cx), 3);
        rig.act(cx, |_, window, cx| window.press("ctrl-z", cx));
        assert_eq!(count(cx), 2);
    }

    #[gpui_kit::test]
    async fn groups_of_sensors_open_with_a_click_or_a_search(cx: &mut TestAppContext) {
        let rig = Rig::open("", cx).await;
        rig.act(cx, |view, _, cx| {
            let state = view.read(cx).state().clone();
            let values = snapshot("cpu/load/total", 12.0);
            state.update(cx, |state, cx| state.set_values(values, Vec::new(), cx));
        });
        let mut is_open = |act: &dyn Fn(&mut Window, &mut App)| {
            rig.act(cx, |_, window, cx| act(window, cx));
            rig.act(cx, |_, window, _| {
                window.try_find("sensor-cpu/load/total").is_some()
            })
        };
        assert!(!is_open(&|_, _| {}));
        assert!(is_open(&|window, cx| window.click("section-cpu", cx)));
        assert!(!is_open(&|window, cx| window.click("section-cpu", cx)));
        assert!(is_open(&|window, cx| {
            window.click("search", cx);
            window.input("load", cx);
        }));
    }

    #[gpui_kit::test]
    async fn borders_between_the_panels_can_be_dragged(cx: &mut TestAppContext) {
        let rig = Rig::open("", cx).await;
        let places = |cx: &mut TestAppContext| {
            rig.act(cx, |_, window, _| {
                ["stage", "side", "elements", "properties"].map(|id| window.find(id).bounds())
            })
        };
        let [stage, side, elements, properties] = places(cx);
        assert_eq!(stage.right(), side.left());
        for (from, by) in [
            (
                point(side.left(), side.center().y),
                point(px(-90.0), px(0.0)),
            ),
            (
                point(side.center().x, elements.bottom()),
                point(px(0.0), px(50.0)),
            ),
            (
                point(side.center().x, properties.top()),
                point(px(0.0), px(-60.0)),
            ),
        ] {
            rig.act(cx, |_, window, cx| window.drag(from, from + by, cx));
        }
        let [new_stage, new_side, new_elements, new_properties] = places(cx);
        let near = |a: Pixels, b: Pixels| (f32::from(a) - f32::from(b)).abs() <= 2.0;
        assert!(near(new_side.size.width, side.size.width + px(90.0)));
        assert!(near(new_stage.size.width, stage.size.width - px(90.0)));
        assert!(near(
            new_elements.size.height,
            elements.size.height + px(50.0)
        ));
        assert!(near(
            new_properties.size.height,
            properties.size.height + px(60.0)
        ));
    }

    #[gpui_kit::test]
    async fn the_wheel_makes_the_screen_larger_at_the_pointer(cx: &mut TestAppContext) {
        let rig = Rig::open(BOX, cx).await;
        let at = rig.on_screen([120.0, 110.0], cx);
        let view = |cx: &mut TestAppContext| {
            cx.update(|cx| rig.view.read(cx).canvas().read(cx).view().unwrap())
        };
        let before = view(cx);
        rig.act(cx, |_, window, cx| {
            window.pointer_move(at, None, cx);
            for _ in 0..4 {
                window.scroll("stage", ScrollDelta::Lines(point(0.0, 3.0)), cx);
            }
        });
        assert!(view(cx).percent() > before.percent());
        // Elements are still found where they are drawn.
        let [from, to] = [[110.0, 110.0], [130.0, 120.0]].map(|at| rig.on_screen(at, cx));
        rig.act(cx, |_, window, cx| {
            window.change_modifiers(Modifiers::alt(), cx);
            window.drag(from, to, cx);
            window.change_modifiers(Modifiers::none(), cx);
        });
        assert_eq!(rig.at(0, cx), [120, 110]);
        rig.act(cx, |_, window, cx| window.click("whole", cx));
        assert_eq!(view(cx), before);
        rig.act(cx, |_, window, cx| window.click("closer", cx));
        assert!(view(cx).percent() > before.percent());
        rig.act(cx, |_, window, cx| window.press("ctrl-0", cx));
        assert_eq!(view(cx), before);
    }

    #[gpui_kit::test]
    async fn the_screen_follows_the_middle_button(cx: &mut TestAppContext) {
        let rig = Rig::open(BOX, cx).await;
        let text = rig.text(cx);
        for (button, start) in [
            (MouseButton::Middle, [150.0, 140.0]),
            (MouseButton::Left, [-30.0, 200.0]),
        ] {
            let from = rig.on_screen(start, cx);
            let to = from + point(px(40.0), px(-25.0));
            rig.act(cx, |_, window, cx| {
                window.pointer_down(from, button, cx);
                window.pointer_move(to, Some(button), cx);
                window.pointer_up(to, button, cx);
                // Let go.
                window.pointer_move(from, None, cx);
            });
            assert_eq!(rig.on_screen(start, cx), to);
        }
        assert_eq!(rig.text(cx), text);
    }

    fn shown(cx: &mut TestAppContext) -> Option<Pointer> {
        cx.update(|cx| pointers::shown(cx))
    }

    #[gpui_kit::test]
    async fn the_pointer_says_what_it_would_do(cx: &mut TestAppContext) {
        let rig = Rig::open(BOX, cx).await;
        rig.edit(cx, |editing| editing.select(Some(0)));
        for (at, expected) in [
            ([210.0, 90.0], Some(Pointer::Turn(315))),
            ([200.0, 100.0], Some(Pointer::Resize(135))),
            ([200.0, 140.0], Some(Pointer::Resize(0))),
            ([150.0, 140.0], None),
        ] {
            let at = rig.on_screen(at, cx);
            rig.act(cx, |_, window, cx| window.pointer_move(at, None, cx));
            assert_eq!(shown(cx), expected);
        }
    }

    #[gpui_kit::test]
    async fn the_pointer_stays_during_a_drag(cx: &mut TestAppContext) {
        let rig = Rig::open(BOX, cx).await;
        rig.edit(cx, |editing| editing.select(Some(0)));
        let left = Some(MouseButton::Left);
        let side = rig.on_screen([200.0, 140.0], cx);
        let outside = rig.act(cx, |_, window, _| window.find("side").bounds().center());
        rig.act(cx, |_, window, cx| {
            window.pointer_move(side, None, cx);
            window.pointer_down(side, MouseButton::Left, cx);
            window.pointer_move(outside, left, cx);
        });
        assert_eq!(shown(cx), Some(Pointer::Resize(0)));
        rig.act(cx, |_, window, cx| {
            window.pointer_up(outside, MouseButton::Left, cx);
        });
        assert_eq!(shown(cx), None);
        rig.act(cx, |_, window, cx| window.press("ctrl-z", cx));

        // From the top right corner to below the bottom right one: a quarter turn.
        let [from, to] = [[210.0, 90.0], [200.0, 200.0]].map(|at| rig.on_screen(at, cx));
        rig.act(cx, |_, window, cx| {
            window.pointer_move(from, None, cx);
            window.pointer_down(from, MouseButton::Left, cx);
            window.pointer_move(to, left, cx);
        });
        rig.next_frame(cx);
        // From the center, the pointer went from 40 degrees above the right to 50 below it.
        assert_eq!(shown(cx), Some(Pointer::Turn(45)));
    }

    #[gpui_kit::test]
    async fn hands_show_what_can_be_dragged(cx: &mut TestAppContext) {
        let rig = Rig::open(BOX, cx).await;
        // GPUI would bring its own pointer back after hiding ours.
        assert!(cx.update(|cx| cx.cursor_hide_mode() == CursorHideMode::Never));
        let from = rig.on_screen([150.0, 140.0], cx);
        let to = from + point(px(10.0), px(10.0));
        rig.act(cx, |_, window, cx| {
            window.pointer_down(from, MouseButton::Middle, cx);
            window.pointer_move(to, Some(MouseButton::Middle), cx);
        });
        assert_eq!(shown(cx), Some(Pointer::ClosedHand));
        rig.act(cx, |_, window, cx| {
            window.pointer_up(to, MouseButton::Middle, cx);
        });
        assert_eq!(shown(cx), None);

        let item = rig.act(cx, |_, window, _| {
            window.find("kind-text").bounds().center()
        });
        rig.act(cx, |_, window, cx| window.pointer_move(item, None, cx));
        assert_eq!(shown(cx), Some(Pointer::OpenHand));
        rig.act(cx, |_, window, cx| {
            window.pointer_down(item, MouseButton::Left, cx);
            window.pointer_move(from, Some(MouseButton::Left), cx);
        });
        assert_eq!(shown(cx), Some(Pointer::ClosedHand));
        // The first move only starts it.
        rig.act(cx, |_, window, cx| {
            window.pointer_move(to, Some(MouseButton::Left), cx);
        });
        assert_eq!(hint(&rig, cx), None);
        rig.act(cx, |_, window, cx| {
            window.pointer_up(from, MouseButton::Left, cx);
        });
        assert_ne!(shown(cx), Some(Pointer::ClosedHand));
    }

    #[gpui_kit::test]
    async fn the_pointer_follows_changes_without_moving(cx: &mut TestAppContext) {
        let rig = Rig::open(BOX, cx).await;
        rig.edit(cx, |editing| editing.select(Some(0)));
        let side = rig.on_screen([200.0, 140.0], cx);
        let to = rig.on_screen([260.0, 140.0], cx);
        rig.act(cx, |_, window, cx| {
            window.pointer_move(side, None, cx);
            window.pointer_down(side, MouseButton::Left, cx);
            window.pointer_move(to, Some(MouseButton::Left), cx);
        });
        rig.next_frame(cx);
        assert_eq!(shown(cx), Some(Pointer::Resize(0)));
        // The side goes back, away from the pointer.
        rig.act(cx, |_, window, cx| window.press("escape", cx));
        assert_eq!(rig.text(cx), theme_text(BOX));
        assert_eq!(shown(cx), None);
        rig.act(cx, |_, window, cx| {
            window.pointer_up(to, MouseButton::Left, cx);
            window.pointer_move(side, None, cx);
        });
        assert_eq!(shown(cx), Some(Pointer::Resize(0)));
        rig.edit(cx, |editing| editing.select(None));
        assert_eq!(shown(cx), None);
    }

    fn size_of(rig: &Rig, cx: &mut TestAppContext) -> [u16; 2] {
        rig.read(cx, |editing| {
            let size = editing.scene().elements()[0].bounds().unwrap().size;
            [size.width, size.height]
        })
    }

    #[gpui_kit::test]
    async fn keys_act_during_a_drag_without_moving(cx: &mut TestAppContext) {
        let rig = Rig::open(BOX, cx).await;
        rig.edit(cx, |editing| editing.select(Some(0)));
        let left = Some(MouseButton::Left);
        let [from, to, end] =
            [[200.0, 140.0], [215.0, 170.0], [220.0, 170.0]].map(|at| rig.on_screen(at, cx));
        rig.act(cx, |_, window, cx| {
            window.pointer_down(from, MouseButton::Left, cx);
            window.pointer_move(to, left, cx);
        });
        rig.next_frame(cx);
        assert_eq!((size_of(&rig, cx), rig.at(0, cx)), ([115, 80], [100, 100]));
        // Pressed and let go, as Windows likes to open a menu with it.
        rig.act(cx, |_, window, cx| {
            window.change_modifiers(Modifiers::alt(), cx)
        });
        assert_eq!((size_of(&rig, cx), rig.at(0, cx)), ([130, 80], [85, 100]));
        rig.act(cx, |_, window, cx| {
            window.change_modifiers(Modifiers::none(), cx)
        });
        assert_eq!((size_of(&rig, cx), rig.at(0, cx)), ([115, 80], [100, 100]));
        rig.act(cx, |_, window, cx| {
            window.pointer_move(end, left, cx);
            window.pointer_up(end, MouseButton::Left, cx);
        });
        assert_eq!(size_of(&rig, cx), [120, 80]);
        // Without a drag, the keys do nothing.
        rig.act(cx, |_, window, cx| {
            window.change_modifiers(Modifiers::alt(), cx)
        });
        assert_eq!(size_of(&rig, cx), [120, 80]);
        rig.act(cx, |_, window, cx| {
            window.change_modifiers(Modifiers::none(), cx)
        });
        rig.act(cx, |_, window, cx| window.press("ctrl-z", cx));
        assert_eq!(rig.text(cx), theme_text(BOX));
    }

    fn space(rig: &Rig, is_down: bool, cx: &mut TestAppContext) {
        rig.act(cx, |_, window, cx| match is_down {
            true => window.key_down("space", false, cx),
            false => window.key_up("space", cx),
        });
    }

    #[gpui_kit::test]
    async fn space_moves_the_screen(cx: &mut TestAppContext) {
        let rig = Rig::open(BOX, cx).await;
        let from = rig.on_screen([150.0, 140.0], cx);
        let to = from + point(px(40.0), px(-25.0));
        rig.act(cx, |_, window, cx| window.pointer_move(from, None, cx));
        space(&rig, true, cx);
        assert_eq!(shown(cx), Some(Pointer::OpenHand));
        rig.act(cx, |_, window, cx| {
            window.pointer_down(from, MouseButton::Left, cx);
        });
        assert_eq!(shown(cx), Some(Pointer::ClosedHand));
        // Letting go of the key does not end it.
        space(&rig, false, cx);
        rig.act(cx, |_, window, cx| {
            window.pointer_move(to, Some(MouseButton::Left), cx);
            window.pointer_up(to, MouseButton::Left, cx);
        });
        assert_eq!(rig.on_screen([150.0, 140.0], cx), to);
        assert_eq!(rig.text(cx), theme_text(BOX));
        assert_eq!(rig.read(cx, |editing| editing.selected()), None);

        rig.act(cx, |_, window, cx| {
            window.change_modifiers(Modifiers::alt(), cx);
            window.drag(to, from, cx);
        });
        assert_ne!(rig.text(cx), theme_text(BOX));
        assert_eq!(rig.on_screen([150.0, 140.0], cx), to);
    }

    #[gpui_kit::test]
    async fn space_is_forgotten_when_the_keyboard_goes_elsewhere(cx: &mut TestAppContext) {
        let rig = Rig::open(BOX, cx).await;
        let from = rig.on_screen([150.0, 140.0], cx);
        let to = from + point(px(40.0), px(-25.0));
        let moves_the_element = |cx: &mut TestAppContext| {
            let before = rig.text(cx);
            rig.act(cx, |_, window, cx| {
                window.change_modifiers(Modifiers::alt(), cx);
                window.drag(from, to, cx);
                window.change_modifiers(Modifiers::none(), cx);
            });
            assert_ne!(rig.text(cx), before);
            rig.act(cx, |_, window, cx| window.press("ctrl-z", cx));
        };
        space(&rig, true, cx);
        rig.act(cx, |_, window, cx| window.click("search", cx));
        moves_the_element(cx);

        space(&rig, true, cx);
        VisualTestContext::from_window(rig.window, cx).deactivate_window();
        rig.act(cx, |_, window, _| window.activate_window());
        moves_the_element(cx);

        // This opens the menu of the window, which gets the release.
        rig.act(cx, |_, window, cx| {
            window.key_down("alt-space", false, cx);
        });
        moves_the_element(cx);

        // In a field it is a character.
        rig.act(cx, |_, window, cx| {
            window.click("search", cx);
            window.input(" ", cx);
        });
        moves_the_element(cx);

        // Pressed during a drag, it means nothing.
        rig.act(cx, |_, window, cx| {
            window.pointer_down(from, MouseButton::Left, cx);
        });
        space(&rig, true, cx);
        rig.act(cx, |_, window, cx| {
            window.pointer_move(to, Some(MouseButton::Left), cx);
            window.pointer_up(to, MouseButton::Left, cx);
        });
        assert_eq!(rig.on_screen([150.0, 140.0], cx), from);
        assert_ne!(rig.at(0, cx), [100, 100]);
    }

    fn hint(rig: &Rig, cx: &mut TestAppContext) -> Option<usize> {
        cx.update(|cx| rig.view.read(cx).canvas().read(cx).hint())
    }

    #[gpui_kit::test]
    async fn an_element_under_the_pointer_gets_a_hint(cx: &mut TestAppContext) {
        let rig = Rig::open(BOX, cx).await;
        let inside = rig.on_screen([150.0, 140.0], cx);
        let near = inside + point(px(9.0), px(9.0));
        let beside = rig.act(cx, |_, window, _| window.find("side").bounds().center());
        let go = |to, button, cx: &mut TestAppContext| {
            rig.act(cx, |_, window, cx| window.pointer_move(to, button, cx));
        };
        go(inside, None, cx);
        assert_eq!(hint(&rig, cx), Some(0));
        go(beside, None, cx);
        assert_eq!(hint(&rig, cx), None);
        go(inside, None, cx);
        space(&rig, true, cx);
        assert_eq!(hint(&rig, cx), None);
        space(&rig, false, cx);
        assert_eq!(hint(&rig, cx), Some(0));
        for button in [MouseButton::Middle, MouseButton::Left] {
            rig.act(cx, |_, window, cx| window.pointer_down(inside, button, cx));
            go(near, Some(button), cx);
            assert_eq!(hint(&rig, cx), None);
            rig.act(cx, |_, window, cx| window.pointer_up(near, button, cx));
        }
    }

    #[gpui_kit::test]
    async fn a_hint_goes_with_its_element(cx: &mut TestAppContext) {
        let rig = Rig::open(BOX, cx).await;
        let inside = rig.on_screen([150.0, 140.0], cx);
        rig.act(cx, |_, window, cx| window.pointer_move(inside, None, cx));
        assert_eq!(hint(&rig, cx), Some(0));
        rig.act(cx, |_, window, cx| window.press("tab", cx));
        assert_eq!(hint(&rig, cx), None);
        rig.act(cx, |_, window, cx| window.press("delete", cx));
        assert_eq!(hint(&rig, cx), None);
        rig.act(cx, |_, window, cx| window.press("ctrl-z", cx));
        rig.edit(cx, |editing| editing.select(None));
        assert_eq!(hint(&rig, cx), Some(0));
        rig.act(cx, |_, window, cx| window.press("ctrl-y", cx));
        assert_eq!(hint(&rig, cx), None);
    }

    #[gpui_kit::test]
    async fn the_value_stays_in_the_window(cx: &mut TestAppContext) {
        let rig = Rig::open(BOX, cx).await;
        let from = rig.on_screen([150.0, 140.0], cx);
        let left = Some(MouseButton::Left);
        rig.act(cx, |_, window, cx| {
            window.pointer_down(from, MouseButton::Left, cx);
        });
        let window_size = size(px(1180.0), px(860.0));
        for [x, y] in [
            [1175.0, 855.0],
            [1175.0, 300.0],
            [400.0, 855.0],
            [1400.0, 990.0],
        ] {
            let to = point(px(x), px(y));
            rig.act(cx, |_, window, cx| window.pointer_move(to, left, cx));
            rig.next_frame(cx);
            let label = rig.act(cx, |_, window, _| window.find("value").bounds());
            assert!(label.right() <= window_size.width, "{to:?}: {label:?}");
            assert!(label.bottom() <= window_size.height, "{to:?}: {label:?}");
            assert!(!label.contains(&to), "{to:?}: {label:?}");
        }
    }

    #[gpui_kit::test]
    async fn positions_convert_both_ways(cx: &mut TestAppContext) {
        let rig = Rig::open("", cx).await;
        let view = cx.update(|cx| rig.view.read(cx).canvas().read(cx).view().unwrap());
        for at in [[0.0, 0.0], [160.0, 240.0], [-7.0, 480.0]] {
            let back = view.to_theme(view.to_window(at));
            assert!((0..2).all(|i| (back[i] - at[i]).abs() < 1e-3), "{back:?}");
        }
        let place = view.to_window([1.0, 0.0]) - view.to_window([0.0, 0.0]);
        assert!(place.x >= px(1.0) && place == point(place.x, px(0.0)));
    }

    #[gpui_kit::test]
    async fn the_tools_are_only_on_the_editor_page(cx: &mut TestAppContext) {
        let rig = Rig::open(BOX, cx).await;
        for (page, has_tools) in [
            ("page-themes", false),
            ("page-settings", false),
            ("page-editor", true),
        ] {
            rig.act(cx, |_, window, cx| window.click(page, cx));
            rig.act(cx, |_, window, _| {
                for id in ["tools", "undo", "save", "show"] {
                    assert_eq!(window.try_find(id).is_some(), has_tools, "{page}: {id}");
                }
                assert!(window.try_find("status").is_some());
            });
        }
    }

    #[gpui_kit::test]
    async fn a_long_name_leaves_room_for_the_buttons(cx: &mut TestAppContext) {
        let rig = Rig::open(BOX, cx).await;
        cx.simulate_window_resize(rig.window, SMALLEST);
        rig.edit(cx, |editing| {
            let name = "Wide ".repeat(12);
            editing
                .change(None, |document| document.set_head("name", name.into()))
                .unwrap();
        });
        rig.act(cx, |_, window, _| {
            let [name, reset, show] =
                ["theme-name", "reset", "show"].map(|id| window.find(id).bounds());
            assert!(name.right() <= reset.left() && show.right() <= SMALLEST.width);
            assert!(name.size.width > px(100.0));
        });
    }

    #[gpui_kit::test]
    async fn the_buttons_in_the_title_bar_do_not_move_the_window(cx: &mut TestAppContext) {
        let rig = Rig::open(BOX, cx).await;
        // The space between two buttons shows whether they lie in the caption; moving the window is
        // a panic in tests.
        for id in ["page-editor", "page-themes"] {
            let button = rig.act(cx, |_, window, _| window.find(id).bounds());
            let at = point(button.right() + px(2.0), button.center().y);
            let mut cx = VisualTestContext::from_window(rig.window, cx);
            let (button, modifiers) = (MouseButton::Left, Modifiers::none());
            cx.simulate_mouse_down(at, button, modifiers);
            cx.simulate_mouse_move(at + point(px(1.0), px(0.0)), Some(button), modifiers);
            cx.simulate_mouse_up(at, button, modifiers);
        }
    }
}
