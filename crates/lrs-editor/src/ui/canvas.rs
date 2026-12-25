//! The screen of the display, with the frame and handles of the selected element.

use std::cell::Cell;
use std::rc::Rc;
use std::sync::Arc;
use std::time::Instant;

use gpui_kit::TestSupportExt;
use gpui_kit::component::{ActiveTheme, Icon};
use gpui_kit::prelude::*;
use gpui_kit::{
    Action, App, BorderStyle, Bounds, Context, CursorStyle, DispatchPhase, Entity, ExternalPaths,
    FocusHandle, Focusable, Hitbox, HitboxBehavior, IntoElement, KeyBinding, MouseButton,
    MouseDownEvent, MouseMoveEvent, MouseUpEvent, PathBuilder, Pixels, Point, Render, RenderImage,
    SharedString, Subscription, Task, Window, actions, canvas, div, fill, point, px, quad, rgb,
    size,
};
use lrs_lcd::Size;
use lrs_theme::{ElementKind, Frame};
use toml_edit::Value;

use crate::catalog::{self, Item, for_sensor};
use crate::editing::Editing;
use crate::geometry::{Grip, Guide};
use crate::gesture::{Gesture, Keys, Outline, outline, target};
use crate::images::Fit;
use crate::picture;
use crate::ui::SELECTION;
use crate::ui::state::{State, ask_for_picture};

const CONTEXT: &str = "Canvas";
/// Around the screen, for its bezel.
const MARGIN: Pixels = px(28.0);
const BEZEL: Pixels = px(9.0);

actions!(
    canvas,
    [SelectNext, SelectPrevious, Remove, Duplicate, Cancel]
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
    ]);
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
    gesture: Option<Gesture>,
    guides: Vec<Guide>,
    /// The last place of the pointer during a gesture, until a frame needs it.
    moved_to: Option<(Point<Pixels>, Keys)>,
    hovered: Option<Grip>,
    animation: Option<Task<()>>,
    _changes: Subscription,
}

struct Drawn {
    frame: Frame,
    zoom: u16,
    image: Arc<RenderImage>,
}

/// Where the screen of the display is in the window.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct View {
    /// Of the whole area around it.
    stage: Point<Pixels>,
    screen: Bounds<Pixels>,
    /// Pixels of the PC's screen for one of the display.
    zoom: u16,
    scale_factor: f32,
}

impl View {
    pub fn new(theme: Size, room: Bounds<Pixels>, scale_factor: f32) -> Self {
        let inside = room.size - size(MARGIN * 2.0, MARGIN * 2.0);
        let zoom = picture::zoom(theme, inside, scale_factor);
        let side = |side: u16| px(f32::from(side) * f32::from(zoom) / scale_factor);
        let screen = size(side(theme.width), side(theme.height));
        // On a whole pixel, or the picture is blurred.
        let snap = |v: Pixels| px((f32::from(v) * scale_factor).round() / scale_factor);
        let origin = point(
            snap(room.origin.x + ((room.size.width - screen.width) / 2.0).max(px(0.0))),
            snap(room.origin.y + ((room.size.height - screen.height) / 2.0).max(px(0.0))),
        );
        Self {
            stage: room.origin,
            screen: Bounds::new(origin, screen),
            zoom,
            scale_factor,
        }
    }

    fn pixel(self) -> f64 {
        f64::from(self.zoom) / f64::from(self.scale_factor)
    }

    pub fn to_theme(self, at: Point<Pixels>) -> [f64; 2] {
        let way = at - self.screen.origin;
        [way.x, way.y].map(|v| f64::from(f32::from(v)) / self.pixel())
    }

    pub fn to_window(self, at: [f64; 2]) -> Point<Pixels> {
        let [x, y] = at.map(|v| px((v * self.pixel()) as f32));
        self.screen.origin + point(x, y)
    }

    /// Handles and snapping keep their size on the PC's screen.
    fn handle_zoom(self) -> f64 {
        self.pixel()
    }
}

/// What is painted, collected before.
struct Scenery {
    hitbox: Hitbox,
    view: View,
    image: Arc<RenderImage>,
    outline: Option<Outline>,
    guides: Vec<Guide>,
}

impl Canvas {
    pub fn new(state: Entity<State>, cx: &mut Context<Self>) -> Self {
        Self {
            _changes: cx.observe(&state, |_, _, cx| cx.notify()),
            state,
            focus: cx.focus_handle(),
            drawn: None,
            view: Rc::default(),
            gesture: None,
            guides: Vec::new(),
            moved_to: None,
            hovered: None,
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
        let point = view.to_theme(at);
        self.gesture = self.state.update(cx, |state, cx| {
            state.edit(cx, |editing| {
                Gesture::press(editing, point, view.handle_zoom())
            })?
        });
    }

    fn moved(
        &mut self,
        at: Point<Pixels>,
        keys: Keys,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.gesture.is_none() {
            let target = self.view.get().and_then(|view| {
                let editing = self.state.read(cx).editing()?;
                target(editing, view.to_theme(at), view.handle_zoom())
            });
            let grip = target.map(|(_, grip)| grip);
            // The icon for turning follows the pointer.
            if grip != self.hovered || grip == Some(Grip::Turn) {
                self.hovered = grip;
                cx.notify();
            }
            return;
        }
        if self.moved_to.replace((at, keys)).is_none() {
            cx.on_next_frame(window, |canvas, _, cx| canvas.follow(cx));
        }
    }

    /// Brings the gesture to the last place of the pointer.
    fn follow(&mut self, cx: &mut Context<Self>) {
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

    fn cancel(&mut self, cx: &mut Context<Self>) {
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
        let view = View::new(frame.size(), room, window.scale_factor());
        self.view.set(Some(view));
        let outline = outline(editing, view.handle_zoom());
        let next = editing.scene().next_frame();

        let is_current = |drawn: &Drawn| drawn.zoom == view.zoom && drawn.frame == *frame;
        if !self.drawn.as_ref().is_some_and(is_current) {
            let image = Arc::new(picture::enlarge(frame, view.zoom));
            let frame = frame.clone();
            let old = self.drawn.replace(Drawn {
                frame,
                zoom: view.zoom,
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
            image: Arc::clone(&self.drawn.as_ref()?.image),
            outline,
            guides: self.guides.clone(),
        })
    }

    fn cursor(&self, outline: Option<&Outline>) -> CursorStyle {
        match self.hovered {
            Some(Grip::Corner(corner)) => outline.map_or(CursorStyle::Arrow, |outline| {
                let [a, b] = [corner, (corner + 2) % 4].map(|corner| outline.frame[corner]);
                resize_cursor(a[0] - b[0], a[1] - b[1])
            }),
            Some(Grip::Round(_)) => CursorStyle::PointingHand,
            Some(Grip::Turn) => CursorStyle::Crosshair,
            Some(Grip::Body) | None => CursorStyle::Arrow,
        }
    }

    fn listen(entity: &Entity<Self>, hitbox: &Hitbox, window: &mut Window) {
        let keys = |modifiers: gpui_kit::Modifiers| Keys {
            alt: modifiers.alt,
            shift: modifiers.shift,
        };
        let (canvas, area) = (entity.clone(), hitbox.clone());
        window.on_mouse_event(move |event: &MouseDownEvent, phase, window, cx| {
            let is_ours = phase == DispatchPhase::Bubble && area.is_hovered(window);
            if is_ours && event.button == MouseButton::Left {
                canvas.update(cx, |canvas, cx| canvas.press(event.position, window, cx));
                // Otherwise the focus goes elsewhere.
                window.prevent_default();
            }
        });
        // Also outside: Windows reports the pointer there while a button is down.
        let (canvas, area) = (entity.clone(), hitbox.clone());
        window.on_mouse_event(move |event: &MouseMoveEvent, phase, window, cx| {
            if phase != DispatchPhase::Bubble {
                return;
            }
            canvas.update(cx, |canvas, cx| {
                let is_held = event.pressed_button == Some(MouseButton::Left);
                if canvas.gesture.is_some() && !is_held {
                    // The release went to another window.
                    canvas.release(cx);
                } else if canvas.gesture.is_some() || area.is_hovered(window) {
                    canvas.moved(event.position, keys(event.modifiers), window, cx);
                } else if canvas.hovered.take().is_some() {
                    cx.notify();
                }
            });
        });
        let canvas = entity.clone();
        window.on_mouse_event(move |event: &MouseUpEvent, phase, _, cx| {
            if phase == DispatchPhase::Capture && event.button == MouseButton::Left {
                canvas.update(cx, |canvas, cx| {
                    if canvas.gesture.is_some() {
                        let last = (event.position, keys(event.modifiers));
                        canvas.moved_to = Some(last);
                        canvas.release(cx);
                    }
                });
            }
        });
    }

    /// The value that a gesture changes, or the icon for turning, beside the pointer.
    fn beside_pointer(&self, window: &Window, cx: &App) -> Option<gpui_kit::AnyElement> {
        let view = self.view.get()?;
        let at = window.mouse_position() - view.stage + point(px(16.0), px(16.0));
        let place = div().absolute().left(at.x).top(at.y);
        let theme = cx.theme();
        if let Some(gesture) = &self.gesture {
            let value = gesture.value(self.state.read(cx).editing()?)?;
            let label = place
                .id("value")
                .px_2()
                .py_0p5()
                .rounded_md()
                .bg(rgb(SELECTION))
                .text_color(theme.background)
                .text_sm()
                .child(SharedString::from(value));
            return Some(label.into_any_element());
        }
        let icon = Icon::empty().path("icons/rotate-cw.svg");
        (self.hovered == Some(Grip::Turn)).then(|| place.child(icon).into_any_element())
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

fn resize_cursor(x: f64, y: f64) -> CursorStyle {
    // Eighths of a turn; opposite directions share a pointer.
    match (y.atan2(x).to_degrees() / 45.0).round() as i32 & 3 {
        0 => CursorStyle::ResizeLeftRight,
        1 => CursorStyle::ResizeUpLeftDownRight,
        2 => CursorStyle::ResizeUpDown,
        _ => CursorStyle::ResizeUpRightDownLeft,
    }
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
        px(10.0),
        rgb(0x08090b),
        px(1.0),
        rgb(0x3a404c),
        BorderStyle::Solid,
    ));
    let image = Arc::clone(&scenery.image);
    let _ = window.paint_image(screen, screen, Default::default(), image, 0, false);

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
    let Some(outline) = &scenery.outline else {
        return;
    };
    let mut path = PathBuilder::stroke(px(1.5));
    path.add_polygon(&outline.frame.map(|corner| view.to_window(corner)), true);
    if let Ok(path) = path.build() {
        window.paint_path(path, rgb(SELECTION));
    }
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
        handle(corner, px(9.0), px(2.0));
    }
    for &round in &outline.rounds {
        handle(round, px(8.0), px(4.0));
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
                let cursor = painter.read(cx).cursor(scenery.outline.as_ref());
                window.set_cursor_style(cursor, &scenery.hitbox);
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
            .on_action(cx.listener(|canvas, &Nudge(by): &Nudge, _, cx| {
                canvas.key(cx, |editing| editing.nudge(by));
            }))
            .on_action(cx.listener(|canvas, _: &Cancel, _, cx| canvas.cancel(cx)))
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
                .p_8()
                .flex()
                .items_center()
                .justify_center()
                .text_color(cx.theme().muted_foreground)
                .child(problem.clone());
            stage = stage.child(message);
        }
        stage.children(self.beside_pointer(window, cx))
    }
}
