//! The screen of the display, with the frame and handles of the selected element.

use std::cell::Cell;
use std::rc::Rc;
use std::sync::Arc;
use std::time::Instant;

use gpui_kit::TestSupportExt;
use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::{ActiveTheme, Icon, Sizable};
use gpui_kit::prelude::*;
use gpui_kit::{
    Action, Anchor, App, BorderStyle, Bounds, Context, CursorStyle, DispatchPhase, Entity,
    ExternalPaths, FocusHandle, Focusable, Hitbox, HitboxBehavior, IntoElement, KeyBinding,
    KeyDownEvent, KeyUpEvent, Modifiers, ModifiersChangedEvent, MouseButton, MouseDownEvent,
    MouseMoveEvent, MouseUpEvent, PathBuilder, Pixels, Point, Render, RenderImage, ScrollDelta,
    ScrollEvent, SharedString, Subscription, Task, Window, actions, anchored, canvas, deferred,
    div, fill, point, px, quad, rgb, size,
};
use lrs_lcd::Rect;
use lrs_theme::{ElementKind, Frame};
use rust_i18n::t;
use toml_edit::Value;

use crate::screen::geometry::{self, Grip, Guide};
use crate::screen::gesture::{Gesture, Keys, Outline, hinted, outline, target};
use crate::screen::picture;
use crate::screen::pointer::Pointer;
use crate::screen::view::{Look, View};
use crate::storage::images::Fit;
use crate::theme::catalog::{self, Item, for_sensor};
use crate::theme::editing::Editing;
use crate::theme::edits::Restack;
use crate::ui::SELECTION;
use crate::ui::pointers;
use crate::ui::state::{State, ask_for_picture};
use crate::ui::style::{round, space};

const CONTEXT: &str = "Canvas";
const BEZEL: Pixels = space::S;

actions!(
    canvas,
    [
        SelectNext,
        SelectPrevious,
        Remove,
        Duplicate,
        Forward,
        Backward,
        ToFront,
        ToBack,
        Cancel,
        Closer,
        Farther,
        Whole
    ]
);

/// Moves the selected element by pixels of the display.
#[derive(Clone, PartialEq, Debug, Action)]
#[action(namespace = canvas, no_json)]
struct Nudge([i64; 2]);

pub fn init(cx: &mut App) {
    let on = Some(CONTEXT);
    cx.bind_keys([
        KeyBinding::new("tab", SelectNext, on),
        KeyBinding::new("shift-tab", SelectPrevious, on),
        KeyBinding::new("delete", Remove, on),
        KeyBinding::new("backspace", Remove, on),
        KeyBinding::new("ctrl-d", Duplicate, on),
        KeyBinding::new("escape", Cancel, on),
        KeyBinding::new("ctrl-=", Closer, on),
        KeyBinding::new("ctrl-+", Closer, on),
        KeyBinding::new("ctrl--", Farther, on),
        KeyBinding::new("ctrl-0", Whole, on),
    ]);
    // Windows names a key by its letter in the current layout, here also the Ukrainian and the Russian.
    for (key, with_ctrl) in [("[", "ctrl-["), ("х", "ctrl-х")] {
        cx.bind_keys([
            KeyBinding::new(key, ToBack, on),
            KeyBinding::new(with_ctrl, Backward, on),
        ]);
    }
    for (key, with_ctrl) in [("]", "ctrl-]"), ("ї", "ctrl-ї"), ("ъ", "ctrl-ъ")] {
        cx.bind_keys([
            KeyBinding::new(key, ToFront, on),
            KeyBinding::new(with_ctrl, Forward, on),
        ]);
    }
    for (key, with_shift, [x, y]) in [
        ("left", "shift-left", [-1, 0]),
        ("right", "shift-right", [1, 0]),
        ("up", "shift-up", [0, -1]),
        ("down", "shift-down", [0, 1]),
    ] {
        cx.bind_keys([
            KeyBinding::new(key, Nudge([x, y]), on),
            KeyBinding::new(with_shift, Nudge([x * 10, y * 10]), on),
        ]);
    }
}

pub struct Canvas {
    state: Entity<State>,
    focus: FocusHandle,
    drawn: Option<Drawn>,
    /// Where the screen was in the last frame.
    view: Rc<Cell<Option<View>>>,
    /// Where the user moved the screen; otherwise all of it is shown.
    look: Option<Look>,
    /// The place of the display that the pointer holds while it moves the screen.
    held: Option<[f64; 2]>,
    /// Space is down: the left button moves the screen.
    has_space: bool,
    gesture: Option<Gesture>,
    guides: Vec<Guide>,
    /// The last place of the pointer during a gesture, until a frame needs it.
    moved_to: Option<(Point<Pixels>, Keys)>,
    hovered: Option<Grip>,
    /// The pointer is over the canvas. GPUI says no while keys are pressed.
    is_over: bool,
    hint: Option<usize>,
    animation: Option<Task<()>>,
    _events: [Subscription; 3],
}

struct Drawn {
    frame: Frame,
    part: Rect,
    repeat: u16,
    image: Arc<RenderImage>,
}

/// What is painted, collected before.
struct Scenery {
    hitbox: Hitbox,
    view: View,
    /// Of the screen, with its picture.
    part: Rect,
    image: Arc<RenderImage>,
    outline: Option<Outline>,
    /// The frame of the element that a click would select.
    hint: Option<[[f64; 2]; 4]>,
    guides: Vec<Guide>,
}

impl Canvas {
    pub fn new(state: Entity<State>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let focus = cx.focus_handle();
        Self {
            _events: [
                cx.observe(&state, |_, _, cx| cx.notify()),
                // Another window or field gets the release of the key.
                cx.on_blur(&focus, window, |canvas, _, cx| canvas.set_space(false, cx)),
                cx.observe_window_activation(window, |canvas, _, cx| canvas.set_space(false, cx)),
            ],
            state,
            focus,
            drawn: None,
            view: Rc::default(),
            look: None,
            held: None,
            has_space: false,
            gesture: None,
            guides: Vec::new(),
            moved_to: None,
            hovered: None,
            is_over: false,
            hint: None,
            animation: None,
        }
    }

    /// Where the screen was in the last frame.
    pub fn view(&self) -> Option<View> {
        self.view.get()
    }

    /// Adds what was dropped or clicked, with its center at `center` or that of the screen.
    pub fn add(&mut self, item: &Item, center: Option<[f64; 2]>, cx: &mut Context<Self>) {
        let Some(editing) = self.state.read(cx).editing() else {
            return;
        };
        let size = editing.scene().frame().size();
        let middle = [size.width, size.height].map(|side| f64::from(side) / 2.0);
        let center = center.unwrap_or(middle);
        let (kind, given) = match item {
            Item::Kind(kind) => (*kind, None),
            Item::Sensor(id) => match for_sensor(editing.kinds(), id) {
                Some((kind, key, value)) => (kind, Some((key, value))),
                None => return,
            },
        };
        let Some(property) = catalog::picture(kind) else {
            let given = given.into_iter().collect();
            add(&self.state, kind, given, center, cx);
            return;
        };
        let state = self.state.clone();
        cx.spawn(async move |_, cx| {
            if let Some(name) = ask_for_picture(&state, Fit::Inside(size), cx).await {
                let given = vec![(property.key, name.into())];
                cx.update(|cx| add(&state, kind, given, center, cx));
            }
        })
        .detach();
    }

    /// Adds pictures that were dropped from another program.
    fn drop_files(&mut self, files: &ExternalPaths, window: &Window, cx: &mut Context<Self>) {
        let at = window.mouse_position();
        let (Some(view), Some(editing)) = (self.view.get(), self.state.read(cx).editing()) else {
            return;
        };
        let size = editing.scene().frame().size();
        let kinds = editing.kinds().iter();
        let kind = kinds
            .filter_map(|kind| Some((kind, catalog::picture(kind)?)))
            .next();
        let Some((kind, property)) = kind.filter(|_| view.screen.contains(&at)) else {
            return;
        };
        let center = view.to_theme(at);
        for file in files.paths() {
            let state = self.state.clone();
            let importing = state.update(cx, |state, cx| {
                state.import(file.clone(), Fit::Inside(size), cx)
            });
            cx.spawn(async move |_, cx| {
                if let Some(name) = importing.await {
                    let given = vec![(property.key, name.into())];
                    cx.update(|cx| add(&state, kind, given, center, cx));
                }
            })
            .detach();
        }
    }

    /// The element that the last frame offered for a click.
    pub fn hint(&self) -> Option<usize> {
        self.hint
    }

    /// Call when another theme was opened.
    pub fn reset(&mut self, cx: &mut Context<Self>) {
        self.look = None;
        self.held = None;
        self.gesture = None;
        self.guides.clear();
        self.moved_to = None;
        self.hovered = None;
        self.hint = None;
        cx.notify();
    }

    pub fn is_busy(&self) -> bool {
        self.gesture.is_some()
    }

    fn drop_item(&mut self, item: &Item, window: &mut Window, cx: &mut Context<Self>) {
        let Some(view) = self.view.get() else { return };
        let at = window.mouse_position();
        if view.screen.contains(&at) {
            self.add(item, Some(view.to_theme(at)), cx);
            window.focus(&self.focus, cx);
        }
    }

    fn edit(&self, cx: &mut Context<Self>, edit: impl FnOnce(&mut Editing)) {
        self.state.update(cx, |state, cx| state.edit(cx, edit));
    }

    /// An edit with a key, which has to wait for the end of a gesture.
    fn key(&self, cx: &mut Context<Self>, edit: impl FnOnce(&mut Editing)) {
        if self.gesture.is_none() {
            self.edit(cx, edit);
        }
    }

    fn press(&mut self, at: Point<Pixels>, window: &mut Window, cx: &mut Context<Self>) {
        let Some(view) = self.view.get() else { return };
        window.focus(&self.focus, cx);
        if self.has_space {
            self.hold(at, cx);
            return;
        }
        self.hovered = self.grip(at, cx);
        let point = view.to_theme(at);
        self.gesture = self.state.update(cx, |state, cx| {
            state.edit(cx, |editing| Gesture::press(editing, point, view.pixel()))?
        });
        // Beside the screen there is nothing else to drag.
        if self.gesture.is_none() && !view.screen.contains(&at) {
            self.hold(at, cx);
        }
    }

    fn set_space(&mut self, is_down: bool, cx: &mut Context<Self>) {
        if self.has_space != is_down {
            self.has_space = is_down;
            cx.notify();
        }
    }

    /// The screen follows the pointer from now on.
    fn hold(&mut self, at: Point<Pixels>, cx: &mut Context<Self>) {
        if self.gesture.is_none() {
            self.held = self.view.get().map(|view| view.to_theme(at));
            cx.notify();
        }
    }

    /// Makes the screen larger by so many notches of the wheel, around `at` or its middle.
    fn zoom(&mut self, notches: f32, at: Option<Point<Pixels>>, cx: &mut Context<Self>) {
        if let Some(view) = self.view.get() {
            let at = at.unwrap_or(view.room.center());
            self.set_look(Some(view.zoomed(notches, at)), cx);
        }
    }

    fn set_look(&mut self, look: Option<Look>, cx: &mut Context<Self>) {
        self.look = look;
        cx.notify();
    }

    fn scroll(&mut self, event: &ScrollEvent, window: &Window, cx: &mut Context<Self>) {
        let Some(view) = self.view.get() else { return };
        let delta = event.delta.pixel_delta(window.line_height());
        if delta.y == px(0.0) {
            let at = event.position;
            let look = view.moved(view.to_theme(at), at + delta);
            self.set_look(Some(look), cx);
            return;
        }
        // Windows turns a notch into as many lines as its settings say.
        let notches = match event.delta {
            ScrollDelta::Lines(lines) => lines.y / 3.0,
            ScrollDelta::Pixels(pixels) => f32::from(pixels.y) / 60.0,
        };
        self.zoom(notches.clamp(-1.0, 1.0), Some(event.position), cx);
    }

    fn moved(
        &mut self,
        at: Point<Pixels>,
        keys: Keys,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.gesture.is_none() {
            let grip = self.grip(at, cx);
            if grip != self.hovered || self.hinted(at, cx) != self.hint {
                self.hovered = grip;
                cx.notify();
            }
            return;
        }
        if self.moved_to.replace((at, keys)).is_none() {
            cx.on_next_frame(window, |canvas, _, cx| canvas.follow(cx));
        }
    }

    fn grip(&self, at: Point<Pixels>, cx: &App) -> Option<Grip> {
        let view = self.view.get()?;
        let editing = self.state.read(cx).editing()?;
        let (_, grip) = target(editing, view.to_theme(at), view.pixel())?;
        Some(grip)
    }

    fn hinted(&self, at: Point<Pixels>, cx: &App) -> Option<usize> {
        let is_busy = self.is_busy() || self.held.is_some() || cx.has_active_drag();
        let is_idle = self.is_over && !is_busy && !self.has_space;
        let view = self.view.get().filter(|_| is_idle)?;
        let editing = self.state.read(cx).editing()?;
        hinted(editing, view.to_theme(at), view.pixel())
    }

    /// Brings the gesture to the last place of the pointer.
    pub fn follow(&mut self, cx: &mut Context<Self>) {
        let (Some((at, keys)), Some(view)) = (self.moved_to.take(), self.view.get()) else {
            return;
        };
        if let Some(gesture) = &mut self.gesture {
            let point = view.to_theme(at);
            let guides = self.state.update(cx, |state, cx| {
                state.edit(cx, |editing| gesture.drag(editing, point, keys))
            });
            self.guides = guides.unwrap_or_default();
            cx.notify();
        }
    }

    fn release(&mut self, cx: &mut Context<Self>) {
        self.follow(cx);
        self.guides.clear();
        if let Some(gesture) = self.gesture.take() {
            self.edit(cx, |editing| gesture.release(editing));
        }
    }

    fn cancel(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if cx.stop_active_drag(window) {
            return;
        }
        self.moved_to = None;
        self.guides.clear();
        match self.gesture.take() {
            Some(gesture) => self.edit(cx, |editing| gesture.cancel(editing)),
            None => self.edit(cx, |editing| editing.select(None)),
        }
    }

    /// The picture for this frame, and what lies over it.
    fn prepare(
        &mut self,
        room: Bounds<Pixels>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<Scenery> {
        let now = Instant::now();
        // Without `notify`: this frame already draws it.
        self.state.update(cx, |state, _| state.render(now));
        let editing = self.state.read(cx).editing()?;
        let frame = editing.scene().frame();
        let view = View::new(frame.size(), room, window.scale_factor(), self.look);
        self.view.set(Some(view));
        // In every frame, because elements come and go under a pointer that rests.
        let at = window.mouse_position();
        self.hint = self.hinted(at, cx);
        if self.gesture.is_none() {
            self.hovered = self.is_over.then(|| self.grip(at, cx)).flatten();
        }
        let editing = self.state.read(cx).editing()?;
        let hint = self.hint.and_then(|index| {
            let selection = editing.scene().elements()[index].selection()?;
            Some(geometry::frame(&selection, view.pixel()))
        });
        let outline = outline(editing, view.pixel());
        let next = editing.scene().next_frame();

        // Only what is in sight, or a large zoom would cost too much.
        let (part, repeat) = (view.visible(), view.repeat());
        let is_current =
            |drawn: &Drawn| drawn.repeat == repeat && drawn.part == part && drawn.frame == *frame;
        if !self.drawn.as_ref().is_some_and(is_current) {
            let image = Arc::new(picture::enlarge(frame, part, repeat));
            let frame = frame.clone();
            let old = self.drawn.replace(Drawn {
                frame,
                part,
                repeat,
                image,
            });
            if let Some(old) = old {
                // GPUI keeps every picture otherwise.
                cx.drop_image(old.image, Some(window));
            }
        }
        self.animation = next.map(|next| {
            let wait = next.saturating_duration_since(now);
            cx.spawn(async move |canvas, cx| {
                cx.background_executor().timer(wait).await;
                let _ = canvas.update(cx, |_, cx| cx.notify());
            })
        });
        Some(Scenery {
            hitbox: window.insert_hitbox(room, HitboxBehavior::Normal),
            view,
            part,
            image: Arc::clone(&self.drawn.as_ref()?.image),
            outline,
            hint,
            guides: self.guides.clone(),
        })
    }

    /// Our own pointer for what the mouse holds or would grab.
    fn pointer(&self, outline: Option<&Outline>) -> Option<Pointer> {
        if self.held.is_some() {
            return Some(Pointer::ClosedHand);
        }
        if self.has_space {
            return Some(Pointer::OpenHand);
        }
        Pointer::of(self.hovered?, &outline?.frame)
    }

    fn paint_pointer(&self, scenery: &Scenery, window: &mut Window, cx: &mut App) {
        let pointer = self.pointer(scenery.outline.as_ref());
        let style = match (pointer, self.hovered) {
            (Some(pointer), _) => pointer.closest(),
            (None, Some(Grip::Round(_))) => CursorStyle::PointingHand,
            _ => CursorStyle::Arrow,
        };
        // What the mouse holds decides, wherever the mouse goes.
        let is_holding = self.gesture.is_some() || self.held.is_some();
        if is_holding {
            window.set_window_cursor_style(style);
        } else {
            window.set_cursor_style(style, &scenery.hitbox);
        }
        if let Some(pointer) = pointer
            && (is_holding || self.is_over)
        {
            pointers::want(pointer, cx);
        }
    }

    fn listen(entity: &Entity<Self>, hitbox: &Hitbox, window: &mut Window) {
        let (canvas, area) = (entity.clone(), hitbox.clone());
        window.on_mouse_event(move |event: &MouseDownEvent, phase, window, cx| {
            let is_ours = phase == DispatchPhase::Bubble && area.is_hovered(window);
            if is_ours && matches!(event.button, MouseButton::Left | MouseButton::Middle) {
                canvas.update(cx, |canvas, cx| match event.button {
                    MouseButton::Left => canvas.press(event.position, window, cx),
                    _ => canvas.hold(event.position, cx),
                });
                // Otherwise the focus goes elsewhere.
                window.prevent_default();
            }
        });
        let (canvas, area) = (entity.clone(), hitbox.clone());
        window.on_mouse_event(move |event: &ScrollEvent, phase, window, cx| {
            if phase == DispatchPhase::Bubble && area.should_handle_scroll(window) {
                canvas.update(cx, |canvas, cx| canvas.scroll(event, window, cx));
            }
        });
        // Also outside: Windows reports the pointer there while a button is down.
        let (canvas, area) = (entity.clone(), hitbox.clone());
        window.on_mouse_event(move |event: &MouseMoveEvent, phase, window, cx| {
            if phase != DispatchPhase::Bubble {
                return;
            }
            canvas.update(cx, |canvas, cx| {
                // A button that was pressed elsewhere, such as on the name of a number.
                let is_elsewhere = event.pressed_button.is_some()
                    && !canvas.is_busy()
                    && canvas.held.is_none()
                    && !cx.has_active_drag();
                let is_over = area.is_hovered(window) && !is_elsewhere;
                if canvas.is_over != is_over {
                    canvas.is_over = is_over;
                    cx.notify();
                }
                if let (Some(place), Some(view)) = (canvas.held, canvas.view.get()) {
                    if event.pressed_button.is_some() {
                        canvas.set_look(Some(view.moved(place, event.position)), cx);
                    } else {
                        canvas.held = None;
                    }
                    return;
                }
                let is_held = event.pressed_button == Some(MouseButton::Left);
                if canvas.gesture.is_some() && !is_held {
                    // The release went to another window.
                    canvas.release(cx);
                } else if canvas.gesture.is_some() || is_over {
                    canvas.moved(event.position, keys(event.modifiers), window, cx);
                } else if canvas.hovered.take().is_some() {
                    cx.notify();
                }
            });
        });
        let (canvas, area) = (entity.clone(), hitbox.clone());
        window.on_mouse_event(move |event: &MouseUpEvent, phase, window, cx| {
            if phase != DispatchPhase::Capture {
                return;
            }
            canvas.update(cx, |canvas, cx| {
                if canvas.held.take().is_some() {
                    cx.notify();
                }
                if event.button == MouseButton::Left && canvas.gesture.is_some() {
                    canvas.moved_to = Some((event.position, keys(event.modifiers)));
                    canvas.release(cx);
                    canvas.is_over = area.is_hovered(window);
                    cx.notify();
                }
            });
        });
    }

    /// Buttons for the size of the screen.
    fn zoom_buttons(&self, cx: &mut Context<Self>) -> Option<impl IntoElement + use<>> {
        let view = self.view.get()?;
        let button = |id: &'static str| Button::new(id).small().ghost();
        let sign = |id: &'static str, icon: &'static str, tooltip: String| {
            button(id).icon(Icon::empty().path(icon)).tooltip(tooltip)
        };
        let farther = t!("canvas.farther").into_owned();
        let closer = t!("canvas.closer").into_owned();
        let row = div()
            .id("zoom")
            .occlude()
            .absolute()
            .left(space::M)
            .bottom(space::M)
            .flex()
            .items_center()
            .rounded(round::S)
            .border_1()
            .border_color(cx.theme().border)
            .bg(cx.theme().sidebar)
            .child(
                sign("farther", "icons/minus.svg", farther)
                    .on_click(cx.listener(|canvas, _, _, cx| canvas.zoom(-1.0, None, cx))),
            )
            .child(
                button("whole")
                    .label(format!("{} %", view.percent()))
                    .tooltip(t!("canvas.whole").into_owned())
                    .on_click(cx.listener(|canvas, _, _, cx| canvas.set_look(None, cx))),
            )
            .child(
                sign("closer", "icons/plus.svg", closer)
                    .on_click(cx.listener(|canvas, _, _, cx| canvas.zoom(1.0, None, cx))),
            );
        Some(row)
    }

    /// The value that a gesture changes, beside the pointer. On the other side of it where the
    /// window ends.
    fn beside_pointer(&self, window: &Window, cx: &App) -> Option<impl IntoElement + use<>> {
        let value = self.gesture.as_ref()?;
        let value = value.value(self.state.read(cx).editing()?)?;
        let at = window.mouse_position();
        let end = window.viewport_size();
        let at = point(
            at.x.clamp(px(0.0), end.width),
            at.y.clamp(px(0.0), end.height),
        );
        let label = div()
            .id("value")
            .test_support()
            .px(space::S)
            .py(space::XS)
            .rounded(round::S)
            .bg(rgb(SELECTION))
            .text_color(cx.theme().background)
            .text_sm()
            .child(SharedString::from(value));
        let around = Bounds::centered_at(at, size(space::L * 2.0, space::L * 2.0));
        let place = anchored().attach(around, Anchor::BottomRight).child(label);
        Some(deferred(place))
    }
}

fn keys(modifiers: Modifiers) -> Keys {
    Keys {
        alt: modifiers.alt,
        shift: modifiers.shift,
    }
}

fn add(
    state: &Entity<State>,
    kind: &'static ElementKind,
    given: Vec<(&'static str, Value)>,
    center: [f64; 2],
    cx: &mut App,
) {
    state.update(cx, |state, cx| {
        let result = state.edit(cx, |editing| editing.add_at(kind, given, center));
        if let Some(Err(error)) = result {
            state.tell(error.to_string(), cx);
        }
    });
}

fn paint(scenery: &Scenery, window: &mut Window) {
    let Scenery { view, .. } = scenery;
    let screen = view.screen;
    let bezel = Bounds::new(
        screen.origin - point(BEZEL, BEZEL),
        screen.size + size(BEZEL * 2.0, BEZEL * 2.0),
    );
    window.paint_quad(quad(
        bezel,
        round::L,
        rgb(0x08090b),
        px(1.0),
        rgb(0x3a404c),
        BorderStyle::Solid,
    ));
    let image = Arc::clone(&scenery.image);
    let place = view.bounds(scenery.part);
    let _ = window.paint_image(place, place, Default::default(), image, 0, false);

    for guide in &scenery.guides {
        let line = match *guide {
            Guide::X(x) => {
                let at = view.to_window([x.into(), 0.0]).x;
                Bounds::new(
                    point(at, screen.origin.y),
                    size(px(1.0), screen.size.height),
                )
            }
            Guide::Y(y) => {
                let at = view.to_window([0.0, y.into()]).y;
                Bounds::new(point(screen.origin.x, at), size(screen.size.width, px(1.0)))
            }
        };
        window.paint_quad(fill(line, rgb(0xff4fa0)));
    }
    let mut stroke = |frame: &[[f64; 2]; 4], width: Pixels| {
        let mut path = PathBuilder::stroke(width);
        path.add_polygon(&frame.map(|corner| view.to_window(corner)), true);
        if let Ok(path) = path.build() {
            window.paint_path(path, rgb(SELECTION));
        }
    };
    if let Some(hint) = &scenery.hint {
        stroke(hint, px(1.0));
    }
    let Some(outline) = &scenery.outline else {
        return;
    };
    stroke(&outline.frame, px(1.5));
    let mut handle = |at: [f64; 2], side: Pixels, rounding: Pixels| {
        let center = view.to_window(at);
        let bounds = Bounds::centered_at(center, size(side, side));
        window.paint_quad(quad(
            bounds,
            rounding,
            rgb(0xffffff),
            px(1.5),
            rgb(SELECTION),
            BorderStyle::Solid,
        ));
    };
    for &corner in &outline.corners {
        handle(corner, space::S, px(0.0));
    }
    for &at in &outline.rounds {
        handle(at, space::S, space::S / 2.0);
    }
}

impl Focusable for Canvas {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}

impl Render for Canvas {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let entity = cx.entity();
        let painter = entity.clone();
        let screen = canvas(
            move |room, window, cx| {
                entity.update(cx, |canvas, cx| canvas.prepare(room, window, cx))
            },
            move |_, scenery, window, cx| {
                let Some(scenery) = scenery else { return };
                paint(&scenery, window);
                painter.update(cx, |canvas, cx| canvas.paint_pointer(&scenery, window, cx));
                Self::listen(&painter, &scenery.hitbox, window);
            },
        );
        let mut stage = div()
            .id("stage")
            .test_support()
            .track_focus(&self.focus)
            .key_context(CONTEXT)
            .relative()
            .size_full()
            .overflow_hidden()
            .on_action(cx.listener(|canvas, _: &SelectNext, _, cx| {
                canvas.key(cx, |editing| editing.select_next(false));
            }))
            .on_action(cx.listener(|canvas, _: &SelectPrevious, _, cx| {
                canvas.key(cx, |editing| editing.select_next(true));
            }))
            .on_action(cx.listener(|canvas, _: &Remove, _, cx| {
                canvas.key(cx, Editing::remove_selected);
            }))
            .on_action(cx.listener(|canvas, _: &Duplicate, _, cx| {
                canvas.key(cx, Editing::duplicate_selected);
            }))
            .on_action(cx.listener(|canvas, _: &Forward, _, cx| {
                canvas.key(cx, |editing| editing.restack_selected(Restack::Forward));
            }))
            .on_action(cx.listener(|canvas, _: &Backward, _, cx| {
                canvas.key(cx, |editing| editing.restack_selected(Restack::Back));
            }))
            .on_action(cx.listener(|canvas, _: &ToFront, _, cx| {
                canvas.key(cx, |editing| editing.restack_selected(Restack::ToFront));
            }))
            .on_action(cx.listener(|canvas, _: &ToBack, _, cx| {
                canvas.key(cx, |editing| editing.restack_selected(Restack::ToBack));
            }))
            .on_action(cx.listener(|canvas, &Nudge(by): &Nudge, _, cx| {
                canvas.key(cx, |editing| editing.nudge(by));
            }))
            .on_action(cx.listener(|canvas, _: &Cancel, window, cx| canvas.cancel(window, cx)))
            .on_key_down(cx.listener(|canvas, event: &KeyDownEvent, _, cx| {
                if event.keystroke.key == "space"
                    && !event.keystroke.modifiers.modified()
                    && canvas.gesture.is_none()
                    && !event.is_held
                {
                    canvas.set_space(true, cx);
                }
            }))
            .on_key_up(cx.listener(|canvas, event: &KeyUpEvent, _, cx| {
                if event.keystroke.key == "space" {
                    canvas.set_space(false, cx);
                }
            }))
            .on_modifiers_changed(cx.listener(
                |canvas, event: &ModifiersChangedEvent, window, cx| {
                    if canvas.gesture.is_some() {
                        canvas.moved_to = Some((window.mouse_position(), keys(event.modifiers)));
                        canvas.follow(cx);
                    }
                },
            ))
            .on_action(cx.listener(|canvas, _: &Closer, _, cx| canvas.zoom(1.0, None, cx)))
            .on_action(cx.listener(|canvas, _: &Farther, _, cx| canvas.zoom(-1.0, None, cx)))
            .on_action(cx.listener(|canvas, _: &Whole, _, cx| canvas.set_look(None, cx)))
            .on_drop(cx.listener(|canvas, item: &Item, window, cx| {
                canvas.drop_item(item, window, cx);
            }))
            .on_drop(cx.listener(|canvas, files: &ExternalPaths, window, cx| {
                canvas.drop_files(files, window, cx);
            }))
            .child(screen.size_full());
        if let Some(problem) = self.state.read(cx).problem() {
            let message = div()
                .id("problem")
                .absolute()
                .inset_0()
                .p(space::XL)
                .flex()
                .items_center()
                .justify_center()
                .text_color(cx.theme().muted_foreground)
                .child(problem.clone());
            stage = stage.child(message);
        }
        stage
            .children(self.zoom_buttons(cx))
            .children(self.beside_pointer(window, cx))
    }
}
