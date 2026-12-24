//! Element kinds. To add one, write its file here and list it in [`element_kinds()`].

mod bar;
mod image;
pub(crate) mod property;
mod shapes;
mod text;

use std::time::Instant;

use lrs_lcd::{Rect, Size};
use lrs_sensors::Snapshot;

pub use property::{Control, Limit, Lowest, Property, Role, Values};

use crate::assets::Assets;
use crate::frame::{Frame, clip};
use crate::theme::ThemeError;

/// Makes an element for a screen of the given size.
pub type Build = fn(&Values, &mut Assets, Size) -> Result<Box<dyn Element>, ThemeError>;

/// What an element kind is: read by the theme loader, and by an editor to offer it.
#[derive(Debug)]
pub struct ElementKind {
    /// The `type` in `theme.toml`.
    pub key: &'static str,
    pub name: &'static str,
    pub properties: &'static [Property],
    pub build: Build,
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
        bar::KIND,
        image::KIND,
        shapes::rectangle::KIND,
        shapes::ellipse::KIND,
        shapes::line::KIND,
        shapes::triangle::KIND,
    ]
}

/// One element on the screen. If its values name no sensor, it is drawn once and never changes.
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

    /// Everything it covers now, also off the screen; `None` if it shows nothing.
    fn bounds(&self) -> Option<Area>;

    /// Draws the part inside `area` into `target`, a frame of just that area.
    fn draw(&self, target: &mut Frame, area: Rect);

    /// The corners of the `Round` property, in the order of `Control::Corners` if it has a radius
    /// for each; empty without one.
    fn corners(&self) -> Vec<Corner> {
        Vec::new()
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

#[cfg(test)]
pub(crate) mod tests {
    use std::collections::HashSet;
    use std::path::Path;

    use lrs_lcd::{Info, PixelFormat, Update};
    use lrs_sensors::{Group, GroupKind, Kind};

    use super::*;
    use crate::scene::tests::{Folder, fonts};
    use crate::theme::{ElementSpec, Theme};
    use crate::{ANIMATION, Scene};

    const HEAD: &str = "name = \"T\"\nsize = [120, 160]\nbackground = \"#000000\"\n";

    /// Builds the one element that `toml` describes, for a screen of 120x160.
    pub(crate) fn build(toml: &str) -> Box<dyn Element> {
        let toml = format!(
            "{HEAD}[[element]]\n{}",
            toml.trim_start_matches("[[element]]\n")
        );
        let theme = Theme::parse(&toml, Path::new(""), &fonts()).unwrap();
        let ElementSpec { kind, values } = &theme.elements[0];
        (kind.build)(values, &mut Assets::default(), theme.size).unwrap()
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
    };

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
            let mut toml = String::new();
            for property in kind.properties {
                let value = property.initial.or(property.default).unwrap_or("\"a.png\"");
                toml += &format!("{} = {value}\n", property.key);
            }
            let folders = property::Folders {
                theme: &folder.0,
                fonts: &fonts(),
            };
            let values = Values::read(kind.properties, toml.parse().unwrap(), folders)
                .unwrap_or_else(|err| panic!("{key}: {err}"));
            let mut element = (kind.build)(&values, &mut Assets::default(), screen).unwrap();
            let now = Instant::now();
            element.set_values(&snapshot(values.sensors()), now);
            element.advance(now);
            element.advance(now + ANIMATION);
            assert_eq!(element.moving_since(), None, "{key}");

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
            assert_eq!(element.corners().is_empty(), !is_round, "{key}");
            assert!(!drawn.is_empty(), "{key} draws nothing");
            for (x, y) in drawn {
                let is_inside = columns.contains(&x.into()) && rows.contains(&y.into());
                assert!(is_inside, "{key} draws outside its bounds at ({x}, {y})");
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
            if !turned.is_empty() {
                assert!(
                    with_role(Role::Resize).any(|p| p.control == Control::Size),
                    "{key}"
                );
            }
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
