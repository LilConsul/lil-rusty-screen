//! The views. They draw the state and pass events to it.

pub mod controls;
pub mod icons;
pub mod pages;
pub mod panels;
pub mod pointers;
pub mod state;
pub mod style;
pub mod updates;
pub mod window;

use async_channel::Receiver;
use gpui_kit::component::{Theme, ThemeMode, TitleBar};
use gpui_kit::prelude::*;
use gpui_kit::{
    App, Bounds, CursorHideMode, Hsla, Pixels, Size, WindowBounds, WindowOptions, px, rgb, size,
};
use rust_i18n::t;

use crate::Options;
use crate::monitor::link::Target;
use crate::storage::gallery::Gallery;
use crate::storage::settings::Settings;
use crate::system::autostart::Autostart;
use crate::updating::Source;
use style::round;
use window::EditorWindow;

pub const SMALLEST: Size<Pixels> = size(px(900.0), px(620.0));
/// Of the column with what can be added and the properties.
pub const SIDE_WIDTH: Pixels = px(330.0);

/// Around the selected element, as opposed to the accent of the buttons.
pub const SELECTION: u32 = 0x57a6ff;

/// Call once before the first window opens.
pub fn init(cx: &mut App) {
    gpui_kit::init(cx);
    // After hiding the pointer, GPUI shows its own one instead of ours.
    cx.set_cursor_hide_mode(CursorHideMode::Never);
    panels::canvas::init(cx);
    window::init(cx);
    Theme::change(ThemeMode::Dark, None, cx);
    Theme::update(cx, |theme| {
        let color = |hex: u32| Hsla::from(rgb(hex));
        let [background, panel, raised, line] = [0x15171c, 0x1c1f26, 0x262a33, 0x30353f].map(color);
        let [text, dim, accent, on_accent] = [0xe8eaf0, 0x969db0, 0xff8a4c, 0x20120a].map(color);
        theme.radius = round::S;
        theme.radius_lg = round::L;
        let colors = &mut theme.colors;
        colors.background = background;
        colors.foreground = text;
        colors.muted_foreground = dim;
        colors.border = line;
        colors.input = line;
        colors.ring = color(SELECTION);
        colors.title_bar = panel;
        colors.title_bar_border = line;
        colors.tab_foreground = dim;
        colors.tab_active_foreground = text;
        colors.sidebar = panel;
        colors.sidebar_border = line;
        colors.popover = panel;
        colors.popover_foreground = text;
        colors.muted = raised;
        colors.accent = raised;
        colors.accent_foreground = text;
        colors.button = raised;
        colors.button_hover = line;
        colors.button_active = line;
        colors.button_foreground = text;
        colors.slider_bar = accent;
        colors.slider_thumb = text;
        colors.secondary = raised;
        colors.secondary_hover = line;
        colors.secondary_active = line;
        colors.secondary_foreground = text;
        for (normal, hover, active, foreground) in [
            (
                &mut colors.primary,
                &mut colors.primary_hover,
                &mut colors.primary_active,
                &mut colors.primary_foreground,
            ),
            (
                &mut colors.button_primary,
                &mut colors.button_primary_hover,
                &mut colors.button_primary_active,
                &mut colors.button_primary_foreground,
            ),
        ] {
            *normal = accent;
            *hover = color(0xff9d69);
            *active = color(0xe87a3f);
            *foreground = on_accent;
        }
    });
}

/// Opens the window, and brings it to the front for each message of `asked_to_show`.
pub fn open(options: Options, asked_to_show: Receiver<()>, cx: &mut App) {
    init(cx);
    rust_i18n::set_locale(&Settings::load(&options.paths).language());
    let bounds = Bounds::centered(None, size(px(1180.0), px(860.0)), cx);
    let mut window = WindowOptions {
        window_bounds: Some(WindowBounds::Windowed(bounds)),
        window_min_size: Some(SMALLEST),
        ..TitleBar::window_options()
    };
    if let Some(bar) = &mut window.titlebar {
        bar.title = Some(t!("window.title").into());
    }
    let theme = state::open_active(&options.paths);
    let opened = gpui_kit::open_window(window, cx, move |window, cx| {
        let view = cx.new(|cx| EditorWindow::new(theme, window, cx));
        let settings = view.read(cx).settings().clone();
        let autostart = Autostart::of(&options.paths);
        settings.update(cx, |settings, _| settings.set_autostart(autostart));
        let themes = view.read(cx).themes().clone();
        themes.update(cx, |themes, cx| {
            themes.set_gallery(Gallery::of_github(), window, cx);
        });
        let source = Source::of_github(&options.paths, options.address);
        let updates = view.read(cx).updates().clone();
        let state = view.read(cx).state().clone();
        state.update(cx, |state, cx| {
            state.use_files(options.paths.clone());
            state.read_sensors(options.fake, cx);
            state.read_fonts(cx);
            state.connect(Target::of(options.paths, options.fake), cx);
        });
        updates.update(cx, |updates, cx| updates.follow(source, cx));
        view.update(cx, |view, cx| view.watch_files(window, cx));
        view
    });
    cx.spawn(async move |cx| {
        let window = match opened.await {
            Ok((window, _)) => window,
            Err(error) => {
                eprintln!("error: no window: {error:#}");
                cx.update(|cx| cx.quit());
                return;
            }
        };
        while asked_to_show.recv().await.is_ok() {
            let shown = cx.update_window(window, |_, window, _| window.activate_window());
            if shown.is_err() {
                break;
            }
        }
    })
    .detach();
}
