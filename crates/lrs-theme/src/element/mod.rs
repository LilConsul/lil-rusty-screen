//! Element kinds. To add one, write its file here and list it in [`element_kinds()`].

mod bar;
mod carousel;
mod digit_board;
mod image;
mod meter;
pub(crate) mod property;
mod ring;
mod segments;
mod shapes;
mod stacked_bar;
mod text;
mod two_way_bar;

use std::time::Instant;

use lrs_lcd::{Rect, Size};
use lrs_sensors::Snapshot;

pub use property::{Control, Limit, Lowest, Part, Property, Role, Values};

use crate::assets::Assets;
use crate::frame::{Frame, clip};
use crate::placement::Placement;
use crate::theme::ThemeError;

/// Makes an element for a screen of the given size.
pub type Build = fn(&Values, &mut Assets, Size) -> Result<Box<dyn Element>, ThemeError>;

/// Looks at values that are right alone but may not fit each other. The message has no place in it: the
/// loader adds the file and the line.
pub type Check = fn(&Values) -> Result<(), String>;

/// What an element kind is: read by the theme loader, and by an editor to offer it.
#[derive(Debug)]
pub struct ElementKind {
    /// The `type` in `theme.toml`.
    pub key: &'static str,
    pub name: &'static str,
    pub properties: &'static [Property],
    pub build: Build,
    pub check: Option<Check>,
    pub group: Option<&'static KindGroup>,
}

/// Kinds that a menu shows together.
#[derive(Debug, PartialEq, Eq)]
pub struct KindGroup {
    pub key: &'static str,
    pub name: &'static str,
}

/// A corner that can be rounded. The rounding's center is at `at + inward * radius`.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Corner {
    /// Of the sharp shape, in pixels of the screen.
    pub at: [f64; 2],
    pub inward: [f64; 2],
    /// As drawn: already reduced if the wanted radius does not fit.
    pub radius: f64,
}

pub fn element_kinds() -> &'static [ElementKind] {
    &[
        text::KIND,
        digit_board::KIND,
        bar::KIND,
        ring::KIND,
        segments::KIND,
        two_way_bar::KIND,
        stacked_bar::KIND,
        image::KIND,
        shapes::rectangle::KIND,
        shapes::ellipse::KIND,
        shapes::line::KIND,
        shapes::triangle::KIND,
        carousel::KIND,
    ]
}

/// The frame that an editor draws around an element, in pixels of the screen.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Selection {
    /// Clockwise, starting with the one that is top left before turning.
    pub corners: [[f64; 2]; 4],
    /// The point it turns around. At quarter turns a box may move by half a pixel to keep sharp edges,
    /// and this point with it.
    pub pivot: [f64; 2],
}

/// One element on the screen. If its values name no sensor and it is not timed, it is drawn once and
/// never changes.
pub trait Element: Send {
    fn set_values(&mut self, _snapshot: &Snapshot, _now: Instant) {}

    /// Moves to `now` and returns the area that may look different since the last call.
    fn advance(&mut self, _now: Instant) -> Option<Rect> {
        None
    }

    /// When the running animation started, `None` at rest.
    fn moving_since(&self) -> Option<Instant> {
        None
    }

    /// Whether it may change by itself, without a sensor.
    fn is_timed(&self) -> bool {
        false
    }

    /// When it changes next although it is at rest, or `None` if it waits for new values. Known after the
    /// first `advance`, and always later than the last one.
    fn next_change(&self) -> Option<Instant> {
        None
    }

    /// Everything it covers now, also off the screen; `None` if it shows nothing.
    fn bounds(&self) -> Option<Area>;

    /// Draws the part inside `area` into `target`, a frame of just that area.
    fn draw(&self, target: &mut Frame, area: Rect);

    /// The corners of the `Round` property, in the order of `Control::Corners` if it has a radius
    /// for each; empty without one.
    fn corners(&self) -> Vec<Corner> {
        Vec::new()
    }

    /// `None` if it shows nothing. By default the upright bounds and their center.
    fn selection(&self) -> Option<Selection> {
        let Area { at, size } = self.bounds()?;
        Some(Placement::new(at, size, 0.0).selection())
    }
}

/// Unlike a [`Rect`], it may reach outside the screen.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Area {
    pub at: [i32; 2],
    pub size: Size,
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

/// Blends into `target`, a frame of just `area`, what `color` gives for the center of each pixel in
/// `bounds`.
pub(crate) fn blend_each(
    target: &mut Frame,
    area: Rect,
    bounds: Area,
    color: impl Fn([f64; 2]) -> [u8; 4],
) {
    let [x, y] = relative(bounds.at, area);
    let size = target.size();
    for row in clip(y, bounds.size.height, size.height) {
        for column in clip(x, bounds.size.width, size.width) {
            let point = [
                f64::from(area.x) + column as f64 + 0.5,
                f64::from(area.y) + row as f64 + 0.5,
            ];
            target.blend(column as i32, row as i32, color(point));
        }
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use std::collections::HashSet;
    use std::path::Path;
    use std::time::Duration;

    use lrs_lcd::{Info, PixelFormat, Update};
    use lrs_sensors::{Group, GroupKind, Kind};

    use super::*;
    use crate::scene::tests::{Folder, fonts};
    use crate::theme::{ElementSpec, Theme};
    use crate::{ANIMATION, Scene};

    const HEAD: &str = "name = \"T\"\nsize = [120, 160]\nbackground = \"#000000\"\n";

    /// Builds the one element that `toml` describes, for a screen of 120x160.
    pub(crate) fn build(toml: &str) -> Box<dyn Element> {
        build_in(Path::new(""), toml)
    }

    /// Like [`build`], with the files of the theme in `dir`.
    pub(crate) fn build_in(dir: &Path, toml: &str) -> Box<dyn Element> {
        let toml = format!(
            "{HEAD}[[element]]\n{}",
            toml.trim_start_matches("[[element]]\n")
        );
        let theme = Theme::parse(&toml, dir, &fonts()).unwrap();
        let ElementSpec { kind, values } = &theme.elements[0];
        (kind.build)(values, &mut Assets::default(), theme.size).unwrap()
    }

    pub(crate) const SCREEN: Rect = Rect {
        x: 0,
        y: 0,
        width: 120,
        height: 160,
    };

    /// Draws the part inside `area` on black.
    pub(crate) fn draw(element: &dyn Element, area: Rect) -> Frame {
        let size = Size {
            width: area.width,
            height: area.height,
        };
        let mut frame = Frame::new(size, [0; 3]);
        element.draw(&mut frame, area);
        frame
    }

    /// Takes an element all the way to `value` of the sensor `a/x` and returns what it reports as changed.
    pub(crate) fn show(element: &mut dyn Element, value: f64) -> Option<Rect> {
        let mut group = Group::new("a", GroupKind::Cpu, "A");
        group.number("x", "x", Kind::Load, Some(value));
        let snapshot = Snapshot {
            groups: vec![group],
            diagnostics: vec![],
        };
        let now = Instant::now();
        element.set_values(&snapshot, now);
        element.advance(now + ANIMATION)
    }

    /// Draws tiles of 7x11 and compares each with the same part of the whole.
    pub(crate) fn assert_parts_equal_the_whole(element: &dyn Element, name: &str) {
        let whole = draw(element, SCREEN);
        assert!(whole != Frame::new(whole.size(), [0; 3]), "{name}");
        for y in (0..SCREEN.height).step_by(11) {
            for x in (0..SCREEN.width).step_by(7) {
                let tile = Rect {
                    x,
                    y,
                    width: 7.min(SCREEN.width - x),
                    height: 11.min(SCREEN.height - y),
                };
                let part = draw(element, tile);
                assert!(part == whole.crop(tile), "{name} at ({x}, {y})");
            }
        }
    }

    /// Shows sharp changes of the sensor `a/x` with trails. The element's track is blue, and no other color
    /// of it has any blue. Everything is drawn inside `around`.
    pub(crate) fn assert_trails_are_clean(toml: &str, around: Rect) {
        const RISE: [u8; 3] = [255, 255, 0];
        const FALL: [u8; 3] = [255, 128, 0];
        let reading = |value| {
            let mut group = Group::new("a", GroupKind::Cpu, "A");
            group.number("x", "x", Kind::Load, value);
            Snapshot {
                groups: vec![group],
                diagnostics: vec![],
            }
        };
        let mut element = build(&format!(
            "{toml}\ntrail = \"both\"\ntrail_rise_color = \"#ffff00\"\n\
             trail_fall_color = \"#ff8000\"\ntrail_delay = 0.5"
        ));
        let pixels = || {
            let Rect { width, height, .. } = around;
            (0..height).flat_map(move |y| (0..width).map(move |x| (x, y)))
        };
        let has = |frame: &Frame, color| pixels().any(|(x, y)| frame.pixel(x, y) == color);

        let mut now = Instant::now();
        let mut before = draw(&*element, around);
        // Values, and how many frames each one stays.
        for (value, frames) in [
            (Some(40.0), 20),
            (Some(100.0), 47),
            (Some(30.0), 47),
            // The trail turns around, grows and gets a small change.
            (Some(80.0), 5),
            (Some(20.0), 10),
            (Some(5.0), 18),
            (Some(9.0), 3),
            (Some(90.0), 27),
            (None, 1),
        ] {
            element.set_values(&reading(value), now);
            for frame in 1..=frames {
                now += Duration::from_millis(20);
                let name = format!("{toml}, frame {frame} of {value:?}");
                let area = element.advance(now);
                let after = draw(&*element, around);
                for (x, y) in pixels() {
                    let [column, row] = [x + around.x, y + around.y];
                    let is_reported = area.is_some_and(|area| {
                        (area.x..area.x + area.width).contains(&column)
                            && (area.y..area.y + area.height).contains(&row)
                    });
                    assert!(
                        is_reported || before.pixel(x, y) == after.pixel(x, y),
                        "{name}: ({column}, {row})"
                    );
                }
                // The slow edge waits at one end of the way and the fast one is at the other.
                if frame == 22 && (value == Some(100.0) || value == Some(30.0)) {
                    let [color, other] = if value == Some(30.0) {
                        [FALL, RISE]
                    } else {
                        [RISE, FALL]
                    };
                    assert!(has(&after, color) && !has(&after, other), "{name}");
                    if value == Some(100.0) {
                        let is_clean = pixels().all(|(x, y)| after.pixel(x, y)[2] == 0);
                        assert!(is_clean, "{name}: the track shows through");
                    }
                    assert_parts_equal_the_whole(&*element, &name);
                }
                before = after;
            }
            if frames > 30 || value.is_none() {
                assert_eq!(element.moving_since(), None, "{toml} at {value:?}");
                let mut plain = build(toml);
                show(&mut *plain, value.unwrap_or(0.0));
                let expected = draw(&*plain, around);
                assert!(before == expected, "{toml} at {value:?}");
            }
        }
    }

    /// Shows `values` of the sensor `a/x` one after another, each with its animation, and compares
    /// the end with a new scene that only ever showed the last one. `elements` is TOML.
    pub(crate) fn assert_leaves_no_marks(elements: &str, values: &[f64]) {
        assert_no_marks_after(elements, values, Duration::ZERO);
    }

    /// The same for an element whose trail needs `rest` more to end.
    pub(crate) fn assert_no_marks_after(elements: &str, values: &[f64], rest: Duration) {
        // The first bar keeps what follows out of the background picture, so that is redrawn in
        // pieces.
        let toml = format!(
            "{HEAD}[[element]]\ntype = \"bar\"\nsensor = \"a/x\"\nat = [0, 150]\n\
             size = [100, 4]\ncolor = \"#ffffff\"\n{elements}"
        );
        let scene = || {
            let theme = Theme::parse(&toml, Path::new(""), &fonts()).unwrap();
            let info = Info {
                size: theme.size,
                format: PixelFormat::Rgb565,
                update: Update::Rects {
                    command_cost: 11,
                    max_pixels: 1000,
                    needs_neighbors: false,
                },
            };
            Scene::new(theme, info).unwrap()
        };
        let reading = |value| {
            let mut group = Group::new("a", GroupKind::Cpu, "A");
            group.number("x", "x", Kind::Load, Some(value));
            Snapshot {
                groups: vec![group],
                diagnostics: vec![],
            }
        };
        let mut moved = scene();
        let mut now = Instant::now();
        for &value in values {
            moved.set_values(&reading(value), now);
            let end = now + ANIMATION;
            while now < end {
                moved.render(now);
                now += Duration::from_millis(30);
            }
            moved.render(now);
        }
        let end = now + rest;
        while now < end {
            now += Duration::from_millis(30);
            moved.render(now);
        }
        assert_eq!(moved.next_frame(), None);

        let mut fresh = scene();
        fresh.set_values(&reading(*values.last().unwrap()), now);
        fresh.render(now);
        fresh.invalidate();
        fresh.render(now + ANIMATION);
        assert!(moved.frame() == fresh.frame());
    }

    /// A kind that no other code knows.
    const STRIPES: ElementKind = ElementKind {
        key: "stripes",
        name: "Stripes",
        group: None,
        properties: &[
            property("sensor", Control::Sensor, Role::Plain, "\"a/x\""),
            property("at", Control::Position, Role::Move, "[10, 20]"),
            property("size", Control::Size, Role::Resize, "[30, 9]"),
            property("color", Control::Color, Role::Plain, "\"#ff0000\""),
            Property {
                key: "gap",
                name: "Gap",
                control: Control::Number {
                    lowest: Lowest::Above(0.0),
                    at_most: 50.0,
                },
                role: Role::Plain,
                default: Some("2"),
                initial: None,
            },
        ],
        build: build_stripes,
        check: Some(check_stripes),
    };

    fn check_stripes(values: &Values) -> Result<(), String> {
        if values.number("gap") < f64::from(values.size("size").width) {
            Ok(())
        } else {
            Err("`gap` must be less than the width".into())
        }
    }

    const fn property(
        key: &'static str,
        control: Control,
        role: Role,
        initial: &'static str,
    ) -> Property {
        Property {
            key,
            name: key,
            control,
            role,
            default: None,
            initial: Some(initial),
        }
    }

    struct Stripes {
        sensor: String,
        area: Area,
        color: [u8; 4],
        step: usize,
        screen: Size,
        is_on: bool,
        is_dirty: bool,
    }

    fn build_stripes(
        values: &Values,
        _assets: &mut Assets,
        screen: Size,
    ) -> Result<Box<dyn Element>, ThemeError> {
        Ok(Box::new(Stripes {
            sensor: values.sensor("sensor").to_owned(),
            area: Area {
                at: values.position("at"),
                size: values.size("size"),
            },
            color: values.color("color"),
            step: values.number("gap") as usize + 1,
            screen,
            is_on: false,
            is_dirty: false,
        }))
    }

    impl Element for Stripes {
        fn set_values(&mut self, snapshot: &Snapshot, _now: Instant) {
            let is_on = crate::find(snapshot, &self.sensor).is_some_and(|s| s.value.is_some());
            self.is_dirty |= is_on != self.is_on;
            self.is_on = is_on;
        }

        fn advance(&mut self, _now: Instant) -> Option<Rect> {
            let is_dirty = std::mem::take(&mut self.is_dirty);
            let visible = on_screen(self.area.at, self.area.size, self.screen);
            visible.filter(|_| is_dirty)
        }

        fn bounds(&self) -> Option<Area> {
            Some(self.area)
        }

        fn draw(&self, target: &mut Frame, area: Rect) {
            if !self.is_on {
                return;
            }
            let [x, y] = relative(self.area.at, area);
            let Size { width, height } = self.area.size;
            for row in (0..i32::from(height)).step_by(self.step) {
                target.fill(x, y + row, Size { width, height: 1 }, self.color);
            }
        }
    }

    /// Gives every sensor in `ids` the value 50.
    fn snapshot<'a>(ids: impl Iterator<Item = &'a str>) -> Snapshot {
        let groups = ids.map(|id| {
            let (group, sensor) = id.split_once('/').unwrap();
            let mut group = Group::new(group, GroupKind::Cpu, group);
            group.number(sensor, sensor, Kind::Load, Some(50.0));
            group
        });
        Snapshot {
            groups: groups.collect(),
            diagnostics: vec![],
        }
    }

    #[test]
    fn a_new_kind_needs_only_its_description() {
        let theme = |more: &str| {
            let dir = Path::new("");
            let toml = format!(
                "{HEAD}[[element]]\ntype = \"stripes\"\nsensor = \"a/x\"\nat = [10, 20]\n\
                 size = [30, 9]\ncolor = \"#ff0000\"\n{more}"
            );
            Theme::parse_with(&[STRIPES], &toml, dir, dir)
        };
        let info = Info {
            size: Size {
                width: 120,
                height: 160,
            },
            format: PixelFormat::Rgb565,
            update: Update::FullFrame,
        };
        let mut scene = Scene::new(theme("").unwrap(), info).unwrap();
        assert!(scene.sensors().eq(["a/x"]));
        let now = Instant::now();
        scene.render(now);
        assert_eq!(scene.frame().pixel(15, 20), [0; 3]);

        scene.set_values(&snapshot(["a/x"].into_iter()), now);
        assert_eq!(scene.render(now).len(), 1);
        for (y, is_filled) in [
            (20, true),
            (21, false),
            (22, false),
            (23, true),
            (29, false),
        ] {
            assert_eq!(scene.frame().pixel(15, y) == [255, 0, 0], is_filled, "{y}");
        }

        let message = theme("gap = 51").unwrap_err().to_string();
        let expected = "theme.toml:4: `gap` must be above 0 and at most 50";
        assert!(message.ends_with(expected), "{message}");
    }

    #[test]
    fn kinds_check_their_values_together() {
        let load = |gap: u8| {
            let dir = Path::new("");
            let toml = format!(
                "{HEAD}\n[[element]]\ntype = \"stripes\"\nsensor = \"a/x\"\nat = [10, 20]\n\
                 size = [30, 9]\ncolor = \"#ff0000\"\ngap = {gap}"
            );
            Theme::parse_with(&[STRIPES], &toml, dir, dir)
        };
        assert!(load(29).is_ok());
        let message = load(30).unwrap_err().to_string();
        let expected = "theme.toml:5: `gap` must be less than the width";
        assert!(message.ends_with(expected), "{message}");
    }

    fn every_kind() -> impl Iterator<Item = &'static ElementKind> {
        element_kinds().iter().chain(const { &[STRIPES] })
    }

    #[test]
    fn new_elements_load_and_stay_inside_their_bounds() {
        let screen = Size {
            width: 320,
            height: 480,
        };
        let whole = Rect {
            x: 0,
            y: 0,
            width: screen.width,
            height: screen.height,
        };
        let folder = Folder::new("new-elements");
        let picture = Size {
            width: 10,
            height: 10,
        };
        let path = folder.0.join("a.png");
        Frame::new(picture, [255; 3]).write_png(&path).unwrap();

        for kind in every_kind() {
            let key = kind.key;
            let is_turnable = kind.properties.iter().any(|p| p.role == Role::Rotate);
            let turns: &[Option<i32>] = if is_turnable {
                &[None, Some(30), Some(90)]
            } else {
                &[None]
            };
            for &turn in turns {
                let name = format!("{key}, turned by {turn:?}");
                let mut toml = String::new();
                for property in kind.properties {
                    let value = match turn {
                        Some(degrees) if property.role == Role::Rotate => degrees.to_string(),
                        _ => {
                            let value = property.initial.or(property.default);
                            value.unwrap_or("\"a.png\"").to_owned()
                        }
                    };
                    toml += &format!("{} = {value}\n", property.key);
                }
                let folders = property::Folders {
                    theme: &folder.0,
                    fonts: &fonts(),
                };
                let values = Values::read(kind.properties, toml.parse().unwrap(), folders)
                    .unwrap_or_else(|err| panic!("{name}: {err}"));
                let mut element = (kind.build)(&values, &mut Assets::default(), screen).unwrap();
                let now = Instant::now();
                element.set_values(&snapshot(values.sensors()), now);
                element.advance(now);
                element.advance(now + ANIMATION);
                assert_eq!(element.moving_since(), None, "{name}");

                let mut frame = Frame::new(screen, [0; 3]);
                element.draw(&mut frame, whole);
                let Area {
                    at: [left, top],
                    size,
                } = element.bounds().unwrap();
                let columns = left..left + i32::from(size.width);
                let rows = top..top + i32::from(size.height);
                let drawn: Vec<_> = (0..screen.height)
                    .flat_map(|y| (0..screen.width).map(move |x| (x, y)))
                    .filter(|&(x, y)| frame.pixel(x, y) != [0; 3])
                    .collect();
                let is_round = kind.properties.iter().any(|p| p.role == Role::Round);
                assert_eq!(element.corners().is_empty(), !is_round, "{name}");
                assert!(!drawn.is_empty(), "{name} draws nothing");
                for (x, y) in drawn {
                    let is_inside = columns.contains(&x.into()) && rows.contains(&y.into());
                    assert!(is_inside, "{name} draws outside its bounds at ({x}, {y})");
                }

                if is_turnable {
                    let corners = element.selection().unwrap().corners;
                    let [dx, dy] = [0, 1].map(|i| corners[1][i] - corners[0][i]);
                    let (sine, cosine) = f64::from(turn.unwrap_or(0)).to_radians().sin_cos();
                    let length = dx.hypot(dy);
                    let off = (dx - length * cosine).hypot(dy - length * sine);
                    assert!(off < 1e-9 * length, "{name}: its selection is not turned");
                }

                if turn.is_none() {
                    // A ring's frame is the whole circle, also around a part of it.
                    let ([left, top], [width, height]) = if key == "ring" {
                        let at = values.position("at").map(f64::from);
                        (at, [values.number("diameter"); 2])
                    } else {
                        let size = [size.width, size.height].map(f64::from);
                        ([left, top].map(f64::from), size)
                    };
                    let [right, bottom] = [left + width, top + height];
                    // Text turns around its `at`, the other kinds around their center.
                    let pivot = if key == "text" {
                        values.position("at").map(f64::from)
                    } else {
                        [left + width / 2.0, top + height / 2.0]
                    };
                    let expected = Selection {
                        corners: [[left, top], [right, top], [right, bottom], [left, bottom]],
                        pivot,
                    };
                    assert_eq!(element.selection(), Some(expected), "{name}");
                }
            }
        }
    }

    #[test]
    fn descriptions_are_consistent() {
        let mut kinds = HashSet::new();
        let mut groups: Vec<&KindGroup> = Vec::new();
        let mut last_group = None;
        for kind in every_kind() {
            let key = kind.key;
            assert!(kinds.insert(key), "two kinds are called {key}");
            assert!(!key.is_empty() && !kind.name.is_empty(), "{key}");
            let mut properties = HashSet::from(["type"]);
            for property in kind.properties {
                assert!(properties.insert(property.key), "{key}: {}", property.key);
                assert!(!property.name.is_empty(), "{key}: {}", property.key);
            }
            let with_role = |role| kind.properties.iter().filter(move |p| p.role == role);
            let moved: Vec<_> = with_role(Role::Move).map(|p| p.control).collect();
            assert_eq!(moved, [Control::Position], "{key}");
            assert!(with_role(Role::Resize).count() <= 1, "{key}");
            let round: Vec<_> = with_role(Role::Round).map(|p| p.control).collect();
            assert!(
                matches!(
                    round[..],
                    [] | [Control::Corners { .. } | Control::Number { .. }]
                ),
                "{key}"
            );
            let turned: Vec<_> = with_role(Role::Rotate).map(|p| p.control).collect();
            assert!(matches!(turned[..], [] | [Control::Number { .. }]), "{key}");
            let [start, end, _] = [Role::Start, Role::End, Role::Thickness].map(|role| {
                let controls: Vec<_> = with_role(role).map(|p| p.control).collect();
                assert!(
                    matches!(controls[..], [] | [Control::Number { .. }]),
                    "{key}: {role:?}"
                );
                controls.len()
            });
            assert_eq!(start, end, "{key} has only one end");
            if let Some(group) = kind.group {
                assert!(!group.key.is_empty() && !group.name.is_empty(), "{key}");
                match groups.iter().find(|known| known.key == group.key) {
                    Some(&known) => {
                        assert_eq!(known, group, "{key}");
                        assert_eq!(last_group, Some(group.key), "{key} is apart from its group");
                    }
                    None => groups.push(group),
                }
            }
            last_group = kind.group.map(|group| group.key);
        }
    }
}
