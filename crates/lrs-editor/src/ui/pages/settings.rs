//! What is in `config.toml`, the monitor itself, and whether it starts with Windows. Every change is
//! applied at once.

use std::rc::Rc;
use std::time::Duration;

use gpui_kit::TestSupportExt;
use gpui_kit::component::button::Button;
use gpui_kit::component::slider::{Slider, SliderEvent, SliderState};
use gpui_kit::component::switch::Switch;
use gpui_kit::component::{ActiveTheme, Disableable, Sizable};
use gpui_kit::prelude::*;
use gpui_kit::{
    AnyElement, Context, Entity, IntoElement, Pixels, Render, ScrollHandle, SharedString,
    Subscription, Task, Window, div, px,
};
use lrs_control::Config;
use lrs_lcd::models;
use lrs_update::Version;
use rust_i18n::t;
use toml_edit::Value;

use crate::i18n;
use crate::monitor::link::{Connection, Order};
use crate::system::autostart::{Autostart, AutostartState};
use crate::ui::controls::{self, Built, Choice, Setting};
use crate::ui::state::State;
use crate::ui::style::{ROW, round, space};
use crate::ui::updates::Updates;

/// How often to look whether Windows still starts the monitor.
const LOOK: Duration = Duration::from_secs(1);
/// Between two values of the brightness while the slider moves.
const PAUSE: Duration = Duration::from_millis(200);
const WIDTH: Pixels = px(560.0);
const LABEL_WIDTH: Pixels = px(200.0);
/// How `config.toml` says that the monitor finds the display itself.
const AUTO: &str = "auto";

const LANGUAGE: &str = "editor.language";
const MODEL: &str = "display.model";
const PORT: &str = "display.port";
const BRIGHTNESS: &str = "display.brightness";
const PING: &str = "sensors.ping";

pub struct SettingsPage {
    state: Entity<State>,
    updates: Entity<Updates>,
    scroll: ScrollHandle,
    /// `None` where nobody asked for it, as in tests.
    autostart: Option<Autostart>,
    autostart_state: AutostartState,
    language: Built,
    model: Built,
    port: Built,
    ping: Built,
    brightness: Entity<SliderState>,
    /// From the first move of the slider until it is released.
    is_sliding: bool,
    /// Writes the brightness now and then while the slider moves.
    writing: Option<Task<()>>,
    /// Looks at Windows as long as the page is shown.
    watching: Option<Task<()>>,
    _events: [Subscription; 3],
}

impl SettingsPage {
    pub fn new(
        state: Entity<State>,
        updates: Entity<Updates>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let config = state.read(cx).config().cloned().unwrap_or_default();
        let language = state.read(cx).settings().map(|s| s.language());
        let languages = i18n::languages().into_iter().map(|(code, name)| Choice {
            value: code.into(),
            name: name.into(),
        });
        let automatic = Choice {
            value: AUTO.into(),
            name: t!("settings.automatic").into_owned().into(),
        };
        let of_models = models().iter().map(|model| Choice {
            value: model.name.into(),
            name: model.name.into(),
        });
        let language = controls::pick(
            languages.collect(),
            &language.unwrap_or_else(|| i18n::ENGLISH.into()).into(),
            setting(LANGUAGE, &state, Some),
            window,
            cx,
        );
        let model = controls::pick(
            [automatic].into_iter().chain(of_models).collect(),
            &or_auto(&config.model),
            setting(MODEL, &state, Some),
            window,
            cx,
        );
        let port = controls::line(
            &or_empty(&config.port),
            read_port,
            setting(PORT, &state, |port| match port.as_str() {
                Some("") => Some(AUTO.into()),
                _ => Some(port),
            }),
            window,
            cx,
        );
        let ping = controls::line(
            &or_empty(&config.ping),
            read_host,
            setting(PING, &state, |host| {
                Some(host).filter(|host| host.as_str() != Some(""))
            }),
            window,
            cx,
        );
        let brightness = cx.new(|_| {
            SliderState::new()
                .min(0.0)
                .max(100.0)
                .step(1.0)
                .default_value(f32::from(config.brightness))
        });
        Self {
            _events: [
                cx.observe(&updates, |_, _, cx| cx.notify()),
                cx.observe_in(&state, window, |this, _, window, cx| {
                    this.follow(window, cx)
                }),
                cx.subscribe_in(
                    &brightness,
                    window,
                    |this, _, event, window, cx| match event {
                        SliderEvent::Change(_) => this.slide(cx),
                        SliderEvent::Release(_) => {
                            this.is_sliding = false;
                            this.writing = None;
                            this.write_brightness(cx);
                            // Back, if it could not be written.
                            this.follow(window, cx);
                        }
                    },
                ),
            ],
            state,
            updates,
            scroll: ScrollHandle::new(),
            autostart: None,
            autostart_state: AutostartState::Off,
            language,
            model,
            port,
            ping,
            brightness,
            is_sliding: false,
            writing: None,
            watching: None,
        }
    }

    #[cfg(test)]
    pub fn scroll_to_end(&self) {
        self.scroll.scroll_to_bottom();
    }

    pub fn set_autostart(&mut self, autostart: Autostart) {
        self.autostart = Some(autostart);
    }

    /// Follows Windows from now on, until `hide`.
    pub fn show(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.follow(window, cx);
        self.watching = Some(cx.spawn(async move |this, cx| {
            loop {
                let looked = this.update(cx, |this, cx| {
                    let state = this.autostart.as_ref().map(Autostart::state);
                    if let Some(state) = state
                        && state != this.autostart_state
                    {
                        this.autostart_state = state;
                        cx.notify();
                    }
                });
                if looked.is_err() {
                    break;
                }
                cx.background_executor().timer(LOOK).await;
            }
        }));
    }

    pub fn hide(&mut self) {
        self.watching = None;
    }

    fn config(&self, cx: &Context<Self>) -> Config {
        self.state.read(cx).config().cloned().unwrap_or_default()
    }

    /// Shows what the file says, also after another program changed it.
    fn follow(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let config = self.config(cx);
        let language = self.state.read(cx).settings().map(|s| s.language());
        if let Some(language) = language {
            (self.language.show)(&language.into(), window, cx);
        }
        (self.model.show)(&or_auto(&config.model), window, cx);
        (self.port.show)(&or_empty(&config.port), window, cx);
        (self.ping.show)(&or_empty(&config.ping), window, cx);
        let brightness = f32::from(config.brightness);
        if !self.is_sliding && self.brightness.read(cx).value().end() != brightness {
            self.brightness
                .update(cx, |slider, cx| slider.set_value(brightness, window, cx));
        }
        cx.notify();
    }

    fn slide(&mut self, cx: &mut Context<Self>) {
        self.is_sliding = true;
        cx.notify();
        if self.writing.is_some() {
            return;
        }
        self.write_brightness(cx);
        self.writing = Some(cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor().timer(PAUSE).await;
                let goes_on = this.update(cx, |this, cx| {
                    let has_moved = this.percent(cx) != this.config(cx).brightness;
                    if has_moved {
                        this.write_brightness(cx);
                    } else {
                        this.writing = None;
                    }
                    has_moved
                });
                if !goes_on.unwrap_or(false) {
                    break;
                }
            }
        }));
    }

    /// Where the slider is.
    fn percent(&self, cx: &Context<Self>) -> u8 {
        self.brightness.read(cx).value().end().round() as u8
    }

    fn write_brightness(&self, cx: &mut Context<Self>) {
        self.write(BRIGHTNESS, i64::from(self.percent(cx)).into(), cx);
    }

    fn write(&self, key: &str, value: Value, cx: &mut Context<Self>) {
        self.state.update(cx, |state, cx| {
            if let Err(problem) = state.set_config(key, Some(value), cx) {
                state.tell(problem, cx);
            }
        });
    }

    fn switch(
        &self,
        key: &'static str,
        is_on: bool,
        label: String,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let switch = Switch::new(key)
            .small()
            .checked(is_on)
            .accessibility_label(label.clone())
            .on_click(cx.listener(move |this, is_on: &bool, _, cx| {
                this.write(key, (*is_on).into(), cx);
            }));
        row(label, switch, cx)
    }

    /// The version of this program, and whether there is a newer one.
    fn version(&self, cx: &mut Context<Self>) -> AnyElement {
        let updates = self.updates.read(cx);
        let is_checking = updates.is_checking();
        let answer = if is_checking {
            Some(t!("settings.checking").into_owned().into())
        } else {
            updates.answer().cloned()
        };
        let button = Button::new("check-now")
            .small()
            .label(t!("settings.check-now").into_owned())
            .disabled(is_checking)
            .on_click(cx.listener(|this, _, _, cx| {
                this.updates.update(cx, |updates, cx| updates.check_now(cx));
            }));
        let answer = answer.map(|answer| hint("update-answer", answer, cx));
        let content = div()
            .flex()
            .items_center()
            .gap(space::S)
            .child(Version::ours().to_string())
            .child(button);
        let content = div().child(content).children(answer);
        row(t!("settings.version").into_owned(), content, cx)
    }

    /// Whether the monitor runs, and the button that changes it.
    fn monitor(&self, cx: &mut Context<Self>) -> AnyElement {
        let state = self.state.read(cx);
        let connection = &state.news().connection;
        // One with other settings can only be stopped by its own editor or its tray icon.
        let order = match connection {
            Connection::Connected(_) | Connection::OtherVersion(_) => Some(Order::Stop),
            Connection::NotRunning | Connection::Failed(_) => Some(Order::Start),
            Connection::Changing | Connection::OtherFolder => None,
        };
        let label = if order == Some(Order::Stop) {
            t!("settings.stop")
        } else {
            t!("settings.start")
        };
        let button = Button::new("monitor")
            .small()
            .label(label.into_owned())
            .disabled(order.is_none())
            .on_click(cx.listener(move |this, _, _, cx| {
                if let Some(order) = order.clone() {
                    this.state.read(cx).send(order);
                }
            }));
        let status = state.label().text();
        let content = div()
            .flex()
            .items_center()
            .gap(space::S)
            .child(button)
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .text_ellipsis()
                    .text_color(cx.theme().muted_foreground)
                    .child(status),
            );
        row(t!("settings.monitor").into_owned(), content, cx)
    }

    fn autostart(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        self.autostart.as_ref()?;
        let is_blocked = self.autostart_state == AutostartState::OffInTaskManager;
        let label = t!("settings.autostart").into_owned();
        let switch = Switch::new("autostart")
            .small()
            .checked(self.autostart_state == AutostartState::On)
            .disabled(is_blocked)
            .accessibility_label(label.clone())
            .on_click(cx.listener(|this, is_on: &bool, _, cx| {
                let Some(autostart) = &this.autostart else {
                    return;
                };
                let result = autostart.set(*is_on);
                this.autostart_state = autostart.state();
                if let Err(error) = result {
                    this.state
                        .update(cx, |state, cx| state.tell(error.to_string(), cx));
                }
                cx.notify();
            }));
        let why = is_blocked.then(|| {
            hint(
                "autostart-off",
                t!("settings.autostart-off").into_owned().into(),
                cx,
            )
        });
        Some(row(label, div().child(switch).children(why), cx))
    }

    fn brightness(&self, cx: &mut Context<Self>) -> AnyElement {
        let percent = self.percent(cx);
        let label = t!("settings.brightness").into_owned();
        let slider = Slider::new(&self.brightness).accessibility_label(label.clone());
        let content = div()
            .h(ROW)
            .flex()
            .items_center()
            .gap(space::M)
            .child(div().id("brightness").test_support().flex_1().child(slider))
            .child(div().w(px(40.0)).text_right().child(format!("{percent} %")));
        row(label, content, cx)
    }
}

/// `written` turns the value of the control into the one for the file; `None` removes the key.
fn setting(
    key: &'static str,
    state: &Entity<State>,
    written: fn(Value) -> Option<Value>,
) -> Setting {
    let changed = state.clone();
    Setting {
        key,
        state: state.clone(),
        change: Rc::new(move |value, _, cx| {
            let result = changed.update(cx, |state, cx| state.set_config(key, written(value), cx));
            result.map_err(SharedString::from)
        }),
    }
}

fn or_auto(value: &Option<String>) -> Value {
    value.as_deref().unwrap_or(AUTO).into()
}

fn or_empty(value: &Option<String>) -> Value {
    value.as_deref().unwrap_or_default().into()
}

/// The settings check the rest.
fn read_port(text: &str) -> Result<Value, String> {
    let port = text.trim();
    let is_auto = port.eq_ignore_ascii_case(AUTO);
    Ok(if is_auto { "" } else { port }.to_uppercase().into())
}

fn read_host(text: &str) -> Result<Value, String> {
    let host = text.trim();
    match host.contains(|c: char| c.is_whitespace() || c.is_control() || "/\\".contains(c)) {
        true => Err(t!("settings.no-host").into_owned()),
        false => Ok(host.into()),
    }
}

fn row(label: String, content: impl IntoElement, cx: &Context<SettingsPage>) -> AnyElement {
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
                .text_color(cx.theme().muted_foreground)
                .child(label),
        )
        .child(
            div()
                .flex_1()
                .min_w_0()
                .min_h(ROW)
                .flex()
                .flex_col()
                .justify_center()
                .child(content),
        )
        .into_any_element()
}

fn hint(
    id: &'static str,
    text: SharedString,
    cx: &Context<SettingsPage>,
) -> impl IntoElement + use<> {
    div()
        .id(id)
        .test_support()
        .pt(space::XS)
        .text_xs()
        .text_color(cx.theme().muted_foreground)
        .child(text)
}

/// A field with a text about it.
fn field(
    built: &Built,
    id: &'static str,
    about: String,
    cx: &Context<SettingsPage>,
) -> impl IntoElement + use<> {
    div()
        .child(built.view.clone())
        .child(hint(id, about.into(), cx))
}

fn group(
    title: String,
    rows: Vec<AnyElement>,
    cx: &Context<SettingsPage>,
) -> impl IntoElement + use<> {
    let theme = cx.theme();
    div()
        .w(WIDTH)
        .flex()
        .flex_col()
        .gap(space::S)
        .child(title)
        .child(
            div()
                .p(space::M)
                .flex()
                .flex_col()
                .gap(space::S)
                .rounded(round::L)
                .border_1()
                .border_color(theme.border)
                .bg(theme.sidebar)
                .children(rows),
        )
}

impl Render for SettingsPage {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let config = self.config(cx);
        let problem = self.state.read(cx).settings().and_then(|s| s.problem());
        let problem = problem.map(|problem| {
            div()
                .id("settings-problem")
                .test_support()
                .w(WIDTH)
                .text_color(cx.theme().danger)
                .child(problem.to_owned())
        });
        let general = [
            Some(self.monitor(cx)),
            self.autostart(cx),
            Some(row(
                t!("settings.language").into_owned(),
                self.language.view.clone(),
                cx,
            )),
        ];
        let port = field(
            &self.port,
            "port-hint",
            t!("settings.port-hint").into_owned(),
            cx,
        );
        let ping = field(
            &self.ping,
            "ping-hint",
            t!("settings.ping-hint").into_owned(),
            cx,
        );
        let shift = t!("settings.pixel-shift").into_owned();
        let display = vec![
            row(
                t!("settings.model").into_owned(),
                self.model.view.clone(),
                cx,
            ),
            row(t!("settings.port").into_owned(), port, cx),
            self.brightness(cx),
            self.switch("display.pixel_shift", config.pixel_shift, shift, cx),
        ];
        let off_when = config.off_when;
        let off = [
            (
                "display.off_when.sleep",
                off_when.sleep,
                t!("settings.sleep"),
            ),
            (
                "display.off_when.locked",
                off_when.locked,
                t!("settings.locked"),
            ),
            (
                "display.off_when.monitors_off",
                off_when.monitors_off,
                t!("settings.monitors-off"),
            ),
        ]
        .map(|(key, is_on, label)| self.switch(key, is_on, label.into_owned(), cx));
        let updates = vec![
            self.version(cx),
            self.switch(
                "updates.check",
                config.check_updates,
                t!("settings.check-updates").into_owned(),
                cx,
            ),
        ];
        let ping = row(t!("settings.ping").into_owned(), ping, cx);
        div()
            .id("settings")
            .test_support()
            .size_full()
            .overflow_y_scroll()
            .track_scroll(&self.scroll)
            .p(space::L)
            .flex()
            .flex_col()
            .gap(space::L)
            .text_sm()
            .children(problem)
            .child(group(
                t!("settings.general").into_owned(),
                general.into_iter().flatten().collect(),
                cx,
            ))
            .child(group(t!("settings.display").into_owned(), display, cx))
            .child(group(t!("settings.off-when").into_owned(), off.into(), cx))
            .child(group(t!("settings.sensors").into_owned(), vec![ping], cx))
            .child(group(t!("settings.updates").into_owned(), updates, cx))
    }
}

#[cfg(test)]
mod tests {
    use gpui_kit::test::TestWindowExt;
    use gpui_kit::{MouseButton, MouseMoveEvent, TestAppContext, point};
    use lrs_control::{DisplayStatus, Source, Status};

    use super::*;
    use crate::monitor::link::News;
    use crate::ui::state::load_config;
    use crate::ui::state::tests::Desk;

    impl Desk {
        fn saved(&self) -> Config {
            load_config(&self.paths).unwrap()
        }

        fn config_text(&self) -> String {
            std::fs::read_to_string(self.paths.config()).unwrap()
        }

        fn fill(&self, id: &'static str, text: &str, cx: &mut TestAppContext) {
            self.rig.act(cx, |_, window, cx| {
                window.click(id, cx);
                window.press("ctrl-a", cx);
                window.press("backspace", cx);
                window.input(text, cx);
            });
        }

        /// The lowest group is below the window.
        fn scroll_settings(&self, cx: &mut TestAppContext) {
            self.rig.act(cx, |view, _, cx| {
                view.read(cx).settings().read(cx).scroll_to_end()
            });
        }

        fn enter(&self, cx: &mut TestAppContext) {
            self.rig.act(cx, |_, window, cx| window.press("enter", cx));
        }

        fn sees_setting(&self, id: &'static str, cx: &mut TestAppContext) -> bool {
            self.rig
                .act(cx, |_, window, _| window.try_find(id).is_some())
        }
    }

    #[gpui_kit::test]
    async fn every_setting_reaches_the_file(cx: &mut TestAppContext) {
        let desk = Desk::open("every-setting", cx).await;
        desk.click("page-settings", cx);
        let before = desk.saved();
        for key in [
            "display.pixel_shift",
            "display.off_when.sleep",
            "display.off_when.locked",
            "display.off_when.monitors_off",
        ] {
            desk.click(key, cx);
        }
        desk.scroll_settings(cx);
        desk.click("updates.check", cx);
        assert!(before.check_updates && !desk.saved().check_updates);
        desk.click("page-editor", cx);
        desk.click("page-settings", cx);
        desk.fill(PORT, " com7 ", cx);
        desk.enter(cx);
        desk.fill(PING, "example.com", cx);
        assert_eq!(desk.saved().ping, None, "not half of it");
        // Going elsewhere is enough.
        desk.click("page-editor", cx);
        desk.click("page-settings", cx);
        desk.rig.act(cx, |_, window, cx| {
            let place = window.find("brightness").bounds();
            window.click_at(
                "brightness",
                point(place.size.width / 2.0, place.size.height / 2.0),
                cx,
            );
        });
        let saved = desk.saved();
        assert_eq!(saved.port.as_deref(), Some("COM7"));
        assert_eq!(saved.ping.as_deref(), Some("example.com"));
        assert_eq!(saved.brightness, 50);
        assert!(before.pixel_shift && !saved.pixel_shift);
        let off = saved.off_when;
        assert!(!off.sleep && !off.locked && !off.monitors_off);

        desk.fill(PORT, "", cx);
        desk.enter(cx);
        desk.fill(PING, "", cx);
        desk.enter(cx);
        desk.click("display.off_when.sleep", cx);
        let saved = desk.saved();
        assert_eq!((saved.port, saved.ping), (None, None));
        assert!(saved.off_when.sleep);
    }

    #[gpui_kit::test]
    async fn a_model_is_picked_from_the_list(cx: &mut TestAppContext) {
        let desk = Desk::open("pick-model", cx).await;
        desk.click("page-settings", cx);
        // The first one is "Automatic".
        for (key, model) in [("down", Some(models()[0].name)), ("up", None)] {
            desk.click(MODEL, cx);
            desk.rig.act(cx, |_, window, cx| {
                window.press(key, cx);
                window.press("enter", cx);
            });
            assert_eq!(desk.saved().model.as_deref(), model);
        }
    }

    #[gpui_kit::test]
    async fn a_bad_ping_or_port_is_explained_and_not_saved(cx: &mut TestAppContext) {
        let desk = Desk::open("bad-setting", cx).await;
        desk.click("page-settings", cx);
        let before = desk.config_text();
        for (key, problem, bad) in [
            (PORT, "display.port-problem", "LPT1"),
            (PING, "sensors.ping-problem", "two words"),
        ] {
            desk.fill(key, bad, cx);
            assert!(!desk.sees_setting(problem, cx));
            desk.enter(cx);
            assert!(desk.sees_setting(problem, cx), "{key}");
            assert_eq!(desk.config_text(), before);
            desk.fill(key, "", cx);
            desk.enter(cx);
            assert!(!desk.sees_setting(problem, cx), "{key}");
            assert_eq!(desk.config_text(), before);
        }
    }

    #[gpui_kit::test]
    async fn the_brightness_is_not_written_for_every_step(cx: &mut TestAppContext) {
        let desk = Desk::open("sliding", cx).await;
        desk.click("page-settings", cx);
        let place = desk
            .rig
            .act(cx, |_, window, _| window.find("brightness").bounds());
        let at = |part: f32| point(place.left() + place.size.width * part, place.center().y);
        let moved = |part, cx: &mut TestAppContext| {
            desk.rig.act(cx, |_, window, cx| {
                let event = MouseMoveEvent {
                    position: at(part),
                    pressed_button: Some(MouseButton::Left),
                    ..Default::default()
                };
                window.dispatch_event(gpui_kit::PlatformInput::MouseMove(event), cx);
            });
        };
        desk.rig.act(cx, |_, window, cx| {
            let event = gpui_kit::MouseDownEvent {
                position: at(0.3),
                button: MouseButton::Left,
                click_count: 1,
                ..Default::default()
            };
            window.dispatch_event(gpui_kit::PlatformInput::MouseDown(event), cx);
        });
        moved(0.3, cx);
        let first = desk.saved().brightness;
        moved(0.6, cx);
        moved(0.8, cx);
        assert_eq!(desk.saved().brightness, first);
        // Another program's change does not pull the slider away.
        desk.look(cx);
        cx.executor().advance_clock(PAUSE);
        cx.run_until_parked();
        assert_eq!(desk.saved().brightness, 80);
        moved(0.9, cx);
        desk.rig.act(cx, |_, window, cx| {
            let event = gpui_kit::MouseUpEvent {
                position: at(0.9),
                button: MouseButton::Left,
                ..Default::default()
            };
            window.dispatch_event(gpui_kit::PlatformInput::MouseUp(event), cx);
        });
        assert_eq!(desk.saved().brightness, 90);
    }

    #[gpui_kit::test]
    async fn changes_of_other_programs_are_shown(cx: &mut TestAppContext) {
        let desk = Desk::open("outside-setting", cx).await;
        desk.click("page-settings", cx);
        let config = "theme = \"a\"\n[display]\nbrightness = 70\n";
        std::fs::write(desk.paths.config(), config).unwrap();
        desk.look(cx);
        let percent = desk.rig.act(cx, |view, _, cx| {
            let page = view.read(cx).settings().clone();
            page.update(cx, |page, cx| page.percent(cx))
        });
        assert_eq!(percent, 70);
        assert!(!desk.sees_setting("settings-problem", cx));
        let broken = "theme = = 1\n";
        std::fs::write(desk.paths.config(), broken).unwrap();
        desk.look(cx);
        assert!(desk.sees_setting("settings-problem", cx));
        desk.click("display.pixel_shift", cx);
        assert!(desk.has_notice(cx));
        assert_eq!(desk.config_text(), broken);
    }

    #[gpui_kit::test]
    async fn the_monitor_starts_and_stops(cx: &mut TestAppContext) {
        let desk = Desk::open("start-stop", cx).await;
        desk.click("page-settings", cx);
        let connected = Connection::Connected(Status {
            display: DisplayStatus::Waiting,
            source: Source::Draft,
            wanted: 1,
            shown: None,
            problems: Vec::new(),
        });
        for (connection, order) in [
            (Connection::NotRunning, Some(Order::Start)),
            (Connection::Failed("no".into()), Some(Order::Start)),
            (connected, Some(Order::Stop)),
            (Connection::OtherVersion("9".into()), Some(Order::Stop)),
            (Connection::Changing, None),
            (Connection::OtherFolder, None),
        ] {
            let news = News {
                connection,
                sent: None,
            };
            desk.state(cx, |state, cx| {
                state.orders.take();
                state.set_news(news.clone(), cx);
            });
            desk.click("monitor", cx);
            let orders = desk.state(cx, |state, _| state.orders.take());
            assert_eq!(orders, Vec::from_iter(order), "{news:?}");
        }
    }

    #[gpui_kit::test]
    async fn tests_do_not_change_what_starts_with_windows(cx: &mut TestAppContext) {
        let desk = Desk::open("no-autostart", cx).await;
        desk.click("page-settings", cx);
        assert!(!desk.sees_setting("autostart", cx));
    }

    #[gpui_kit::test]
    async fn a_choice_that_is_not_written_says_why(cx: &mut TestAppContext) {
        let desk = Desk::open("failed-choice", cx).await;
        desk.click("page-settings", cx);
        let broken = "theme = \"a\"\nbright = = 1\n";
        std::fs::write(desk.paths.config(), broken).unwrap();
        desk.click(MODEL, cx);
        desk.rig.act(cx, |_, window, cx| {
            window.press("down", cx);
            window.press("enter", cx);
        });
        assert!(desk.has_notice(cx));
        assert_eq!(desk.config_text(), broken);
    }
}
