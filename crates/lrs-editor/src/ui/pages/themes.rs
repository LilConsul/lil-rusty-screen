//! All themes as cards, and what can be done with them.

use std::sync::Arc;
use std::time::Duration;

use gpui_kit::TestSupportExt;
use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::input::{Input, InputEvent, InputState};
use gpui_kit::component::{ActiveTheme, Disableable, Icon, Sizable};
use gpui_kit::prelude::*;
use gpui_kit::{
    AnyElement, App, Context, Entity, EventEmitter, Focusable, IntoElement, KeyDownEvent,
    ObjectFit, Pixels, Render, RenderImage, SharedString, Subscription, Task, Window, div, img, px,
};
use lrs_control::Paths;
use lrs_lcd::{Size, models};
use lrs_theme::About;
use rust_i18n::t;
use toml_edit::Value;

use crate::screen::picture;
use crate::search::Search;
use crate::storage::gallery::Gallery;
use crate::storage::settings::Part;
use crate::storage::themes::{self, Stamp};
use crate::ui::controls::{self, Built, Choice, Setting};
use crate::ui::pages::gallery::{Changed, Found, GalleryView, by_line};
use crate::ui::pages::{arrow, count, is_found};
use crate::ui::state::State;
use crate::ui::style::{ROW, round, space};

/// How often to look for changed themes.
const LOOK: Duration = Duration::from_secs(1);
pub const CARD_WIDTH: Pixels = px(260.0);
/// Of the place for a picture, upright or on its side.
pub const PICTURE_HEIGHT: Pixels = px(200.0);
/// Of the fields above the cards.
pub const FIELD_WIDTH: Pixels = px(300.0);
const FORM_WIDTH: Pixels = px(420.0);
const LABEL_WIDTH: Pixels = px(90.0);
const UPRIGHT: &str = "upright";
const ON_ITS_SIDE: &str = "side";

/// What the window does, because it may have to ask first.
pub enum Wish {
    Open(String),
    Delete { folder: String, name: SharedString },
}

pub struct ThemesPage {
    state: Entity<State>,
    cards: Vec<Card>,
    form: Option<Form>,
    renaming: Option<Renaming>,
    search: Search,
    search_field: Entity<InputState>,
    gallery: Entity<GalleryView>,
    _added: Option<Subscription>,
    /// Looks at the disk as long as the page is shown.
    watching: Option<Task<()>>,
    _changes: [Subscription; 3],
}

struct Card {
    folder: String,
    stamp: Stamp,
    /// The files that `content` is of.
    drawn: Option<Stamp>,
    /// Or why the theme does not load; `None` until it was tried.
    content: Option<Result<Content, SharedString>>,
}

struct Content {
    name: SharedString,
    size: Size,
    about: About,
    /// The version and the author.
    by_line: Option<SharedString>,
    image: Option<Arc<RenderImage>>,
}

/// For a new theme.
struct Form {
    name: Entity<InputState>,
    model: Built,
    orientation: Built,
    picked_model: usize,
    is_upright: bool,
    _events: Subscription,
}

struct Renaming {
    folder: String,
    input: Entity<InputState>,
    _events: Subscription,
}

impl EventEmitter<Wish> for ThemesPage {}

impl Card {
    fn content(&self) -> Option<&Content> {
        self.content.as_ref()?.as_ref().ok()
    }

    fn name(&self) -> SharedString {
        let name = self.content().map(|content| content.name.clone());
        name.unwrap_or_else(|| self.folder.clone().into())
    }

    fn is_found(&self, search: &Search) -> bool {
        let about = self.content().map(|content| &content.about);
        is_found(search, &[&self.name(), &self.folder], about)
    }
}

impl ThemesPage {
    pub fn new(state: Entity<State>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let gallery = cx.new(|cx| GalleryView::new(state.clone(), cx));
        let search_field = cx.new(|cx| {
            InputState::new(window, cx)
                .placeholder(t!("themes.search"))
                .clean_on_escape()
        });
        let typed = |this: &mut Self,
                     field: Entity<InputState>,
                     event: &InputEvent,
                     cx: &mut Context<_>| {
            if matches!(event, InputEvent::Change) {
                this.search = Search::new(&field.read(cx).value());
                let search = this.search.clone();
                this.gallery
                    .update(cx, |gallery, cx| gallery.set_search(search, cx));
                cx.notify();
            }
        };
        Self {
            _changes: [
                cx.observe(&state, |_, _, cx| cx.notify()),
                cx.observe(&gallery, |_, _, cx| cx.notify()),
                cx.subscribe(&search_field, typed),
            ],
            search: Search::default(),
            search_field,
            gallery,
            _added: None,
            state,
            cards: Vec::new(),
            form: None,
            renaming: None,
            watching: None,
        }
    }

    /// Shows the themes on GitHub too.
    pub fn set_gallery(&mut self, gallery: Gallery, window: &mut Window, cx: &mut Context<Self>) {
        self.gallery.update(cx, |view, _| view.set_gallery(gallery));
        let added = cx.subscribe_in(&self.gallery, window, |this, _, Changed, window, cx| {
            if this.watching.is_some() {
                this.look(window, cx);
            }
        });
        self._added = Some(added);
    }

    #[cfg(test)]
    pub fn gallery(&self) -> &Entity<GalleryView> {
        &self.gallery
    }

    #[cfg(test)]
    pub fn count(&self) -> usize {
        self.cards.len()
    }

    pub fn show(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.gallery
            .update(cx, |gallery, cx| gallery.show(window, cx));
        self.look(window, cx);
    }

    /// Looks at the themes now, and again until `hide`.
    fn look(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let watching = cx.spawn_in(window, async move |this, cx| {
            loop {
                let paths = this.read_with(cx, |this, cx| this.state.read(cx).paths().cloned());
                let Ok(Some(paths)) = paths else { return };
                let scanning = {
                    let paths = paths.clone();
                    cx.background_executor()
                        .spawn(async move { themes::scan(&paths) })
                };
                let themes = scanning.await;
                let taken = this.update_in(cx, |this, window, cx| this.take(themes, window, cx));
                if taken.is_err() {
                    return;
                }
                while Self::draw_next(&this, &paths, cx).await {}
                cx.background_executor().timer(LOOK).await;
            }
        });
        self.watching = Some(watching);
    }

    pub fn hide(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.finish_renaming(window, cx);
        self.watching = None;
        self.form = None;
    }

    fn take(&mut self, themes: Vec<(String, Stamp)>, window: &mut Window, cx: &mut Context<Self>) {
        let mut old = std::mem::take(&mut self.cards);
        for (folder, stamp) in themes {
            let card = match old.iter().position(|card| card.folder == folder) {
                Some(index) => Card {
                    stamp,
                    ..old.swap_remove(index)
                },
                None => Card {
                    folder,
                    stamp,
                    drawn: None,
                    content: None,
                },
            };
            self.cards.push(card);
        }
        for card in old {
            forget(card.content, window, cx);
        }
        cx.notify();
    }

    /// Draws one theme that changed, if there is any.
    async fn draw_next(
        this: &gpui_kit::WeakEntity<Self>,
        paths: &Paths,
        cx: &mut gpui_kit::AsyncWindowContext,
    ) -> bool {
        let next = this.update_in(cx, |this, window, cx| {
            let mut cards = this.cards.iter();
            let card = cards.find(|card| card.drawn.as_ref() != Some(&card.stamp))?;
            let room = [CARD_WIDTH, PICTURE_HEIGHT]
                .map(|side| (f32::from(side) * window.scale_factor()) as u32);
            let snapshot = this.state.read(cx).snapshot().clone();
            Some((card.folder.clone(), card.stamp.clone(), room, snapshot))
        });
        let Ok(Some((folder, stamp, room, snapshot))) = next else {
            return false;
        };
        let path = paths.theme(&folder);
        let drawing = cx.background_executor().spawn(async move {
            let drawn = themes::draw(&path, &snapshot)?;
            let image = drawn.frame.map(|frame| picture::shrink(&frame, room));
            Ok(Content {
                name: drawn.name.into(),
                size: drawn.size,
                by_line: by_line(&drawn.about).map(SharedString::from),
                about: drawn.about,
                image: image.map(Arc::new),
            })
        });
        let content = drawing.await.map_err(|error: String| error.into());
        let shown = this.update_in(cx, |this, window, cx| {
            if let Some(card) = this.cards.iter_mut().find(|card| card.folder == folder) {
                card.drawn = Some(stamp);
                let old = card.content.replace(content);
                forget(old, window, cx);
                cx.notify();
            }
        });
        shown.is_ok()
    }

    fn start_form(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let name = t!("themes.new-name").into_owned();
        let name = cx.new(|cx| InputState::new(window, cx).default_value(name));
        let events = cx.subscribe_in(&name, window, |this, _, event: &InputEvent, window, cx| {
            if matches!(event, InputEvent::PressEnter { .. }) {
                this.create(window, cx);
            }
            cx.notify();
        });
        select_all(&name, window, cx);
        // Like the open theme.
        let open = self.state.read(cx).editing();
        let open = open.map(|editing| editing.scene().frame().size());
        let fitting = open.and_then(|size| models().iter().position(|m| m.info.fits(size)));
        let picked_model = fitting.unwrap_or(0);
        let is_upright = open.is_none_or(|size| size.width <= size.height);
        let of_models = models().iter().map(|model| Choice {
            value: model.name.into(),
            name: model.name.into(),
        });
        let model = self.pick(
            "new-model",
            of_models.collect(),
            models()[picked_model].name,
            |form, value| {
                let picked = models().iter().position(|model| model.name == value);
                form.picked_model = picked.unwrap_or(form.picked_model);
            },
            window,
            cx,
        );
        let orientations = [
            (UPRIGHT, t!("themes.upright")),
            (ON_ITS_SIDE, t!("themes.on-its-side")),
        ];
        let orientation = self.pick(
            "new-orientation",
            orientations
                .map(|(value, name)| Choice {
                    value: value.into(),
                    name: name.into_owned().into(),
                })
                .into(),
            if is_upright { UPRIGHT } else { ON_ITS_SIDE },
            |form, value| form.is_upright = value == UPRIGHT,
            window,
            cx,
        );
        self.form = Some(Form {
            name,
            model,
            orientation,
            picked_model,
            is_upright,
            _events: events,
        });
        cx.notify();
    }

    fn pick(
        &self,
        key: &'static str,
        choices: Vec<Choice>,
        value: &str,
        picked: fn(&mut Form, &str),
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Built {
        let page = cx.weak_entity();
        let setting = Setting {
            key,
            state: self.state.clone(),
            change: std::rc::Rc::new(move |value, _, cx| {
                let _ = page.update(cx, |page, _| {
                    if let (Some(form), Some(value)) = (&mut page.form, value.as_str()) {
                        picked(form, value);
                    }
                });
                Ok(())
            }),
        };
        controls::pick(choices, &Value::from(value), setting, window, cx)
    }

    fn create(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(form) = &self.form else { return };
        let name = form.name.read(cx).value().trim().to_owned();
        let Size { width, height } = models()[form.picked_model].info.size;
        let size = if form.is_upright {
            Size { width, height }
        } else {
            Size {
                width: height,
                height: width,
            }
        };
        if name.is_empty() {
            return;
        }
        let created = self.change(window, cx, |paths| themes::create(paths, &name, size));
        if let Some(folder) = created {
            self.form = None;
            cx.emit(Wish::Open(folder));
        }
    }

    fn duplicate(
        &mut self,
        folder: &str,
        name: &SharedString,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let name = t!("themes.copy-name", name = name);
        self.change(window, cx, |paths| themes::duplicate(paths, folder, &name));
    }

    /// Changes the folders, tells what went wrong, and looks at them again.
    fn change<T>(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
        change: impl FnOnce(&Paths) -> Result<T, String>,
    ) -> Option<T> {
        let result = change(self.state.read(cx).paths()?);
        self.show(window, cx);
        match result {
            Ok(done) => Some(done),
            Err(problem) => {
                self.state.update(cx, |state, cx| state.tell(problem, cx));
                None
            }
        }
    }

    fn start_renaming(
        &mut self,
        folder: String,
        name: &SharedString,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let input = cx.new(|cx| InputState::new(window, cx).default_value(name.clone()));
        select_all(&input, window, cx);
        let events = cx.subscribe_in(&input, window, |this, input, event, window, cx| {
            let is_done = match event {
                InputEvent::PressEnter { .. } => true,
                // Not when another program comes to the front.
                InputEvent::Blur => !input.focus_handle(cx).is_focused(window),
                _ => false,
            };
            if is_done {
                this.finish_renaming(window, cx);
            }
        });
        self.renaming = Some(Renaming {
            folder,
            input,
            _events: events,
        });
        cx.notify();
    }

    fn finish_renaming(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(renaming) = self.renaming.take() else {
            return;
        };
        let name = renaming.input.read(cx).value().trim().to_owned();
        let mut cards = self.cards.iter();
        let card = cards.find(|card| card.folder == renaming.folder);
        if !name.is_empty() && card.is_some_and(|card| card.name() != name) {
            self.state.update(cx, |state, cx| {
                state.rename_theme(&renaming.folder, &name, cx);
            });
            self.show(window, cx);
        }
        cx.notify();
    }

    fn tools(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let new = Button::new("new")
            .small()
            .icon(Icon::empty().path("icons/plus.svg"))
            .label(t!("themes.new").into_owned())
            .disabled(self.form.is_some())
            .on_click(cx.listener(|this, _, window, cx| this.start_form(window, cx)));
        let search = Input::new(&self.search_field)
            .id("search-themes")
            .small()
            .cleanable(true);
        div()
            .flex()
            .items_center()
            .gap(space::L)
            .child(new)
            .child(div().w(FIELD_WIDTH).h(ROW).child(search))
    }

    /// Why no theme is in sight during a search, unless the gallery has some.
    fn nothing(&self, cx: &App) -> Option<impl IntoElement + use<>> {
        let is_loading = self.cards.iter().any(|card| card.content.is_none());
        let (id, text) = match self.gallery.read(cx).found() {
            Found::Themes => return None,
            Found::Nothing if !is_loading => ("nothing-found", t!("themes.nothing-found")),
            _ => ("still-looking", t!("gallery.loading")),
        };
        let line = div().id(id).test_support().text_sm();
        let dim = cx.theme().muted_foreground;
        Some(line.text_color(dim).child(text.into_owned()))
    }

    fn form(&self, form: &Form, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let is_unnamed = form.name.read(cx).value().trim().is_empty();
        let dim = cx.theme().muted_foreground;
        let row = |label: String, control: AnyElement| {
            div()
                .flex()
                .gap(space::S)
                .child(
                    div()
                        .flex_none()
                        .flex()
                        .items_center()
                        .w(LABEL_WIDTH)
                        .h(ROW)
                        .text_color(dim)
                        .child(label),
                )
                .child(div().flex_1().min_w_0().child(control))
        };
        let name = Input::new(&form.name).id("new-name").small();
        div()
            .id("new-form")
            .test_support()
            .w(FORM_WIDTH)
            .p(space::M)
            .flex()
            .flex_col()
            .gap(space::S)
            .rounded(round::L)
            .bg(cx.theme().sidebar)
            .text_sm()
            .child(row(t!("themes.name").into_owned(), name.into_any_element()))
            .child(row(
                t!("themes.display").into_owned(),
                form.model.view.clone().into_any_element(),
            ))
            .child(row(
                t!("themes.orientation").into_owned(),
                form.orientation.view.clone().into_any_element(),
            ))
            .child(
                div()
                    .flex()
                    .justify_end()
                    .gap(space::S)
                    .child(
                        Button::new("new-cancel")
                            .small()
                            .label(t!("themes.cancel").into_owned())
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.form = None;
                                cx.notify();
                            })),
                    )
                    .child(
                        Button::new("new-create")
                            .small()
                            .primary()
                            .disabled(is_unnamed)
                            .label(t!("themes.create").into_owned())
                            .on_click(cx.listener(|this, _, window, cx| this.create(window, cx))),
                    ),
            )
    }

    fn card(&self, card: &Card, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let id = |part: &str| SharedString::from(format!("{part}-{}", card.folder));
        let state = self.state.read(cx);
        let is_active = is_active(state, &card.folder);
        let theme = cx.theme();
        let content = card.content();
        let is_other_size = content.is_some_and(|content| {
            let model = state.connected_model();
            let fits = model.is_none_or(|model| model.info.fits(content.size));
            !fits || content.image.is_none()
        });
        let picture = div()
            .id(id("picture"))
            .test_support()
            .h(PICTURE_HEIGHT)
            .flex()
            .items_center()
            .justify_center()
            .overflow_hidden()
            .rounded(round::S)
            .bg(theme.background)
            .text_sm()
            .children(match &card.content {
                Some(Err(problem)) => Some(
                    div()
                        .id(id("problem"))
                        .test_support()
                        .size_full()
                        .overflow_y_scroll()
                        .p(space::S)
                        .text_color(theme.danger)
                        .child(problem.clone())
                        .into_any_element(),
                ),
                Some(Ok(content)) => content.image.clone().map(|image| {
                    img(image)
                        .size_full()
                        .object_fit(ObjectFit::ScaleDown)
                        .into_any_element()
                }),
                None => None,
            })
            .when(
                content.is_some_and(|content| content.image.is_some()),
                |picture| {
                    let folder = card.folder.clone();
                    picture.cursor_pointer().on_click(
                        cx.listener(move |_, _, _, cx| cx.emit(Wish::Open(folder.clone()))),
                    )
                },
            );
        let size = content.map(|content| {
            let Size { width, height } = content.size;
            format!("{width} × {height}")
        });
        let by_line = content.and_then(|content| content.by_line.clone());
        let by_line = by_line.map(|text| {
            div()
                .text_xs()
                .text_color(theme.muted_foreground)
                .child(text)
        });
        let mark = |part: &str, text: String, color| {
            div()
                .id(id(part))
                .test_support()
                .text_color(color)
                .child(text)
        };
        let marks = div()
            .h(ROW)
            .flex()
            .items_center()
            .gap(space::S)
            .text_xs()
            .text_color(theme.muted_foreground)
            .children(size)
            .when(is_active, |marks| {
                marks.child(mark(
                    "active",
                    t!("themes.active").into_owned(),
                    theme.success,
                ))
            })
            .when(is_other_size, |marks| {
                marks.child(mark(
                    "other-size",
                    t!("themes.other-size").into_owned(),
                    theme.warning,
                ))
            });
        div()
            .id(id("theme"))
            .test_support()
            .w(CARD_WIDTH)
            .p(space::S)
            .flex()
            .flex_col()
            .gap(space::S)
            .rounded(round::L)
            .border_1()
            .border_color(if is_active {
                theme.primary
            } else {
                theme.border
            })
            .bg(theme.sidebar)
            .child(picture)
            .child(self.title(card, cx))
            .children(by_line)
            .child(marks)
            .child(self.actions(card, is_active, cx))
    }

    /// The name, or the field to change it.
    fn title(&self, card: &Card, cx: &mut Context<Self>) -> AnyElement {
        let renaming = self.renaming.as_ref();
        match renaming.filter(|renaming| renaming.folder == card.folder) {
            Some(renaming) => div()
                .h(ROW)
                .on_key_down(cx.listener(|this, event: &KeyDownEvent, _, cx| {
                    if event.keystroke.key == "escape" {
                        this.renaming = None;
                        cx.notify();
                    }
                }))
                .child(Input::new(&renaming.input).id("rename-field").small())
                .into_any_element(),
            None => div()
                .h(ROW)
                .flex()
                .items_center()
                .child(div().min_w_0().text_ellipsis().child(card.name()))
                .into_any_element(),
        }
    }

    fn actions(
        &self,
        card: &Card,
        is_active: bool,
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        let is_broken = card.content().is_none();
        // Neither the editor nor the monitor can show it.
        let is_unknown = card.content().is_none_or(|content| content.image.is_none());
        let button =
            |part: &str| Button::new(SharedString::from(format!("{part}-{}", card.folder))).small();
        let icon = |part: &str, icon: &'static str, tooltip: String| {
            button(part)
                .ghost()
                .icon(Icon::empty().path(icon))
                .tooltip(tooltip)
        };
        let folder = card.folder.clone();
        let edit = button("edit")
            .label(t!("themes.edit").into_owned())
            .disabled(is_unknown)
            .on_click(cx.listener(move |_, _, _, cx| cx.emit(Wish::Open(folder.clone()))));
        let folder = card.folder.clone();
        let use_it = button("use")
            .label(t!("themes.use").into_owned())
            .disabled(is_unknown || is_active)
            .on_click(cx.listener(move |this, _, _, cx| {
                this.state
                    .update(cx, |state, cx| state.use_theme(&folder, cx));
            }));
        let (folder, name) = (card.folder.clone(), card.name());
        let rename = icon(
            "rename",
            "icons/pencil.svg",
            t!("themes.rename").into_owned(),
        )
        .disabled(is_broken)
        .on_click(cx.listener(move |this, _, window, cx| {
            this.start_renaming(folder.clone(), &name, window, cx);
        }));
        let (folder, name) = (card.folder.clone(), card.name());
        let duplicate = icon(
            "duplicate",
            "icons/copy.svg",
            t!("themes.duplicate").into_owned(),
        )
        .disabled(is_broken)
        .on_click(cx.listener(move |this, _, window, cx| {
            this.duplicate(&folder, &name, window, cx);
        }));
        let why = if is_active {
            t!("themes.delete-active")
        } else {
            t!("themes.delete")
        };
        let (folder, name) = (card.folder.clone(), card.name());
        let delete = icon("delete", "icons/trash.svg", why.into_owned())
            .disabled(is_active)
            .on_click(cx.listener(move |_, _, _, cx| {
                cx.emit(Wish::Delete {
                    folder: folder.clone(),
                    name: name.clone(),
                });
            }));
        div()
            .flex()
            .items_center()
            .gap(space::XS)
            .child(edit)
            .child(use_it)
            .child(div().flex_1())
            .child(rename)
            .child(duplicate)
            .child(delete)
    }
}

/// Whether the settings name the theme.
pub fn is_active(state: &State, folder: &str) -> bool {
    // Windows does not tell letters by their case either.
    let active = state.config().map(|config| config.theme.to_lowercase());
    active == Some(folder.to_lowercase())
}

fn select_all(input: &Entity<InputState>, window: &mut Window, cx: &mut App) {
    input.update(cx, |input, cx| {
        input.focus(window, cx);
        input.select_all(window, cx);
    });
}

fn forget(content: Option<Result<Content, SharedString>>, window: &mut Window, cx: &mut App) {
    if let Some(Ok(Content {
        image: Some(image), ..
    })) = content
    {
        // GPUI keeps every picture otherwise.
        cx.drop_image(image, Some(window));
    }
}

impl Render for ThemesPage {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let state = self.state.read(cx);
        let is_searching = !self.search.is_empty();
        let is_open = is_searching || !state.is_collapsed(&Part::Mine);
        let (active, others): (Vec<_>, Vec<_>) = self
            .cards
            .iter()
            .filter(|card| card.is_found(&self.search))
            .partition(|card| is_active(state, &card.folder));
        let number = active.len() + others.len();
        let heading = div()
            .flex()
            .items_center()
            .gap(space::S)
            .child(
                arrow(&Part::Mine, is_open)
                    .disabled(is_searching)
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.state.update(cx, |state, cx| {
                            state.set_collapsed(&Part::Mine, is_open, cx)
                        });
                    })),
            )
            .child(t!("themes.mine").into_owned())
            .child(count(&Part::Mine, number, cx));
        let cards = is_open.then(|| {
            let cards = active.into_iter().chain(others);
            let cards: Vec<_> = cards.map(|card| self.card(card, cx)).collect();
            div().flex().flex_wrap().gap(space::L).children(cards)
        });
        let mine = div()
            .flex()
            .flex_col()
            .items_start()
            .gap(space::S)
            .child(heading)
            .children(cards);
        let is_shown = number > 0 || !is_searching;
        let nothing = (!is_shown).then(|| self.nothing(cx)).flatten();
        let form = self.form.as_ref().map(|form| self.form(form, cx));
        div()
            .id("themes")
            .test_support()
            .size_full()
            .overflow_y_scroll()
            .p(space::L)
            .flex()
            .flex_col()
            .items_start()
            .gap(space::L)
            .child(self.tools(cx))
            .children(form)
            .children(is_shown.then_some(mine))
            .children(nothing)
            .child(self.gallery.clone())
    }
}

#[cfg(test)]
mod tests {
    use std::fs;

    use gpui_kit::TestAppContext;
    use gpui_kit::test::TestWindowExt;
    use lrs_control::{DisplayStatus, Source, Status};

    use super::*;
    use crate::monitor::link::{Answer, Connection, News, Order, Sent};
    use crate::tests::theme_text;
    use crate::ui::state::tests::Desk;
    use crate::ui::window::tests::BOX;

    impl Desk {
        fn sees(&self, id: &str, cx: &mut TestAppContext) -> bool {
            let id = SharedString::from(id.to_owned());
            self.rig
                .act(cx, |_, window, _| window.try_find(id).is_some())
        }

        fn press(&self, id: &str, cx: &mut TestAppContext) {
            self.click(SharedString::from(id.to_owned()), cx);
        }

        fn is_open_theme(&self, folder: &str, cx: &mut TestAppContext) -> bool {
            self.state(cx, |state, _| state.open_folder() == Some(folder))
        }

        fn wait(&self, cx: &mut TestAppContext) {
            cx.executor().advance_clock(LOOK);
            cx.run_until_parked();
            self.rig.act(cx, |_, _, _| {});
        }

        fn folders(&self) -> Vec<String> {
            let found = themes::scan(&self.paths);
            found.into_iter().map(|(folder, _)| folder).collect()
        }

        fn image(&self, folder: &str, cx: &mut TestAppContext) -> Option<Arc<RenderImage>> {
            self.rig.act(cx, |view, _, cx| {
                let page = view.read(cx).themes().read(cx);
                let card = page.cards.iter().find(|card| card.folder == folder)?;
                card.content()?.image.clone()
            })
        }

        fn write(&self, folder: &str, text: &str) {
            fs::create_dir_all(self.paths.theme(folder)).unwrap();
            fs::write(self.paths.theme(folder).join(themes::FILE), text).unwrap();
        }

        /// Deleting is for good here: tests leave the recycle bin alone.
        fn delete_for_good(&self, cx: &mut TestAppContext) {
            self.rig.act(cx, |view, _, cx| {
                view.update(cx, |view, _| {
                    view.set_recycle(|folder| fs::remove_dir_all(folder));
                });
            });
        }

        fn type_name(&self, name: &str, cx: &mut TestAppContext) {
            self.rig.act(cx, |_, window, cx| {
                window.input(name, cx);
                window.press("enter", cx);
            });
        }
    }

    #[gpui_kit::test]
    async fn every_theme_has_a_card(cx: &mut TestAppContext) {
        let desk = Desk::open("cards", cx).await;
        desk.write("0-broken", "name = \"A\"\nsize = = 3\n");
        desk.write("small", &theme_text("").replace("[320, 480]", "[7, 9]"));
        assert!(!desk.sees("themes", cx));
        desk.press("page-themes", cx);
        assert!(desk.sees("themes", cx) && !desk.sees("stage", cx));
        for folder in ["a", "b", "0-broken", "small"] {
            assert!(desk.sees(&format!("theme-{folder}"), cx), "{folder}");
        }
        assert!(desk.sees("active-a", cx) && !desk.sees("active-b", cx));
        assert!(desk.sees("problem-0-broken", cx) && !desk.sees("problem-a", cx));
        assert!(desk.sees("other-size-small", cx) && !desk.sees("other-size-a", cx));
        for id in ["use-small", "edit-small", "picture-small", "use-0-broken"] {
            desk.press(id, cx);
        }
        assert!(!desk.has_notice(cx) && desk.sees("active-a", cx));
        // The one in use is the first.
        let [a, broken] = ["theme-a", "theme-0-broken"].map(|id| {
            desk.rig
                .act(cx, |_, window, _| window.find(id).bounds().origin)
        });
        assert!((a.y, a.x) < (broken.y, broken.x));
        desk.press("page-editor", cx);
        assert!(!desk.sees("themes", cx) && desk.sees("stage", cx));
    }

    #[gpui_kit::test]
    async fn the_users_themes_can_be_collapsed(cx: &mut TestAppContext) {
        let desk = Desk::open("collapse-mine", cx).await;
        desk.press("page-themes", cx);
        let cards = |cx: &mut TestAppContext| ["theme-a", "theme-b"].map(|id| desk.sees(id, cx));
        assert_eq!(cards(cx), [true; 2]);
        desk.press("collapse-mine", cx);
        assert_eq!(cards(cx), [false; 2]);
        assert!(desk.sees("count-mine", cx));
        desk.press("page-editor", cx);
        desk.press("page-themes", cx);
        assert_eq!(cards(cx), [false; 2]);
        desk.press("collapse-mine", cx);
        assert_eq!(cards(cx), [true; 2]);
    }

    #[gpui_kit::test]
    async fn a_broken_config_collapses_nothing(cx: &mut TestAppContext) {
        let desk = Desk::open("collapse-broken", cx).await;
        desk.press("page-themes", cx);
        let broken = "theme = = 1\n";
        fs::write(desk.paths.config(), broken).unwrap();
        desk.press("collapse-mine", cx);
        assert!(desk.has_notice(cx) && desk.sees("theme-a", cx));
        assert_eq!(fs::read_to_string(desk.paths.config()).unwrap(), broken);
    }

    #[gpui_kit::test]
    async fn a_picture_is_drawn_again_only_when_its_theme_changes(cx: &mut TestAppContext) {
        let desk = Desk::open("pictures", cx).await;
        desk.press("page-themes", cx);
        let before = ["a", "b"].map(|folder| desk.image(folder, cx).unwrap());
        desk.write("b", &theme_text(""));
        desk.wait(cx);
        let after = ["a", "b"].map(|folder| desk.image(folder, cx).unwrap());
        assert!(Arc::ptr_eq(&before[0], &after[0]));
        assert_ne!(before[1].as_bytes(0), after[1].as_bytes(0));
        fs::remove_dir_all(desk.paths.theme("b")).unwrap();
        desk.wait(cx);
        assert!(!desk.sees("theme-b", cx));
        // Nobody looks while another page is shown.
        desk.press("page-editor", cx);
        desk.write("c", &theme_text(""));
        desk.wait(cx);
        assert!(desk.image("c", cx).is_none());
    }

    #[gpui_kit::test]
    async fn a_theme_for_another_display_is_marked(cx: &mut TestAppContext) {
        let desk = Desk::open("other-display", cx).await;
        desk.press("page-themes", cx);
        let status = |model: &str| Status {
            display: DisplayStatus::Connected {
                model: model.into(),
                port: "COM250".into(),
            },
            source: Source::Draft,
            wanted: 1,
            shown: Some(1),
            problems: Vec::new(),
        };
        // A model that this editor does not know says nothing about the themes.
        for model in [models()[0].name, "newer"] {
            desk.state(cx, |state, cx| {
                let connection = Connection::Connected(status(model));
                let sent = None;
                state.set_news(News { connection, sent }, cx);
                assert_eq!(state.connected_model().is_some(), model != "newer");
            });
            assert!(!desk.sees("other-size-a", cx));
        }
    }

    #[gpui_kit::test]
    async fn opening_another_theme_with_changes_asks(cx: &mut TestAppContext) {
        for (answer, opened, name) in [
            ("Cancel", "a", "Test"),
            ("Don't save", "b", "Test"),
            ("Save", "b", "Mine"),
        ] {
            let desk = Desk::open("open-another", cx).await;
            desk.rename("Mine", cx);
            desk.press("page-themes", cx);
            desk.press("edit-b", cx);
            cx.simulate_prompt_answer(answer);
            cx.run_until_parked();
            assert!(desk.is_open_theme(opened, cx), "{answer}");
            assert_eq!(desk.sees("stage", cx), opened == "b", "{answer}");
            assert!(desk.on_disk().contains(&format!("\"{name}\"")), "{answer}");
            if answer == "Cancel" {
                assert!(desk.rig.text(cx).contains("Mine"));
            }
        }
        let desk = Desk::open("open-another", cx).await;
        desk.press("page-themes", cx);
        desk.press("picture-b", cx);
        assert!(!cx.has_pending_prompt());
        assert!(desk.is_open_theme("b", cx) && desk.sees("stage", cx));
        assert!(!desk.rig.read(cx, |editing| editing.can_undo()));
        // The open one is still open, with all its changes.
        desk.rename("Mine", cx);
        desk.press("page-themes", cx);
        desk.press("edit-b", cx);
        assert!(!cx.has_pending_prompt() && desk.sees("stage", cx));
        assert!(desk.rig.text(cx).contains("Mine"));
    }

    #[gpui_kit::test]
    async fn a_theme_that_broke_meanwhile_does_not_replace_the_open_one(cx: &mut TestAppContext) {
        let desk = Desk::open("broke-meanwhile", cx).await;
        desk.press("page-themes", cx);
        desk.write("b", "no theme");
        desk.press("edit-b", cx);
        assert!(desk.is_open_theme("a", cx) && desk.sees("themes", cx));
        assert!(desk.has_notice(cx));
    }

    #[gpui_kit::test]
    async fn using_a_theme_changes_the_config(cx: &mut TestAppContext) {
        let desk = Desk::open("use-theme", cx).await;
        desk.press("page-themes", cx);
        desk.press("use-a", cx);
        desk.press("use-b", cx);
        let config = fs::read_to_string(desk.paths.config()).unwrap();
        assert_eq!(config, "theme = \"b\"\n");
        assert!(desk.sees("active-b", cx) && !desk.sees("active-a", cx));
        assert!(desk.is_open_theme("a", cx));
    }

    #[gpui_kit::test]
    async fn the_active_theme_cannot_be_deleted(cx: &mut TestAppContext) {
        let desk = Desk::open("delete-theme", cx).await;
        desk.delete_for_good(cx);
        desk.press("page-themes", cx);
        desk.press("delete-a", cx);
        assert!(!cx.has_pending_prompt());
        desk.press("delete-b", cx);
        cx.simulate_prompt_answer("Cancel");
        cx.run_until_parked();
        assert_eq!(desk.folders(), ["a", "b"]);
        // Another program makes it the active one while the question is open.
        desk.press("delete-b", cx);
        fs::write(desk.paths.config(), "theme = \"B\"\n").unwrap();
        desk.look(cx);
        cx.simulate_prompt_answer("Delete");
        cx.run_until_parked();
        assert_eq!(desk.folders(), ["a", "b"]);
        desk.press("delete-a", cx);
        cx.simulate_prompt_answer("Delete");
        cx.run_until_parked();
        assert_eq!(desk.folders(), ["b"]);
        assert!(!desk.sees("theme-a", cx));
        // It was open.
        assert_eq!(
            desk.state(cx, |state, _| state.config().unwrap().theme.clone()),
            "B"
        );
        assert!(desk.is_open_theme("B", cx));
    }

    #[gpui_kit::test]
    async fn a_theme_that_cannot_be_deleted_says_why(cx: &mut TestAppContext) {
        let desk = Desk::open("delete-fails", cx).await;
        desk.rig.act(cx, |view, _, cx| {
            view.update(cx, |view, _| {
                view.set_recycle(|_| Err(std::io::ErrorKind::PermissionDenied.into()));
            });
        });
        desk.press("page-themes", cx);
        desk.press("delete-b", cx);
        cx.simulate_prompt_answer("Delete");
        cx.run_until_parked();
        assert!(desk.has_notice(cx) && desk.sees("theme-b", cx));
    }

    #[gpui_kit::test]
    async fn a_theme_gets_another_name(cx: &mut TestAppContext) {
        let desk = Desk::open("rename-card", cx).await;
        desk.rig.edit(cx, |editing| {
            let edit = editing.change(None, |document| document.remove(0));
            edit.unwrap();
        });
        desk.press("page-themes", cx);
        for (folder, name) in [("a", "Mine"), ("b", "Yours")] {
            desk.press(&format!("rename-{folder}"), cx);
            desk.type_name(name, cx);
            let file = desk.paths.theme(folder).join(themes::FILE);
            let expected = theme_text(BOX).replace("Test", name);
            assert_eq!(fs::read_to_string(file).unwrap(), expected);
        }
        // The open theme has both the name and its unsaved changes.
        assert_eq!(desk.rig.text(cx), theme_text("").replace("Test", "Mine"));
        desk.look(cx);
        assert!(!cx.has_pending_prompt() && !desk.has_notice(cx));

        desk.press("rename-b", cx);
        assert!(desk.sees("rename-field", cx));
        desk.rig.act(cx, |_, window, cx| {
            window.input("No", cx);
            window.press("escape", cx);
        });
        assert!(!desk.sees("rename-field", cx));
        desk.press("rename-b", cx);
        desk.type_name("  ", cx);
        let text = fs::read_to_string(desk.paths.theme("b").join(themes::FILE)).unwrap();
        assert!(text.contains("Yours"));
        // A click elsewhere is enough.
        desk.press("rename-b", cx);
        desk.rig.act(cx, |_, window, cx| window.input("Ours", cx));
        desk.press("page-editor", cx);
        let text = fs::read_to_string(desk.paths.theme("b").join(themes::FILE)).unwrap();
        assert!(text.contains("Ours"));
    }

    #[gpui_kit::test]
    async fn a_theme_renamed_out_of_the_search_is_saved(cx: &mut TestAppContext) {
        let desk = Desk::open("rename-found", cx).await;
        desk.press("page-themes", cx);
        desk.search_themes("test", cx);
        assert!(desk.sees("theme-a", cx) && desk.sees("theme-b", cx));
        desk.press("rename-b", cx);
        desk.type_name("Yours", cx);
        cx.run_until_parked();
        let text = fs::read_to_string(desk.paths.theme("b").join(themes::FILE)).unwrap();
        assert!(text.contains("Yours"));
        assert!(desk.sees("theme-a", cx) && !desk.sees("theme-b", cx));
    }

    #[gpui_kit::test]
    async fn a_new_theme_opens(cx: &mut TestAppContext) {
        let desk = Desk::open("new-card", cx).await;
        desk.press("page-themes", cx);
        desk.press("new", cx);
        desk.press("new-cancel", cx);
        assert!(!desk.sees("new-form", cx));
        desk.press("new", cx);
        // Upright, like the open theme.
        desk.type_name("Clock", cx);
        assert!(desk.is_open_theme("clock", cx) && desk.sees("stage", cx));
        let size = desk.rig.read(cx, |editing| editing.scene().frame().size());
        assert_eq!(size, models()[0].info.size);

        desk.press("page-themes", cx);
        assert!(!desk.sees("new-form", cx));
        desk.press("new", cx);
        desk.rig.act(cx, |view, _, cx| {
            let page = view.read(cx).themes().clone();
            page.update(cx, |page, _| page.form.as_mut().unwrap().is_upright = false);
        });
        desk.type_name("Clock", cx);
        assert!(desk.is_open_theme("clock-2", cx));
        let size = desk.rig.read(cx, |editing| editing.scene().frame().size());
        assert!(size.width > size.height);
    }

    #[gpui_kit::test]
    async fn a_copy_gets_a_name_of_its_own(cx: &mut TestAppContext) {
        let desk = Desk::open("copy-card", cx).await;
        desk.press("page-themes", cx);
        desk.press("duplicate-b", cx);
        assert_eq!(desk.folders(), ["a", "b", "test-copy"]);
        assert!(desk.sees("theme-test-copy", cx));
        assert!(desk.is_open_theme("a", cx));
    }

    #[gpui_kit::test]
    async fn the_keys_of_the_editor_do_nothing_on_other_pages(cx: &mut TestAppContext) {
        let desk = Desk::open("page-keys", cx).await;
        desk.rename("Mine", cx);
        desk.press("page-themes", cx);
        desk.rig.act(cx, |_, window, cx| {
            window.press("ctrl-z", cx);
            window.press("delete", cx);
        });
        assert!(desk.rig.text(cx).contains("Mine"));
        desk.rig.act(cx, |_, window, cx| window.press("ctrl-s", cx));
        assert!(desk.on_disk().contains("Mine"));
        desk.press("page-editor", cx);
        desk.rig.act(cx, |_, window, cx| window.press("ctrl-z", cx));
        assert!(!desk.rig.text(cx).contains("Mine"));
    }

    #[gpui_kit::test]
    async fn the_display_leaves_the_draft_of_a_closed_theme(cx: &mut TestAppContext) {
        let desk = Desk::open("closed-draft", cx).await;
        desk.press("page-themes", cx);
        let orders = |cx: &mut TestAppContext| desk.state(cx, |state, _| state.orders.take());
        desk.press("edit-b", cx);
        assert_eq!(orders(cx), []);
        let sent = Some(Sent {
            text: theme_text(BOX),
            answer: Answer::Waiting,
        });
        for (id, connection, expected) in [
            ("edit-a", Connection::Changing, vec![Order::ShowSaved]),
            (
                "use-b",
                Connection::NotRunning,
                vec![Order::ShowSaved, Order::Start],
            ),
            (
                "use-a",
                Connection::Failed("no".into()),
                vec![Order::ShowSaved, Order::Start],
            ),
        ] {
            let sent = sent.clone();
            desk.state(cx, |state, cx| {
                state.set_news(News { connection, sent }, cx);
            });
            desk.press("page-themes", cx);
            desk.press(id, cx);
            assert_eq!(orders(cx), expected, "{id}");
        }
    }

    #[gpui_kit::test]
    async fn renaming_does_not_hide_the_changes_of_others(cx: &mut TestAppContext) {
        let desk = Desk::open("rename-conflict", cx).await;
        desk.rename("Mine", cx);
        desk.press("page-themes", cx);
        let theirs = theme_text(BOX).replace("#000000", "#111111");
        desk.write("a", &theirs);
        desk.look(cx);
        cx.simulate_prompt_answer("Cancel");
        cx.run_until_parked();
        desk.press("rename-a", cx);
        desk.type_name("Other", cx);
        assert_eq!(desk.on_disk(), theirs.replace("Test", "Other"));
        desk.rig.act(cx, |_, window, cx| window.press("ctrl-s", cx));
        assert!(cx.has_pending_prompt());
        assert_eq!(desk.on_disk(), theirs.replace("Test", "Other"));
    }

    #[gpui_kit::test]
    async fn deleting_another_theme_leaves_the_view_alone(cx: &mut TestAppContext) {
        let desk = Desk::open("delete-other", cx).await;
        desk.delete_for_good(cx);
        let view = |cx: &mut TestAppContext| {
            cx.update(|cx| desk.rig.view.read(cx).canvas().read(cx).view().unwrap())
        };
        desk.press("closer", cx);
        let closer = view(cx);
        desk.press("page-themes", cx);
        desk.press("delete-b", cx);
        cx.simulate_prompt_answer("Delete");
        cx.run_until_parked();
        assert_eq!(desk.folders(), ["a"]);
        desk.press("page-editor", cx);
        assert_eq!(view(cx), closer);
    }

    #[gpui_kit::test]
    async fn a_theme_that_does_not_become_the_active_one_says_so(cx: &mut TestAppContext) {
        let desk = Desk::open("not-active", cx).await;
        desk.rename("Mine", cx);
        desk.state(cx, |state, cx| {
            let sent = Some(Sent {
                text: theme_text(BOX),
                answer: Answer::Waiting,
            });
            let connection = Connection::Changing;
            state.set_news(News { connection, sent }, cx);
        });
        desk.press("page-themes", cx);
        fs::write(desk.paths.config(), "theme = = 1\n").unwrap();
        desk.press("edit-b", cx);
        cx.simulate_prompt_answer("Save");
        cx.run_until_parked();
        assert!(desk.on_disk().contains("Mine"));
        assert!(desk.has_notice(cx));
    }
}
