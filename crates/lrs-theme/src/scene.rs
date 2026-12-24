use std::collections::HashMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Weak};
use std::time::{Duration, Instant};

use ab_glyph::{FontArc, FontVec};
use lrs_lcd::{Info, PixelFormat, Rect, Size, Update};
use lrs_sensors::{Snapshot, Value};

use crate::diff::changed_rects;
use crate::element::Limit;
use crate::frame::{Frame, Picture, clip};
use crate::template::find;
use crate::text::Text;
use crate::theme::{self, Background, Direction, Element, Theme, ThemeError};

pub const ANIMATION: Duration = Duration::from_millis(400);
// Two Windows timer ticks of 15.6 ms; waiting 33 ms would take three.
const FRAME_INTERVAL: Duration = Duration::from_millis(30);

/// Pixels to send to the display, as RGB rows.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Patch {
    pub rect: Rect,
    pub rgb: Vec<u8>,
}

/// A theme with its current values, and the frame the display shows.
pub struct Scene {
    format: PixelFormat,
    update: Update,
    sensors: Vec<String>,
    /// The background and the static elements below the first changing one.
    base: Frame,
    /// The elements above `base`.
    layers: Vec<Layer>,
    shown: Frame,
    display_is_known: bool,
    last_render: Option<Instant>,
}

impl Scene {
    pub fn new(theme: Theme, info: Info) -> Result<Self, ThemeError> {
        let Size { width, height } = info.size;
        let size = theme.size;
        if size != info.size && (size.height, size.width) != (width, height) {
            return Err(ThemeError::new(
                Path::new("theme.toml"),
                format!(
                    "the theme is {}x{}, but the display is {width}x{height}",
                    size.width, size.height
                ),
            ));
        }

        let mut assets = Assets::default();
        let mut base = Frame::new(size, [0; 3]);
        match &theme.background {
            Background::Color(color) => base.fill(0, 0, size, *color),
            Background::Image(path) => base.draw(0, 0, &*assets.picture(path)?),
        }

        let mut sensors: Vec<String> = Vec::new();
        let mut layers = Vec::new();
        for element in theme.elements {
            let ids = element_sensors(&element);
            let is_static = ids.is_empty();
            for id in ids {
                if !sensors.contains(&id) {
                    sensors.push(id);
                }
            }
            let layer = Layer::new(element, &mut assets, size)?;
            if is_static && layers.is_empty() {
                layer.draw(&mut base, whole(size));
            } else {
                layers.push(layer);
            }
        }

        Ok(Self {
            format: info.format,
            update: info.update,
            sensors,
            base,
            layers,
            shown: Frame::new(size, [0; 3]),
            display_is_known: false,
            last_render: None,
        })
    }

    pub fn landscape(&self) -> bool {
        let size = self.shown.size();
        size.width > size.height
    }

    /// Every sensor id the theme mentions, once each.
    pub fn sensors(&self) -> impl Iterator<Item = &str> + Clone {
        self.sensors.iter().map(String::as_str)
    }

    /// The sensors of the theme that are not in `snapshot`, not even without a value.
    pub fn missing<'a>(&'a self, snapshot: &Snapshot) -> Vec<&'a str> {
        self.sensors()
            .filter(|id| find(snapshot, id).is_none())
            .collect()
    }

    pub fn set_values(&mut self, snapshot: &Snapshot, now: Instant) {
        let screen = self.shown.size();
        for layer in &mut self.layers {
            match layer {
                Layer::Text(text) => text.set_values(snapshot, screen),
                Layer::Bar(bar) => bar.set_values(snapshot, now),
                Layer::Image(_) => {}
            }
        }
    }

    /// When to render again, or `None` when nothing moves.
    pub fn next_frame(&self) -> Option<Instant> {
        let started = self.layers.iter().filter_map(|layer| match layer {
            Layer::Bar(bar) => bar.started,
            _ => None,
        });
        let first = started.min()?;
        Some(self.last_render.map_or(first, |last| last + FRAME_INTERVAL))
    }

    /// The pixels to send, in order. They count as shown from now on.
    pub fn render(&mut self, now: Instant) -> Vec<Patch> {
        self.last_render = Some(now);
        let screen = self.shown.size();
        let dirty: Vec<Rect> = self
            .layers
            .iter_mut()
            .filter_map(|layer| layer.advance(now, screen))
            .collect();

        let changed = if self.display_is_known {
            dirty
                .into_iter()
                .flat_map(|area| self.redraw(area))
                .collect()
        } else {
            self.display_is_known = true;
            self.shown.paste(0, 0, &self.base);
            for layer in &self.layers {
                layer.draw(&mut self.shown, whole(screen));
            }
            vec![whole(screen)]
        };

        let patch = |rect| Patch {
            rect,
            rgb: self.shown.copy_rect(rect),
        };
        match self.update {
            Update::Rects { max_pixels, .. } => changed
                .into_iter()
                .flat_map(|rect| strips(rect, max_pixels))
                .map(patch)
                .collect(),
            Update::FullFrame if changed.is_empty() => Vec::new(),
            Update::FullFrame => vec![patch(whole(screen))],
        }
    }

    /// Call when the display may show something else, for example after a failed send.
    pub fn invalidate(&mut self) {
        self.display_is_known = false;
    }

    /// What the display shows after the last patches.
    pub fn frame(&self) -> &Frame {
        &self.shown
    }

    /// Updates `area` of the shown frame and returns the parts that look different on the display.
    fn redraw(&mut self, area: Rect) -> Vec<Rect> {
        let mut fresh = self.base.crop(area);
        for layer in &self.layers {
            layer.draw(&mut fresh, area);
        }
        let command_cost = match self.update {
            Update::Rects { command_cost, .. } => command_cost,
            Update::FullFrame => 0,
        };
        let changed = changed_rects(area, command_cost, |x, y| {
            let new = fresh.pixel(x - area.x, y - area.y);
            self.format.quantize(new) != self.format.quantize(self.shown.pixel(x, y))
        });
        self.shown.paste(area.x, area.y, &fresh);
        changed
    }
}

fn element_sensors(element: &Element) -> Vec<String> {
    match element {
        Element::Text(text) => text.template.sensors().map(str::to_owned).collect(),
        Element::Bar(bar) => {
            let limits = bar.range.iter().filter_map(|limit| match limit {
                Limit::Number(_) => None,
                Limit::Sensor(id) => Some(id.clone()),
            });
            std::iter::once(bar.sensor.clone()).chain(limits).collect()
        }
        Element::Image(_) => Vec::new(),
    }
}

#[derive(Default)]
struct Assets {
    fonts: HashMap<PathBuf, FontArc>,
    /// Weak, so that a picture is freed once it is part of the base.
    pictures: HashMap<PathBuf, Weak<Picture>>,
}

impl Assets {
    fn font(&mut self, path: &Path) -> Result<FontArc, ThemeError> {
        if let Some(font) = self.fonts.get(path) {
            return Ok(font.clone());
        }
        let data = fs::read(path).map_err(|err| ThemeError::new(path, err))?;
        let font = FontVec::try_from_vec(data)
            .map_err(|_| ThemeError::new(path, "broken or not a TrueType or OpenType font"))?;
        let font = FontArc::new(font);
        self.fonts.insert(path.to_owned(), font.clone());
        Ok(font)
    }

    fn picture(&mut self, path: &Path) -> Result<Arc<Picture>, ThemeError> {
        if let Some(picture) = self.pictures.get(path).and_then(Weak::upgrade) {
            return Ok(picture);
        }
        let picture = Picture::load(path).map_err(|err| ThemeError::new(path, err))?;
        let picture = Arc::new(picture);
        self.pictures
            .insert(path.to_owned(), Arc::downgrade(&picture));
        Ok(picture)
    }
}

enum Layer {
    Text(Text),
    Bar(Bar),
    Image(Image),
}

impl Layer {
    fn new(element: Element, assets: &mut Assets, screen: Size) -> Result<Self, ThemeError> {
        Ok(match element {
            Element::Text(spec) => {
                let font = assets.font(&spec.font)?;
                Self::Text(Text::new(spec, font, screen))
            }
            Element::Bar(spec) => Self::Bar(Bar::new(spec)),
            Element::Image(spec) => Self::Image(Image {
                picture: assets.picture(&spec.path)?,
                at: spec.at,
            }),
        })
    }

    /// Moves to `now` and returns the area that may look different since the last call.
    fn advance(&mut self, now: Instant, screen: Size) -> Option<Rect> {
        match self {
            Self::Text(text) => text.take_dirty(),
            Self::Bar(bar) => bar.advance(now, screen),
            Self::Image(_) => None,
        }
    }

    /// Draws the part inside `area` into `target`, a frame of just that area.
    fn draw(&self, target: &mut Frame, area: Rect) {
        match self {
            Self::Text(text) => text.draw(target, area),
            Self::Bar(bar) => bar.draw(target, area),
            Self::Image(image) => {
                let [x, y] = relative(image.at, area);
                target.draw(x, y, &image.picture);
            }
        }
    }
}

struct Image {
    picture: Arc<Picture>,
    at: [i32; 2],
}

struct Bar {
    spec: theme::Bar,
    from: f64,
    target: f64,
    /// When the bar left `from`, or `None` at rest.
    started: Option<Instant>,
    filled: u16,
}

impl Bar {
    fn new(spec: theme::Bar) -> Self {
        Self {
            spec,
            from: 0.0,
            target: 0.0,
            started: None,
            filled: 0,
        }
    }

    fn set_values(&mut self, snapshot: &Snapshot, now: Instant) {
        match self.fraction(snapshot) {
            None => {
                self.target = 0.0;
                self.started = None;
            }
            Some(target) if target != self.target => {
                self.from = self.position(now);
                self.target = target;
                self.started = Some(now);
            }
            Some(_) => {}
        }
    }

    fn fraction(&self, snapshot: &Snapshot) -> Option<f64> {
        let number = |id: &str| match find(snapshot, id)?.value {
            Some(Value::Number(number)) => Some(number),
            _ => None,
        };
        let limit = |limit: &Limit| match limit {
            Limit::Number(limit) => Some(*limit),
            Limit::Sensor(id) => number(id),
        };
        let value = number(&self.spec.sensor)?;
        let [min, max] = &self.spec.range;
        let (min, max) = (limit(min)?, limit(max)?);
        let fraction = (value - min) / (max - min);
        (min < max && !fraction.is_nan()).then(|| fraction.clamp(0.0, 1.0))
    }

    fn position(&self, now: Instant) -> f64 {
        let Some(started) = self.started else {
            return self.target;
        };
        let elapsed = now.saturating_duration_since(started);
        let left = 1.0 - elapsed.div_duration_f64(ANIMATION).min(1.0);
        self.target + (self.from - self.target) * left.powi(3)
    }

    fn advance(&mut self, now: Instant, screen: Size) -> Option<Rect> {
        let before = self.filled;
        self.filled = self.pixels(self.position(now));
        // The rest of the way would not be visible.
        if self.filled == self.pixels(self.target) {
            self.started = None;
        }
        let (at, size) = self.strip(before.min(self.filled), before.max(self.filled));
        on_screen(at, size, screen)
    }

    fn pixels(&self, fraction: f64) -> u16 {
        let Size { width, height } = self.spec.size;
        let length = match self.spec.direction {
            Direction::Right | Direction::Left => width,
            Direction::Up | Direction::Down => height,
        };
        (fraction * f64::from(length)).round() as u16
    }

    /// The part between `from` and `to` pixels along the bar's direction.
    fn strip(&self, from: u16, to: u16) -> ([i32; 2], Size) {
        let Size { width, height } = self.spec.size;
        let [x, y] = self.spec.at;
        let length = to - from;
        let across = Size {
            width: length,
            height,
        };
        let along = Size {
            width,
            height: length,
        };
        match self.spec.direction {
            Direction::Right => ([x.saturating_add(from.into()), y], across),
            Direction::Left => ([x.saturating_add((width - to).into()), y], across),
            Direction::Down => ([x, y.saturating_add(from.into())], along),
            Direction::Up => ([x, y.saturating_add((height - to).into())], along),
        }
    }

    fn draw(&self, target: &mut Frame, area: Rect) {
        let [x, y] = relative(self.spec.at, area);
        target.fill(x, y, self.spec.size, self.spec.track);
        let (at, size) = self.strip(0, self.filled);
        let [x, y] = relative(at, area);
        target.fill(x, y, size, self.spec.color);
    }
}

fn whole(size: Size) -> Rect {
    Rect {
        x: 0,
        y: 0,
        width: size.width,
        height: size.height,
    }
}

pub(crate) fn relative([x, y]: [i32; 2], area: Rect) -> [i32; 2] {
    [
        x.saturating_sub(area.x.into()),
        y.saturating_sub(area.y.into()),
    ]
}

pub(crate) fn on_screen([x, y]: [i32; 2], size: Size, screen: Size) -> Option<Rect> {
    let columns = clip(x, size.width, screen.width);
    let rows = clip(y, size.height, screen.height);
    (!columns.is_empty() && !rows.is_empty()).then(|| Rect {
        x: columns.start as u16,
        y: rows.start as u16,
        width: columns.len() as u16,
        height: rows.len() as u16,
    })
}

fn strips(rect: Rect, max_pixels: u32) -> impl Iterator<Item = Rect> {
    let max_pixels = max_pixels.max(1);
    let width = u32::from(rect.width).min(max_pixels) as u16;
    let height = u32::from(rect.height).min(max_pixels / u32::from(width)) as u16;
    let rows = (0..rect.height).step_by(height.into());
    rows.flat_map(move |y| {
        let columns = (0..rect.width).step_by(width.into());
        columns.map(move |x| Rect {
            x: rect.x + x,
            y: rect.y + y,
            width: width.min(rect.width - x),
            height: height.min(rect.height - y),
        })
    })
}

#[cfg(test)]
pub(crate) mod tests {
    use std::path::{Path, PathBuf};

    use lrs_sensors::{Group, GroupKind, Kind};

    use super::*;
    use crate::template::Template;
    use crate::theme::{Align, Direction};

    const SCREEN: Size = Size {
        width: 120,
        height: 160,
    };
    const MAX_PIXELS: u32 = 1000;
    const WHITE: [u8; 4] = [255; 4];
    const RED: [u8; 4] = [255, 0, 0, 255];
    const BLUE: [u8; 4] = [0, 0, 255, 255];

    fn info(update: Update) -> Info {
        Info {
            size: SCREEN,
            format: PixelFormat::Rgb565,
            update,
        }
    }

    fn rects() -> Info {
        info(Update::Rects {
            command_cost: 11,
            max_pixels: MAX_PIXELS,
        })
    }

    fn theme(elements: Vec<Element>) -> Theme {
        Theme {
            name: "T".into(),
            size: SCREEN,
            background: Background::Color([12, 14, 20, 255]),
            elements,
        }
    }

    fn scene(elements: Vec<Element>) -> Scene {
        Scene::new(theme(elements), rects()).unwrap()
    }

    pub(crate) fn arial() -> PathBuf {
        let windows = std::env::var_os("WINDIR").unwrap_or_else(|| "C:\\Windows".into());
        Path::new(&windows).join("Fonts").join("arial.ttf")
    }

    fn text(template: &str, at: [i32; 2], align: Align, color: [u8; 4]) -> Element {
        Element::Text(theme::Text {
            template: Template::parse(template).unwrap(),
            at,
            align,
            font: arial(),
            font_size: 30.0,
            color,
        })
    }

    fn bar(sensor: &str, at: [i32; 2], color: [u8; 4]) -> theme::Bar {
        theme::Bar {
            sensor: sensor.into(),
            at,
            size: Size {
                width: 100,
                height: 10,
            },
            range: [Limit::Number(0.0), Limit::Number(100.0)],
            color,
            track: [0; 4],
            direction: Direction::Right,
        }
    }

    fn red_bar() -> Element {
        Element::Bar(bar("a/x", [10, 20], RED))
    }

    fn values(values: &[(&'static str, Option<f64>)]) -> Snapshot {
        let mut group = Group::new("a", GroupKind::Cpu, "A");
        for &(id, value) in values {
            group.number(id, id, Kind::Load, value);
        }
        Snapshot {
            groups: vec![group],
            diagnostics: vec![],
        }
    }

    fn x(value: f64) -> Snapshot {
        values(&[("x", Some(value))])
    }

    fn ms(millis: u64) -> Duration {
        Duration::from_millis(millis)
    }

    fn at_rest(elements: Vec<Element>, snapshot: &Snapshot) -> Scene {
        let mut scene = scene(elements);
        let now = Instant::now();
        scene.set_values(snapshot, now);
        scene.render(now);
        scene.render(now + ANIMATION);
        assert_eq!(scene.next_frame(), None);
        scene
    }

    fn filled(scene: &Scene) -> usize {
        (0..SCREEN.width)
            .filter(|&x| scene.frame().pixel(x, 25) == [255, 0, 0])
            .count()
    }

    fn quantized(frame: &Frame) -> Vec<[u8; 3]> {
        let size = frame.size();
        (0..size.height)
            .flat_map(|y| (0..size.width).map(move |x| (x, y)))
            .map(|(x, y)| PixelFormat::Rgb565.quantize(frame.pixel(x, y)))
            .collect()
    }

    struct Screen(Vec<Option<[u8; 3]>>);

    impl Screen {
        fn new() -> Self {
            Self(vec![
                None;
                usize::from(SCREEN.width) * usize::from(SCREEN.height)
            ])
        }

        fn apply(&mut self, patches: &[Patch]) {
            for Patch { rect, rgb } in patches {
                let pixels = usize::from(rect.width) * usize::from(rect.height);
                assert!(pixels > 0 && pixels <= MAX_PIXELS as usize);
                assert_eq!(rgb.len(), pixels * 3);
                for (i, color) in rgb.as_chunks::<3>().0.iter().enumerate() {
                    let x = usize::from(rect.x) + i % usize::from(rect.width);
                    let y = usize::from(rect.y) + i / usize::from(rect.width);
                    self.0[y * usize::from(SCREEN.width) + x] =
                        Some(PixelFormat::Rgb565.quantize(*color));
                }
            }
        }

        fn shows(&self, frame: &Frame) -> bool {
            quantized(frame).into_iter().map(Some).eq(self.0.clone())
        }
    }

    fn random(seed: u32) -> impl FnMut(u64) -> u64 {
        let mut state = seed;
        move |limit| {
            state ^= state << 13;
            state ^= state >> 17;
            state ^= state << 5;
            u64::from(state) % limit
        }
    }

    fn overlapping() -> Vec<Element> {
        let vertical = theme::Bar {
            size: Size {
                width: 30,
                height: 120,
            },
            direction: Direction::Up,
            track: [80, 80, 0, 90],
            ..bar("a/y", [50, 10], [0, 200, 90, 120])
        };
        let leftward = theme::Bar {
            direction: Direction::Left,
            range: [Limit::Number(0.0), Limit::Sensor("a/z".into())],
            ..bar("a/x", [-20, 45], [90, 0, 200, 60])
        };
        vec![
            text("under", [5, 40], Align::Left, WHITE),
            Element::Bar(bar("a/x", [10, 30], [255, 0, 0, 100])),
            text("{a/x|0}%", [110, 50], Align::Right, [255, 255, 255, 130]),
            Element::Bar(vertical),
            text("fixed", [60, 60], Align::Center, [0, 255, 255, 140]),
            Element::Bar(leftward),
            text("{a/y|1} {a/z}", [60, 70], Align::Center, [200, 90, 10, 200]),
        ]
    }

    #[test]
    fn patches_reproduce_the_frame() {
        let mut random = random(0x9E37_79B9);
        let mut scene = scene(overlapping());
        let mut redrawn = self::scene(overlapping());
        let mut screen = Screen::new();
        let mut now = Instant::now();
        for step in 0..100 {
            let mut value = || (random(8) > 0).then(|| random(1200) as f64 / 10.0);
            let snapshot = values(&[("x", value()), ("y", value()), ("z", value())]);
            for scene in [&mut scene, &mut redrawn] {
                scene.set_values(&snapshot, now);
            }
            for _ in 0..random(4) {
                screen.apply(&scene.render(now));
                assert!(screen.shows(scene.frame()), "step {step}");
                redrawn.invalidate();
                redrawn.render(now);
                assert!(scene.frame() == redrawn.frame(), "step {step}");
                now += ms(random(250));
            }
            if step % 10 == 9 {
                now += ANIMATION;
                screen.apply(&scene.render(now));
                assert_eq!(scene.next_frame(), None);
                let fresh = at_rest(overlapping(), &snapshot);
                assert!(screen.shows(fresh.frame()), "step {step}");
                redrawn.render(now);
            }
        }
    }

    #[test]
    fn first_render_covers_the_screen() {
        let mut scene = scene(overlapping());
        let mut screen = Screen::new();
        screen.apply(&scene.render(Instant::now()));
        assert!(screen.shows(scene.frame()));
    }

    #[test]
    fn strips_are_never_bigger_than_allowed() {
        for max_pixels in [0, 1, 7, 120, 121, 6400, u32::MAX] {
            let rect = Rect {
                x: 3,
                y: 5,
                width: 120,
                height: 50,
            };
            let mut covered = 0;
            for strip in strips(rect, max_pixels) {
                let pixels = u32::from(strip.width) * u32::from(strip.height);
                assert!(pixels <= max_pixels.max(1), "{strip:?}");
                assert!(strip.x >= 3 && strip.x + strip.width <= 123);
                assert!(strip.y >= 5 && strip.y + strip.height <= 55);
                covered += pixels;
            }
            assert_eq!(covered, 120 * 50);
        }
    }

    #[test]
    fn same_values_render_nothing() {
        let mut scene = at_rest(overlapping(), &x(40.0));
        let now = Instant::now() + ms(5000);
        scene.set_values(&x(40.0), now);
        assert_eq!(scene.next_frame(), None);
        assert!(scene.render(now).is_empty());
    }

    #[test]
    fn shorter_text_leaves_nothing_behind() {
        let label = || {
            vec![text(
                "{a/x|0}%",
                [100, 60],
                Align::Right,
                [255, 255, 255, 150],
            )]
        };
        let mut scene = scene(label());
        let mut screen = Screen::new();
        let now = Instant::now();
        for value in [100.0, 7.0] {
            scene.set_values(&x(value), now);
            screen.apply(&scene.render(now));
        }
        assert!(screen.shows(at_rest(label(), &x(7.0)).frame()));
    }

    #[test]
    fn values_skipped_between_renders_leave_nothing_behind() {
        let label = || vec![text("{a/x|0}%", [100, 60], Align::Right, WHITE)];
        let mut scene = at_rest(label(), &x(100.0));
        let now = Instant::now();
        scene.set_values(&x(7.0), now);
        scene.set_values(&x(8.0), now);
        scene.render(now);
        assert!(scene.frame() == at_rest(label(), &x(8.0)).frame());
    }

    #[test]
    fn only_the_changed_part_is_sent() {
        let mut scene = at_rest(vec![red_bar()], &x(50.0));
        let now = Instant::now() + ms(5000);
        scene.set_values(&x(60.0), now);
        scene.render(now);
        let patches = scene.render(now + ANIMATION);
        let sent: Vec<Rect> = patches.iter().map(|patch| patch.rect).collect();
        assert_eq!(
            sent,
            [Rect {
                x: 60,
                y: 20,
                width: 10,
                height: 10
            }]
        );
    }

    #[test]
    fn bar_glides() {
        let mut scene = scene(vec![red_bar()]);
        let now = Instant::now();
        scene.set_values(&x(100.0), now);
        scene.render(now);
        assert_eq!(filled(&scene), 0);
        scene.render(now + ms(200));
        assert!((51..100).contains(&filled(&scene)));
        assert!(scene.next_frame().is_some());
        scene.render(now + ms(400));
        assert_eq!(filled(&scene), 100);
        assert_eq!(scene.next_frame(), None);
    }

    #[test]
    fn bar_redirects_from_its_current_position() {
        let mut scene = scene(vec![red_bar()]);
        let now = Instant::now();
        scene.set_values(&x(100.0), now);
        let turn = now + ms(200);
        scene.render(turn);
        let before = filled(&scene);
        scene.set_values(&x(0.0), turn);
        assert!(scene.render(turn).is_empty());
        assert_eq!(filled(&scene), before);
        scene.render(turn + ms(100));
        assert!((1..before).contains(&filled(&scene)));
        scene.render(turn + ms(400));
        assert_eq!(filled(&scene), 0);
    }

    #[test]
    fn frames_are_capped() {
        let mut scene = scene(vec![red_bar()]);
        let now = Instant::now();
        scene.set_values(&x(100.0), now);
        for elapsed in [0, 50, 90] {
            scene.render(now + ms(elapsed));
            assert_eq!(scene.next_frame(), Some(now + ms(elapsed + 30)));
        }
    }

    #[test]
    fn a_move_below_one_pixel_needs_no_frames() {
        let mut scene = at_rest(vec![red_bar()], &x(50.0));
        let now = Instant::now() + ms(5000);
        scene.set_values(&x(50.2), now);
        assert!(scene.render(now).is_empty());
        assert_eq!(scene.next_frame(), None);
    }

    #[test]
    fn bars_grow_in_their_direction() {
        for (direction, rect) in [
            (Direction::Right, [10, 20, 5, 40]),
            (Direction::Left, [25, 20, 5, 40]),
            (Direction::Down, [10, 20, 20, 10]),
            (Direction::Up, [10, 50, 20, 10]),
        ] {
            let element = Element::Bar(theme::Bar {
                size: Size {
                    width: 20,
                    height: 40,
                },
                direction,
                ..bar("a/x", [10, 20], RED)
            });
            let scene = at_rest(vec![element], &x(25.0));
            let [left, top, width, height] = rect;
            for y in 0..SCREEN.height {
                for x in 0..SCREEN.width {
                    let inside =
                        (left..left + width).contains(&x) && (top..top + height).contains(&y);
                    let red = scene.frame().pixel(x, y) == [255, 0, 0];
                    assert_eq!(red, inside, "{direction:?} ({x}, {y})");
                }
            }
        }
    }

    #[test]
    fn static_element_above_a_bar_stays_on_top() {
        let elements = || vec![red_bar(), text("HHHH", [10, 40], Align::Left, BLUE)];
        let mut scene = scene(elements());
        let now = Instant::now();
        scene.set_values(&x(100.0), now);
        for elapsed in (0..=400).step_by(40) {
            scene.render(now + ms(elapsed));
        }
        let row = |scene: &Scene| -> Vec<_> {
            (0..SCREEN.width)
                .map(|x| scene.frame().pixel(x, 25))
                .collect()
        };
        assert!(row(&scene).contains(&[0, 0, 255]));
        assert!(row(&scene).contains(&[255, 0, 0]));
        assert!(scene.frame() == at_rest(elements(), &x(100.0)).frame());
    }

    #[test]
    fn full_frame_displays_get_one_patch() {
        let mut scene = Scene::new(theme(vec![red_bar()]), info(Update::FullFrame)).unwrap();
        let now = Instant::now();
        let check = |patches: Vec<Patch>, scene: &Scene| {
            assert_eq!(patches.len(), 1);
            assert_eq!(patches[0].rect, whole(SCREEN));
            assert_eq!(patches[0].rgb, scene.frame().copy_rect(patches[0].rect));
        };
        check(scene.render(now), &scene);
        assert!(scene.render(now).is_empty());
        scene.set_values(&x(50.0), now);
        check(scene.render(now + ANIMATION), &scene);
    }

    #[test]
    fn invalidate_sends_everything_again() {
        let mut scene = at_rest(overlapping(), &x(40.0));
        let before = scene.frame().clone();
        scene.invalidate();
        let mut screen = Screen::new();
        screen.apply(&scene.render(Instant::now() + ms(5000)));
        assert!(screen.shows(&before));
        assert!(scene.render(Instant::now() + ms(5000)).is_empty());
    }

    #[test]
    fn wrong_size_is_an_error() {
        let mut theme = theme(vec![]);
        theme.size.width += 1;
        let error = Scene::new(theme, rects()).err().unwrap().to_string();
        assert!(
            error.contains("121x160") && error.contains("120x160"),
            "{error}"
        );
    }

    #[test]
    fn landscape() {
        let revision_a = Info {
            size: Size {
                width: 320,
                height: 480,
            },
            ..rects()
        };
        for (width, height, landscape) in [(320, 480, false), (480, 320, true)] {
            let size = Size { width, height };
            let theme = Theme {
                size,
                ..theme(vec![])
            };
            let scene = Scene::new(theme, revision_a).unwrap();
            assert_eq!(scene.landscape(), landscape);
            assert_eq!(scene.frame().size(), size);
        }
    }

    #[test]
    fn elements_outside_the_screen_are_clipped() {
        for at in [
            [-50, -50],
            [10_000, 10_000],
            [i32::MAX, 0],
            [0, i32::MAX],
            [i32::MIN, i32::MIN],
            [-5, 5],
            [115, 155],
        ] {
            for align in [Align::Left, Align::Center, Align::Right] {
                let mut elements = vec![text("static", at, align, WHITE)];
                for direction in [
                    Direction::Right,
                    Direction::Left,
                    Direction::Up,
                    Direction::Down,
                ] {
                    elements.push(Element::Bar(theme::Bar {
                        direction,
                        ..bar("a/x", at, RED)
                    }));
                }
                elements.push(text("{a/x|0}%", at, align, WHITE));
                elements.push(text("static", at, align, WHITE));
                let mut scene = scene(elements);
                let mut screen = Screen::new();
                let now = Instant::now();
                screen.apply(&scene.render(now));
                scene.set_values(&x(70.0), now);
                for elapsed in [0, 100, 400] {
                    screen.apply(&scene.render(now + ms(elapsed)));
                }
                assert!(screen.shows(scene.frame()), "{at:?}");
            }
        }
    }

    #[test]
    fn unknown_characters_do_not_panic() {
        let scene = at_rest(
            vec![text("🎧 Наушники", [5, 50], Align::Left, WHITE)],
            &x(0.0),
        );
        assert!(scene.frame() != at_rest(vec![], &x(0.0)).frame());
    }

    #[test]
    fn glyphs_reaching_outside_their_advance_are_redrawn_whole() {
        let label = |at| {
            let Element::Text(text) = text("{a/x|0}", at, Align::Left, WHITE) else {
                unreachable!()
            };
            Element::Text(theme::Text {
                template: Template::parse("j{a/x|0}j").unwrap(),
                font_size: 90.0,
                ..text
            })
        };
        let mut scene = at_rest(vec![label([10, 100])], &x(1.0));
        let drawn = |scene: &Scene, columns: std::ops::Range<u16>, rows: std::ops::Range<u16>| {
            columns.into_iter().any(|x| {
                rows.clone()
                    .any(|y| scene.frame().pixel(x, y) != [12, 14, 20])
            })
        };
        assert!(drawn(&scene, 0..10, 0..160), "left of the origin");
        assert!(drawn(&scene, 0..120, 100..160), "below the baseline");
        let now = Instant::now() + ms(5000);
        scene.set_values(&x(22.0), now);
        scene.render(now);
        assert!(scene.frame() == at_rest(vec![label([10, 100])], &x(22.0)).frame());
    }

    #[test]
    fn bar_fill_is_clamped() {
        let number = Limit::Number;
        for (value, range, expected) in [
            (150.0, [number(0.0), number(100.0)], 100),
            (-5.0, [number(0.0), number(100.0)], 0),
            (f64::NAN, [number(0.0), number(100.0)], 0),
            (5.0, [number(5.0), number(5.0)], 0),
            (5.0, [number(10.0), number(0.0)], 0),
            (5.0, [number(0.0), Limit::Sensor("a/none".into())], 0),
            (5.0, [Limit::Sensor("a/x".into()), number(10.0)], 0),
            (15.0, [number(10.0), number(20.0)], 50),
        ] {
            let element = Element::Bar(theme::Bar {
                range: range.clone(),
                ..bar("a/x", [10, 20], RED)
            });
            let scene = at_rest(vec![element], &x(value));
            assert_eq!(filled(&scene), expected, "{value} in {range:?}");
        }
    }

    #[test]
    fn no_value() {
        let label = |template| text(template, [10, 100], Align::Left, WHITE);
        let mut scene = at_rest(vec![red_bar(), label("{a/x|0}")], &x(80.0));
        let now = Instant::now() + ms(5000);
        scene.set_values(&values(&[("x", None)]), now);
        scene.render(now);
        assert_eq!(scene.next_frame(), None);
        assert!(scene.frame() == at_rest(vec![label("--")], &x(0.0)).frame());
    }

    #[test]
    fn sensors_and_missing_ones_are_listed_once() {
        let limited = theme::Bar {
            range: [
                Limit::Sensor("a/low".into()),
                Limit::Sensor("a/high".into()),
            ],
            ..bar("a/x", [0, 0], RED)
        };
        let scene = scene(vec![
            text("{a/x} {a/y}", [0, 50], Align::Left, WHITE),
            Element::Bar(limited),
            text("{b/z}", [0, 50], Align::Left, WHITE),
        ]);
        assert!(scene.sensors().eq(["a/x", "a/y", "a/low", "a/high", "b/z"]));
        let snapshot = values(&[("x", None), ("high", Some(1.0))]);
        assert_eq!(scene.missing(&snapshot), ["a/y", "a/low", "b/z"]);
    }

    struct Folder(PathBuf);

    impl Folder {
        fn new(name: &str) -> Self {
            let path =
                std::env::temp_dir().join(format!("lrs-scene-{}-{name}", std::process::id()));
            std::fs::create_dir_all(&path).unwrap();
            Self(path)
        }
    }

    impl Drop for Folder {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn images_are_drawn_in_order() {
        let folder = Folder::new("images");
        let path = folder.0.join("a.png");
        let green = Size {
            width: 20,
            height: 10,
        };
        Frame::new(green, [0, 255, 0]).write_png(&path).unwrap();
        let image = |at| {
            Element::Image(theme::Image {
                path: path.clone(),
                at,
            })
        };
        let theme = Theme {
            background: Background::Image(path.clone()),
            ..theme(vec![
                image([5, 20]),
                red_bar(),
                image([50, 20]),
                image([80, 20]),
            ])
        };
        let mut scene = Scene::new(theme, rects()).unwrap();
        let now = Instant::now();
        scene.set_values(&x(100.0), now);
        scene.render(now);
        scene.render(now + ANIMATION);
        for (x, y, color) in [
            (0, 0, [0, 255, 0]),
            (30, 0, [0, 0, 0]),
            (5, 25, [0, 255, 0]),
            (10, 25, [255, 0, 0]),
            (50, 25, [0, 255, 0]),
            (70, 25, [255, 0, 0]),
            (80, 25, [0, 255, 0]),
        ] {
            assert_eq!(scene.frame().pixel(x, y), color, "({x}, {y})");
        }
    }

    #[test]
    fn broken_assets_name_the_file() {
        let folder = Folder::new("broken");
        let path = folder.0.join("broken.bin");
        std::fs::write(&path, "nothing useful").unwrap();
        let Element::Text(label) = text("a", [0, 0], Align::Left, WHITE) else {
            unreachable!()
        };
        let font = Element::Text(theme::Text {
            font: path.clone(),
            ..label
        });
        let image = Element::Image(theme::Image {
            path: path.clone(),
            at: [0, 0],
        });
        let background = Theme {
            background: Background::Image(path),
            ..theme(vec![])
        };
        for theme in [theme(vec![font]), theme(vec![image]), background] {
            let error = Scene::new(theme, rects()).err().unwrap().to_string();
            assert!(error.contains("broken.bin: "), "{error}");
        }
    }
}
