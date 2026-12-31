//! What the views share: the open theme and the values of the sensors.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};

use gpui_kit::{AsyncApp, Context, Entity, PathPromptOptions, SharedString, Task};
use lrs_control::{Config, DisplayStatus, Paths};
use lrs_lcd::Model;
use lrs_sensors::collectors::fake::Fake;
use lrs_sensors::{Collector, Offer, Sensors, Snapshot, default_collectors, needs_gpu_watts};
use lrs_theme::{ElementKind, element_kinds, system_fonts};
use rust_i18n::t;
use toml_edit::{Array, Value};

use crate::monitor::label::{Label, label};
use crate::monitor::link::{Connection, Draft, Link, News, Order, Target};
use crate::storage::files::{self, Outside, Theirs};
use crate::storage::images::{self, Fit, Imported};
use crate::storage::settings::{Part, Settings};
use crate::storage::themes::{self, FILE};
use crate::system::fonts::{self, Font};
use crate::theme::document::Document;
use crate::theme::editing::Editing;

/// How long the thread that waits for values may outlive the window.
const LOOK: Duration = Duration::from_secs(1);
const COLLAPSED: &str = "editor.collapsed";

pub struct State {
    /// Or why it did not open.
    theme: Result<Editing, SharedString>,
    snapshot: Snapshot,
    offers: Vec<Offer>,
    readings: Option<Readings>,
    fonts: Arc<[Font]>,
    imported: Imported,
    /// What went wrong last, until the user closes it.
    notice: Option<SharedString>,
    files: Option<Files>,
    link: Option<Link>,
    news: News,
    #[cfg(test)]
    pub orders: std::cell::RefCell<Vec<Order>>,
}

struct Files {
    paths: Paths,
    settings: Settings,
    /// What is on the disk, if it did not load or the user did not decide. It is left alone until
    /// it changes, or until the user saves.
    put_off: Option<Theirs>,
}

struct Readings {
    sensors: Arc<Sensors>,
    options: lrs_sensors::Options,
    is_fake: bool,
}

/// The theme that the settings name.
pub fn open_active(paths: &Paths) -> Result<Editing, String> {
    paths
        .create()
        .map_err(|error| format!("{}: {error}", paths.root().display()))?;
    let name = load_config(paths)?.theme;
    open_theme(&paths.theme(&name), element_kinds())
}

pub fn load_config(paths: &Paths) -> Result<Config, String> {
    let models: Vec<_> = lrs_lcd::models().iter().map(|model| model.name).collect();
    let loaded = Config::load(&paths.config(), &models).map_err(|error| error.to_string())?;
    Ok(loaded.config)
}

pub fn open_theme(folder: &Path, kinds: &'static [ElementKind]) -> Result<Editing, String> {
    let file = folder.join(FILE);
    let text =
        std::fs::read_to_string(&file).map_err(|error| format!("{}: {error}", file.display()))?;
    Editing::open(folder.to_owned(), &text, kinds).map_err(|error| error.to_string())
}

impl State {
    pub fn new(theme: Result<Editing, String>) -> Self {
        Self {
            theme: theme.map_err(SharedString::from),
            snapshot: Snapshot::default(),
            offers: Vec::new(),
            readings: None,
            fonts: Arc::default(),
            imported: Imported::default(),
            notice: None,
            files: None,
            link: None,
            news: News::default(),
            #[cfg(test)]
            orders: Default::default(),
        }
    }

    /// Where the settings are, and the theme that opens once it can be read.
    pub fn use_files(&mut self, paths: Paths) {
        let settings = Settings::load(&paths);
        rust_i18n::set_locale(&settings.language());
        self.files = Some(Files {
            paths,
            settings,
            put_off: None,
        });
    }

    pub fn paths(&self) -> Option<&Paths> {
        self.files.as_ref().map(|files| &files.paths)
    }

    pub fn config(&self) -> Option<&Config> {
        self.files.as_ref().map(|files| files.settings.config())
    }

    /// Changes `config.toml`, which the monitor notices by itself.
    pub fn set_config(
        &mut self,
        key: &str,
        value: Option<Value>,
        cx: &mut Context<Self>,
    ) -> Result<(), String> {
        let Some(files) = &mut self.files else {
            return Ok(());
        };
        let result = files.settings.set(key, value);
        self.follow_settings(cx);
        result
    }

    pub fn is_collapsed(&self, part: &Part) -> bool {
        let settings = self.settings();
        settings.is_some_and(|settings| settings.collapsed().iter().any(|known| known.is(part)))
    }

    /// Keeps it in `config.toml`, or tells why that is not possible.
    pub fn set_collapsed(&mut self, part: &Part, is_collapsed: bool, cx: &mut Context<Self>) {
        let settings = self.settings();
        let mut parts = settings.map_or_else(Vec::new, |settings| settings.collapsed().to_vec());
        parts.retain(|known| !known.is(part));
        if is_collapsed {
            parts.push(part.clone());
        }
        let names: Array = parts.iter().map(Part::to_string).collect();
        let names = (!names.is_empty()).then(|| names.into());
        if let Err(problem) = self.set_config(COLLAPSED, names, cx) {
            self.tell(problem, cx);
        }
    }

    pub fn settings(&self) -> Option<&Settings> {
        self.files.as_ref().map(|files| &files.settings)
    }

    /// Applies what concerns the editor itself.
    fn follow_settings(&mut self, cx: &mut Context<Self>) {
        self.follow_options();
        let language = self.settings().map(Settings::language);
        if let Some(language) = language
            && *rust_i18n::locale() != *language
        {
            rust_i18n::set_locale(&language);
            cx.refresh_windows();
        }
        cx.notify();
    }

    /// The folder's name of the open theme.
    pub fn open_folder(&self) -> Option<&str> {
        let folder = self.editing()?.folder();
        let name = folder.file_name()?.to_str()?;
        (self.paths()?.theme(name) == folder).then_some(name)
    }

    /// Opens another theme instead of the current one, whose unsaved changes are gone. If it does
    /// not load, nothing changes.
    pub fn open(&mut self, folder: &str, cx: &mut Context<Self>) -> bool {
        let Some(files) = &self.files else {
            return false;
        };
        match open_theme(&files.paths.theme(folder), element_kinds()) {
            Ok(theme) => {
                self.replace(Ok(theme), cx);
                true
            }
            Err(problem) => {
                self.tell(problem, cx);
                false
            }
        }
    }

    /// Opens the theme in the settings, or shows why it does not load.
    pub fn open_active(&mut self, cx: &mut Context<Self>) {
        if let Some(files) = &self.files {
            let theme = open_active(&files.paths);
            self.replace(theme.map_err(SharedString::from), cx);
        }
    }

    fn replace(&mut self, theme: Result<Editing, SharedString>, cx: &mut Context<Self>) {
        self.close();
        self.end_draft();
        self.theme = theme;
        self.imported = Imported::default();
        self.notice = None;
        if let Some(files) = &mut self.files {
            files.put_off = None;
        }
        if let Ok(editing) = &mut self.theme {
            editing.set_values(self.snapshot.clone(), Instant::now());
        }
        self.follow_options();
        self.read_fonts(cx);
        cx.notify();
    }

    /// The display goes back to the theme in the settings.
    fn end_draft(&self) {
        if self.news.sent.is_some() {
            self.send(Order::ShowSaved);
        }
    }

    /// Makes the theme the one that the display shows.
    pub fn use_theme(&mut self, folder: &str, cx: &mut Context<Self>) {
        if let Err(problem) = self.set_config("theme", Some(folder.into()), cx) {
            return self.tell(problem, cx);
        }
        self.end_draft();
        if matches!(
            self.news.connection,
            Connection::NotRunning | Connection::Failed(_)
        ) {
            self.send(Order::Start);
        }
    }

    /// Changes the name inside the theme; unsaved changes of the open one stay unsaved.
    pub fn rename_theme(&mut self, folder: &str, name: &str, cx: &mut Context<Self>) {
        let Some(paths) = self.paths() else { return };
        let path = paths.theme(folder);
        let is_open = self.open_folder() == Some(folder);
        let before = std::fs::read_to_string(path.join(FILE));
        match themes::rename(&path, name) {
            Ok(text) if is_open => {
                let is_ours = self.edit(cx, |editing| {
                    let _ = editing.change(None, |document| document.set_head("name", name.into()));
                    let is_ours = before.is_ok_and(|before| before == editing.on_disk());
                    if is_ours {
                        editing.set_saved(text.clone());
                    }
                    is_ours
                });
                // What another program wrote before still waits for the user's decision.
                if is_ours == Some(false) {
                    self.put_off(Ok(text));
                }
            }
            Ok(_) => cx.notify(),
            Err(problem) => self.tell(problem, cx),
        }
    }

    /// The model of the display that is connected now.
    pub fn connected_model(&self) -> Option<&'static Model> {
        let Connection::Connected(status) = &self.news.connection else {
            return None;
        };
        let DisplayStatus::Connected { model, .. } = &status.display else {
            return None;
        };
        lrs_lcd::models().iter().find(|known| known.name == model)
    }

    /// Talks to the monitor from now on.
    pub fn connect(&mut self, target: Target, cx: &mut Context<Self>) {
        let (sender, news) = async_channel::unbounded();
        self.link = Some(Link::start(target, move |news| {
            let _ = sender.try_send(news);
        }));
        cx.spawn(async move |state, cx| {
            while let Ok(news) = news.recv().await {
                let updated = state.update(cx, |state, cx| {
                    state.news = news;
                    cx.notify();
                });
                if updated.is_err() {
                    break;
                }
            }
        })
        .detach();
    }

    #[cfg(test)]
    pub fn set_news(&mut self, news: News, cx: &mut Context<Self>) {
        self.news = news;
        cx.notify();
    }

    pub fn news(&self) -> &News {
        &self.news
    }

    pub fn send(&self, order: Order) {
        #[cfg(test)]
        self.orders.borrow_mut().push(order.clone());
        if let Some(link) = &self.link {
            link.send(order);
        }
    }

    pub fn show_on_display(&self) {
        if let Some(editing) = self.editing() {
            self.send(Order::Show(Draft {
                text: editing.document().text(),
                folder: editing.folder().to_owned(),
            }));
        }
    }

    pub fn label(&self) -> Label {
        let Some(editing) = self.editing() else {
            return label(&self.news, "", true);
        };
        let is_active = self.files.as_ref().is_some_and(|files| {
            files.paths.theme(&files.settings.config().theme) == editing.folder()
        });
        let text = editing.document().text();
        label(&self.news, &text, is_active && editing.is_saved())
    }

    pub fn notice(&self) -> Option<&SharedString> {
        self.notice.as_ref()
    }

    /// Shows what went wrong.
    pub fn tell(&mut self, notice: impl Into<SharedString>, cx: &mut Context<Self>) {
        self.notice = Some(notice.into());
        cx.notify();
    }

    pub fn forget_notice(&mut self, cx: &mut Context<Self>) {
        self.notice = None;
        cx.notify();
    }

    /// Whether everything is written now. A theme that the display shows as a draft becomes the theme
    /// in the settings, or an older one would take its place there.
    pub fn save(&mut self, cx: &mut Context<Self>) -> bool {
        cx.notify();
        let Ok(editing) = &mut self.theme else {
            return false;
        };
        let text = editing.document().text();
        let file = editing.folder().join(FILE);
        let written = std::fs::create_dir_all(editing.folder())
            .and_then(|()| lrs_control::replace_file(&file, text.as_bytes()));
        if let Err(error) = written {
            self.tell(format!("{}: {error}", file.display()), cx);
            return false;
        }
        editing.set_saved(text);
        self.notice = None;
        if self.news.sent.is_some() {
            match self.make_active() {
                Ok(()) => self.send(Order::ShowSaved),
                Err(error) => {
                    self.tell(error, cx);
                    return false;
                }
            }
        }
        true
    }

    fn make_active(&mut self) -> Result<(), String> {
        let Some(name) = self.open_folder().map(Value::from) else {
            return Ok(());
        };
        match &mut self.files {
            Some(files) => files.settings.set("theme", Some(name)),
            None => Ok(()),
        }
    }

    /// Looks whether another program changed the settings.
    pub fn look_at_settings(&mut self, cx: &mut Context<Self>) {
        if let Some(files) = &mut self.files
            && files.settings.reload()
        {
            self.follow_settings(cx);
        }
    }

    /// Looks whether another program changed the theme. Returns what only the user can decide.
    pub fn look_at_files(&mut self, is_saving: bool, cx: &mut Context<Self>) -> Option<Theirs> {
        self.look_at_settings(cx);
        let files = self.files.as_mut()?;
        let editing = match &mut self.theme {
            Ok(editing) => editing,
            Err(problem) => {
                let opened = open_active(&files.paths);
                if opened.as_ref().err() != Some(&problem.to_string()) {
                    self.replace(opened.map_err(SharedString::from), cx);
                }
                return None;
            }
        };
        match files::outside(
            editing,
            std::fs::read_to_string(editing.folder().join(FILE)),
        ) {
            Outside::Unchanged => files.put_off = None,
            Outside::Ask(theirs) if !is_saving && files.put_off.as_ref() == Some(&theirs) => {}
            Outside::Ask(theirs) => return Some(theirs),
            Outside::Gone => {
                editing.set_saved(String::new());
                self.tell(t!("files.gone"), cx);
            }
            Outside::Reload(text) if files.put_off == Some(Ok(text.clone())) => {}
            Outside::Reload(text) => self.reload(Ok(text), cx),
        }
        None
    }

    /// Takes the theme's file instead of the unsaved changes, which can be brought back.
    pub fn reload(&mut self, theirs: Theirs, cx: &mut Context<Self>) {
        let result = theirs.clone().and_then(|text| {
            let result = self.edit(cx, |editing| editing.reload(text));
            result.unwrap_or(Ok(())).map_err(|error| error.to_string())
        });
        match result {
            Ok(()) => self.forget_notice(cx),
            Err(problem) => {
                self.put_off(theirs);
                self.tell(problem, cx);
            }
        }
    }

    /// Keeps the unsaved changes; the next save replaces `theirs` in the file.
    pub fn keep_mine(&mut self, theirs: Theirs, cx: &mut Context<Self>) {
        match theirs {
            Ok(text) => {
                self.edit(cx, |editing| editing.set_saved(text));
            }
            // Without a text to compare with, saving asks again.
            Err(_) => self.put_off(theirs),
        }
    }

    /// Asks about `theirs` again only when the user saves.
    pub fn put_off(&mut self, theirs: Theirs) {
        if let Some(files) = &mut self.files {
            files.put_off = Some(theirs);
        }
    }

    pub fn is_saved(&self) -> bool {
        self.editing().is_none_or(Editing::is_saved)
    }

    /// Call when the theme is closed, after saving it or not.
    pub fn close(&mut self) {
        if let Ok(editing) = &self.theme {
            // A broken file may use any of the copies.
            if let Ok(saved) = Document::parse(editing.on_disk(), editing.kinds()) {
                self.imported.keep_used(&saved, editing.folder());
            }
        }
    }

    /// Brings a picture into the theme's folder and returns its name there.
    pub fn import(
        &mut self,
        source: PathBuf,
        fit: Fit,
        cx: &mut Context<Self>,
    ) -> Task<Option<String>> {
        let Some(editing) = self.editing() else {
            return Task::ready(None);
        };
        let folder = editing.folder().to_owned();
        let importing = cx.background_executor().spawn({
            let folder = folder.clone();
            async move { images::import(&source, &folder, fit) }
        });
        cx.spawn(async move |state, cx| {
            let imported = importing.await;
            state
                .update(cx, |state, cx| match imported {
                    // Another theme was opened meanwhile.
                    Ok(picture)
                        if state.editing().map(Editing::folder) != Some(folder.as_path()) =>
                    {
                        if picture.is_copy {
                            let _ = std::fs::remove_file(folder.join(&picture.name));
                        }
                        None
                    }
                    Ok(picture) => {
                        if picture.is_copy {
                            state.imported.add(folder.join(&picture.name));
                        }
                        Some(picture.name)
                    }
                    Err(error) => {
                        state.tell(error, cx);
                        None
                    }
                })
                .ok()?
        })
    }

    /// Reads the sensors from now on.
    pub fn read_sensors(&mut self, is_fake: bool, cx: &mut Context<Self>) {
        let mut options = lrs_sensors::Options::default();
        self.choose_options(&mut options);
        let sensors = Arc::new(Sensors::start(collectors(&options, is_fake)));
        let (sender, changed) = async_channel::bounded(1);
        let waiting = Arc::clone(&sensors);
        std::thread::spawn(move || {
            let mut seen = 0;
            while !sender.is_closed() {
                let now = waiting.wait(seen, Some(LOOK));
                if now != seen {
                    // A full channel means that the window has not looked yet.
                    let _ = sender.try_send(());
                }
                seen = now;
            }
        });
        cx.spawn(async move |state, cx| {
            while changed.recv().await.is_ok() {
                let updated = state.update(cx, |state, cx| {
                    let sensors = state.readings.as_ref().map(|readings| &readings.sensors);
                    let values = sensors.map(|sensors| (sensors.snapshot(), sensors.offers()));
                    if let Some((snapshot, offers)) = values {
                        state.set_values(snapshot, offers, cx);
                    }
                });
                if updated.is_err() {
                    break;
                }
            }
        })
        .detach();
        self.readings = Some(Readings {
            sensors,
            options,
            is_fake,
        });
    }

    /// Reads the names of all fonts, once and in the background.
    pub fn read_fonts(&mut self, cx: &mut Context<Self>) {
        let Some(editing) = self.editing() else {
            return;
        };
        let folder = editing.folder().to_owned();
        let reading = cx
            .background_executor()
            .spawn(async move { fonts::list(&[&folder, &system_fonts()]) });
        cx.spawn(async move |state, cx| {
            let fonts = reading.await;
            let _ = state.update(cx, |state, _| state.fonts = fonts.into());
        })
        .detach();
    }

    pub fn fonts(&self) -> &[Font] {
        &self.fonts
    }

    pub fn set_values(&mut self, snapshot: Snapshot, offers: Vec<Offer>, cx: &mut Context<Self>) {
        if let Ok(editing) = &mut self.theme {
            editing.set_values(snapshot.clone(), Instant::now());
        }
        self.snapshot = snapshot;
        self.offers = offers;
        cx.notify();
    }

    pub fn editing(&self) -> Option<&Editing> {
        self.theme.as_ref().ok()
    }

    pub fn problem(&self) -> Option<&SharedString> {
        self.theme.as_ref().err()
    }

    /// Every change of the theme or the selection goes through here.
    pub fn edit<T>(
        &mut self,
        cx: &mut Context<Self>,
        edit: impl FnOnce(&mut Editing) -> T,
    ) -> Option<T> {
        let result = edit(self.theme.as_mut().ok()?);
        self.follow_options();
        cx.notify();
        Some(result)
    }

    /// Reads the sensors that the settings and the open theme need now.
    fn follow_options(&mut self) {
        let Some(mut readings) = self.readings.take() else {
            return;
        };
        let old = (
            readings.options.gpu_power_watts,
            readings.options.ping_target.clone(),
        );
        self.choose_options(&mut readings.options);
        let options = &readings.options;
        if (options.gpu_power_watts, &options.ping_target) != (old.0, &old.1) {
            let collectors = collectors(options, readings.is_fake);
            readings.sensors.update(collectors);
        }
        self.readings = Some(readings);
    }

    /// The costly sensors only while the theme shows them.
    fn choose_options(&self, options: &mut lrs_sensors::Options) {
        options.gpu_power_watts = self.needs_watts();
        options.ping_target = self.config().and_then(|config| config.ping.clone());
    }

    /// Draws the animation. The views that call this draw the result themselves.
    pub fn render(&mut self, now: Instant) {
        if let Ok(editing) = &mut self.theme {
            editing.render(now);
        }
    }

    pub fn snapshot(&self) -> &Snapshot {
        &self.snapshot
    }

    pub fn offers(&self) -> &[Offer] {
        &self.offers
    }

    fn needs_watts(&self) -> bool {
        self.editing()
            .is_some_and(|editing| needs_gpu_watts(editing.scene().sensors()))
    }
}

/// `None` if the user cancels, or if the picture cannot be used.
pub async fn ask_for_picture(state: &Entity<State>, fit: Fit, cx: &mut AsyncApp) -> Option<String> {
    let asked = cx.update(|cx| {
        cx.prompt_for_paths(PathPromptOptions {
            files: true,
            directories: false,
            multiple: false,
            prompt: None,
        })
    });
    let source = asked.await.ok()?.ok()??.pop()?;
    let imported = state.update(cx, |state, cx| state.import(source, fit, cx));
    imported.await
}

fn collectors(options: &lrs_sensors::Options, is_fake: bool) -> Vec<Box<dyn Collector>> {
    if is_fake {
        vec![Box::new(Fake::new())]
    } else {
        default_collectors(options)
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use std::fs;

    use gpui_kit::test::TestWindowExt;
    use gpui_kit::{
        AppContext, ElementId, ExternalPaths, FileDropEvent, InputEvent, TestAppContext,
        VisualTestContext,
    };

    use super::*;
    use crate::monitor::link::{Answer, Sent};
    use crate::tests::{Folder, theme_text};
    use crate::ui::window::tests::{BOX, Rig};

    /// The window on real files: a theme "a" in the settings, open or not.
    pub struct Desk {
        folder: Folder,
        pub paths: Paths,
        pub rig: Rig,
    }

    impl Desk {
        pub async fn open(test: &str, cx: &mut TestAppContext) -> Self {
            Self::with(test, "a", &theme_text(BOX), cx).await
        }

        pub async fn with(test: &str, theme: &str, text: &str, cx: &mut TestAppContext) -> Self {
            let folder = Folder::new(test);
            let paths = Paths::at(folder.path());
            for name in ["a", "b"] {
                fs::create_dir_all(paths.theme(name)).unwrap();
                fs::write(paths.theme(name).join(FILE), text).unwrap();
            }
            fs::write(paths.config(), "theme = \"a\"\n").unwrap();
            let opened = open_theme(&paths.theme(theme), element_kinds());
            let rig = Rig::with(opened, cx).await;
            let desk = Self { folder, paths, rig };
            desk.state(cx, |state, _| state.use_files(desk.paths.clone()));
            desk
        }

        pub fn state<T>(
            &self,
            cx: &mut TestAppContext,
            act: impl FnOnce(&mut State, &mut Context<State>) -> T,
        ) -> T {
            self.rig.act(cx, |view, _, cx| {
                let state = view.read(cx).state().clone();
                state.update(cx, act)
            })
        }

        pub fn rename(&self, name: &'static str, cx: &mut TestAppContext) {
            self.rig.edit(cx, |editing| {
                editing
                    .change(None, |document| document.set_head("name", name.into()))
                    .unwrap();
            });
        }

        pub fn look(&self, cx: &mut TestAppContext) {
            self.rig.act(cx, |view, window, cx| {
                view.update(cx, |view, cx| view.look(window, cx));
            });
        }

        pub fn click(&self, id: impl Into<ElementId>, cx: &mut TestAppContext) {
            let id = id.into();
            self.rig.act(cx, |_, window, cx| window.click(id, cx));
        }

        /// Types into the search of the page *Themes*.
        pub fn search_themes(&self, text: &str, cx: &mut TestAppContext) {
            self.click("search-themes", cx);
            self.rig.act(cx, |_, window, cx| {
                window.press("ctrl-a", cx);
                window.input(text, cx);
            });
            cx.run_until_parked();
        }

        pub fn has_notice(&self, cx: &mut TestAppContext) -> bool {
            let is_told = self.state(cx, |state, _| state.notice.is_some());
            let is_seen = self
                .rig
                .act(cx, |_, window, _| window.try_find("notice").is_some());
            assert_eq!(is_told, is_seen);
            is_told
        }

        pub fn file(&self) -> PathBuf {
            self.paths.theme("a").join(FILE)
        }

        pub fn on_disk(&self) -> String {
            fs::read_to_string(self.file()).unwrap()
        }

        /// Whether the window closed at once.
        fn close(&self, cx: &mut TestAppContext) -> bool {
            VisualTestContext::from_window(self.rig.window, cx).simulate_close()
        }

        fn is_open(&self, cx: &mut TestAppContext) -> bool {
            cx.update_window(self.rig.window, |_, _, _| {}).is_ok()
        }

        /// A file outside the theme.
        fn picture(&self, side: u32) -> PathBuf {
            let file = self.folder.path().join("photo.png");
            image::RgbImage::new(side, side).save(&file).unwrap();
            file
        }
    }

    fn named(name: &str) -> String {
        theme_text(BOX).replace("Test", name)
    }

    #[gpui_kit::test]
    async fn collapsing_is_kept_in_the_config(cx: &mut TestAppContext) {
        let desk = Desk::open("collapsing", cx).await;
        let config = || fs::read_to_string(desk.paths.config()).unwrap();
        let of = |name: &str| Part::parse(name).unwrap();
        desk.state(cx, |state, cx| {
            state.set_collapsed(&Part::Mine, true, cx);
            state.set_collapsed(&of("a/b"), true, cx);
            assert!(state.is_collapsed(&Part::Mine) && state.is_collapsed(&of("A/b")));
        });
        let text = config();
        assert!(text.contains("collapsed = [\"mine\", \"a/b\"]"), "{text}");
        let again = Settings::load(&desk.paths);
        assert_eq!(again.collapsed(), [Part::Mine, of("a/b")]);
        desk.state(cx, |state, cx| state.set_collapsed(&of("A/B"), false, cx));
        assert!(config().contains("collapsed = [\"mine\"]"));
        desk.state(cx, |state, cx| state.set_collapsed(&Part::Mine, false, cx));
        assert!(!config().contains("collapsed"));
    }

    #[gpui_kit::test]
    async fn closing_with_changes_asks(cx: &mut TestAppContext) {
        for (answer, is_open, name) in [
            ("Cancel", true, "Test"),
            ("Don't save", false, "Test"),
            ("Save", false, "Mine"),
        ] {
            let desk = Desk::open("closing", cx).await;
            let copy = desk.paths.theme("a").join("copy.png");
            fs::write(&copy, "").unwrap();
            desk.state(cx, |state, _| state.imported.add(copy.clone()));
            desk.rename("Mine", cx);
            assert!(!desk.close(cx));
            cx.simulate_prompt_answer(answer);
            cx.run_until_parked();
            assert_eq!(desk.is_open(cx), is_open, "{answer}");
            assert_eq!(desk.on_disk(), named(name), "{answer}");
            assert_eq!(copy.exists(), is_open, "nothing uses the copy");
        }
        let desk = Desk::open("closing", cx).await;
        assert!(desk.close(cx));
        assert!(!cx.has_pending_prompt());
    }

    #[gpui_kit::test]
    async fn a_failed_save_loses_nothing(cx: &mut TestAppContext) {
        let desk = Desk::open("failed-save", cx).await;
        desk.rename("Mine", cx);
        // A folder in the place of the file cannot be replaced.
        fs::remove_file(desk.file()).unwrap();
        fs::create_dir(desk.file()).unwrap();
        desk.click("save", cx);
        assert!(desk.has_notice(cx));
        assert!(!desk.state(cx, |state, _| state.is_saved()));
        assert_eq!(desk.rig.text(cx), named("Mine"));
        fs::remove_dir(desk.file()).unwrap();
        desk.rig.act(cx, |_, window, cx| window.press("ctrl-s", cx));
        assert_eq!(desk.on_disk(), named("Mine"));
        assert!(!desk.has_notice(cx));
    }

    #[gpui_kit::test]
    async fn a_deleted_theme_can_be_saved_again(cx: &mut TestAppContext) {
        let desk = Desk::open("deleted", cx).await;
        fs::remove_dir_all(desk.paths.theme("a")).unwrap();
        desk.look(cx);
        assert!(desk.has_notice(cx));
        desk.look(cx);
        desk.click("save", cx);
        assert_eq!(desk.on_disk(), theme_text(BOX));
        assert!(!desk.has_notice(cx));
    }

    #[gpui_kit::test]
    async fn changes_from_outside_arrive(cx: &mut TestAppContext) {
        let desk = Desk::open("outside", cx).await;
        fs::write(desk.file(), named("Theirs")).unwrap();
        desk.look(cx);
        assert_eq!(desk.rig.text(cx), named("Theirs"));
        assert!(!cx.has_pending_prompt());
        // Half written: told once, and the picture stays.
        fs::write(desk.file(), "name = ").unwrap();
        desk.look(cx);
        assert!(desk.has_notice(cx));
        desk.click("close-notice", cx);
        desk.look(cx);
        assert!(!desk.has_notice(cx));
        fs::write(desk.file(), named("Repaired")).unwrap();
        desk.look(cx);
        assert_eq!(desk.rig.text(cx), named("Repaired"));

        // With unsaved changes only the user can decide.
        for (mine, answer, name) in [
            ("Mine", "Keep my version", "Mine"),
            ("Changed", "Load the file", "Theirs"),
        ] {
            desk.rename(mine, cx);
            fs::write(desk.file(), named("Theirs")).unwrap();
            desk.look(cx);
            cx.simulate_prompt_answer(answer);
            cx.run_until_parked();
            assert_eq!(desk.rig.text(cx), named(name));
            desk.look(cx);
            assert!(!cx.has_pending_prompt());
            assert_eq!(desk.on_disk(), named("Theirs"));
            desk.click("save", cx);
            assert_eq!(desk.on_disk(), named(name));
        }
    }

    #[gpui_kit::test]
    async fn saving_asks_before_it_replaces_other_changes(cx: &mut TestAppContext) {
        let desk = Desk::open("replacing", cx).await;
        desk.rename("Mine", cx);
        fs::write(desk.file(), named("Theirs")).unwrap();
        desk.click("save", cx);
        assert_eq!(desk.on_disk(), named("Theirs"));
        cx.simulate_prompt_answer("Keep my version");
        cx.run_until_parked();
        assert_eq!(desk.on_disk(), named("Mine"));
    }

    #[gpui_kit::test]
    async fn a_dismissed_question_replaces_nothing(cx: &mut TestAppContext) {
        let desk = Desk::open("dismissed", cx).await;
        desk.rename("Mine", cx);
        fs::write(desk.file(), named("Theirs")).unwrap();
        for _ in 0..2 {
            desk.click("save", cx);
            cx.simulate_prompt_answer("Cancel");
            cx.run_until_parked();
            assert_eq!(desk.on_disk(), named("Theirs"));
            assert_eq!(desk.rig.text(cx), named("Mine"));
            // Asked again only when saving.
            desk.look(cx);
            assert!(!cx.has_pending_prompt());
        }
        fs::write(desk.file(), named("Newer")).unwrap();
        desk.look(cx);
        assert!(cx.has_pending_prompt());
    }

    #[gpui_kit::test]
    async fn a_file_that_does_not_load_is_asked_about_once(cx: &mut TestAppContext) {
        let desk = Desk::open("broken", cx).await;
        desk.rename("Mine", cx);
        fs::write(desk.file(), "name = ").unwrap();
        desk.look(cx);
        cx.simulate_prompt_answer("Load the file");
        cx.run_until_parked();
        assert!(desk.has_notice(cx));
        assert_eq!(desk.rig.text(cx), named("Mine"));
        desk.look(cx);
        assert!(!cx.has_pending_prompt());
    }

    #[gpui_kit::test]
    async fn a_file_in_another_encoding_is_not_replaced_unasked(cx: &mut TestAppContext) {
        let desk = Desk::open("encoding", cx).await;
        let theirs = b"name = \"\xcf\xf0\"\n";
        desk.rename("Mine", cx);
        fs::write(desk.file(), theirs).unwrap();
        desk.click("save", cx);
        assert_eq!(fs::read(desk.file()).unwrap(), theirs);
        cx.simulate_prompt_answer("Load the file");
        cx.run_until_parked();
        assert!(desk.has_notice(cx));
        assert_eq!(desk.rig.text(cx), named("Mine"));
        desk.click("save", cx);
        cx.simulate_prompt_answer("Keep my version");
        cx.run_until_parked();
        assert_eq!(desk.on_disk(), named("Mine"));
    }

    #[gpui_kit::test]
    async fn copies_stay_beside_a_file_that_nobody_can_read(cx: &mut TestAppContext) {
        let desk = Desk::open("copies", cx).await;
        let copy = desk.paths.theme("a").join("copy.png");
        fs::write(&copy, "").unwrap();
        desk.state(cx, |state, _| state.imported.add(copy.clone()));
        desk.rename("Mine", cx);
        fs::write(desk.file(), "file = \"copy.png\" and a mistake").unwrap();
        desk.look(cx);
        cx.simulate_prompt_answer("Keep my version");
        cx.run_until_parked();
        assert!(!desk.close(cx));
        cx.simulate_prompt_answer("Don't save");
        cx.run_until_parked();
        assert!(copy.exists());
    }

    #[gpui_kit::test]
    async fn a_picture_for_a_removed_element_is_dropped(cx: &mut TestAppContext) {
        let desk = Desk::open("removed", cx).await;
        let photo = desk.picture(50);
        desk.click("kind-image", cx);
        cx.simulate_path_prompt_response(|_| Some(vec![photo.clone()]));
        cx.run_until_parked();
        let other = desk.folder.path().join("other.png");
        fs::copy(&photo, &other).unwrap();
        desk.click("path-file", cx);
        cx.simulate_path_prompt_response(|_| Some(vec![other]));
        // Before the picture is there.
        desk.rig.edit(cx, |editing| {
            editing.remove_selected();
        });
        assert_eq!(desk.rig.text(cx), theme_text(BOX));
    }

    #[gpui_kit::test]
    async fn saving_a_shown_draft_makes_it_the_active_theme(cx: &mut TestAppContext) {
        let desk = Desk::with("active", "b", &theme_text(BOX), cx).await;
        let config = || fs::read_to_string(desk.paths.config()).unwrap();
        desk.rename("One", cx);
        desk.click("save", cx);
        assert_eq!(config(), "theme = \"a\"\n", "nothing was shown");
        desk.rename("Two", cx);
        desk.state(cx, |state, _| {
            state.news.sent = Some(Sent {
                text: String::new(),
                answer: Answer::Number(1),
            });
        });
        desk.click("save", cx);
        assert_eq!(config(), "theme = \"b\"\n");
        assert_eq!(desk.on_disk(), named("Test"), "another theme");
    }

    #[gpui_kit::test]
    async fn a_broken_theme_opens_once_it_is_repaired(cx: &mut TestAppContext) {
        let desk = Desk::with("repaired", "a", "name = ", cx).await;
        desk.look(cx);
        assert!(desk.state(cx, |state, _| state.problem().is_some()));
        fs::write(desk.file(), named("Good")).unwrap();
        desk.look(cx);
        assert_eq!(desk.rig.text(cx), named("Good"));
    }

    #[gpui_kit::test]
    async fn an_element_with_a_picture_asks_for_it(cx: &mut TestAppContext) {
        let desk = Desk::open("picture", cx).await;
        let photo = desk.picture(50);
        let count = |cx: &mut TestAppContext| desk.rig.read(cx, |e| e.document().len());
        desk.click("kind-image", cx);
        cx.simulate_path_prompt_response(|_| None);
        cx.run_until_parked();
        assert_eq!(count(cx), 1);

        desk.click("kind-image", cx);
        cx.simulate_path_prompt_response(|_| Some(vec![photo.clone()]));
        cx.run_until_parked();
        assert_eq!(count(cx), 2);
        assert!(desk.rig.text(cx).contains("path = \"photo.png\""));
        assert_eq!(desk.rig.at(1, cx), [160 - 25, 240 - 25]);
        assert!(desk.paths.theme("a").join("photo.png").exists());

        fs::write(&photo, "no picture").unwrap();
        desk.click("kind-image", cx);
        cx.simulate_path_prompt_response(|_| Some(vec![photo.clone()]));
        cx.run_until_parked();
        assert_eq!(count(cx), 2);
        assert!(desk.has_notice(cx));
    }

    #[gpui_kit::test]
    async fn dropped_files_become_elements(cx: &mut TestAppContext) {
        let desk = Desk::open("dropped", cx).await;
        let photo = desk.picture(40);
        let position = desk.rig.on_screen([100.0, 200.0], cx);
        desk.rig.act(cx, |_, window, cx| {
            let paths = ExternalPaths([photo].into_iter().collect());
            for event in [
                FileDropEvent::Entered { position, paths },
                FileDropEvent::Pending { position },
                FileDropEvent::Submit { position },
            ] {
                window.dispatch_event(event.to_platform_input(), cx);
                window.render_frame(cx);
            }
        });
        cx.run_until_parked();
        assert_eq!(desk.rig.at(1, cx), [80, 180]);
    }

    #[gpui_kit::test]
    async fn a_background_can_be_a_picture(cx: &mut TestAppContext) {
        let desk = Desk::open("background", cx).await;
        let photo = desk.picture(500);
        desk.click("background-file", cx);
        cx.simulate_path_prompt_response(|_| Some(vec![photo]));
        cx.run_until_parked();
        assert!(desk.rig.text(cx).contains("background = \"photo.png\""));
        let file = desk.paths.theme("a").join("photo.png");
        assert_eq!(image::image_dimensions(file).unwrap(), (320, 480));
    }
}
