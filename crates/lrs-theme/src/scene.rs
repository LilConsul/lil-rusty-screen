use std::path::Path;
use std::time::{Duration, Instant};

use lrs_lcd::{Info, PixelFormat, Rect, Size, Update};
use lrs_sensors::Snapshot;

use crate::assets::Assets;
use crate::diff::changed_rects;
use crate::element::Element;
use crate::frame::Frame;
use crate::shift::offset;
use crate::template::find;
use crate::theme::{Background, ElementSpec, Theme, ThemeError};

pub const ANIMATION: Duration = Duration::from_millis(400);
// Two Windows timer ticks of 15.6 ms; waiting 33 ms would take three.
const FRAME_INTERVAL: Duration = Duration::from_millis(30);

/// Pixels to send to the display, as RGB rows.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Patch {
    pub rect: Rect,
    pub rgb: Vec<u8>,
}

/// A theme with its current values, and what the display shows of it.
pub struct Scene {
    format: PixelFormat,
    update: Update,
    sensors: Vec<String>,
    /// The background and the static elements below the first changing one.
    base: Frame,
    /// The elements above `base`.
    layers: Vec<Box<dyn Element>>,
    is_for_editing: bool,
    /// The picture on the display, before `shift` moves it.
    shown: Frame,
    shift: [i32; 2],
    next_shift: [i32; 2],
    display_is_known: bool,
    /// `shown` comes from another scene, so every pixel may differ.
    has_taken_over: bool,
    last_render: Option<Instant>,
}

impl Scene {
    pub fn new(theme: Theme, info: Info) -> Result<Self, ThemeError> {
        Self::build(theme, info, &mut Assets::default(), false)
    }

    /// Like [`Scene::new`], but every element stays apart from the background, and `assets` can be used
    /// again for the next scene.
    pub fn for_editing(theme: Theme, info: Info, assets: &mut Assets) -> Result<Self, ThemeError> {
        assets.for_scene(|assets| Self::build(theme, info, assets, true))
    }

    fn build(
        theme: Theme,
        info: Info,
        assets: &mut Assets,
        is_for_editing: bool,
    ) -> Result<Self, ThemeError> {
        let Size { width, height } = info.size;
        let size = theme.size;
        if !info.fits(size) {
            return Err(ThemeError::new(
                Path::new("theme.toml"),
                format!(
                    "the theme is {}x{}, but the display is {width}x{height}",
                    size.width, size.height
                ),
            ));
        }

        let mut base = Frame::new(size, [0; 3]);
        match &theme.background {
            Background::Color(color) => base.fill(0, 0, size, *color),
            Background::Image(path) => base.draw(0, 0, &*assets.picture(path, None)?),
        }

        let mut sensors: Vec<String> = Vec::new();
        let mut layers = Vec::new();
        for ElementSpec { kind, values } in &theme.elements {
            let mut has_sensors = false;
            for id in values.sensors() {
                has_sensors = true;
                if !sensors.iter().any(|known| known == id) {
                    sensors.push(id.to_owned());
                }
            }
            let layer = (kind.build)(values, assets, size)?;
            let is_static = !has_sensors && !layer.is_timed();
            if is_static && layers.is_empty() && !is_for_editing {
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
            is_for_editing,
            shown: Frame::new(size, [0; 3]),
            shift: [0; 2],
            next_shift: [0; 2],
            display_is_known: false,
            has_taken_over: false,
            last_render: None,
        })
    }

    pub fn landscape(&self) -> bool {
        let size = self.shown.size();
        size.width > size.height
    }

    /// All elements in the order of the theme. Empty unless the scene is for editing.
    pub fn elements(&self) -> &[Box<dyn Element>] {
        if self.is_for_editing {
            &self.layers
        } else {
            &[]
        }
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
        for layer in &mut self.layers {
            layer.set_values(snapshot, now);
        }
    }

    /// Continues on the display where `old` stopped: the next `render` returns only what differs.
    /// Both must be for the same display in the same orientation.
    pub fn take_over(&mut self, old: Self, snapshot: &Snapshot, now: Instant) {
        self.shown = old.shown;
        self.shift = old.shift;
        self.next_shift = old.next_shift;
        self.display_is_known = old.display_is_known;
        self.has_taken_over = true;
        for layer in &mut self.layers {
            layer.set_values(snapshot, now);
            // At rest, so that bars do not grow from zero again.
            layer.advance(now + ANIMATION);
        }
    }

    /// When to render again, or `None` when nothing changes without new values.
    pub fn next_frame(&self) -> Option<Instant> {
        let started = self.layers.iter().filter_map(|layer| layer.moving_since());
        let moving = started
            .min()
            .map(|first| self.last_render.map_or(first, |last| last + FRAME_INTERVAL));
        let changes = self.layers.iter().filter_map(|layer| layer.next_change());
        changes.chain(moving).min()
    }

    /// The pixels to send, in order. They count as shown from now on.
    pub fn render(&mut self, now: Instant) -> Vec<Patch> {
        self.last_render = Some(now);
        let screen = self.shown.size();
        let mut dirty: Vec<Rect> = self
            .layers
            .iter_mut()
            .filter_map(|layer| layer.advance(now))
            .collect();
        if std::mem::take(&mut self.has_taken_over) {
            dirty = vec![whole(screen)];
        }

        let old_shift = std::mem::replace(&mut self.shift, self.next_shift);
        let changed = if self.display_is_known {
            let mut changed: Vec<Rect> = dirty
                .into_iter()
                .flat_map(|area| self.redraw(area))
                .filter_map(|rect| shifted(rect, old_shift, screen))
                .collect();
            if self.shift != old_shift {
                changed.extend(self.changed(whole(screen), |x, y| {
                    let pixel = |shift| self.shown.shifted_pixel(x, y, shift);
                    [pixel(old_shift), pixel(self.shift)]
                }));
            }
            changed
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
            rgb: self.shown.copy_shifted(rect, self.shift),
        };
        match self.update {
            Update::Rects {
                max_pixels,
                needs_neighbors,
                ..
            } => changed
                .into_iter()
                .map(|rect| {
                    if needs_neighbors {
                        self.with_neighbors(rect)
                    } else {
                        rect
                    }
                })
                .flat_map(|rect| strips(rect, max_pixels))
                .map(patch)
                .collect(),
            Update::FullFrame if changed.is_empty() => Vec::new(),
            Update::FullFrame => vec![patch(whole(screen))],
        }
    }

    /// Moves the whole picture to its place at `step`, from the next render on.
    pub fn shift(&mut self, step: u64) {
        self.next_shift = offset(step);
    }

    /// Moves the picture back to its own place, from the next render on.
    pub fn unshift(&mut self) {
        self.next_shift = [0; 2];
    }

    /// Call when the display may show something else, for example after a failed send.
    pub fn invalidate(&mut self) {
        self.display_is_known = false;
    }

    /// The picture after the last render, without the shift.
    pub fn frame(&self) -> &Frame {
        &self.shown
    }

    /// Updates `area` of the shown frame and returns the parts that look different on the display.
    fn redraw(&mut self, area: Rect) -> Vec<Rect> {
        let mut fresh = self.base.crop(area);
        for layer in &self.layers {
            layer.draw(&mut fresh, area);
        }
        let changed = self.changed(area, |x, y| {
            let new = fresh.pixel(x - area.x, y - area.y);
            [self.shown.pixel(x, y), new]
        });
        self.shown.paste(area.x, area.y, &fresh);
        changed
    }

    /// The parts of `area` where the two colors look different on the display.
    fn changed(&self, area: Rect, colors: impl Fn(u16, u16) -> [[u8; 3]; 2]) -> Vec<Rect> {
        let command_cost = match self.update {
            Update::Rects { command_cost, .. } => command_cost,
            Update::FullFrame => 0,
        };
        changed_rects(area, command_cost, |x, y| {
            let [old, new] = colors(x, y).map(|color| self.format.quantize(color));
            old != new
        })
    }

    /// Widens a changed rectangle by the pixels that lost or got a neighbor of their color, and further until
    /// it cuts no pixel off from its only such neighbor.
    fn with_neighbors(&self, rect: Rect) -> Rect {
        let pixel = |x, y| {
            let color = self.shown.shifted_pixel(x, y, self.shift);
            self.format.quantize(color)
        };
        let is_cut_off = |end: u16, inside: u16, outside: u16| {
            (rect.y..rect.y + rect.height).any(|y| {
                let color = pixel(end, y);
                color == pixel(outside, y) && color != pixel(inside, y)
            })
        };
        let last_column = self.shown.size().width - 1;
        let mut left = rect.x.saturating_sub(1);
        let mut right = (rect.x + rect.width).min(last_column);
        while left > 0 && is_cut_off(left, left + 1, left - 1) {
            left -= 1;
        }
        while right < last_column && is_cut_off(right, right - 1, right + 1) {
            right += 1;
        }
        Rect {
            x: left,
            width: right - left + 1,
            ..rect
        }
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

/// Where `rect` of the picture is once moved, with the repeated pixels next to it.
fn shifted(rect: Rect, [dx, dy]: [i32; 2], screen: Size) -> Option<Rect> {
    let span = |start: u16, length: u16, by: i32, limit: u16| {
        let end = start + length;
        let first = if start == 0 { 0 } else { i32::from(start) + by };
        let last = if end == limit {
            limit.into()
        } else {
            i32::from(end) + by
        };
        let limit = i32::from(limit);
        (first.clamp(0, limit), last.clamp(0, limit))
    };
    let (left, right) = span(rect.x, rect.width, dx, screen.width);
    let (top, bottom) = span(rect.y, rect.height, dy, screen.height);
    (left < right && top < bottom).then(|| Rect {
        x: left as u16,
        y: top as u16,
        width: (right - left) as u16,
        height: (bottom - top) as u16,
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

    pub(crate) use crate::theme::system_fonts as fonts;

    use super::*;
    use crate::shift::offset;

    const SCREEN: Size = Size {
        width: 120,
        height: 160,
    };
    const MAX_PIXELS: u32 = 1000;
    const WHITE: &str = "#ffffff";
    const RED: &str = "#ff0000";
    const BLUE: &str = "#0000ff";

    fn info(update: Update) -> Info {
        Info {
            size: SCREEN,
            format: PixelFormat::Rgb565,
            update,
        }
    }

    fn rects() -> Info {
        rects_with(false)
    }

    fn rects_with(needs_neighbors: bool) -> Info {
        info(Update::Rects {
            command_cost: 11,
            max_pixels: MAX_PIXELS,
            needs_neighbors,
        })
    }

    fn theme(elements: Vec<String>) -> Theme {
        theme_in(Path::new(""), "#0c0e14", elements)
    }

    fn theme_in(dir: &Path, background: &str, elements: Vec<String>) -> Theme {
        let head = format!("name = \"T\"\nsize = [120, 160]\nbackground = \"{background}\"\n");
        Theme::parse(&(head + &elements.concat()), dir, &fonts()).unwrap()
    }

    pub(crate) fn scene(elements: Vec<String>) -> Scene {
        Scene::new(theme(elements), rects()).unwrap()
    }

    pub(crate) fn text(template: &str, at: [i32; 2], align: &str, color: &str) -> String {
        format!(
            "[[element]]\ntype = \"text\"\ntext = \"{template}\"\nat = {at:?}\nalign = \"{align}\"\n\
             font = \"arial.ttf\"\nfont_size = 30\ncolor = \"{color}\"\n"
        )
    }

    fn bar(sensor: &str, at: [i32; 2], size: [u16; 2], color: &str, more: &str) -> String {
        format!(
            "[[element]]\ntype = \"bar\"\nsensor = \"{sensor}\"\nat = {at:?}\nsize = {size:?}\n\
             color = \"{color}\"\n{more}\n"
        )
    }

    fn image(path: &str, at: [i32; 2]) -> String {
        format!("[[element]]\ntype = \"image\"\npath = \"{path}\"\nat = {at:?}\n")
    }

    fn red_bar() -> String {
        bar("a/x", [10, 20], [100, 10], RED, "")
    }

    pub(crate) fn values(values: &[(&'static str, Option<f64>)]) -> Snapshot {
        let mut group = Group::new("a", GroupKind::Cpu, "A");
        for &(id, value) in values {
            group.number(id, id, Kind::Load, value);
        }
        Snapshot {
            groups: vec![group],
            diagnostics: vec![],
        }
    }

    pub(crate) fn x(value: f64) -> Snapshot {
        values(&[("x", Some(value))])
    }

    pub(crate) fn ms(millis: u64) -> Duration {
        Duration::from_millis(millis)
    }

    fn at_rest(elements: Vec<String>, snapshot: &Snapshot) -> Scene {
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

    pub(crate) struct Screen(Vec<Option<[u8; 3]>>);

    impl Screen {
        pub(crate) fn new() -> Self {
            Self(vec![
                None;
                usize::from(SCREEN.width) * usize::from(SCREEN.height)
            ])
        }

        pub(crate) fn apply(&mut self, patches: &[Patch]) {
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

        pub(crate) fn shows(&self, frame: &Frame) -> bool {
            quantized(frame).into_iter().map(Some).eq(self.0.clone())
        }

        pub(crate) fn shows_shifted(&self, frame: &Frame, step: u64) -> bool {
            let [dx, dy] = offset(step);
            let mut moved = Frame::new(SCREEN, [0; 3]);
            for y in 0..SCREEN.height {
                for x in 0..SCREEN.width {
                    let source_x = (i32::from(x) - dx).clamp(0, i32::from(SCREEN.width) - 1);
                    let source_y = (i32::from(y) - dy).clamp(0, i32::from(SCREEN.height) - 1);
                    let [r, g, b] = frame.pixel(source_x as u16, source_y as u16);
                    moved.blend(x.into(), y.into(), [r, g, b, 255]);
                }
            }
            self.shows(&moved)
        }
    }

    pub(crate) fn random(seed: u32) -> impl FnMut(u64) -> u64 {
        let mut state = seed;
        move |limit| {
            state ^= state << 13;
            state ^= state >> 17;
            state ^= state << 5;
            u64::from(state) % limit
        }
    }

    fn overlapping() -> Vec<String> {
        let up = "direction = \"up\"\ntrack = \"#5050005a\"";
        let left = "direction = \"left\"\nrange = [0, \"a/z\"]";
        vec![
            text("under", [5, 40], "left", WHITE),
            bar("a/x", [10, 30], [100, 10], "#ff000064", ""),
            text("{a/x|0}%", [110, 50], "right", "#ffffff82"),
            bar("a/y", [50, 10], [30, 120], "#00c85a78", up),
            text("fixed", [60, 60], "center", "#00ffff8c"),
            bar("a/x", [-20, 45], [100, 10], "#5a00c83c", left),
            text("{a/y|1} {a/z}", [60, 70], "center", "#c85a0ac8"),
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

    /// Marks in `spoiled` what a display shows wrong that needs a pixel of the same color beside each one.
    fn spoil(spoiled: &mut [bool], patches: &[Patch]) {
        for Patch { rect, rgb } in patches {
            let width = usize::from(rect.width);
            let rows = rgb.as_chunks::<3>().0.chunks(width);
            for (y, row) in (usize::from(rect.y)..).zip(rows) {
                let start = y * usize::from(SCREEN.width) + usize::from(rect.x);
                spoiled[start..][..width].copy_from_slice(&alone(row));
            }
        }
    }

    /// For each pixel of a row, whether both neighbors have another color.
    fn alone(row: &[[u8; 3]]) -> Vec<bool> {
        let row: Vec<_> = row
            .iter()
            .map(|&color| PixelFormat::Rgb565.quantize(color))
            .collect();
        let is_same =
            |x: usize, other: Option<usize>| other.and_then(|i| row.get(i)) == Some(&row[x]);
        (0..row.len())
            .map(|x| !is_same(x, x.checked_sub(1)) && !is_same(x, Some(x + 1)))
            .collect()
    }

    #[test]
    fn no_pixel_loses_the_neighbors_it_needs() {
        let ring = "[[element]]\ntype = \"ring\"\nsensor = \"a/y\"\nat = [30, 70]\ndiameter = 60\nthickness = 12\n\
                    color = \"#ffa046\"\ntrack = \"#222734\"\n";
        let mut random = random(0x9E37_79B9);
        let elements = [overlapping(), vec![ring.to_owned()]].concat();
        let mut scene = Scene::new(theme(elements), rects_with(true)).unwrap();
        let mut spoiled = vec![false; usize::from(SCREEN.width) * usize::from(SCREEN.height)];
        let mut now = Instant::now();
        for step in 0..300 {
            if step % 20 == 19 {
                scene.shift(step);
            }
            let mut value = || Some(random(1200) as f64 / 10.0);
            scene.set_values(
                &values(&[("x", value()), ("y", value()), ("z", value())]),
                now,
            );
            for _ in 0..4 {
                spoil(&mut spoiled, &scene.render(now));
                for y in 0..SCREEN.height {
                    let pixel = |x| scene.shown.shifted_pixel(x, y, scene.shift);
                    let row: Vec<_> = (0..SCREEN.width).map(pixel).collect();
                    let start = usize::from(y) * row.len();
                    let is_spoiled = &spoiled[start..][..row.len()];
                    for (x, (&is_spoiled, is_alone)) in
                        is_spoiled.iter().zip(alone(&row)).enumerate()
                    {
                        assert!(is_alone || !is_spoiled, "step {step}: ({x}, {y})");
                    }
                }
                now += ms(60);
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
        let label = || vec![text("{a/x|0}%", [100, 60], "right", "#ffffff96")];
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
        let label = || vec![text("{a/x|0}%", [100, 60], "right", WHITE)];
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
            ("right", [10, 20, 5, 40]),
            ("left", [25, 20, 5, 40]),
            ("down", [10, 20, 20, 10]),
            ("up", [10, 50, 20, 10]),
        ] {
            let direction_line = format!("direction = \"{direction}\"");
            let element = bar("a/x", [10, 20], [20, 40], RED, &direction_line);
            let scene = at_rest(vec![element], &x(25.0));
            let [left, top, width, height] = rect;
            for y in 0..SCREEN.height {
                for x in 0..SCREEN.width {
                    let inside =
                        (left..left + width).contains(&x) && (top..top + height).contains(&y);
                    let red = scene.frame().pixel(x, y) == [255, 0, 0];
                    assert_eq!(red, inside, "{direction} ({x}, {y})");
                }
            }
        }
    }

    #[test]
    fn static_element_above_a_bar_stays_on_top() {
        let elements = || vec![red_bar(), text("HHHH", [10, 40], "left", BLUE)];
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
    fn patches_follow_the_shift() {
        let mut elements = overlapping();
        elements.push(bar("a/x", [0, 0], [120, 6], RED, ""));
        elements.push(bar("a/y", [117, 0], [3, 160], BLUE, "direction = \"up\""));
        let mut scene = scene(elements);
        let mut random = random(0x9E37_79B9);
        let mut screen = Screen::new();
        let mut now = Instant::now();
        let mut step = 0;
        for round in 0..200 {
            if random(3) == 0 {
                let mut value = || Some(random(1200) as f64 / 10.0);
                let snapshot = values(&[("x", value()), ("y", value()), ("z", value())]);
                scene.set_values(&snapshot, now);
            }
            if random(2) == 0 {
                step += [1, 1, random(80)][random(3) as usize];
                scene.shift(step);
            }
            if random(20) == 0 {
                scene.invalidate();
            }
            screen.apply(&scene.render(now));
            assert!(screen.shows_shifted(scene.frame(), step), "round {round}");
            now += ms(random(250));
        }
    }

    #[test]
    fn a_shift_sends_only_the_changed_edges() {
        let mut scene = at_rest(vec![red_bar()], &x(50.0));
        let start = (0..1000).find(|&step| offset(step) == [0, 0]).unwrap();
        let [dx, dy] = offset(start + 1);
        assert_eq!((dx.abs(), dy), (1, 0));
        scene.shift(start);
        let now = Instant::now() + ms(5000);
        assert!(scene.render(now).is_empty());

        scene.shift(start + 1);
        let mut sent: Vec<Rect> = scene.render(now).iter().map(|patch| patch.rect).collect();
        sent.sort_by_key(|rect| rect.x);
        let edge = |x| Rect {
            x,
            y: 20,
            width: 1,
            height: 10,
        };
        let first = if dx > 0 { 10 } else { 9 };
        assert_eq!(sent, [edge(first), edge(first + 50)]);
        assert!(scene.render(now).is_empty());
        assert_eq!(scene.next_frame(), None);
    }

    #[test]
    fn full_frame_displays_get_one_patch_per_shift() {
        let mut scene = Scene::new(theme(vec![red_bar()]), info(Update::FullFrame)).unwrap();
        let now = Instant::now();
        scene.set_values(&x(50.0), now);
        scene.render(now);
        scene.render(now + ANIMATION);
        scene.shift(1);
        let patches = scene.render(now + ANIMATION);
        assert_eq!(patches.len(), 1);
        assert_eq!(patches[0].rect, whole(SCREEN));
        assert_ne!(patches[0].rgb, scene.frame().copy_rect(whole(SCREEN)));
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
            for align in ["left", "center", "right"] {
                let mut elements = vec![text("static", at, align, WHITE)];
                for direction in ["right", "left", "up", "down"] {
                    let line = format!("direction = \"{direction}\"");
                    elements.push(bar("a/x", at, [100, 10], RED, &line));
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
        let scene = at_rest(vec![text("🎧 Наушники", [5, 50], "left", WHITE)], &x(0.0));
        assert!(scene.frame() != at_rest(vec![], &x(0.0)).frame());
    }

    #[test]
    fn glyphs_reaching_outside_their_advance_are_redrawn_whole() {
        let label =
            |at| text("j{a/x|0}j", at, "left", WHITE).replace("font_size = 30", "font_size = 90");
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
        for (value, range, expected) in [
            (150.0, "[0, 100]", 100),
            (-5.0, "[0, 100]", 0),
            (f64::NAN, "[0, 100]", 0),
            (5.0, "[5, 5]", 0),
            (5.0, "[10, 0]", 0),
            (5.0, "[0, \"a/none\"]", 0),
            (5.0, "[\"a/x\", 10]", 0),
            (15.0, "[10, 20]", 50),
        ] {
            let range_line = format!("range = {range}");
            let element = bar("a/x", [10, 20], [100, 10], RED, &range_line);
            let scene = at_rest(vec![element], &x(value));
            assert_eq!(filled(&scene), expected, "{value} in {range}");
        }
    }

    #[test]
    fn no_value() {
        let label = |template| text(template, [10, 100], "left", WHITE);
        let mut scene = at_rest(vec![red_bar(), label("{a/x|0}")], &x(80.0));
        let now = Instant::now() + ms(5000);
        scene.set_values(&values(&[("x", None)]), now);
        scene.render(now);
        assert_eq!(scene.next_frame(), None);
        assert!(scene.frame() == at_rest(vec![label("--")], &x(0.0)).frame());
    }

    #[test]
    fn sensors_and_missing_ones_are_listed_once() {
        let range = "range = [\"a/low\", \"a/high\"]";
        let scene = scene(vec![
            text("{a/x} {a/y}", [0, 50], "left", WHITE),
            bar("a/x", [0, 0], [100, 10], RED, range),
            text("{b/z}", [0, 50], "left", WHITE),
        ]);
        assert!(scene.sensors().eq(["a/x", "a/y", "a/low", "a/high", "b/z"]));
        let snapshot = values(&[("x", None), ("high", Some(1.0))]);
        assert_eq!(scene.missing(&snapshot), ["a/y", "a/low", "b/z"]);
    }

    pub(crate) struct Folder(pub PathBuf);

    impl Folder {
        pub(crate) fn new(name: &str) -> Self {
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
        let elements = vec![
            image("a.png", [5, 20]),
            red_bar(),
            image("a.png", [50, 20]),
            image("a.png", [80, 20]),
        ];
        let theme = theme_in(&folder.0, "a.png", elements);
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
        std::fs::write(folder.0.join("broken.bin"), "nothing useful").unwrap();
        let font = text("a", [0, 0], "left", WHITE).replace("arial.ttf", "broken.bin");
        for (background, elements) in [
            ("#000000", vec![font]),
            ("#000000", vec![image("broken.bin", [0, 0])]),
            ("broken.bin", vec![]),
        ] {
            let theme = theme_in(&folder.0, background, elements);
            let error = Scene::new(theme, rects()).err().unwrap().to_string();
            assert!(error.contains("broken.bin: "), "{error}");
        }
    }

    #[test]
    fn taking_over_reproduces_the_new_theme() {
        std::thread::scope(|scope| {
            for seed in [0x51F1_5EED, 0x0BAD_CAFE, 0x1234_5678, 0x9E37_79B9] {
                scope.spawn(move || take_over_at_random(seed, 50));
            }
        });
    }

    fn take_over_at_random(seed: u32, rounds: usize) {
        let mut random = random(seed);
        for round in 0..rounds {
            let mut scenes = Vec::new();
            for _ in 0..2 {
                let mut elements = overlapping();
                for i in (1..elements.len()).rev() {
                    elements.swap(i, random(i as u64 + 1) as usize);
                }
                elements.truncate(random(8) as usize);
                let background = ["#0c0e14", "#0c0e15", "#402000"][random(3) as usize];
                scenes.push((background, elements));
            }
            let [(old_background, old), (background, new)] = &scenes[..] else {
                unreachable!()
            };
            let build = |background: &str, elements: &Vec<String>| {
                let theme = theme_in(Path::new(""), background, elements.clone());
                Scene::new(theme, rects()).unwrap()
            };
            let mut value = || (random(8) > 0).then(|| random(1200) as f64 / 10.0);
            let snapshot = values(&[("x", value()), ("y", value()), ("z", value())]);

            let mut screen = Screen::new();
            let mut old = build(old_background, old);
            let mut now = Instant::now();
            screen.apply(&old.render(now));
            old.set_values(&snapshot, now);
            // The last shift may not have been rendered yet.
            let shift = random(200);
            for _ in 0..random(4) {
                old.shift(shift + random(3));
                now += ms(random(150));
                screen.apply(&old.render(now));
            }
            old.shift(shift);

            let mut taken = build(background, new);
            taken.take_over(old, &snapshot, now);
            screen.apply(&taken.render(now));
            assert_eq!(taken.next_frame(), None, "round {round}");
            let mut fresh = build(background, new);
            fresh.set_values(&snapshot, now);
            fresh.render(now);
            fresh.render(now + ANIMATION);
            assert!(screen.shows_shifted(fresh.frame(), shift), "round {round}");

            // It goes on like any other scene.
            now += ms(1000);
            taken.set_values(&x(33.0), now);
            for elapsed in [0, 100, 400] {
                screen.apply(&taken.render(now + ms(elapsed)));
                assert!(screen.shows_shifted(taken.frame(), shift), "round {round}");
            }
        }
    }

    #[test]
    fn taking_over_sends_only_the_different_element() {
        let elements = |letter| vec![red_bar(), text(letter, [5, 100], "left", WHITE)];
        let old = at_rest(elements("A"), &x(50.0));
        let now = Instant::now() + ms(5000);
        let mut new = scene(elements("B"));
        new.take_over(old, &x(50.0), now);
        let patches = new.render(now);
        assert!(!patches.is_empty());
        for Patch { rect, .. } in patches {
            assert!(rect.x + rect.width < 60 && rect.y > 60, "{rect:?}");
        }
    }

    #[test]
    fn taking_over_the_same_theme_sends_nothing() {
        let old = at_rest(overlapping(), &x(50.0));
        let now = Instant::now() + ms(5000);
        let mut new = scene(overlapping());
        new.take_over(old, &x(50.0), now);
        assert!(new.render(now).is_empty());
        assert_eq!(new.next_frame(), None);
    }

    #[test]
    fn taking_over_an_unknown_display_draws_everything() {
        let mut old = at_rest(vec![red_bar()], &x(50.0));
        old.invalidate();
        let now = Instant::now() + ms(5000);
        let mut new = scene(vec![red_bar()]);
        new.take_over(old, &x(50.0), now);
        let mut screen = Screen::new();
        screen.apply(&new.render(now));
        assert!(screen.shows(new.frame()));
    }

    fn for_editing(theme: Theme, assets: &mut Assets) -> Scene {
        Scene::for_editing(theme, rects(), assets).unwrap()
    }

    #[test]
    fn a_scene_for_editing_looks_the_same() {
        std::thread::scope(|scope| {
            for seed in [0x51F1_5EED, 0x0BAD_CAFE, 0x1234_5678, 0x9E37_79B9] {
                scope.spawn(move || edit_at_random(seed, 50));
            }
        });
    }

    fn edit_at_random(seed: u32, rounds: usize) {
        let mut random = random(seed);
        let mut assets = Assets::keeping();
        for round in 0..rounds {
            let mut elements = overlapping();
            for i in (1..elements.len()).rev() {
                elements.swap(i, random(i as u64 + 1) as usize);
            }
            elements.truncate(random(8) as usize);
            let count = elements.len();
            let snapshot = values(&[("x", Some(random(100) as f64)), ("y", None)]);
            let expected = at_rest(elements.clone(), &snapshot);
            let mut edited = for_editing(theme(elements), &mut assets);
            assert_eq!(edited.elements().len(), count);
            let now = Instant::now();
            edited.set_values(&snapshot, now);
            edited.render(now);
            edited.render(now + ANIMATION);
            assert!(edited.frame() == expected.frame(), "round {round}");
        }
    }

    #[test]
    fn elements_are_in_the_order_of_the_theme() {
        let elements = || {
            vec![
                bar("a/x", [1, 0], [10, 10], RED, ""),
                "[[element]]\ntype = \"rectangle\"\nat = [2, 0]\nsize = [9, 9]\n\
                 color = \"#ffffff\"\n"
                    .to_owned(),
                bar("a/x", [3, 0], [10, 10], RED, ""),
            ]
        };
        let mut backwards = elements();
        backwards.reverse();
        for (elements, expected) in [(elements(), [1, 2, 3]), (backwards, [3, 2, 1])] {
            let scene = for_editing(theme(elements), &mut Assets::keeping());
            let places = scene.elements().iter().map(|e| e.bounds().unwrap().at[0]);
            assert!(places.eq(expected));
        }
        assert!(scene(elements()).elements().is_empty());
    }

    /// A theme with a picture, twice its own size, and a font, both files of the folder.
    fn with_files(folder: &Folder) -> Theme {
        let text = text("a", [0, 60], "left", WHITE).replace("arial.ttf", "own.ttf");
        let image = image("a.png", [0, 0]) + "size = [40, 40]\n";
        theme_in(&folder.0, "#000000", vec![image, text])
    }

    fn write_square(path: &Path, color: [u8; 3]) {
        let size = Size {
            width: 20,
            height: 20,
        };
        Frame::new(size, color).write_png(path).unwrap();
    }

    fn folder_with_files(name: &str) -> Folder {
        let folder = Folder::new(name);
        std::fs::copy(fonts().join("arial.ttf"), folder.0.join("own.ttf")).unwrap();
        write_square(&folder.0.join("a.png"), [255, 0, 0]);
        folder
    }

    fn corner(scene: &mut Scene) -> [u8; 3] {
        scene.render(Instant::now());
        scene.frame().pixel(30, 30)
    }

    #[test]
    fn kept_files_are_read_once() {
        let folder = folder_with_files("kept");
        let mut assets = Assets::keeping();
        let [first, second] = [with_files(&folder), with_files(&folder)];
        drop(for_editing(first, &mut assets));
        std::fs::remove_file(folder.0.join("own.ttf")).unwrap();
        std::fs::remove_file(folder.0.join("a.png")).unwrap();
        assert_eq!(corner(&mut for_editing(second, &mut assets)), [255, 0, 0]);
    }

    #[test]
    fn a_changed_picture_is_read_again() {
        let folder = folder_with_files("changed");
        let mut assets = Assets::keeping();
        // The first scene still holds the old picture.
        let mut first = for_editing(with_files(&folder), &mut assets);
        assert_eq!(corner(&mut first), [255, 0, 0]);
        let path = folder.0.join("a.png");
        write_square(&path, [0, 0, 255]);
        let later = std::time::SystemTime::now() + ms(5000);
        let file = std::fs::File::options().write(true).open(&path).unwrap();
        file.set_modified(later).unwrap();
        drop(file);
        let mut second = for_editing(with_files(&folder), &mut assets);
        assert_eq!(corner(&mut second), [0, 0, 255]);
    }

    #[test]
    fn unused_files_are_forgotten() {
        let folder = folder_with_files("unused");
        let mut assets = Assets::keeping();
        drop(for_editing(with_files(&folder), &mut assets));
        // The font, the picture and its scaled copy.
        assert_eq!(assets.len(), 3);

        // A theme that does not load must not cost the files of the last good one.
        std::fs::write(folder.0.join("broken.png"), "nothing useful").unwrap();
        let broken = theme_in(&folder.0, "broken.png", vec![]);
        assert!(Scene::for_editing(broken, rects(), &mut assets).is_err());
        assert_eq!(assets.len(), 3);

        drop(for_editing(theme(vec![red_bar()]), &mut assets));
        assert_eq!(assets.len(), 0);
    }

    #[test]
    fn failing_loads_do_not_pile_up() {
        let folder = folder_with_files("failing");
        let mut assets = Assets::keeping();
        drop(for_editing(with_files(&folder), &mut assets));
        let kept = assets.len();
        std::fs::write(folder.0.join("broken.png"), "nothing useful").unwrap();
        // Resizing one image while another one cannot be read.
        for side in 41..60 {
            let resized = image("a.png", [0, 0]) + &format!("size = [{side}, {side}]\n");
            let elements = vec![resized, image("broken.png", [0, 0])];
            let theme = theme_in(&folder.0, "#000000", elements);
            assert!(Scene::for_editing(theme, rects(), &mut assets).is_err());
            assert_eq!(assets.len(), kept);
        }
    }
}
