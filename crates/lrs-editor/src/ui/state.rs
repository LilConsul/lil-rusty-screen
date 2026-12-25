//! What the views share: the open theme and the values of the sensors.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};

use gpui_kit::{AsyncApp, Context, Entity, PathPromptOptions, SharedString, Task};
use lrs_control::{Config, Paths};
use lrs_sensors::collectors::fake::Fake;
use lrs_sensors::{Collector, Offer, Sensors, Snapshot, default_collectors, needs_gpu_watts};
use lrs_theme::{ElementKind, element_kinds, system_fonts};
use rust_i18n::t;

use crate::document::Document;
use crate::editing::Editing;
use crate::files::{self, Outside};
use crate::fonts::{self, Font};
use crate::images::{self, Fit, Imported};
use crate::label::{Label, label};
use crate::link::{Draft, Link, News, Order, Target};
use crate::settings::Settings;

/// How long the thread that waits for values may outlive the window.
const LOOK: Duration = Duration::from_secs(1);
const FILE: &str = "theme.toml";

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
}

struct Files {
    paths: Paths,
    settings: Settings,
    /// Of the theme on the disk, if it does not load. It is not tried again.
    refused: Option<String>,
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
        }
    }

    /// Where the settings are, and the theme that opens once it can be read.
    pub fn use_files(&mut self, paths: Paths) {
        let (settings, _) = Settings::load(&paths);
        self.files = Some(Files {
            paths,
            settings,
            refused: None,
        });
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

    pub fn news(&self) -> &News {
        &self.news
    }

    pub fn send(&self, order: Order) {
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

    /// Whether the theme is written now. One that the display shows as a draft becomes the theme
    /// in the settings, or an older one would take its place there.
    pub fn save(&mut self, cx: &mut Context<Self>) -> bool {
        cx.notify();
        let Ok(editing) = &mut self.theme else {
            return false;
        };
        let text = editing.document().text();
        let file = editing.folder().join(FILE);
        let written = std::fs::create_dir_all(editing.folder())
            .and_then(|()| files::replace(&file, text.as_bytes()));
        if let Err(error) = written {
            self.tell(format!("{}: {error}", file.display()), cx);
            return false;
        }
        editing.set_saved(text);
        self.notice = None;
        if self.news.sent.is_some() {
            match self.make_active() {
                Ok(()) => self.send(Order::ShowSaved),
                Err(error) => self.tell(error, cx),
            }
        }
        true
    }

    fn make_active(&mut self) -> Result<(), String> {
        let (Some(files), Ok(editing)) = (&mut self.files, &self.theme) else {
            return Ok(());
        };
        let name = editing.folder().file_name().and_then(|name| name.to_str());
        match name {
            Some(name) if files.paths.theme(name) == editing.folder() => {
                files.settings.set("theme", Some(name.into()))
            }
            _ => Ok(()),
        }
    }

    /// Looks whether another program changed the theme. Returns what only the user can decide.
    pub fn look_at_files(&mut self, cx: &mut Context<Self>) -> Option<String> {
        let files = self.files.as_mut()?;
        // A mistake in the settings is told when they are needed.
        let _ = files.settings.reload();
        let editing = match &mut self.theme {
            Ok(editing) => editing,
            Err(problem) => {
                match open_active(&files.paths) {
                    Err(new) if *problem == new => return None,
                    opened => self.theme = opened.map_err(SharedString::from),
                }
                cx.notify();
                return None;
            }
        };
        match files::outside(
            editing,
            std::fs::read_to_string(editing.folder().join(FILE)),
        ) {
            Outside::Unchanged => files.refused = None,
            Outside::Ask(text) => return Some(text),
            Outside::Gone => {
                editing.set_saved(String::new());
                self.tell(t!("files.gone"), cx);
            }
            Outside::Reload(text) if files.refused.as_ref() == Some(&text) => {}
            Outside::Reload(text) => self.reload(text, cx),
        }
        None
    }

    /// Takes the theme's file instead of the unsaved changes, which can be brought back.
    pub fn reload(&mut self, text: String, cx: &mut Context<Self>) {
        let result = self.edit(cx, |editing| editing.reload(text.clone()));
        let error = result.and_then(Result::err);
        if let Some(files) = &mut self.files {
            files.refused = error.is_some().then_some(text);
        }
        match error {
            Some(error) => self.tell(error.to_string(), cx),
            None => self.forget_notice(cx),
        }
    }

    /// Keeps the unsaved changes; the next save replaces `text` in the file.
    pub fn keep_mine(&mut self, text: String, cx: &mut Context<Self>) {
        self.edit(cx, |editing| editing.set_saved(text));
    }

    pub fn is_saved(&self) -> bool {
        self.editing().is_none_or(Editing::is_saved)
    }

    /// Call when the theme is closed, after saving it or not.
    pub fn close(&mut self) {
        if let Ok(editing) = &self.theme {
            let saved = Document::parse(editing.on_disk(), editing.kinds()).ok();
            self.imported.keep_used(saved.as_ref(), editing.folder());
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
    pub fn read_sensors(&mut self, ping: Option<String>, is_fake: bool, cx: &mut Context<Self>) {
        let mut options = lrs_sensors::Options::default();
        options.ping_target = ping;
        options.gpu_power_watts = self.needs_watts();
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
        let needs_watts = self.needs_watts();
        if let Some(readings) = &mut self.readings
            && readings.options.gpu_power_watts != needs_watts
        {
            readings.options.gpu_power_watts = needs_watts;
            let collectors = collectors(&readings.options, readings.is_fake);
            readings.sensors.update(collectors);
        }
        cx.notify();
        Some(result)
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
