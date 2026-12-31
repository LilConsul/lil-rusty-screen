//! Themes on GitHub as cards, below those of the user.

use std::sync::Arc;

use gpui_kit::TestSupportExt;
use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::input::{Input, InputEvent, InputState};
use gpui_kit::component::{ActiveTheme, Disableable, Icon, Sizable};
use gpui_kit::prelude::*;
use gpui_kit::{
    AnyElement, Context, Entity, EventEmitter, IntoElement, ObjectFit, Render, RenderImage,
    SharedString, Subscription, Task, Window, div, img, px,
};
use lrs_theme::About;
use rust_i18n::t;
use toml_edit::Array;

use crate::screen::picture;
use crate::search::Search;
use crate::storage::gallery::{self, Gallery, Installed, Listed, Repository, Step};
use crate::storage::settings::Part;
use crate::storage::themes;
use crate::ui::pages::themes::{CARD_WIDTH, FIELD_WIDTH, PICTURE_HEIGHT};
use crate::ui::pages::{arrow, count, is_found};
use crate::ui::state::State;
use crate::ui::style::{ROW, round, space};

const REPOSITORIES: &str = "editor.repositories";

/// The folders of the user's themes are different now.
pub struct Changed;

/// What the search came to.
pub enum Found {
    Themes,
    /// None yet.
    Loading,
    Nothing,
}

pub struct GalleryView {
    state: Entity<State>,
    /// `None` where nobody asked for it, as in tests.
    gallery: Option<Gallery>,
    shelves: Vec<Shelf>,
    installed: Vec<Installed>,
    /// Reads `installed`.
    reading: Option<Task<()>>,
    address: Option<Address>,
    search: Search,
    _changes: Subscription,
}

/// One repository.
struct Shelf {
    repository: Repository,
    /// `None` until GitHub answers.
    cards: Option<Result<Vec<Card>, SharedString>>,
    /// Gets the list and then the themes.
    _loading: Task<()>,
}

struct Card {
    theme: Listed,
    /// Or why it cannot be shown; `None` until it is here.
    content: Option<Result<Content, SharedString>>,
    is_busy: bool,
}

struct Content {
    name: SharedString,
    size: SharedString,
    about: About,
    image: Option<Arc<RenderImage>>,
}

/// The field for another repository.
struct Address {
    input: Entity<InputState>,
    _events: Subscription,
}

impl EventEmitter<Changed> for GalleryView {}

impl GalleryView {
    pub fn new(state: Entity<State>, cx: &mut Context<Self>) -> Self {
        Self {
            _changes: cx.observe(&state, |_, _, cx| cx.notify()),
            state,
            gallery: None,
            shelves: Vec::new(),
            installed: Vec::new(),
            reading: None,
            address: None,
            search: Search::default(),
        }
    }

    pub fn set_gallery(&mut self, gallery: Gallery) {
        self.gallery = Some(gallery);
    }

    pub fn set_search(&mut self, search: Search, cx: &mut Context<Self>) {
        self.search = search;
        cx.notify();
    }

    pub fn found(&self) -> Found {
        let mut cards = self.shelves.iter().flat_map(Shelf::cards);
        let is_loading = |shelf: &Shelf| {
            shelf.cards.is_none() || shelf.cards().iter().any(|card| card.content.is_none())
        };
        if cards.any(|card| card.is_found(&self.search)) {
            Found::Themes
        } else if self.shelves.iter().any(is_loading) {
            Found::Loading
        } else {
            Found::Nothing
        }
    }

    /// Asks GitHub for the repositories that were not asked for yet.
    pub fn show(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.gallery.is_none() {
            return;
        }
        if self.address.is_none() {
            let hint = t!("gallery.address").into_owned();
            let input = cx.new(|cx| InputState::new(window, cx).placeholder(hint));
            let events = cx.subscribe_in(&input, window, |this, _, event, window, cx| {
                if matches!(event, InputEvent::PressEnter { .. }) {
                    this.add_repository(window, cx);
                }
            });
            self.address = Some(Address {
                input,
                _events: events,
            });
        }
        let mut wanted = vec![Repository::ours()];
        for repository in self.others(cx) {
            if !wanted.iter().any(|known| known.is(&repository)) {
                wanted.push(repository);
            }
        }
        let mut old = std::mem::take(&mut self.shelves);
        for repository in wanted {
            let known = old.iter().position(|shelf| shelf.repository == repository);
            let shelf = match known {
                Some(index) => old.swap_remove(index),
                None => self.load(repository, window, cx),
            };
            self.shelves.push(shelf);
        }
        for shelf in old {
            forget(shelf, window, cx);
        }
        self.read_installed(cx);
        cx.notify();
    }

    fn refresh(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        for shelf in std::mem::take(&mut self.shelves) {
            forget(shelf, window, cx);
        }
        self.show(window, cx);
    }

    /// Looks at the user's themes again.
    pub fn read_installed(&mut self, cx: &mut Context<Self>) {
        let Some(paths) = self.state.read(cx).paths().cloned() else {
            return;
        };
        if self.gallery.is_none() {
            return;
        }
        self.reading = Some(cx.spawn(async move |this, cx| {
            let reading = cx
                .background_executor()
                .spawn(async move { gallery::installed(&paths) });
            let installed = reading.await;
            let _ = this.update(cx, |this, cx| {
                this.installed = installed;
                cx.notify();
            });
        }));
    }

    /// Those that the user added.
    fn others(&self, cx: &Context<Self>) -> Vec<Repository> {
        let settings = self.state.read(cx).settings();
        settings.map_or_else(Vec::new, |settings| settings.repositories().to_vec())
    }

    fn load(&self, repository: Repository, window: &mut Window, cx: &mut Context<Self>) -> Shelf {
        let gallery = self.gallery.clone().expect("`show` looks for it");
        let wanted = repository.clone();
        let loading = cx.spawn_in(window, async move |this, cx| {
            let listing = {
                let (gallery, wanted) = (gallery.clone(), wanted.clone());
                cx.background_executor()
                    .spawn(async move { gallery.list(&wanted) })
            };
            let themes = listing.await;
            let next = themes.clone().unwrap_or_default();
            let cards = themes.map(|themes| themes.into_iter().map(Card::new).collect());
            let taken = this.update(cx, |this, cx| {
                if let Some(shelf) = this.shelf(&wanted) {
                    shelf.cards = Some(cards.map_err(SharedString::from));
                }
                cx.notify();
            });
            if taken.is_err() {
                return;
            }
            for theme in next {
                let prepared = this.update_in(cx, |this, window, cx| {
                    let room = [CARD_WIDTH, PICTURE_HEIGHT]
                        .map(|side| (f32::from(side) * window.scale_factor()) as u32);
                    (room, this.state.read(cx).snapshot().clone())
                });
                let Ok((room, snapshot)) = prepared else {
                    return;
                };
                let drawing = {
                    let (gallery, theme) = (gallery.clone(), theme.clone());
                    cx.background_executor().spawn(async move {
                        let folder = gallery.download(&theme)?;
                        let drawn = themes::draw(&folder, &snapshot)?;
                        let image = drawn.frame.map(|frame| picture::shrink(&frame, room));
                        Ok(Content {
                            name: drawn.name.into(),
                            size: format!("{} × {}", drawn.size.width, drawn.size.height).into(),
                            about: drawn.about,
                            image: image.map(Arc::new),
                        })
                    })
                };
                let content = drawing.await.map_err(|error: String| error.into());
                let shown = this.update(cx, |this, cx| {
                    if let Some(card) = this.card(&theme) {
                        card.content = Some(content);
                    }
                    cx.notify();
                });
                if shown.is_err() {
                    return;
                }
            }
        });
        Shelf {
            repository,
            cards: None,
            _loading: loading,
        }
    }

    fn shelf(&mut self, repository: &Repository) -> Option<&mut Shelf> {
        let mut shelves = self.shelves.iter_mut();
        shelves.find(|shelf| shelf.repository == *repository)
    }

    fn card(&mut self, theme: &Listed) -> Option<&mut Card> {
        let cards = self.shelf(&theme.repository)?.cards.as_mut()?;
        let mut cards = cards.as_mut().ok()?.iter_mut();
        cards.find(|card| card.theme == *theme)
    }

    /// Adds the theme, or replaces the older version in `folder`.
    fn take(&mut self, theme: Listed, folder: Option<String>, cx: &mut Context<Self>) {
        let paths = self.state.read(cx).paths().cloned();
        let (Some(gallery), Some(paths)) = (self.gallery.clone(), paths) else {
            return;
        };
        match self.card(&theme) {
            Some(card) if !card.is_busy => card.is_busy = true,
            _ => return,
        }
        cx.notify();
        let taking = cx.background_executor().spawn({
            let theme = theme.clone();
            async move {
                let done = match folder {
                    Some(folder) => gallery.update(&paths, &theme, &folder),
                    None => gallery.add(&paths, &theme).map(|_| ()),
                };
                (done, gallery::installed(&paths))
            }
        });
        // Also when another page is shown meanwhile.
        cx.spawn(async move |this, cx| {
            let (done, installed) = taking.await;
            let _ = this.update(cx, |this, cx| {
                this.reading = None;
                this.installed = installed;
                if let Some(card) = this.card(&theme) {
                    card.is_busy = false;
                }
                if let Err(problem) = done {
                    this.state.update(cx, |state, cx| state.tell(problem, cx));
                }
                cx.emit(Changed);
                cx.notify();
            });
        })
        .detach();
    }

    fn add_repository(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(address) = &self.address else { return };
        let input = address.input.clone();
        let text = input.read(cx).value().to_string();
        let Some(repository) = Repository::parse(&text) else {
            if !text.trim().is_empty() {
                let problem = t!("gallery.bad-address").into_owned();
                self.state.update(cx, |state, cx| state.tell(problem, cx));
            }
            return;
        };
        let mut others = self.others(cx);
        let is_known = |known: &Repository| known.is(&repository);
        if !is_known(&Repository::ours()) && !others.iter().any(is_known) {
            others.push(repository);
            if !self.keep(&others, cx) {
                return;
            }
        }
        input.update(cx, |input, cx| input.set_value("", window, cx));
        self.show(window, cx);
    }

    fn remove_repository(
        &mut self,
        repository: &Repository,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let mut others = self.others(cx);
        others.retain(|known| !known.is(repository));
        if self.keep(&others, cx) {
            let part = Part::Of(repository.clone());
            self.state
                .update(cx, |state, cx| state.set_collapsed(&part, false, cx));
            self.show(window, cx);
        }
    }

    /// Writes `config.toml`, or tells why that is not possible.
    fn keep(&self, others: &[Repository], cx: &mut Context<Self>) -> bool {
        let names: Array = others.iter().map(Repository::to_string).collect();
        let names = (!names.is_empty()).then(|| names.into());
        self.state.update(cx, |state, cx| {
            let result = state.set_config(REPOSITORIES, names, cx);
            let is_kept = result.is_ok();
            if let Err(problem) = result {
                state.tell(problem, cx);
            }
            is_kept
        })
    }

    /// `None` if the search finds nothing there.
    fn shelf_view(&self, shelf: &Shelf, cx: &mut Context<Self>) -> Option<AnyElement> {
        let is_searching = !self.search.is_empty();
        let found = shelf.cards().iter();
        let found: Vec<_> = found.filter(|card| card.is_found(&self.search)).collect();
        if is_searching && found.is_empty() {
            return None;
        }
        let dim = cx.theme().muted_foreground;
        let name = SharedString::from(shelf.repository.to_string());
        let id = |part: &str| SharedString::from(format!("{part}-{name}"));
        let part = Part::Of(shelf.repository.clone());
        let is_open = is_searching || !self.state.read(cx).is_collapsed(&part);
        let is_listed = matches!(shelf.cards, Some(Ok(_)));
        let number = is_listed.then(|| count(&part, found.len(), cx));
        let new_versions = self.new_versions(shelf.cards());
        let new_versions = (new_versions > 0).then(|| {
            div()
                .id(id("new-versions"))
                .test_support()
                .text_sm()
                .text_color(cx.theme().warning)
                .child(t!("gallery.new-versions", count = new_versions).into_owned())
        });
        let arrow = arrow(&part, is_open)
            .disabled(is_searching)
            .on_click(cx.listener(move |this, _, _, cx| {
                this.state
                    .update(cx, |state, cx| state.set_collapsed(&part, is_open, cx));
            }));
        let page = shelf.repository.page();
        let title = Button::new(id("repository"))
            .small()
            .link()
            .label(name.clone())
            .on_click(move |_, _, cx| cx.open_url(&page));
        let is_ours = shelf.repository.is(&Repository::ours());
        let remove = (!is_ours).then(|| {
            let repository = shelf.repository.clone();
            Button::new(id("remove"))
                .small()
                .ghost()
                .icon(Icon::empty().path("icons/x.svg"))
                .tooltip(t!("gallery.remove").into_owned())
                .on_click(cx.listener(move |this, _, window, cx| {
                    this.remove_repository(&repository, window, cx);
                }))
        });
        let line = |part: &str, text: SharedString, color| {
            div()
                .id(id(part))
                .test_support()
                .text_sm()
                .text_color(color)
                .child(text)
                .into_any_element()
        };
        let content = is_open.then(|| match &shelf.cards {
            None => line("loading", t!("gallery.loading").into_owned().into(), dim),
            Some(Err(problem)) => line("failed", problem.clone(), cx.theme().danger),
            Some(Ok(cards)) if cards.is_empty() => {
                line("empty", t!("gallery.empty").into_owned().into(), dim)
            }
            Some(Ok(_)) => {
                let cards: Vec<_> = found.iter().map(|card| self.card_view(card, cx)).collect();
                let cards = div().flex().flex_wrap().gap(space::L).children(cards);
                cards.into_any_element()
            }
        });
        let heading = div()
            .flex()
            .items_center()
            .gap(space::S)
            .child(arrow)
            .child(title)
            .children(number)
            .children(new_versions)
            .children(remove);
        let view = div()
            .flex()
            .flex_col()
            .items_start()
            .gap(space::S)
            .child(heading)
            .children(content);
        Some(view.into_any_element())
    }

    fn new_versions(&self, cards: &[Card]) -> usize {
        let steps = cards.iter().map(|card| card.theme.step(&self.installed));
        steps
            .filter(|step| matches!(step, Step::Update(_) | Step::AddNewVersion))
            .count()
    }

    fn card_view(&self, card: &Card, cx: &mut Context<Self>) -> AnyElement {
        let folder = &card.theme.folder;
        // Two repositories may have a theme in the same folder.
        let id =
            |part: &str| SharedString::from(format!("{part}-{}/{folder}", card.theme.repository));
        let theme = cx.theme();
        let dim = theme.muted_foreground;
        let content = card
            .content
            .as_ref()
            .and_then(|content| content.as_ref().ok());
        let picture = div()
            .h(PICTURE_HEIGHT)
            .flex()
            .items_center()
            .justify_center()
            .overflow_hidden()
            .rounded(round::S)
            .bg(theme.background)
            .text_sm()
            .children(match &card.content {
                None => Some(
                    div()
                        .text_color(dim)
                        .child(t!("gallery.loading").into_owned())
                        .into_any_element(),
                ),
                Some(Err(problem)) => Some(
                    div()
                        .id(id("gallery-problem"))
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
            });
        let name = content.map_or_else(|| folder.clone().into(), |content| content.name.clone());
        let facts = content.map(|content| {
            let about = by_line(&content.about);
            [Some(content.size.to_string()), about]
                .into_iter()
                .flatten()
                .collect::<Vec<_>>()
                .join(" · ")
        });
        let texts = content.map(|content| {
            let About {
                description,
                credits,
                ..
            } = &content.about;
            let texts = [description, credits].map(|text| text.clone().map(SharedString::from));
            texts.into_iter().flatten().map(|text| div().child(text))
        });
        div()
            .id(id("gallery"))
            .test_support()
            .w(CARD_WIDTH)
            .p(space::S)
            .flex()
            .flex_col()
            .gap(space::S)
            .rounded(round::L)
            .border_1()
            .border_color(theme.border)
            .bg(theme.sidebar)
            .child(picture)
            .child(div().text_ellipsis().child(name))
            .children(facts.map(|facts| div().text_xs().text_color(dim).child(facts)))
            .child(
                div()
                    .flex_1()
                    .flex()
                    .flex_col()
                    .gap(space::XS)
                    .text_xs()
                    .text_color(dim)
                    .children(texts.into_iter().flatten()),
            )
            .child(self.action(card, id("add"), cx))
            .into_any_element()
    }

    fn action(
        &self,
        card: &Card,
        id: SharedString,
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        let step = card.theme.step(&self.installed);
        let (label, mark) = match step {
            Step::Add => (t!("gallery.add"), None),
            Step::Added => (t!("gallery.add-again"), Some(t!("gallery.added"))),
            Step::Update(_) => (t!("gallery.update"), Some(t!("gallery.new-version"))),
            Step::AddNewVersion => (
                t!("gallery.add-new-version"),
                Some(t!("gallery.new-version")),
            ),
        };
        let color = match step {
            Step::Added => cx.theme().success,
            _ => cx.theme().warning,
        };
        // Neither the editor nor the monitor could show another one.
        let is_good = matches!(&card.content, Some(Ok(content)) if content.image.is_some());
        let theme = card.theme.clone();
        let button = Button::new(id)
            .small()
            .label(label.into_owned())
            .loading(card.is_busy)
            .disabled(!is_good || card.is_busy)
            .when(step != Step::Added, |button| button.primary())
            .on_click(cx.listener(move |this, _, _, cx| {
                let folder = match &step {
                    Step::Update(folder) => Some(folder.clone()),
                    _ => None,
                };
                this.take(theme.clone(), folder, cx);
            }));
        div()
            .flex()
            .items_center()
            .gap(space::S)
            .child(button)
            .children(mark.map(|mark| div().text_xs().text_color(color).child(mark.into_owned())))
    }
}

impl Shelf {
    /// None as long as they are not known.
    fn cards(&self) -> &[Card] {
        match &self.cards {
            Some(Ok(cards)) => cards,
            _ => &[],
        }
    }
}

impl Card {
    fn is_found(&self, search: &Search) -> bool {
        let repository = self.theme.repository.to_string();
        let content = self.content.as_ref();
        let content = content.and_then(|content| content.as_ref().ok());
        let name = content.map_or("", |content| &content.name);
        let names = [name, &self.theme.folder, &repository];
        is_found(search, &names, content.map(|content| &content.about))
    }

    fn new(theme: Listed) -> Self {
        Self {
            theme,
            content: None,
            is_busy: false,
        }
    }
}

/// The version and the author, as far as they are known.
pub fn by_line(about: &About) -> Option<String> {
    let version = about.version.as_ref();
    let version = version.map(|version| t!("gallery.version", version = version).into_owned());
    let author = about.author.as_ref();
    let author = author.map(|author| t!("gallery.by", author = author).into_owned());
    let known: Vec<_> = [version, author].into_iter().flatten().collect();
    (!known.is_empty()).then(|| known.join(" · "))
}

fn forget(shelf: Shelf, window: &mut Window, cx: &mut Context<GalleryView>) {
    for card in shelf.cards.into_iter().flatten().flatten() {
        if let Some(Ok(Content {
            image: Some(image), ..
        })) = card.content
        {
            // GPUI keeps every picture otherwise.
            cx.drop_image(image, Some(window));
        }
    }
}

impl Render for GalleryView {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let shelves = std::mem::take(&mut self.shelves);
        let views: Vec<_> = shelves
            .iter()
            .filter_map(|shelf| self.shelf_view(shelf, cx))
            .collect();
        self.shelves = shelves;
        let address = self.address.as_ref().map(|address| {
            div()
                .flex()
                .items_center()
                .gap(space::S)
                .child(
                    div()
                        .w(FIELD_WIDTH)
                        .h(ROW)
                        .child(Input::new(&address.input).id("gallery-address").small()),
                )
                .child(
                    Button::new("add-repository")
                        .small()
                        .label(t!("gallery.add-repository").into_owned())
                        .on_click(
                            cx.listener(|this, _, window, cx| this.add_repository(window, cx)),
                        ),
                )
        });
        let head = div()
            .flex()
            .items_center()
            .gap(space::M)
            .child(t!("gallery.title").into_owned())
            .child(
                Button::new("refresh-gallery")
                    .small()
                    .label(t!("gallery.refresh").into_owned())
                    .on_click(cx.listener(|this, _, window, cx| this.refresh(window, cx))),
            );
        let hint = div()
            .text_sm()
            .text_color(cx.theme().muted_foreground)
            .child(t!("gallery.hint").into_owned());
        div()
            .when(self.gallery.is_some(), |view| {
                view.child(head)
                    .child(hint)
                    .children(address)
                    .children(views)
            })
            .flex()
            .flex_col()
            .items_start()
            .gap(space::M)
    }
}

#[cfg(test)]
mod tests {
    use std::fs;

    use gpui_kit::test::TestWindowExt;
    use gpui_kit::{ScrollDelta, TestAppContext, point};

    use super::*;
    use crate::storage::gallery::tests::GitHub;
    use crate::tests::theme_text;
    use crate::ui::state::tests::Desk;

    const RED: &str = "themes/red/theme.toml";
    const OURS: &str = "LilConsul/lil-rusty-screen";

    async fn open(test: &str, github: &GitHub, cx: &mut TestAppContext) -> Desk {
        let desk = Desk::open(test, cx).await;
        let gallery = github.gallery();
        desk.rig.act(cx, |view, window, cx| {
            let page = view.read(cx).themes().clone();
            page.update(cx, |page, cx| page.set_gallery(gallery, window, cx));
        });
        desk
    }

    fn sees(desk: &Desk, id: &str, cx: &mut TestAppContext) -> bool {
        let id = SharedString::from(id.to_owned());
        cx.run_until_parked();
        desk.rig
            .act(cx, |_, window, _| window.try_find(id).is_some())
    }

    fn press(desk: &Desk, id: &str, cx: &mut TestAppContext) {
        if id.starts_with("add-") {
            // Below the user's themes.
            let down = ScrollDelta::Pixels(point(px(0.0), px(-5000.0)));
            desk.rig
                .act(cx, |_, window, cx| window.scroll("themes", down, cx));
            desk.rig.act(cx, |_, _, _| {});
        }
        desk.click(SharedString::from(id.to_owned()), cx);
        cx.run_until_parked();
    }

    #[gpui_kit::test]
    async fn a_theme_is_added_and_updated(cx: &mut TestAppContext) {
        let github = GitHub::new("gallery-page");
        github.put(&Repository::ours(), &[(RED, &theme_text(""))]);
        let desk = open("gallery-page", &github, cx).await;
        cx.run_until_parked();
        // Only the page needs GitHub.
        assert_eq!(github.asked(), 0);
        press(&desk, "page-themes", cx);
        assert!(sees(&desk, &format!("gallery-{OURS}/red"), cx));
        assert!(!sees(&desk, "theme-red", cx));
        let add = format!("add-{OURS}/red");
        press(&desk, &add, cx);
        assert!(sees(&desk, "theme-red", cx) && !desk.has_notice(cx));
        press(&desk, "page-editor", cx);
        github.asked();
        press(&desk, "page-themes", cx);
        assert_eq!(github.asked(), 0);

        let text = theme_text("version = \"2\"\n");
        github.put(&Repository::ours(), &[(RED, &text)]);
        press(&desk, "refresh-gallery", cx);
        press(&desk, &add, cx);
        let file = desk.paths.theme("red").join(themes::FILE);
        assert_eq!(fs::read_to_string(file).unwrap(), text);
        assert!(!sees(&desk, "theme-red-2", cx));
        press(&desk, &add, cx);
        assert!(sees(&desk, "theme-red-2", cx));
    }

    #[gpui_kit::test]
    async fn a_theme_for_a_newer_program_says_so(cx: &mut TestAppContext) {
        let github = GitHub::new("gallery-newer");
        let newer = theme_text("[[element]]\ntype = \"hologram\"\n");
        github.put(&Repository::ours(), &[(RED, &newer)]);
        let desk = open("gallery-newer", &github, cx).await;
        press(&desk, "page-themes", cx);
        assert!(sees(&desk, &format!("gallery-problem-{OURS}/red"), cx));
        press(&desk, &format!("add-{OURS}/red"), cx);
        assert!(!sees(&desk, "theme-red", cx));
    }

    #[gpui_kit::test]
    async fn a_failed_list_can_be_asked_for_again(cx: &mut TestAppContext) {
        let github = GitHub::new("gallery-failed");
        let desk = open("gallery-failed", &github, cx).await;
        press(&desk, "page-themes", cx);
        assert!(sees(&desk, &format!("failed-{OURS}"), cx) && sees(&desk, "theme-a", cx));
        github.put(&Repository::ours(), &[]);
        press(&desk, "refresh-gallery", cx);
        assert!(sees(&desk, &format!("empty-{OURS}"), cx));
    }

    #[gpui_kit::test]
    async fn other_repositories_are_kept_in_the_config(cx: &mut TestAppContext) {
        let github = GitHub::new("gallery-others");
        github.put(&Repository::ours(), &[]);
        let theirs = Repository::parse("a/b").unwrap();
        github.put(&theirs, &[(RED, &theme_text(""))]);
        let desk = open("gallery-others", &github, cx).await;
        let config = || fs::read_to_string(desk.paths.config()).unwrap();
        let start = config();
        press(&desk, "page-themes", cx);
        let enter = |text: &str, cx: &mut TestAppContext| {
            press(&desk, "gallery-address", cx);
            desk.rig.act(cx, |_, window, cx| {
                window.press("ctrl-a", cx);
                window.input(text, cx);
                window.press("enter", cx);
            });
            cx.run_until_parked();
        };
        enter("nothing", cx);
        assert!(desk.has_notice(cx) && config() == start);
        enter("https://github.com/a/b/tree/main/themes", cx);
        assert!(
            config().contains("repositories = [\"a/b\"]"),
            "{}",
            config()
        );
        assert!(sees(&desk, "gallery-a/b/red", cx));
        // Once is enough, also in other letters.
        enter("A/B", cx);
        enter(OURS, cx);
        assert!(
            config().contains("repositories = [\"a/b\"]"),
            "{}",
            config()
        );
        press(&desk, "remove-a/b", cx);
        assert!(!config().contains("a/b") && !sees(&desk, "gallery-a/b/red", cx));
        assert!(!sees(&desk, &format!("remove-{OURS}"), cx));
    }

    #[gpui_kit::test]
    async fn a_collapsed_repository_tells_new_versions(cx: &mut TestAppContext) {
        let github = GitHub::new("collapsed-versions");
        github.put(&Repository::ours(), &[(RED, &theme_text(""))]);
        let desk = open("collapsed-versions", &github, cx).await;
        press(&desk, "page-themes", cx);
        press(&desk, "collapse-mine", cx);
        press(&desk, &format!("add-{OURS}/red"), cx);
        press(&desk, &format!("collapse-{OURS}"), cx);
        let card = format!("gallery-{OURS}/red");
        let news = format!("new-versions-{OURS}");
        assert!(!sees(&desk, &card, cx) && !sees(&desk, &news, cx));
        assert!(sees(&desk, &format!("count-{OURS}"), cx));

        let text = theme_text("version = \"2\"\n");
        github.put(&Repository::ours(), &[(RED, &text)]);
        press(&desk, "refresh-gallery", cx);
        assert!(!sees(&desk, &card, cx) && !sees(&desk, "theme-red", cx));
        assert!(sees(&desk, &news, cx));
        press(&desk, &format!("collapse-{OURS}"), cx);
        assert!(sees(&desk, &card, cx) && sees(&desk, &news, cx));
    }

    #[gpui_kit::test]
    async fn a_theme_added_to_collapsed_ones_is_counted(cx: &mut TestAppContext) {
        let github = GitHub::new("collapsed-added");
        github.put(&Repository::ours(), &[(RED, &theme_text(""))]);
        let desk = open("collapsed-added", &github, cx).await;
        press(&desk, "page-themes", cx);
        press(&desk, "collapse-mine", cx);
        press(&desk, &format!("add-{OURS}/red"), cx);
        assert!(sees(&desk, "count-mine", cx) && !sees(&desk, "theme-red", cx));
        let count = desk.rig.act(cx, |view, _, cx| {
            let page = view.read(cx).themes().read(cx);
            page.count()
        });
        assert_eq!(count, 3);
    }

    #[gpui_kit::test]
    async fn a_removed_repository_is_not_remembered_as_collapsed(cx: &mut TestAppContext) {
        let github = GitHub::new("collapsed-removed");
        github.put(&Repository::ours(), &[]);
        github.put(&Repository::parse("a/b").unwrap(), &[]);
        let desk = open("collapsed-removed", &github, cx).await;
        let config = || fs::read_to_string(desk.paths.config()).unwrap();
        let start = "theme = \"a\"\n\n[editor]\nrepositories = [\"a/b\"]\n";
        fs::write(desk.paths.config(), start).unwrap();
        desk.look(cx);
        press(&desk, "page-themes", cx);
        press(&desk, "collapse-mine", cx);
        press(&desk, "collapse-a/b", cx);
        assert!(
            config().contains("collapsed = [\"mine\", \"a/b\"]"),
            "{}",
            config()
        );
        press(&desk, "remove-a/b", cx);
        assert!(!config().contains("a/b") && config().contains("mine"));
    }

    fn crimson() -> String {
        let about = "author = \"Ann\"\ndescription = \"A rainy night\"\n";
        theme_text(about).replace("Test", "Crimson")
    }

    #[gpui_kit::test]
    async fn the_search_looks_everywhere(cx: &mut TestAppContext) {
        let github = GitHub::new("search-everywhere");
        let (red, other) = (crimson(), theme_text(""));
        let blue = "themes/blue/theme.toml";
        github.put(&Repository::ours(), &[(RED, &red), (blue, &other)]);
        let theirs = Repository::parse("a/b").unwrap();
        github.put(&theirs, &[("themes/green/theme.toml", &other)]);
        let desk = open("search-everywhere", &github, cx).await;
        let start = "theme = \"a\"\n\n[editor]\nrepositories = [\"a/b\"]\ncollapsed = [\"mine\", \"a/b\"]\n";
        fs::write(desk.paths.config(), start).unwrap();
        desk.look(cx);
        press(&desk, "page-themes", cx);
        github.asked();

        let [red, blue] = ["red", "blue"].map(|folder| format!("gallery-{OURS}/{folder}"));
        let all = [&*red, &*blue, "gallery-a/b/green", "theme-a", "theme-b"];
        let seen = |cx: &mut TestAppContext| -> Vec<&str> {
            let all = all.into_iter();
            all.filter(|id| sees(&desk, id, cx)).collect()
        };
        assert_eq!(seen(cx), all[..2]);
        for text in ["CRIM", "night rainy", "ann", "red"] {
            desk.search_themes(text, cx);
            assert_eq!(seen(cx), all[..1], "{text}");
            assert!(!sees(&desk, "collapse-a/b", cx) && !sees(&desk, "collapse-mine", cx));
        }
        desk.search_themes("a/b", cx);
        assert_eq!(seen(cx), all[2..3]);
        desk.search_themes("test", cx);
        assert_eq!(seen(cx), all[1..]);
        // What was found is in sight, whatever the arrow says.
        press(&desk, "collapse-mine", cx);
        assert_eq!(seen(cx), all[1..]);
        assert!(!sees(&desk, "nothing-found", cx));
        desk.search_themes("zzz", cx);
        assert!(seen(cx).is_empty() && sees(&desk, "nothing-found", cx));
        desk.rig.act(cx, |_, window, cx| window.press("escape", cx));
        for _ in 0..2 {
            assert_eq!(seen(cx), all[..2]);
            assert!(sees(&desk, "collapse-a/b", cx) && sees(&desk, "collapse-mine", cx));
            assert!(!sees(&desk, "nothing-found", cx));
            desk.search_themes("  ", cx);
        }
        assert_eq!(github.asked(), 0);
        assert_eq!(fs::read_to_string(desk.paths.config()).unwrap(), start);
    }

    #[gpui_kit::test]
    async fn a_theme_that_is_still_loading_is_found_later(cx: &mut TestAppContext) {
        let github = GitHub::new("search-loading");
        github.put(&Repository::ours(), &[(RED, &crimson())]);
        let desk = open("search-loading", &github, cx).await;
        press(&desk, "page-themes", cx);
        let swap = |content: Option<Result<Content, SharedString>>, cx: &mut TestAppContext| {
            desk.rig.act(cx, |view, _, cx| {
                let gallery = view.read(cx).themes().read(cx).gallery().clone();
                gallery.update(cx, |gallery, cx| {
                    let cards = gallery.shelves[0].cards.as_mut().unwrap();
                    cx.notify();
                    std::mem::replace(&mut cards.as_mut().unwrap()[0].content, content)
                })
            })
        };
        let content = swap(None, cx);
        desk.search_themes("crim", cx);
        let card = format!("gallery-{OURS}/red");
        assert!(sees(&desk, "still-looking", cx) && !sees(&desk, &card, cx));
        assert!(!sees(&desk, "nothing-found", cx));
        swap(content, cx);
        assert!(!sees(&desk, "still-looking", cx) && sees(&desk, &card, cx));
    }

    /// The only test that needs a network.
    #[test]
    #[ignore = "asks GitHub"]
    fn the_real_repository_has_themes() {
        let gallery = Gallery::of_github();
        let themes = gallery.list(&Repository::ours()).unwrap();
        assert!(themes.iter().any(|theme| theme.folder == "default"));
        for theme in themes {
            let folder = gallery.download(&theme).unwrap();
            themes::draw(&folder, &Default::default()).unwrap();
        }
    }
}
