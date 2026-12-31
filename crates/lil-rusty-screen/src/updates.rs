//! When the monitor looks for a new version, and what it tells the user.

use std::path::PathBuf;
use std::sync::{Arc, Mutex, MutexGuard, OnceLock, PoisonError};
use std::thread::{self, JoinHandle};
use std::time::{Duration, SystemTime};

use lrs_control::{EDITOR_MUTEX, Paths, has_mutex};
use lrs_update::{Known, PAGE, Started, Version};

use crate::errand::{Errand, Outcome, can_update};
use crate::{log, tray};

/// Windows has more important things to do when it starts.
pub const FIRST_LOOK: Duration = Duration::from_secs(2 * 60);
pub const LOOK: Duration = Duration::from_secs(60 * 60);

static UPDATES: OnceLock<Arc<Updates>> = OnceLock::new();

/// What the item in the menu says.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Item {
    Check,
    Checking,
    Update(Version),
    /// The page of the release, because this program cannot replace itself.
    Get(Version),
    Downloading(Version),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Notice {
    pub text: String,
    /// What a click on it opens.
    pub click: Target,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Target {
    Editor,
    Page(String),
    Nothing,
}

/// The world outside, so that tests start no programs.
pub trait Desktop: Send + Sync {
    fn send(&self, errand: Errand) -> Outcome;
    /// Whether Windows took it.
    fn tell(&self, notice: &Notice) -> bool;
    fn open(&self, target: &Target);
    fn has_editor(&self) -> bool;
    fn is_editor_open(&self) -> bool;
}

pub struct Updates {
    file: PathBuf,
    ours: Version,
    can_install: bool,
    desktop: Box<dyn Desktop>,
    state: Mutex<State>,
}

struct State {
    /// The user's setting.
    is_on: bool,
    running: Option<Errand>,
    /// The user waits for the answer of the check.
    is_asked: bool,
}

struct Windows;

impl Desktop for Windows {
    fn send(&self, errand: Errand) -> Outcome {
        errand.send()
    }

    fn tell(&self, notice: &Notice) -> bool {
        tray::tell(notice)
    }

    fn open(&self, target: &Target) {
        tray::open(target);
    }

    fn has_editor(&self) -> bool {
        tray::has_editor()
    }

    fn is_editor_open(&self) -> bool {
        has_mutex(EDITOR_MUTEX)
    }
}

/// Call it once, before the settings are read.
pub fn start(paths: &Paths) {
    let updates = Updates::new(paths.updates(), Version::ours(), can_update(paths), Windows);
    let _ = UPDATES.set(Arc::new(updates));
}

/// `None` in the console tool.
pub fn get() -> Option<&'static Arc<Updates>> {
    UPDATES.get()
}

impl Updates {
    fn new(
        file: PathBuf,
        ours: Version,
        can_install: bool,
        desktop: impl Desktop + 'static,
    ) -> Self {
        Self {
            file,
            ours,
            can_install,
            desktop: Box::new(desktop),
            state: Mutex::new(State {
                is_on: true,
                running: None,
                is_asked: false,
            }),
        }
    }

    pub fn follow(&self, is_on: bool) {
        self.lock().is_on = is_on;
    }

    /// The first look comes late, but who just tried an update is waiting. If Windows cannot show it
    /// yet, that look tells it.
    pub fn started(&self) {
        self.tell_failed();
    }

    /// Now and then. Asks GitHub at most once a day.
    pub fn look(self: &Arc<Self>, now: SystemTime) -> Option<JoinHandle<()>> {
        self.tell_failed();
        if !self.lock().is_on {
            return None;
        }
        let known = Known::load(&self.file);
        if known.is_due(now) {
            return self.send(Errand::Check, false);
        }
        // The editor may have found it.
        self.announce(&known);
        None
    }

    /// The user asks, and gets an answer in any case.
    pub fn check_now(self: &Arc<Self>) -> Option<JoinHandle<()>> {
        self.send(Errand::Check, true)
    }

    /// Does what the item in the menu says about a new version.
    pub fn update(self: &Arc<Self>) -> Option<JoinHandle<()>> {
        match self.item() {
            Item::Update(_) if self.desktop.is_editor_open() => {
                self.desktop.open(&Target::Editor);
                None
            }
            Item::Update(_) => self.send(Errand::Install, true),
            Item::Get(_) => {
                self.desktop.open(&Target::Page(self.page()));
                None
            }
            Item::Check | Item::Checking | Item::Downloading(_) => None,
        }
    }

    pub fn item(&self) -> Item {
        let running = self.lock().running;
        let known = Known::load(&self.file);
        let newer = known.newer(self.ours);
        match (running, newer) {
            (Some(Errand::Check), _) => Item::Checking,
            (Some(Errand::Install), Some(release)) => Item::Downloading(release.version),
            (None, Some(release)) if self.can_install && release.installer.is_some() => {
                Item::Update(release.version)
            }
            (None, Some(release)) => Item::Get(release.version),
            (_, None) => Item::Check,
        }
    }

    /// `None` if something runs already.
    fn send(self: &Arc<Self>, errand: Errand, is_asked: bool) -> Option<JoinHandle<()>> {
        {
            let mut state = self.lock();
            state.is_asked |= is_asked;
            if state.running.is_some() {
                return None;
            }
            state.running = Some(errand);
        }
        let this = Arc::clone(self);
        let thread = thread::Builder::new()
            .name("updates".into())
            .spawn(move || {
                let outcome = this.desktop.send(errand);
                let is_asked = {
                    let mut state = this.lock();
                    state.running = None;
                    std::mem::take(&mut state.is_asked)
                };
                match errand {
                    Errand::Check => this.checked(outcome, is_asked),
                    Errand::Install => this.installs(outcome),
                }
            });
        if let Err(error) = &thread {
            log::line(&format!("warning: cannot check for updates: {error}"));
            self.lock().running = None;
        }
        thread.ok()
    }

    fn checked(&self, outcome: Outcome, is_asked: bool) {
        let known = Known::load(&self.file);
        match outcome {
            Outcome::Failed(reason) if is_asked => {
                self.tell(
                    format!("Cannot check for updates: {reason}"),
                    Target::Nothing,
                );
            }
            Outcome::Failed(_) | Outcome::EditorIsOpen => {}
            Outcome::Done if !is_asked => self.announce(&known),
            Outcome::Done => match known.newer(self.ours) {
                Some(release) => self.tell_about(release.version),
                None => {
                    let text = format!("You have the latest version ({})", self.ours);
                    self.tell(text, Target::Nothing);
                }
            },
        }
    }

    fn installs(&self, outcome: Outcome) {
        match outcome {
            // The installer stops this program soon.
            Outcome::Done => {}
            Outcome::EditorIsOpen => self.desktop.open(&Target::Editor),
            Outcome::Failed(reason) => {
                let version = Known::load(&self.file)
                    .newer(self.ours)
                    .map(|new| new.version);
                let version = version.unwrap_or(self.ours);
                let text = format!("The update to {version} failed: {reason}");
                self.tell(text, Target::Page(self.page()));
            }
        }
    }

    /// Once for each version.
    fn announce(&self, known: &Known) {
        if let Some(release) = known.newer(self.ours)
            && known.announced != Some(release.version)
        {
            self.tell_about(release.version);
        }
    }

    fn tell_about(&self, version: Version) {
        let click = match self.desktop.has_editor() {
            true => Target::Editor,
            false => Target::Page(self.page()),
        };
        if self.tell(format!("Version {version} is available"), click) {
            self.change(|known| known.announced = Some(version));
        }
    }

    /// The installer ran, but this is still the old program.
    fn tell_failed(&self) {
        if let Some(version) = Known::take_failed(&self.file, self.ours, false) {
            let text = format!("The update to {version} failed");
            if !self.tell(text, Target::Page(self.page())) {
                let started = Started {
                    version,
                    by_editor: false,
                };
                self.change(|known| known.started = Some(started));
            }
        }
    }

    fn page(&self) -> String {
        let known = Known::load(&self.file);
        let newer = known.newer(self.ours);
        newer.map_or_else(|| PAGE.to_owned(), |release| release.page.clone())
    }

    fn tell(&self, text: String, click: Target) -> bool {
        self.desktop.tell(&Notice { text, click })
    }

    fn change(&self, change: impl FnOnce(&mut Known)) {
        if let Err(error) = Known::change(&self.file, change) {
            log::line(&format!("warning: {}: {error}", self.file.display()));
        }
    }

    fn lock(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

#[cfg(test)]
mod tests {
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::sync::mpsc::{Receiver, Sender, channel};
    use std::time::UNIX_EPOCH;

    use lrs_update::{Installer, Release};

    use super::*;
    use crate::testing::Folder;

    const OLD: Version = Version([0, 1, 0]);
    const NEW: Version = Version([0, 2, 0]);
    const DAY: Duration = Duration::from_secs(24 * 60 * 60);

    /// What would have happened on the desktop.
    #[derive(Default)]
    struct Seen {
        sent: Mutex<Vec<Errand>>,
        told: Mutex<Vec<Notice>>,
        opened: Mutex<Vec<Target>>,
        /// What GitHub would say, or why it does not.
        answer: Mutex<Option<Result<Known, String>>>,
        install: Mutex<Option<Outcome>>,
        /// An errand waits until this ends.
        held: Mutex<Option<Receiver<()>>>,
        is_hidden: AtomicBool,
        is_editor_open: AtomicBool,
    }

    struct Fake(Arc<Seen>, PathBuf);

    impl Desktop for Fake {
        fn send(&self, errand: Errand) -> Outcome {
            self.0.sent.lock().unwrap().push(errand);
            if let Some(held) = self.0.held.lock().unwrap().take() {
                let _ = held.recv();
            }
            match errand {
                Errand::Install => self.0.install.lock().unwrap().clone().unwrap(),
                Errand::Check => match self.0.answer.lock().unwrap().clone().unwrap() {
                    Err(reason) => Outcome::Failed(reason),
                    Ok(answer) => {
                        Known::change(&self.1, |known| {
                            known.answered = answer.answered;
                            known.release = answer.release;
                        })
                        .unwrap();
                        Outcome::Done
                    }
                },
            }
        }

        fn tell(&self, notice: &Notice) -> bool {
            let is_shown = !self.0.is_hidden.load(Ordering::Relaxed);
            if is_shown {
                self.0.told.lock().unwrap().push(notice.clone());
            }
            is_shown
        }

        fn open(&self, target: &Target) {
            self.0.opened.lock().unwrap().push(target.clone());
        }

        fn has_editor(&self) -> bool {
            true
        }

        fn is_editor_open(&self) -> bool {
            self.0.is_editor_open.load(Ordering::Relaxed)
        }
    }

    struct Rig {
        folder: Folder,
        seen: Arc<Seen>,
        updates: Arc<Updates>,
    }

    fn day(number: u32) -> SystemTime {
        UNIX_EPOCH + number * DAY
    }

    fn answer(version: Version, day: u64) -> Result<Known, String> {
        Ok(Known {
            answered: Some(day * DAY.as_secs()),
            release: Some(Release {
                version,
                page: "page".into(),
                installer: Some(Installer {
                    url: "https://x".into(),
                    size: 1,
                    sha256: String::new(),
                }),
            }),
            ..Known::default()
        })
    }

    impl Rig {
        fn new(test: &str, can_install: bool) -> Self {
            let folder = Folder::new(test);
            let seen = Arc::<Seen>::default();
            let updates = Self::start(&folder, &seen, can_install);
            Self {
                folder,
                seen,
                updates,
            }
        }

        fn start(folder: &Folder, seen: &Arc<Seen>, can_install: bool) -> Arc<Updates> {
            let file = folder.0.join("updates.json");
            let desktop = Fake(Arc::clone(seen), file.clone());
            Arc::new(Updates::new(file, OLD, can_install, desktop))
        }

        fn answers(&self, answer: Result<Known, String>) {
            *self.seen.answer.lock().unwrap() = Some(answer);
        }

        fn look(&self, now: SystemTime) {
            join(self.updates.look(now));
        }

        fn sent(&self) -> usize {
            self.seen.sent.lock().unwrap().len()
        }

        /// What was told since the last call.
        fn told(&self) -> Vec<String> {
            let told = std::mem::take(&mut *self.seen.told.lock().unwrap());
            told.into_iter().map(|notice| notice.text).collect()
        }

        /// The next errand lasts until the result is dropped.
        fn hold(&self) -> Sender<()> {
            let (sender, receiver) = channel();
            *self.seen.held.lock().unwrap() = Some(receiver);
            sender
        }
    }

    fn join(thread: Option<JoinHandle<()>>) {
        if let Some(thread) = thread {
            thread.join().unwrap();
        }
    }

    #[test]
    fn a_look_asks_once_a_day() {
        let rig = Rig::new("once-a-day", true);
        rig.answers(answer(OLD, 5));
        for _ in 0..3 {
            rig.look(day(5));
        }
        assert_eq!(rig.sent(), 1);
        rig.look(day(6));
        assert_eq!(rig.sent(), 2);
        assert!(rig.told().is_empty());
    }

    #[test]
    fn nothing_is_asked_when_it_is_off() {
        let rig = Rig::new("off", true);
        rig.answers(answer(NEW, 5));
        rig.updates.follow(false);
        rig.look(day(5));
        assert_eq!(rig.sent(), 0);
        join(rig.updates.check_now());
        assert_eq!(rig.told(), ["Version 0.2.0 is available"]);
    }

    #[test]
    fn a_version_is_announced_once() {
        let rig = Rig::new("announced", true);
        rig.answers(answer(NEW, 5));
        rig.look(day(5));
        assert_eq!(rig.told(), ["Version 0.2.0 is available"]);
        rig.look(day(5));
        let again = Rig::start(&rig.folder, &rig.seen, true);
        join(again.look(day(5)));
        join(again.look(day(7)));
        assert!(rig.told().is_empty());
    }

    #[test]
    fn it_is_announced_again_if_nobody_could_see_it() {
        let rig = Rig::new("hidden", true);
        rig.answers(answer(NEW, 5));
        rig.seen.is_hidden.store(true, Ordering::Relaxed);
        rig.look(day(5));
        rig.seen.is_hidden.store(false, Ordering::Relaxed);
        rig.look(day(5));
        assert_eq!(rig.told(), ["Version 0.2.0 is available"]);
        assert_eq!(rig.sent(), 1);
    }

    #[test]
    fn a_silent_check_does_not_complain() {
        let rig = Rig::new("silent", true);
        rig.answers(Err("no connection".into()));
        rig.look(day(5));
        assert!(rig.told().is_empty());
        // It did not work, so the next look tries again.
        rig.look(day(5));
        assert_eq!(rig.sent(), 2);
        join(rig.updates.check_now());
        assert_eq!(rig.told(), ["Cannot check for updates: no connection"]);
        rig.answers(answer(OLD, 5));
        join(rig.updates.check_now());
        assert_eq!(rig.told(), ["You have the latest version (0.1.0)"]);
    }

    #[test]
    fn two_clicks_are_one_errand() {
        let rig = Rig::new("clicks", true);
        rig.answers(answer(OLD, 5));
        let held = rig.hold();
        let first = rig.updates.look(day(5));
        assert_eq!(rig.updates.item(), Item::Checking);
        assert!(rig.updates.check_now().is_none());
        assert!(rig.updates.check_now().is_none());
        drop(held);
        join(first);
        assert_eq!(rig.sent(), 1);
        // The user asked during the silent check.
        assert_eq!(rig.told(), ["You have the latest version (0.1.0)"]);
    }

    #[test]
    fn the_item_follows_what_is_known() {
        let rig = Rig::new("item", true);
        assert_eq!(rig.updates.item(), Item::Check);
        rig.answers(answer(NEW, 5));
        rig.look(day(5));
        assert_eq!(rig.updates.item(), Item::Update(NEW));
        let held = rig.hold();
        *rig.seen.install.lock().unwrap() = Some(Outcome::Done);
        let update = rig.updates.update();
        assert_eq!(rig.updates.item(), Item::Downloading(NEW));
        drop(held);
        join(update);

        let page = Rig::start(&rig.folder, &rig.seen, false);
        assert_eq!(page.item(), Item::Get(NEW));
        assert!(page.update().is_none());
        assert_eq!(
            *rig.seen.opened.lock().unwrap(),
            [Target::Page("page".into())]
        );
    }

    #[test]
    fn an_open_editor_does_the_update() {
        let rig = Rig::new("editor", true);
        rig.answers(answer(NEW, 5));
        rig.look(day(5));
        rig.seen.is_editor_open.store(true, Ordering::Relaxed);
        assert!(rig.updates.update().is_none());
        // It was opened during the download.
        rig.seen.is_editor_open.store(false, Ordering::Relaxed);
        *rig.seen.install.lock().unwrap() = Some(Outcome::EditorIsOpen);
        join(rig.updates.update());
        assert_eq!(rig.sent(), 2);
        let opened = rig.seen.opened.lock().unwrap();
        assert_eq!(*opened, [Target::Editor, Target::Editor]);
    }

    #[test]
    fn an_update_that_failed_is_told() {
        let rig = Rig::new("failed", true);
        rig.answers(answer(NEW, 5));
        rig.look(day(5));
        rig.told();
        *rig.seen.install.lock().unwrap() = Some(Outcome::Failed("no space".into()));
        join(rig.updates.update());
        assert_eq!(rig.told(), ["The update to 0.2.0 failed: no space"]);

        let started = Started {
            version: NEW,
            by_editor: false,
        };
        let file = rig.folder.0.join("updates.json");
        Known::change(&file, |known| known.started = Some(started)).unwrap();
        rig.seen.is_hidden.store(true, Ordering::Relaxed);
        rig.look(day(5));
        rig.seen.is_hidden.store(false, Ordering::Relaxed);
        rig.look(day(5));
        rig.look(day(5));
        assert_eq!(rig.told(), ["The update to 0.2.0 failed"]);
    }

    #[test]
    fn a_failed_update_is_told_at_the_start() {
        let rig = Rig::new("failed-start", true);
        rig.updates.follow(false);
        let started = Started {
            version: NEW,
            by_editor: false,
        };
        let file = rig.folder.0.join("updates.json");
        Known::change(&file, |known| known.started = Some(started)).unwrap();

        rig.seen.is_hidden.store(true, Ordering::Relaxed);
        rig.updates.started();
        assert_eq!(Known::load(&file).started, Some(started));

        rig.seen.is_hidden.store(false, Ordering::Relaxed);
        rig.updates.started();
        rig.updates.started();
        assert_eq!(rig.told(), ["The update to 0.2.0 failed"]);
        assert_eq!(rig.sent(), 0);
    }
}
