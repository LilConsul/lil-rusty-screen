//! Looks for new versions while the window is open, and downloads them.

use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};

use gpui_kit::{Context, Entity, EventEmitter, SharedString};
use lrs_update::{Known, PAGE, Started};
use rust_i18n::t;

use crate::ui::state::State;
use crate::updating::{Offer, Source, Stage, offer, percent};

const LOOK: Duration = Duration::from_secs(60 * 60);

/// The installer is here and can start.
pub struct Ready(pub PathBuf);

pub struct Updates {
    state: Entity<State>,
    /// `None` in tests that are about something else.
    source: Option<Source>,
    known: Known,
    stage: Stage,
    is_checking: bool,
    /// What the user's own check found.
    answer: Option<SharedString>,
}

impl EventEmitter<Ready> for Updates {}

impl Updates {
    pub fn new(state: Entity<State>) -> Self {
        Self {
            state,
            source: None,
            known: Known::default(),
            stage: Stage::Idle,
            is_checking: false,
            answer: None,
        }
    }

    /// Looks now and then every hour. The settings must be there.
    pub fn follow(&mut self, source: Source, cx: &mut Context<Self>) {
        if let Some(paths) = self.state.read(cx).paths()
            && Known::take_failed(&paths.updates(), source.ours, true).is_some()
        {
            let reason = t!("update.not-installed").into_owned();
            self.stage = Stage::Failed(reason);
        }
        self.source = Some(source);
        cx.spawn(async move |this, cx| {
            while this.update(cx, Self::look).is_ok() {
                cx.background_executor().timer(LOOK).await;
            }
        })
        .detach();
    }

    fn look(&mut self, cx: &mut Context<Self>) {
        self.read(cx);
        let config = self.state.read(cx).config();
        let is_on = config.is_some_and(|config| config.check_updates);
        if is_on && self.known.is_due(SystemTime::now()) {
            self.check(false, cx);
        }
    }

    /// The monitor may have found something.
    pub fn read(&mut self, cx: &mut Context<Self>) {
        if self.source.is_some()
            && let Some(paths) = self.state.read(cx).paths()
        {
            let known = Known::load(&paths.updates());
            if known != self.known {
                self.known = known;
                cx.notify();
            }
        }
    }

    pub fn check_now(&mut self, cx: &mut Context<Self>) {
        self.check(true, cx);
    }

    fn check(&mut self, is_asked: bool, cx: &mut Context<Self>) {
        let Some(source) = &self.source else { return };
        if self.is_checking {
            return;
        }
        self.is_checking = is_asked;
        self.answer = None;
        let (check, ours) = (source.check.clone(), source.ours);
        let checked = cx.background_executor().spawn(async move { check() });
        cx.spawn(async move |this, cx| {
            let result = checked.await;
            this.update(cx, |this, cx| {
                this.read(cx);
                if is_asked {
                    this.is_checking = false;
                    this.answer = Some(match (result, this.known.newer(ours)) {
                        (Err(reason), _) => reason.into(),
                        (Ok(()), None) => t!("settings.latest").into_owned().into(),
                        (Ok(()), Some(new)) => t!("settings.newer", version = new.version)
                            .into_owned()
                            .into(),
                    });
                }
                cx.notify();
            })
        })
        .detach();
        cx.notify();
    }

    /// Whether the user waits for an answer.
    pub fn is_checking(&self) -> bool {
        self.is_checking
    }

    pub fn answer(&self) -> Option<&SharedString> {
        self.answer.as_ref()
    }

    pub fn offer(&self) -> Offer {
        let source = self.source.as_ref();
        source.map_or(Offer::Nothing, |source| {
            offer(&self.known, &self.stage, source.ours, source.can_install)
        })
    }

    /// Where the user can do it by hand.
    pub fn page(&self) -> String {
        let source = self.source.as_ref();
        let newer = source.and_then(|source| self.known.newer(source.ours));
        newer.map_or_else(|| PAGE.to_owned(), |release| release.page.clone())
    }

    pub fn download(&mut self, cx: &mut Context<Self>) {
        if matches!(self.stage, Stage::Downloading(_) | Stage::Installing) {
            return;
        }
        self.stage = Stage::Idle;
        cx.notify();
        let Some(source) = &self.source else { return };
        let newer = self.known.newer(source.ours);
        let Some(installer) = newer.and_then(|new| new.installer.clone()) else {
            return;
        };
        self.stage = Stage::Downloading(0);
        let fetch = source.fetch.clone();
        let (sender, percents) = async_channel::unbounded();
        let fetched = cx.background_executor().spawn(async move {
            let mut last = 0;
            fetch(&installer, &mut |bytes| {
                let now = percent(bytes, installer.size);
                if now != last {
                    last = now;
                    let _ = sender.try_send(now);
                }
            })
        });
        cx.spawn(async move |this, cx| {
            // It ends with the download, which owns the sender.
            while let Ok(percent) = percents.recv().await {
                let _ = this.update(cx, |this, cx| {
                    this.stage = Stage::Downloading(percent);
                    cx.notify();
                });
            }
            let result = fetched.await;
            this.update(cx, |this, cx| {
                match result {
                    Ok(setup) => {
                        // The window may have a question first.
                        this.stage = Stage::Idle;
                        cx.emit(Ready(setup));
                    }
                    Err(reason) => this.stage = Stage::Failed(reason),
                }
                cx.notify();
            })
        })
        .detach();
    }

    /// Whether the installer runs now, and the editor has to close.
    pub fn install(&mut self, setup: &Path, cx: &mut Context<Self>) -> bool {
        let file = self.state.read(cx).paths().map(|paths| paths.updates());
        let (Some(source), Some(file)) = (&self.source, file) else {
            return false;
        };
        let Some(release) = self.known.newer(source.ours) else {
            return false;
        };
        let started = Started {
            version: release.version,
            by_editor: true,
        };
        let result = Known::change(&file, |known| known.started = Some(started))
            .and_then(|()| (source.start)(setup));
        self.stage = match &result {
            Ok(()) => Stage::Installing,
            Err(error) => {
                let _ = Known::change(&file, |known| known.started = None);
                Stage::Failed(error.to_string())
            }
        };
        cx.notify();
        result.is_ok()
    }
}

#[cfg(test)]
mod tests {
    use std::fs;
    use std::io;
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::sync::{Arc, Mutex};

    use gpui_kit::TestAppContext;
    use gpui_kit::prelude::*;
    use gpui_kit::test::TestWindowExt;

    use super::*;
    use crate::ui::SMALLEST;
    use crate::ui::state::tests::Desk;
    use crate::updating::tests::{NEW, OLD, release};

    /// Counts what is asked for, and answers as it is told.
    #[derive(Default)]
    struct World {
        checks: AtomicUsize,
        fetches: AtomicUsize,
        starts: AtomicUsize,
        /// GitHub does not answer.
        is_offline: Mutex<bool>,
        does_not_download: Mutex<bool>,
        does_not_start: Mutex<bool>,
    }

    struct Rig {
        desk: Desk,
        world: Arc<World>,
    }

    impl Rig {
        /// With a new version in the file, or with nothing and a day since the last check.
        async fn open(test: &str, is_known: bool, cx: &mut TestAppContext) -> Self {
            let desk = Desk::open(test, cx).await;
            if is_known {
                let now = SystemTime::now().duration_since(SystemTime::UNIX_EPOCH);
                Known::change(&desk.paths.updates(), |known| {
                    known.answered = Some(now.unwrap().as_secs());
                    known.release = Some(release(NEW));
                })
                .unwrap();
            }
            let world = Arc::<World>::default();
            Self { desk, world }
        }

        fn follow(&self, cx: &mut TestAppContext) {
            let [check, fetch, start] = [(); 3].map(|()| Arc::clone(&self.world));
            let source = Source {
                ours: OLD,
                can_install: true,
                check: Arc::new(move || {
                    check.checks.fetch_add(1, Ordering::Relaxed);
                    match *check.is_offline.lock().unwrap() {
                        true => Err("no connection".into()),
                        false => Ok(()),
                    }
                }),
                fetch: Arc::new(move |_, progress| {
                    fetch.fetches.fetch_add(1, Ordering::Relaxed);
                    progress(100);
                    match *fetch.does_not_download.lock().unwrap() {
                        true => Err("it broke".into()),
                        false => Ok("setup.exe".into()),
                    }
                }),
                start: Arc::new(move |_| {
                    start.starts.fetch_add(1, Ordering::Relaxed);
                    match *start.does_not_start.lock().unwrap() {
                        true => Err(io::ErrorKind::NotFound.into()),
                        false => Ok(()),
                    }
                }),
            };
            self.desk.rig.act(cx, |view, _, cx| {
                let updates = view.read(cx).updates().clone();
                updates.update(cx, |updates, cx| updates.follow(source, cx));
            });
            self.desk.rig.act(cx, |_, _, _| {});
        }

        fn offer(&self, cx: &mut TestAppContext) -> Offer {
            self.desk
                .rig
                .act(cx, |view, _, cx| view.read(cx).updates().read(cx).offer())
        }

        fn sees(&self, id: &'static str, cx: &mut TestAppContext) -> bool {
            self.desk
                .rig
                .act(cx, |_, window, _| window.try_find(id).is_some())
        }

        fn is_open(&self, cx: &mut TestAppContext) -> bool {
            cx.update_window(self.desk.rig.window, |_, _, _| {}).is_ok()
        }

        /// Clicks where the window may close afterwards.
        fn update(&self, cx: &mut TestAppContext) {
            let _ = cx.update_window(self.desk.rig.window, |_, window, cx| {
                window.render_frame(cx);
                window.click("update", cx);
            });
            cx.run_until_parked();
        }

        fn started(&self) -> Option<Started> {
            Known::load(&self.desk.paths.updates()).started
        }

        fn counts(&self) -> [usize; 3] {
            let World {
                checks,
                fetches,
                starts,
                ..
            } = &*self.world;
            [checks, fetches, starts].map(|count| count.load(Ordering::Relaxed))
        }
    }

    #[gpui_kit::test]
    async fn no_button_without_a_new_version(cx: &mut TestAppContext) {
        let rig = Rig::open("up-none", false, cx).await;
        rig.follow(cx);
        assert!(!rig.sees("update", cx));
        assert_eq!(rig.counts(), [1, 0, 0]);
    }

    #[gpui_kit::test]
    async fn the_button_fits_the_smallest_window(cx: &mut TestAppContext) {
        let rig = Rig::open("up-fits", true, cx).await;
        rig.follow(cx);
        cx.simulate_window_resize(rig.desk.rig.window, SMALLEST);
        for page in ["page-editor", "page-themes", "page-settings"] {
            rig.desk.click(page, cx);
            rig.desk.rig.act(cx, |_, window, _| {
                let [tabs, status, update] =
                    ["page-settings", "status", "update"].map(|id| window.find(id).bounds());
                assert!(tabs.right() <= status.left() && status.right() <= update.left());
                assert!(update.right() <= SMALLEST.width);
            });
        }
    }

    #[gpui_kit::test]
    async fn an_update_starts_the_installer_and_closes(cx: &mut TestAppContext) {
        let rig = Rig::open("up-closes", true, cx).await;
        rig.follow(cx);
        assert_eq!(rig.offer(cx), Offer::Update(NEW));
        rig.update(cx);
        assert_eq!(rig.counts(), [0, 1, 1]);
        assert!(!rig.is_open(cx));
        assert!(rig.started().unwrap().by_editor);
    }

    #[gpui_kit::test]
    async fn unsaved_changes_stop_an_update(cx: &mut TestAppContext) {
        let rig = Rig::open("up-unsaved", true, cx).await;
        rig.follow(cx);
        rig.desk.rename("New", cx);
        rig.update(cx);
        cx.simulate_prompt_answer("Cancel");
        cx.run_until_parked();
        assert_eq!(rig.counts(), [0, 0, 0]);
        assert_eq!(rig.offer(cx), Offer::Update(NEW));

        rig.update(cx);
        cx.simulate_prompt_answer("Don't save");
        cx.run_until_parked();
        // The user gave these changes up, so there is no second question.
        assert_eq!(rig.counts(), [0, 1, 1]);
        assert!(!rig.is_open(cx));
        assert!(!rig.desk.on_disk().contains("New"));
    }

    #[gpui_kit::test]
    async fn changes_during_the_download_are_asked_about(cx: &mut TestAppContext) {
        let rig = Rig::open("up-during", true, cx).await;
        rig.follow(cx);
        rig.desk.rename("New", cx);
        rig.desk.rig.act(cx, |view, _, cx| {
            let updates = view.read(cx).updates().clone();
            updates.update(cx, |_, cx| cx.emit(Ready("setup.exe".into())));
        });
        assert!(cx.has_pending_prompt());
        cx.simulate_prompt_answer("Cancel");
        cx.run_until_parked();
        assert_eq!(rig.counts(), [0, 0, 0]);
        assert_eq!(rig.offer(cx), Offer::Update(NEW));
        assert!(rig.is_open(cx));
    }

    #[gpui_kit::test]
    async fn a_failed_download_can_be_tried_again(cx: &mut TestAppContext) {
        let rig = Rig::open("up-again", true, cx).await;
        *rig.world.does_not_download.lock().unwrap() = true;
        rig.follow(cx);
        rig.update(cx);
        assert_eq!(rig.offer(cx), Offer::Failed("it broke".into()));
        assert_eq!(rig.counts(), [0, 1, 0]);
        *rig.world.does_not_download.lock().unwrap() = false;
        rig.update(cx);
        let (_, detail) = cx.pending_prompt().unwrap();
        assert_eq!(detail, "it broke");
        cx.simulate_prompt_answer("Try again");
        cx.run_until_parked();
        assert_eq!(rig.counts(), [0, 2, 1]);
    }

    #[gpui_kit::test]
    async fn an_installer_that_does_not_start_leaves_the_editor_open(cx: &mut TestAppContext) {
        let rig = Rig::open("up-no-start", true, cx).await;
        *rig.world.does_not_start.lock().unwrap() = true;
        rig.follow(cx);
        rig.update(cx);
        assert!(rig.is_open(cx) && matches!(rig.offer(cx), Offer::Failed(_)));
        assert_eq!(rig.started(), None);
    }

    #[gpui_kit::test]
    async fn an_update_that_did_not_arrive_is_told(cx: &mut TestAppContext) {
        let rig = Rig::open("up-not-arrived", true, cx).await;
        let started = Started {
            version: NEW,
            by_editor: true,
        };
        let file = rig.desk.paths.updates();
        Known::change(&file, |known| known.started = Some(started)).unwrap();
        rig.follow(cx);
        assert!(matches!(rig.offer(cx), Offer::Failed(_)));
        assert_eq!(rig.started(), None);
    }

    #[gpui_kit::test]
    async fn automatic_checks_are_silent(cx: &mut TestAppContext) {
        let rig = Rig::open("up-silent", false, cx).await;
        *rig.world.is_offline.lock().unwrap() = true;
        rig.follow(cx);
        rig.desk.click("page-settings", cx);
        assert!(!rig.desk.has_notice(cx) && !rig.sees("update-answer", cx));
        assert_eq!(rig.counts(), [1, 0, 0]);
        rig.desk.rig.act(cx, |view, window, cx| {
            let settings = view.read(cx).settings().clone();
            settings.update(cx, |settings, _| settings.scroll_to_end());
            window.render_frame(cx);
            window.click("check-now", cx);
        });
        assert!(rig.sees("update-answer", cx));
        assert_eq!(rig.counts(), [2, 0, 0]);
    }

    #[gpui_kit::test]
    async fn nothing_is_asked_when_it_is_off(cx: &mut TestAppContext) {
        let rig = Rig::open("up-off", false, cx).await;
        fs::write(
            rig.desk.paths.config(),
            "theme = \"a\"\n[updates]\ncheck = false\n",
        )
        .unwrap();
        rig.desk.look(cx);
        rig.follow(cx);
        assert_eq!(rig.counts(), [0, 0, 0]);
    }
}
