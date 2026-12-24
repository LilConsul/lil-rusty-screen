//! A frame with pages of other elements that take turns by time.

mod dots;

use std::time::{Duration, Instant};

use lrs_lcd::{Rect, Size};
use lrs_sensors::Snapshot;

use self::dots::Dots;
use super::{Area, Control, Element, ElementKind, Lowest, Property, Role, Values, on_screen};
use crate::assets::Assets;
use crate::diff::union;
use crate::frame::Frame;
use crate::scene::ANIMATION;
use crate::theme::ThemeError;

const SHORTEST_WIPE: Duration = Duration::from_millis(400);
/// The display takes about 12, so the edge never has to wait for it.
const MICROS_PER_PIXEL: u64 = 14;

pub(super) const KIND: ElementKind = ElementKind {
    key: "carousel",
    name: "Carousel",
    properties: &[
        Property {
            key: "at",
            name: "Position",
            control: Control::Position,
            role: Role::Move,
            default: None,
            initial: Some("[20, 20]"),
        },
        Property {
            key: "size",
            name: "Size",
            control: Control::Size,
            role: Role::Resize,
            default: None,
            initial: Some("[240, 84]"),
        },
        Property {
            key: "seconds",
            name: "Seconds per page",
            control: Control::Number {
                lowest: Lowest::AtLeast(1.0),
                at_most: 3600.0,
            },
            role: Role::Plain,
            default: Some("5"),
            initial: None,
        },
        Property {
            key: "transition",
            name: "Transition",
            control: Control::Choice(&[("wipe", "Wipe"), ("cut", "At once")]),
            role: Role::Plain,
            default: Some(r#""wipe""#),
            initial: None,
        },
        Property {
            key: "dots",
            name: "Dots",
            control: Control::Choice(&[("show", "Show"), ("hide", "Hide")]),
            role: Role::Plain,
            default: Some(r#""show""#),
            initial: None,
        },
        Property {
            key: "dot_color",
            name: "Current dot",
            control: Control::Color,
            role: Role::Plain,
            default: Some(r##""#ebeef5""##),
            initial: None,
        },
        Property {
            key: "dot_track",
            name: "Other dots",
            control: Control::Color,
            role: Role::Plain,
            default: Some(r##""#222734""##),
            initial: None,
        },
        Property {
            key: "page",
            name: "Pages",
            control: Control::Pages { at_most: 12 },
            role: Role::Plain,
            default: None,
            initial: Some("[{}, {}]"),
        },
    ],
    build,
    check: None,
    group: None,
};

type Page = Vec<Box<dyn Element>>;

struct Carousel {
    at: [i32; 2],
    size: Size,
    screen: Size,
    /// The part of the frame on the screen.
    visible: Option<Rect>,
    /// Their elements take the frame for the screen.
    pages: Vec<Page>,
    dots: Option<Dots>,
    stay: Duration,
    has_wipe: bool,
    current: usize,
    /// When the next page is wanted. The time starts with the first `advance`.
    due: Option<Instant>,
    wipe: Option<Wipe>,
}

/// On the way from the current page to the next. Both stand still, or what changes away from the edge
/// would have to be drawn too.
struct Wipe {
    started: Instant,
    length: Duration,
    /// The first column of the screen that still shows the current page.
    edge: u16,
    /// Values for when it is over.
    waiting: Option<Snapshot>,
}

fn build(
    values: &Values,
    assets: &mut Assets,
    screen: Size,
) -> Result<Box<dyn Element>, ThemeError> {
    let (at, size) = (values.position("at"), values.size("size"));
    let mut pages = Vec::new();
    for page in values.pages("page") {
        let elements = page
            .iter()
            .map(|element| (element.kind.build)(&element.values, assets, size));
        pages.push(elements.collect::<Result<Page, _>>()?);
    }
    let (color, track) = (values.color("dot_color"), values.color("dot_track"));
    let dots = match values.choice("dots") {
        "show" => Dots::new(pages.len(), size, color, track),
        _ => None,
    };
    Ok(Box::new(Carousel {
        at,
        size,
        screen,
        visible: on_screen(at, size, screen),
        pages,
        dots,
        stay: Duration::from_secs_f64(values.number("seconds")),
        has_wipe: values.choice("transition") == "wipe",
        current: 0,
        due: None,
        wipe: None,
    }))
}

impl Carousel {
    fn turns(&self) -> bool {
        self.pages.len() > 1 && self.visible.is_some()
    }

    fn next(&self) -> usize {
        (self.current + 1) % self.pages.len()
    }

    /// Moves what is on the current page.
    fn advance_page(&mut self, now: Instant) -> Option<Rect> {
        let page = self.pages[self.current].iter_mut();
        let Rect {
            x,
            y,
            width,
            height,
        } = page
            .filter_map(|element| element.advance(now))
            .reduce(union)?;
        let at = [
            self.at[0].saturating_add(x.into()),
            self.at[1].saturating_add(y.into()),
        ];
        on_screen(at, Size { width, height }, self.screen)
    }

    /// Changes to the next page, at once or by starting a wipe.
    fn turn(&mut self, now: Instant) -> Option<Rect> {
        let visible = self.visible?;
        let next = self.next();
        for element in &mut self.pages[next] {
            // At rest, so that bars do not move from a value of long ago.
            element.advance(now + ANIMATION);
        }
        let pixels = if self.has_wipe {
            self.differing(visible)
        } else {
            0
        };
        if pixels == 0 {
            self.current = next;
            self.due = Some(now + self.stay);
            return Some(visible);
        }
        self.wipe = Some(Wipe {
            started: now,
            length: SHORTEST_WIPE.max(Duration::from_micros(pixels * MICROS_PER_PIXEL)),
            edge: visible.x,
            waiting: None,
        });
        None
    }

    /// How many pixels of `visible` the current and the next page show differently.
    fn differing(&self, visible: Rect) -> u64 {
        let size = Size {
            width: visible.width,
            height: visible.height,
        };
        let [old, new] = [self.current, self.next()].map(|page| {
            // What is below is not known here. Hardly any page has this color.
            let mut frame = Frame::new(size, [255, 0, 254]);
            self.draw_page(page, &mut frame, visible, visible);
            frame
        });
        let pixels = (0..size.height).flat_map(|y| (0..size.width).map(move |x| (x, y)));
        pixels
            .filter(|&(x, y)| old.pixel(x, y) != new.pixel(x, y))
            .count() as u64
    }

    /// Moves the edge of the wipe, and returns the strip that it passed.
    fn advance_wipe(&mut self, now: Instant) -> Option<Rect> {
        let (visible, wipe) = (self.visible?, self.wipe.as_mut()?);
        let elapsed = now.saturating_duration_since(wipe.started);
        let done = elapsed.div_duration_f64(wipe.length).min(1.0);
        let edge = visible.x + (f64::from(visible.width) * done) as u16;
        let passed = Rect {
            x: wipe.edge,
            width: edge.saturating_sub(wipe.edge),
            ..visible
        };
        let passed = (passed.width > 0).then_some(passed);
        wipe.edge = wipe.edge.max(edge);
        if done < 1.0 {
            return passed;
        }

        let waiting = self.wipe.take().and_then(|wipe| wipe.waiting);
        self.current = self.next();
        self.due = Some(now + self.stay);
        if let Some(snapshot) = waiting {
            self.set_values(&snapshot, now);
        }
        let moved = self.advance_page(now);
        [passed, moved].into_iter().flatten().reduce(union)
    }

    /// Draws the part of a page inside `part` of the screen into `target`, a frame of just `area`.
    fn draw_page(&self, page: usize, target: &mut Frame, area: Rect, part: Rect) {
        // The elements cut at the edges of their target, so this one ends where the page has to end.
        let place = Rect {
            x: part.x - area.x,
            y: part.y - area.y,
            ..part
        };
        let mut cut = target.crop(place);
        let inside = Rect {
            x: (i32::from(part.x) - self.at[0]) as u16,
            y: (i32::from(part.y) - self.at[1]) as u16,
            ..part
        };
        for element in &self.pages[page] {
            element.draw(&mut cut, inside);
        }
        if let Some(dots) = &self.dots {
            dots.draw(page, &mut cut, inside);
        }
        target.paste(place.x, place.y, &cut);
    }
}

impl Element for Carousel {
    fn set_values(&mut self, snapshot: &Snapshot, now: Instant) {
        if let Some(wipe) = &mut self.wipe {
            wipe.waiting = Some(snapshot.clone());
            return;
        }
        for element in self.pages.iter_mut().flatten() {
            element.set_values(snapshot, now);
        }
    }

    fn advance(&mut self, now: Instant) -> Option<Rect> {
        if self.wipe.is_some() {
            return self.advance_wipe(now);
        }
        // Also when the page is about to go: a wipe takes time.
        let moved = self.advance_page(now);
        if !self.turns() || now < *self.due.get_or_insert(now + self.stay) {
            return moved;
        }
        let turned = self.turn(now);
        [moved, turned].into_iter().flatten().reduce(union)
    }

    fn moving_since(&self) -> Option<Instant> {
        match &self.wipe {
            Some(wipe) => Some(wipe.started),
            None => {
                let page = self.pages[self.current].iter();
                page.filter_map(|element| element.moving_since()).min()
            }
        }
    }

    fn is_timed(&self) -> bool {
        let mut elements = self.pages.iter().flatten();
        self.turns() || elements.any(|element| element.is_timed())
    }

    fn next_change(&self) -> Option<Instant> {
        if self.wipe.is_some() {
            return None;
        }
        let page = self.pages[self.current].iter();
        let changes = page.filter_map(|element| element.next_change());
        changes.chain(self.due).min()
    }

    fn bounds(&self) -> Option<Area> {
        Some(Area {
            at: self.at,
            size: self.size,
        })
    }

    fn draw(&self, target: &mut Frame, area: Rect) {
        let part = self.visible.and_then(|visible| overlap(visible, area));
        let Some(part) = part else { return };
        let Some(wipe) = &self.wipe else {
            self.draw_page(self.current, target, area, part);
            return;
        };
        let new = Rect {
            width: wipe.edge.saturating_sub(part.x).min(part.width),
            ..part
        };
        let old = Rect {
            x: part.x + new.width,
            width: part.width - new.width,
            ..part
        };
        for (page, part) in [(self.next(), new), (self.current, old)] {
            if part.width > 0 {
                self.draw_page(page, target, area, part);
            }
        }
    }
}

fn overlap(a: Rect, b: Rect) -> Option<Rect> {
    let x = a.x.max(b.x);
    let y = a.y.max(b.y);
    let right = (a.x + a.width).min(b.x + b.width);
    let bottom = (a.y + a.height).min(b.y + b.height);
    (x < right && y < bottom).then(|| Rect {
        x,
        y,
        width: right - x,
        height: bottom - y,
    })
}

#[cfg(test)]
mod tests {
    use std::path::Path;

    use super::*;
    use crate::element::element_kinds;
    use crate::element::tests::{
        SCREEN, assert_parts_equal_the_whole, build as element, build_in, draw, show,
    };
    use crate::scene::tests::{Folder, Screen, fonts, ms, random, scene, text, values, x};
    use crate::theme::Theme;

    const STAY: Duration = Duration::from_secs(5);

    /// A carousel at `[at]` with `pages`, each a list of elements that begin with `[[element]]`.
    fn carousel(at: [i32; 2], size: [u16; 2], more: &str, pages: &[&str]) -> String {
        let mut toml =
            format!("[[element]]\ntype = \"carousel\"\nat = {at:?}\nsize = {size:?}\n{more}\n");
        for page in pages {
            toml += "[[element.page]]\n";
            toml += &page.replace("[[element]]", "[[element.page.element]]");
        }
        toml
    }

    fn rectangle(at: [i32; 2], size: [u16; 2], color: &str) -> String {
        format!(
            "[[element]]\ntype = \"rectangle\"\nat = {at:?}\nsize = {size:?}\ncolor = \"{color}\"\n"
        )
    }

    fn bar(at: [i32; 2], size: [u16; 2], color: &str) -> String {
        format!(
            "[[element]]\ntype = \"bar\"\nsensor = \"a/x\"\nat = {at:?}\nsize = {size:?}\n\
             color = \"{color}\"\n"
        )
    }

    /// Colors that differ from pixel to pixel, to see what is drawn over them and how often.
    fn backdrop() -> Frame {
        let size = Size {
            width: SCREEN.width,
            height: SCREEN.height,
        };
        let mut frame = Frame::new(size, [0; 3]);
        for y in 0..size.height {
            for x in 0..size.width {
                let color = [x as u8, y as u8, (x * 7 + y * 3) as u8, 255];
                frame.blend(x.into(), y.into(), color);
            }
        }
        frame
    }

    fn on_backdrop(element: &dyn Element) -> Frame {
        let mut frame = backdrop();
        element.draw(&mut frame, SCREEN);
        frame
    }

    fn pixels() -> impl Iterator<Item = (u16, u16)> {
        (0..SCREEN.height).flat_map(|y| (0..SCREEN.width).map(move |x| (x, y)))
    }

    #[test]
    fn every_kind_looks_the_same_on_a_page() {
        let folder = Folder::new("carousel-kinds");
        let side = Size {
            width: 30,
            height: 20,
        };
        let picture = folder.0.join("a.png");
        Frame::new(side, [200, 90, 10]).write_png(&picture).unwrap();
        let has_pages = |kind: &ElementKind| kind.key == KIND.key;
        for kind in element_kinds().iter().filter(|kind| !has_pages(kind)) {
            let toml = |at: [i32; 2], degrees: i32| {
                let mut toml = format!("[[element]]\ntype = \"{}\"\n", kind.key);
                for property in kind.properties {
                    let value = match (property.control, property.role) {
                        (Control::Sensor, _) => "\"a/x\"".to_owned(),
                        (_, Role::Move) => format!("{at:?}"),
                        (_, Role::Rotate) => degrees.to_string(),
                        _ => {
                            let value = property.initial.or(property.default);
                            value.unwrap_or("\"a.png\"").to_owned()
                        }
                    };
                    toml += &format!("{} = {value}\n", property.key);
                }
                toml
            };
            for frame in [[-7, 11], [30, -9]] {
                for degrees in [0, 30] {
                    let name = format!("{}, {degrees} degrees, {frame:?}", kind.key);
                    let mut outside = build_in(&folder.0, &toml([10, 40], degrees));
                    show(&mut *outside, 60.0);
                    let outside = on_backdrop(&*outside);
                    assert!(outside != backdrop(), "{name}");

                    let at = [10 - frame[0], 40 - frame[1]];
                    let on_page = carousel(frame, [80, 70], "", &[&toml(at, degrees)]);
                    let mut inside = build_in(&folder.0, &on_page);
                    show(&mut *inside, 60.0);
                    let inside = on_backdrop(&*inside);
                    let backdrop = backdrop();
                    for (x, y) in pixels() {
                        let is_in_frame = (frame[0]..frame[0] + 80).contains(&x.into())
                            && (frame[1]..frame[1] + 70).contains(&y.into());
                        let expected = if is_in_frame {
                            outside.pixel(x, y)
                        } else {
                            backdrop.pixel(x, y)
                        };
                        assert_eq!(inside.pixel(x, y), expected, "{name} at ({x}, {y})");
                    }
                }
            }
        }
    }
    /// Two pages with translucent elements that partly cover each other, and dots.
    fn two_pages(at: [i32; 2], more: &str) -> String {
        let first = rectangle([0, 10], [60, 30], "#ff000080") + &bar([5, 20], [90, 8], "#00ff0080");
        let second = rectangle([20, 0], [70, 50], "#0000ff80");
        carousel(at, [100, 60], more, &[&first, &second])
    }

    /// At rest on its first page at the returned time.
    fn started(toml: &str) -> (Box<dyn Element>, Instant) {
        let mut carousel = element(toml);
        let now = Instant::now();
        carousel.set_values(&x(50.0), now);
        carousel.advance(now);
        carousel.advance(now + ANIMATION);
        (carousel, now)
    }

    #[test]
    fn a_wipe_is_a_clean_mix() {
        for at in [[10, 20], [-30, -10], [70, 130]] {
            let (mut carousel, start) = started(&two_pages(at, ""));
            let visible = on_screen(
                at,
                Size {
                    width: 100,
                    height: 60,
                },
                Size {
                    width: SCREEN.width,
                    height: SCREEN.height,
                },
            )
            .unwrap();
            let mut now = start + STAY;
            let old = on_backdrop(&*carousel);
            assert_eq!(carousel.advance(now), None);
            let mut frames = Vec::new();
            let mut edge = visible.x;
            while carousel.moving_since().is_some() {
                now += ms(30);
                let strip = carousel.advance(now).unwrap();
                assert_eq!(strip.x, edge);
                assert_eq!([strip.y, strip.height], [visible.y, visible.height]);
                assert!(strip.width <= visible.width.div_ceil(13), "{strip:?}");
                edge += strip.width;
                frames.push((edge, on_backdrop(&*carousel)));
            }
            assert_eq!(edge, visible.x + visible.width);
            assert_eq!(now - start - STAY, ms(420));
            let new = on_backdrop(&*carousel);
            assert!(new != old);
            for (edge, frame) in frames {
                for (x, y) in pixels() {
                    let side = if x < edge { &new } else { &old };
                    assert_eq!(frame.pixel(x, y), side.pixel(x, y), "({x}, {y}) at {edge}");
                }
            }
        }
    }

    #[test]
    fn parts_equal_the_whole() {
        let (mut carousel, start) = started(&two_pages([-3, 40], ""));
        assert_parts_equal_the_whole(&*carousel, "a page");
        carousel.advance(start + STAY);
        carousel.advance(start + STAY + ms(200));
        assert!(carousel.moving_since().is_some());
        assert_parts_equal_the_whole(&*carousel, "a wipe");
    }

    #[test]
    fn a_cut_changes_the_page_at_once() {
        let (mut carousel, start) = started(&two_pages([10, 20], "transition = \"cut\""));
        let old = on_backdrop(&*carousel);
        assert_eq!(carousel.advance(start + STAY - ms(1)), None);
        let changed = Rect {
            x: 10,
            y: 20,
            width: 100,
            height: 60,
        };
        assert_eq!(carousel.advance(start + STAY), Some(changed));
        assert_eq!(carousel.moving_since(), None);
        assert_eq!(carousel.next_change(), Some(start + 2 * STAY));
        assert!(on_backdrop(&*carousel) != old);
        carousel.advance(start + 2 * STAY);
        assert!(on_backdrop(&*carousel) == old);
    }

    #[test]
    fn dots_follow_the_page() {
        let more = "transition = \"cut\"\ndot_color = \"#ff0000\"\ndot_track = \"#0000ff\"";
        let (mut carousel, start) = started(&self::carousel([10, 20], [100, 60], more, &[""; 3]));
        for turn in 0..7 {
            carousel.advance(start + turn * STAY);
            let frame = draw(&*carousel, SCREEN);
            for i in 0..3 {
                let expected = if turn % 3 == i {
                    [255, 0, 0]
                } else {
                    [0, 0, 255]
                };
                // 30 wide in the middle of the frame.
                assert_eq!(frame.pixel(48 + 12 * i as u16, 73), expected, "{turn}: {i}");
            }
        }
        let more = "dots = \"hide\"";
        let (hidden, _) = started(&self::carousel([10, 20], [100, 60], more, &[""; 3]));
        assert!(on_backdrop(&*hidden) == backdrop());
    }

    #[test]
    fn a_long_pause_turns_one_page() {
        let more = "transition = \"cut\"\ndots = \"hide\"";
        let pages = ["#ff0000", "#00ff00", "#0000ff"].map(|c| rectangle([0, 0], [50, 50], c));
        let pages = pages.each_ref().map(String::as_str);
        let (mut carousel, start) = started(&self::carousel([0, 0], [50, 50], more, &pages));
        let later = start + Duration::from_secs(3600);
        carousel.advance(later);
        assert_eq!(draw(&*carousel, SCREEN).pixel(20, 20), [0, 255, 0]);
        assert_eq!(carousel.advance(later + ms(30)), None);
        assert_eq!(carousel.next_change(), Some(later + STAY));
    }

    #[test]
    fn a_pause_in_a_wipe_turns_one_page() {
        let (mut carousel, start) = started(&two_pages([10, 20], ""));
        carousel.advance(start + STAY);
        carousel.advance(start + STAY + ms(100));
        let later = start + Duration::from_secs(3600);
        carousel.advance(later);
        assert_eq!(carousel.moving_since(), None);
        assert_eq!(carousel.next_change(), Some(later + STAY));
    }

    #[test]
    fn hidden_pages_appear_at_the_current_value() {
        let width = |frame: &Frame| (0..100).filter(|&x| frame.pixel(x, 5) != [0; 3]).count();
        let page = bar([0, 0], [100, 10], "#ff0000");
        let more = "transition = \"cut\"\ndots = \"hide\"";
        let (mut carousel, start) = started(&self::carousel([0, 0], [100, 60], more, &["", &page]));
        assert_eq!(width(&draw(&*carousel, SCREEN)), 0);
        for value in [10.0, 80.0] {
            carousel.set_values(&x(value), start + STAY);
            assert_eq!(carousel.advance(start + STAY - ms(1)), None);
            assert_eq!(
                carousel.moving_since(),
                None,
                "a hidden bar needs no frames"
            );
        }
        carousel.advance(start + STAY);
        assert_eq!(width(&draw(&*carousel, SCREEN)), 80);
        assert_eq!(carousel.moving_since(), None);
    }

    #[test]
    fn values_wait_for_the_end_of_a_wipe() {
        let label = text("{a/x|0}", [5, 40], "left", "#ffffff");
        let page = label + &bar([0, 0], [100, 10], "#ff0000");
        let toml = carousel([0, 0], [100, 60], "", &["", &page]);
        let (mut carousel, start) = started(&toml);
        let turn = start + STAY;
        carousel.advance(turn);
        carousel.advance(turn + ms(390));
        let before = draw(&*carousel, SCREEN);
        carousel.set_values(&x(90.0), turn + ms(390));
        assert!(draw(&*carousel, SCREEN) == before);
        let end = turn + ms(400);
        carousel.advance(end);
        assert_eq!(carousel.moving_since(), Some(end), "the bar starts now");
        assert_eq!(draw(&*carousel, SCREEN).pixel(49, 5), [255, 0, 0]);
        assert_eq!(draw(&*carousel, SCREEN).pixel(50, 5), [0; 3]);
        carousel.advance(end + ANIMATION);
        assert_eq!(draw(&*carousel, SCREEN).pixel(89, 5), [255, 0, 0]);
        assert_eq!(carousel.moving_since(), None);
    }

    /// How long the wipe between two pages takes on a display of 320x480.
    fn length(size: [u16; 2], pages: [&str; 2]) -> Duration {
        let toml = format!(
            "name = \"T\"\nsize = [320, 480]\nbackground = \"#000000\"\n{}",
            carousel([0, 0], size, "dots = \"hide\"", &pages)
        );
        let theme = Theme::parse(&toml, Path::new(""), &fonts()).unwrap();
        let values = &theme.elements[0].values;
        let mut carousel = super::build(values, &mut Assets::default(), theme.size).unwrap();
        let start = Instant::now();
        carousel.advance(start);
        carousel.advance(start + STAY);
        let mut length = Duration::ZERO;
        while carousel.moving_since().is_some() {
            length += ms(1);
            carousel.advance(start + STAY + length);
        }
        length
    }

    #[test]
    fn a_wipe_takes_as_long_as_the_display_needs() {
        let full = rectangle([0, 0], [320, 480], "#ff0000");
        let small = rectangle([5, 5], [100, 50], "#ff0000");
        assert_eq!(length([320, 480], [&full, ""]), ms(2151));
        assert_eq!(length([320, 480], [&small, ""]), ms(400));
        assert_eq!(length([320, 480], [&small, &full]), ms(2081));
        assert_eq!(length([320, 480], [&small, &small]), ms(0));
    }

    /// The times at which the scene wants to be rendered during a minute.
    fn wakes(toml: String) -> Vec<Duration> {
        let mut scene = scene(vec![toml]);
        let start = Instant::now();
        let mut now = start;
        let mut wakes = Vec::new();
        scene.render(now);
        while let Some(next) = scene.next_frame() {
            assert!(next > now);
            now = next;
            if now > start + Duration::from_secs(60) {
                break;
            }
            wakes.push(now - start);
            scene.render(now);
        }
        wakes
    }

    #[test]
    fn the_scene_wakes_only_for_a_page() {
        let label = |letter| text(letter, [5, 40], "left", "#ffffff");
        let pages = [label("A"), label("B")];
        let pages = pages.each_ref().map(String::as_str);
        let cut = "transition = \"cut\"";
        let every_page: Vec<_> = (1..=12).map(|i| i * STAY).collect();
        assert_eq!(wakes(carousel([0, 0], [90, 60], cut, &pages)), every_page);

        let wiping = wakes(carousel([0, 0], [90, 60], "", &pages));
        assert_eq!(wiping[0], STAY);
        // 14 frames of 30 ms, then 5 seconds of rest.
        assert_eq!(wiping[14], STAY + ms(420));
        assert_eq!(wiping[15], 2 * STAY + ms(420));

        for (at, pages) in [([0, 0], &pages[..1]), ([500, 0], &pages[..])] {
            assert_eq!(wakes(carousel(at, [90, 60], "", pages)), []);
        }
    }

    /// Carousels between other elements, one of them partly off the screen.
    fn crowded() -> Vec<String> {
        let label = |at| text("{a/x|0}%", at, "left", "#ffffffb0");
        let first = rectangle([4, 4], [80, 40], "#46a0ff80") + &label([10, 40]);
        let second = bar([0, 5], [90, 12], "#ff000090") + &label([20, 50]);
        vec![
            rectangle([5, 5], [100, 90], "#22273480"),
            carousel([10, 10], [90, 60], "seconds = 1", &[&first, &second, ""]),
            bar([0, 40], [120, 10], "#00ff0060"),
            carousel(
                [60, 100],
                [90, 70],
                "seconds = 1.3\ntransition = \"cut\"",
                &[&second, &first],
            ),
        ]
    }

    #[test]
    fn patches_reproduce_the_carousel() {
        let mut random = random(0x9E37_79B9);
        let mut scene = self::scene(crowded());
        let mut redrawn = self::scene(crowded());
        let mut screen = Screen::new();
        let mut now = Instant::now();
        let mut shift = 0;
        scene.shift(shift);
        for step in 0..250 {
            if random(3) == 0 {
                let snapshot = values(&[("x", (random(8) > 0).then(|| random(100) as f64))]);
                scene.set_values(&snapshot, now);
                redrawn.set_values(&snapshot, now);
            }
            if random(4) == 0 {
                shift += 1;
                scene.shift(shift);
            }
            if random(20) == 0 {
                scene.invalidate();
            }
            screen.apply(&scene.render(now));
            assert!(screen.shows_shifted(scene.frame(), shift), "step {step}");
            redrawn.invalidate();
            redrawn.render(now);
            assert!(scene.frame() == redrawn.frame(), "step {step}");
            now += ms(random(130));
        }
    }

    #[test]
    fn a_new_scene_takes_over_in_a_wipe() {
        let mut screen = Screen::new();
        let mut old = scene(crowded());
        let mut now = Instant::now();
        old.set_values(&x(70.0), now);
        for wait in [0, 400, 600, 200] {
            now += ms(wait);
            screen.apply(&old.render(now));
        }
        let mut new = scene(crowded());
        new.take_over(old, &x(70.0), now);
        screen.apply(&new.render(now));
        assert!(screen.shows(new.frame()));

        let mut fresh = scene(crowded());
        fresh.set_values(&x(70.0), now);
        fresh.render(now);
        fresh.render(now + ANIMATION);
        assert!(new.frame() == fresh.frame(), "the first page at rest");
        for _ in 0..40 {
            now += ms(50);
            screen.apply(&new.render(now));
            assert!(screen.shows(new.frame()));
        }
        assert!(new.frame() != fresh.frame(), "pages go on turning");
    }

    #[test]
    fn sensors_come_from_every_page() {
        let page = |id: &str| bar([0, 0], [9, 9], "#ffffff").replace("a/x", id);
        let pages = [page("a/one") + &page("a/two"), page("a/three")];
        let toml = carousel([0, 0], [90, 60], "", &pages.each_ref().map(String::as_str));
        let scene = scene(vec![toml]);
        assert!(scene.sensors().eq(["a/one", "a/two", "a/three"]));
    }

    fn message(elements: &str) -> String {
        let toml = format!("name = \"T\"\nsize = [120, 160]\nbackground = \"#000000\"\n{elements}");
        let error = Theme::parse(&toml, Path::new(""), &fonts()).unwrap_err();
        let error = error.to_string();
        error.strip_prefix("theme.toml:").unwrap().to_owned()
    }

    #[test]
    fn errors_in_pages_name_the_line() {
        // The carousel begins in line 9, and the wrong element in line 21.
        let theme = |wrong: &str| {
            let good = rectangle([0, 0], [9, 9], "#ffffff");
            message(&(good.clone() + &carousel([0, 0], [90, 60], "", &["", &(good + wrong)])))
        };
        let wrong = rectangle([0, 0], [9, 9], "#ffffff");
        for (wrong, expected) in [
            (wrong.replace("color", "colour"), "unknown field `colour`"),
            (wrong.replace("#ffffff", "#12"), "bad color \"#12\""),
            (wrong.replace("[9, 9]", "[0, 9]"), "`size` must not be zero"),
            (
                wrong.replace("rectangle", "dial"),
                "unknown `type` \"dial\"",
            ),
            (
                "[[element]]\ntype = \"image\"\npath = \"none.png\"\nat = [0, 0]\n".into(),
                "file \"none.png\" not found",
            ),
            (
                bar([0, 0], [9, 9], "#ffffff").replace("a/x", "x"),
                "\"x\" is not a sensor id",
            ),
        ] {
            let message = theme(&wrong);
            assert!(message.starts_with(&format!("21: {expected}")), "{message}");
        }
    }

    #[test]
    fn pages_are_checked() {
        let with = |line: &str| message(&carousel([0, 0], [90, 60], line, &[]));
        for (line, expected) in [
            ("", "4: missing field `page`"),
            ("page = []", "4: `page` must be given 1 to 12 times, not 0"),
            ("page = [{element = 5}]", "8: "),
            ("page = [\n{},\n{speed = 1}]", "10: unknown field `speed`"),
            ("page = [5]", "8: "),
            ("page = 5", "4: "),
            ("page = [\n{element = [\n{}]}]", "10: missing `type`"),
            (
                "page = [{}]\nseconds = 0.5",
                "4: `seconds` must be at least 1",
            ),
            (
                "page = [{}]\nseconds = 3601",
                "4: `seconds` must be at least 1",
            ),
        ] {
            let message = with(line);
            assert!(message.starts_with(expected), "{line}: {message}");
            assert!(!message.contains("RawPage"), "{message}");
        }
        let message = message(&carousel([0, 0], [90, 60], "", &[""; 13]));
        assert_eq!(message, "4: `page` must be given 1 to 12 times, not 13");
        element(&carousel([0, 0], [90, 60], "", &[""; 12]));
    }

    #[test]
    fn a_carousel_cannot_hold_another() {
        let inner = "[[element]]\ntype = \"carousel\"\n";
        assert_eq!(
            message(&carousel([0, 0], [90, 60], "", &["", inner])),
            "11: a carousel cannot be on a page of another element"
        );
    }

    #[test]
    fn extremes_do_not_panic() {
        let page = rectangle([-5, i32::MAX], [u16::MAX; 2], "#ffffff")
            + &text("{a/x}", [i32::MIN, 5], "left", "#ffffff")
            + &bar([0, 0], [u16::MAX; 2], "#ffffff");
        for size in [[1, 1], [u16::MAX, 1], [u16::MAX; 2]] {
            for at in [
                [0, 0],
                [-65534, -1],
                [119, 159],
                [i32::MIN, i32::MAX],
                [i32::MAX, i32::MIN],
            ] {
                let (mut carousel, start) = started(&carousel(at, size, "", &[&page, ""]));
                for wait in [5000, 5100, 5900, 11_000, 11_200] {
                    carousel.advance(start + ms(wait));
                    draw(&*carousel, SCREEN);
                }
                assert!(carousel.bounds().is_some() && carousel.selection().is_some());
            }
        }
    }
}
