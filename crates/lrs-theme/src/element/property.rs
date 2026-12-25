use std::path::{Component, Path, PathBuf};

use lrs_lcd::Size;
use serde::Deserialize;
use serde::de::DeserializeOwned;

use crate::frame::MAX_PICTURE_SIDE;
use crate::template::{Template, check_id};
use crate::theme::{ElementSpec, Loader, Problem};

/// One setting of an element kind, as a theme file writes it and an editor shows it.
#[derive(Debug)]
pub struct Property {
    pub key: &'static str,
    pub name: &'static str,
    pub control: Control,
    pub role: Role,
    /// TOML for a missing key; `None` makes the key required.
    pub default: Option<&'static str>,
    /// TOML that a new element starts with instead of `default`. With neither, the user must choose.
    pub initial: Option<&'static str>,
}

#[derive(Debug, Clone, Copy, PartialEq)]
#[non_exhaustive]
pub enum Control {
    Template,
    Sensor,
    /// Two limits, each a number or a sensor.
    Range,
    /// A number or a sensor.
    Limit,
    /// A list, each item with a `sensor` and a `color`.
    Parts {
        at_least: usize,
        at_most: usize,
    },
    Number {
        lowest: Lowest,
        at_most: f64,
    },
    /// A whole number from 0.
    Count {
        at_most: u32,
    },
    /// One radius for all corners, or four: top left, top right, bottom right, bottom left.
    Corners {
        at_most: f64,
    },
    Color,
    /// Keys with their English names.
    Choice(&'static [(&'static str, &'static str)]),
    Image,
    Font,
    Position,
    Size,
    /// A size, or `"auto"` for the picture's own.
    ImageSize,
    /// At least one page, each a table whose `element` lists what is on it.
    Pages {
        at_most: usize,
    },
}

/// The lower limit of a number.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Lowest {
    Above(f64),
    AtLeast(f64),
}

/// What dragging an element, or one of its handles, changes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Role {
    Plain,
    Move,
    Resize,
    /// Handles in the element's corners.
    Round,
    /// Degrees clockwise. The element's selection() has the point it turns around.
    Rotate,
    /// The angle at which an arc begins, in degrees clockwise from the top.
    Start,
    /// The angle at which an arc ends.
    End,
    /// From the outer edge of an arc to its inner one.
    Thickness,
}

pub(crate) const ROTATION: Property = Property {
    key: "rotation",
    name: "Rotation",
    control: Control::Number {
        lowest: Lowest::AtLeast(-360.0),
        at_most: 360.0,
    },
    role: Role::Rotate,
    default: Some("0"),
    initial: None,
};

#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(untagged, expecting = "a number or a sensor id")]
pub enum Limit {
    Number(f64),
    Sensor(String),
}

/// One of several sensors that an element shows.
#[derive(Debug, Clone, PartialEq)]
pub struct Part {
    pub sensor: String,
    /// RGBA.
    pub color: [u8; 4],
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RawPart {
    sensor: String,
    color: String,
}

#[derive(Deserialize)]
#[serde(untagged, expecting = "a number or four numbers")]
enum Radii {
    One(f32),
    Four([f32; 4]),
}

#[derive(Deserialize)]
#[serde(untagged)]
enum Sides {
    Auto(Auto),
    Given([u32; 2]),
}

#[derive(Deserialize)]
#[serde(rename_all = "lowercase")]
enum Auto {
    Auto,
}

#[derive(Debug, Clone, PartialEq)]
enum Setting {
    Template(Template),
    Sensor(String),
    Range([Limit; 2]),
    Limit(Limit),
    Parts(Vec<Part>),
    Number(f64),
    Count(u32),
    Corners([f64; 4]),
    Color([u8; 4]),
    Choice(&'static str),
    File(PathBuf),
    Position([i32; 2]),
    Size(Size),
    ImageSize(Option<Size>),
    Pages(Vec<Vec<ElementSpec>>),
}

/// The checked properties of one element, in the order of its description.
///
/// The getters panic if the description has no such key of that type: a bug in the kind.
#[derive(Debug, Clone, PartialEq)]
pub struct Values(Vec<(&'static str, Setting)>);

/// Where files named in a theme are looked up.
#[derive(Clone, Copy)]
pub(crate) struct Folders<'a> {
    pub theme: &'a Path,
    pub fonts: &'a Path,
}

impl Limit {
    fn sensor(&self) -> Option<&str> {
        match self {
            Self::Number(_) => None,
            Self::Sensor(id) => Some(id),
        }
    }
}

impl Values {
    pub(crate) fn read_with(
        properties: &'static [Property],
        mut table: toml::Table,
        loader: Loader<'_>,
    ) -> Result<Self, Problem> {
        let is_known = |key: &str| properties.iter().any(|property| property.key == key);
        if let Some(key) = table.keys().find(|key| !is_known(key)) {
            let known = expected(properties.iter().map(|property| property.key));
            return Err(format!("unknown field `{key}`, {known}").into());
        }
        let read = |property: &'static Property| {
            let value = match (table.remove(property.key), property.default) {
                (Some(value), _) => value,
                (None, Some(default)) => default.parse().expect("a default is valid TOML"),
                (None, None) => return Err(format!("missing field `{}`", property.key).into()),
            };
            Ok((property.key, property.read(value, loader)?))
        };
        properties
            .iter()
            .map(read)
            .collect::<Result<_, _>>()
            .map(Self)
    }

    #[cfg(test)]
    pub(crate) fn read(
        properties: &'static [Property],
        table: toml::Table,
        folders: Folders<'_>,
    ) -> Result<Self, String> {
        let loader = Loader::new(crate::element_kinds(), folders);
        Self::read_with(properties, table, loader).map_err(|problem| problem.message)
    }

    /// Every sensor id in the settings, pages included, in order and with repeats.
    pub fn sensors(&self) -> impl Iterator<Item = &str> {
        self.0.iter().flat_map(|(_, setting)| match setting {
            Setting::Template(template) => template.sensors().collect(),
            Setting::Sensor(id) => vec![id.as_str()],
            Setting::Range(limits) => limits.iter().filter_map(Limit::sensor).collect(),
            Setting::Limit(limit) => limit.sensor().into_iter().collect(),
            Setting::Parts(parts) => parts.iter().map(|part| part.sensor.as_str()).collect(),
            Setting::Pages(pages) => {
                let elements = pages.iter().flatten();
                elements.flat_map(|e| e.values.sensors()).collect()
            }
            _ => Vec::new(),
        })
    }

    pub fn template(&self, key: &str) -> &Template {
        self.get(key, |setting| match setting {
            Setting::Template(template) => Some(template),
            _ => None,
        })
    }

    pub fn sensor(&self, key: &str) -> &str {
        self.get(key, |setting| match setting {
            Setting::Sensor(id) => Some(id.as_str()),
            _ => None,
        })
    }

    pub fn range(&self, key: &str) -> &[Limit; 2] {
        self.get(key, |setting| match setting {
            Setting::Range(limits) => Some(limits),
            _ => None,
        })
    }

    pub fn limit(&self, key: &str) -> &Limit {
        self.get(key, |setting| match setting {
            Setting::Limit(limit) => Some(limit),
            _ => None,
        })
    }

    pub fn parts(&self, key: &str) -> &[Part] {
        self.get(key, |setting| match setting {
            Setting::Parts(parts) => Some(parts.as_slice()),
            _ => None,
        })
    }

    pub fn number(&self, key: &str) -> f64 {
        self.get(key, |setting| match setting {
            Setting::Number(number) => Some(*number),
            _ => None,
        })
    }

    pub fn count(&self, key: &str) -> u32 {
        self.get(key, |setting| match setting {
            Setting::Count(count) => Some(*count),
            _ => None,
        })
    }

    /// Radii: top left, top right, bottom right, bottom left.
    pub fn corners(&self, key: &str) -> [f64; 4] {
        self.get(key, |setting| match setting {
            Setting::Corners(radii) => Some(*radii),
            _ => None,
        })
    }

    /// RGBA.
    pub fn color(&self, key: &str) -> [u8; 4] {
        self.get(key, |setting| match setting {
            Setting::Color(color) => Some(*color),
            _ => None,
        })
    }

    pub fn choice(&self, key: &str) -> &'static str {
        self.get(key, |setting| match setting {
            Setting::Choice(choice) => Some(*choice),
            _ => None,
        })
    }

    /// The full path of an image or a font.
    pub fn file(&self, key: &str) -> &Path {
        self.get(key, |setting| match setting {
            Setting::File(path) => Some(path.as_path()),
            _ => None,
        })
    }

    pub fn position(&self, key: &str) -> [i32; 2] {
        self.get(key, |setting| match setting {
            Setting::Position(at) => Some(*at),
            _ => None,
        })
    }

    pub fn size(&self, key: &str) -> Size {
        self.get(key, |setting| match setting {
            Setting::Size(size) => Some(*size),
            _ => None,
        })
    }

    /// `None` for `"auto"`.
    pub fn image_size(&self, key: &str) -> Option<Size> {
        self.get(key, |setting| match setting {
            Setting::ImageSize(size) => Some(*size),
            _ => None,
        })
    }

    pub fn pages(&self, key: &str) -> &[Vec<ElementSpec>] {
        self.get(key, |setting| match setting {
            Setting::Pages(pages) => Some(pages.as_slice()),
            _ => None,
        })
    }

    fn get<'a, T>(&'a self, key: &str, pick: impl Fn(&'a Setting) -> Option<T>) -> T {
        self.0
            .iter()
            .find(|(known, _)| *known == key)
            .and_then(|(_, setting)| pick(setting))
            .unwrap_or_else(|| panic!("the kind does not describe `{key}` like this"))
    }
}

impl Property {
    fn read(&'static self, value: toml::Value, loader: Loader<'_>) -> Result<Setting, Problem> {
        let key = self.key;
        let folders = loader.folders;
        Ok(match self.control {
            Control::Template => {
                Setting::Template(Template::parse(&self.convert::<String>(value)?)?)
            }
            Control::Sensor => {
                let id: String = self.convert(value)?;
                check_id(&id)?;
                Setting::Sensor(id)
            }
            Control::Range => {
                let limits: [Limit; 2] = self.convert(value)?;
                for limit in &limits {
                    match limit {
                        Limit::Number(n) if !n.is_finite() => {
                            return Err(format!("`{key}` limits must be finite").into());
                        }
                        Limit::Number(_) => {}
                        Limit::Sensor(id) => check_id(id)?,
                    }
                }
                Setting::Range(limits)
            }
            Control::Limit => {
                let limit = self.convert(value)?;
                match &limit {
                    Limit::Number(n) if !n.is_finite() => {
                        return Err(format!("`{key}` must be finite").into());
                    }
                    Limit::Number(_) => {}
                    Limit::Sensor(id) => check_id(id)?,
                }
                Setting::Limit(limit)
            }
            Control::Parts { at_least, at_most } => {
                let parts: Vec<RawPart> = self.convert(value)?;
                if !(at_least..=at_most).contains(&parts.len()) {
                    return Err(format!(
                        "`{key}` must have at least {at_least} and at most {at_most} parts"
                    )
                    .into());
                }
                let part = |RawPart {
                                sensor,
                                color: text,
                            }| {
                    check_id(&sensor)?;
                    let color = color(&text)?;
                    Ok(Part { sensor, color })
                };
                let parts: Result<_, String> = parts.into_iter().map(part).collect();
                Setting::Parts(parts.map_err(|err| format!("{err} in `{key}`"))?)
            }
            Control::Number { lowest, at_most } => {
                let number = f64::from(self.convert::<f32>(value)?);
                Setting::Number(within(key, number, lowest, at_most)?)
            }
            Control::Count { at_most } => {
                let count: u32 = self.convert(value)?;
                if count > at_most {
                    return Err(format!("`{key}` must be at most {at_most}").into());
                }
                Setting::Count(count)
            }
            Control::Corners { at_most } => {
                let radii = match self.convert(value)? {
                    Radii::One(radius) => [radius; 4],
                    Radii::Four(radii) => radii,
                }
                .map(f64::from);
                for radius in radii {
                    within(key, radius, Lowest::AtLeast(0.0), at_most)?;
                }
                Setting::Corners(radii)
            }
            Control::Color => Setting::Color(color(&self.convert::<String>(value)?)?),
            Control::Choice(choices) => {
                let text: String = self.convert(value)?;
                let mut keys = choices.iter().map(|&(key, _)| key);
                match keys.clone().find(|key| *key == text) {
                    Some(choice) => Setting::Choice(choice),
                    None => {
                        let known = expected(&mut keys);
                        return Err(format!("unknown variant `{text}`, {known} in `{key}`").into());
                    }
                }
            }
            Control::Image => {
                Setting::File(find_file(folders.theme, &self.convert::<String>(value)?)?)
            }
            Control::Font => {
                let name: String = self.convert(value)?;
                Setting::File(find_font(folders.theme, folders.fonts, &name)?)
            }
            Control::Position => Setting::Position(self.convert(value)?),
            Control::Size => Setting::Size(non_zero(key, self.convert(value)?)?),
            Control::ImageSize => {
                let form = |_| format!("`{key}` must be \"auto\" or [width, height]");
                Setting::ImageSize(match value.try_into().map_err(form)? {
                    Sides::Auto(Auto::Auto) => None,
                    Sides::Given(sides) => {
                        // Scaling costs memory, unlike the size of a shape.
                        if sides.iter().any(|&side| side > MAX_PICTURE_SIDE) {
                            let most = MAX_PICTURE_SIDE;
                            return Err(format!("`{key}` must be at most {most}x{most}").into());
                        }
                        Some(non_zero(key, sides.map(|side| side as u16))?)
                    }
                })
            }
            Control::Pages { at_most } => {
                let pages: Vec<toml::Value> = self.convert(value)?;
                let count = pages.len();
                if count == 0 || count > at_most {
                    let message =
                        format!("`{key}` must be given 1 to {at_most} times, not {count}");
                    return Err(message.into());
                }
                Setting::Pages(loader.pages(key, pages)?)
            }
        })
    }

    fn convert<T: DeserializeOwned>(&self, value: toml::Value) -> Result<T, String> {
        value
            .try_into()
            .map_err(|err: toml::de::Error| format!("{} in `{}`", err.message(), self.key))
    }
}

fn within(key: &str, number: f64, lowest: Lowest, at_most: f64) -> Result<f64, String> {
    let (is_high_enough, limit) = match lowest {
        Lowest::Above(limit) => (number > limit, format!("above {limit}")),
        Lowest::AtLeast(limit) => (number >= limit, format!("at least {limit}")),
    };
    if is_high_enough && number <= at_most {
        Ok(number)
    } else {
        Err(format!("`{key}` must be {limit} and at most {at_most}"))
    }
}

fn expected(keys: impl Iterator<Item = &'static str>) -> String {
    let keys: Vec<_> = keys.map(|key| format!("`{key}`")).collect();
    match &keys[..] {
        [_, _] => format!("expected {}", keys.join(" or ")),
        _ => format!("expected one of {}", keys.join(", ")),
    }
}

pub(crate) fn non_zero(key: &str, [width, height]: [u16; 2]) -> Result<Size, String> {
    if width == 0 || height == 0 {
        return Err(format!("`{key}` must not be zero"));
    }
    Ok(Size { width, height })
}

pub(crate) fn color(text: &str) -> Result<[u8; 4], String> {
    let bad = || format!("bad color {text:?}: expected #rrggbb or #rrggbbaa");
    let digits = text.strip_prefix('#').ok_or_else(bad)?;
    // `from_str_radix` alone would accept a sign.
    if !matches!(digits.len(), 6 | 8) || !digits.bytes().all(|b| b.is_ascii_hexdigit()) {
        return Err(bad());
    }
    let mut rgba = [255; 4];
    for (channel, at) in rgba.iter_mut().zip((0..digits.len()).step_by(2)) {
        *channel = u8::from_str_radix(&digits[at..at + 2], 16).map_err(|_| bad())?;
    }
    Ok(rgba)
}

fn inside(name: &str) -> Result<&Path, String> {
    let path = Path::new(name);
    let stays = path
        .components()
        .all(|c| matches!(c, Component::Normal(_) | Component::CurDir));
    if stays {
        Ok(path)
    } else {
        Err(format!("{name:?} is outside the theme folder"))
    }
}

pub(crate) fn find_file(dir: &Path, name: &str) -> Result<PathBuf, String> {
    let path = dir.join(inside(name)?);
    if path.is_file() {
        Ok(path)
    } else {
        Err(format!("file {name:?} not found"))
    }
}

fn find_font(dir: &Path, system_fonts: &Path, name: &str) -> Result<PathBuf, String> {
    find_file(dir, name).or_else(|error| {
        let path = Path::new(name);
        let system = system_fonts.join(path);
        if path.file_name() == Some(path.as_os_str()) && system.is_file() {
            Ok(system)
        } else {
            Err(error)
        }
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    const fn property(
        key: &'static str,
        control: Control,
        default: Option<&'static str>,
    ) -> Property {
        Property {
            key,
            name: key,
            control,
            role: Role::Plain,
            default,
            initial: None,
        }
    }

    fn read(properties: &'static [Property], toml: &str) -> Result<Values, String> {
        let folder = Path::new("");
        let folders = Folders {
            theme: folder,
            fonts: folder,
        };
        Values::read(properties, toml::from_str(toml).unwrap(), folders)
    }

    #[test]
    fn numbers_may_be_whole_or_not() {
        const NUMBER: Control = Control::Number {
            lowest: Lowest::Above(0.0),
            at_most: 1000.0,
        };
        let read = |toml| read(const { &[property("n", NUMBER, None)] }, toml);
        assert_eq!(read("n = 12").unwrap().number("n"), 12.0);
        assert_eq!(read("n = 12.5").unwrap().number("n"), 12.5);
        for bad in ["n = nan", "n = inf", "n = -1", "n = 1000.5"] {
            let message = read(bad).unwrap_err();
            assert_eq!(message, "`n` must be above 0 and at most 1000");
        }
    }

    #[test]
    fn corners_are_one_number_or_four() {
        const CORNERS: Control = Control::Corners { at_most: 1000.0 };
        let read = |toml: &str| read(const { &[property("radius", CORNERS, Some("0"))] }, toml);
        assert_eq!(read("").unwrap().corners("radius"), [0.0; 4]);
        assert_eq!(read("radius = 16").unwrap().corners("radius"), [16.0; 4]);
        let four = read("radius = [1, 2.5, 0, 1000]").unwrap();
        assert_eq!(four.corners("radius"), [1.0, 2.5, 0.0, 1000.0]);
        for bad in ["-1", "1000.5", "nan", "inf", "[0, 0, 0, -1]"] {
            let message = read(&format!("radius = {bad}")).unwrap_err();
            assert_eq!(message, "`radius` must be at least 0 and at most 1000");
        }
        for bad in ["\"16\"", "[16]", "[1, 2, 3]", "[1, 2, 3, 4, 5]"] {
            let message = read(&format!("radius = {bad}")).unwrap_err();
            assert_eq!(message, "a number or four numbers in `radius`");
        }
    }

    #[test]
    fn a_number_may_include_its_lowest_value() {
        const NUMBER: Control = Control::Number {
            lowest: Lowest::AtLeast(0.0),
            at_most: 9.0,
        };
        let read = |toml| read(const { &[property("n", NUMBER, None)] }, toml);
        assert_eq!(read("n = 0").unwrap().number("n"), 0.0);
        let message = read("n = -0.5").unwrap_err();
        assert_eq!(message, "`n` must be at least 0 and at most 9");
    }

    #[test]
    fn counts_are_whole_numbers() {
        const COUNT: Control = Control::Count { at_most: 360 };
        let read = |value: &str| {
            let properties = const { &[property("ticks", COUNT, Some("0"))] };
            read(properties, &format!("ticks = {value}"))
        };
        for count in [0, 20, 360] {
            let values = read(&count.to_string()).unwrap();
            assert_eq!(values.count("ticks"), count);
        }
        for (bad, message) in [
            ("361", "`ticks` must be at most 360"),
            (
                "2.5",
                "invalid type: floating point `2.5`, expected u32 in `ticks`",
            ),
            ("-1", "invalid value: integer `-1`, expected u32 in `ticks`"),
        ] {
            assert_eq!(read(bad).unwrap_err(), message);
        }
    }

    #[test]
    fn huge_coordinates_are_refused() {
        let read = |toml| read(const { &[property("at", Control::Position, None)] }, toml);
        let message = read("at = [3000000000, 0]").unwrap_err();
        assert!(message.ends_with("in `at`"), "{message}");
        let values = read("at = [-2147483648, 2147483647]").unwrap();
        assert_eq!(values.position("at"), [i32::MIN, i32::MAX]);
    }

    #[test]
    fn a_missing_key_takes_its_default() {
        let read = |toml| {
            read(
                const {
                    &[
                        property("size", Control::Size, None),
                        property("range", Control::Range, Some("[0, 100]")),
                    ]
                },
                toml,
            )
        };
        let expected = [Limit::Number(0.0), Limit::Number(100.0)];
        assert_eq!(read("size = [1, 2]").unwrap().range("range"), &expected);
        assert_eq!(read("").unwrap_err(), "missing field `size`");
    }

    #[test]
    fn sensors_come_from_every_property() {
        let values = read(
            const {
                &[
                    property("text", Control::Template, None),
                    property("sensor", Control::Sensor, None),
                    property("range", Control::Range, None),
                ]
            },
            "text = \"{a/x} {a/y}\"\nsensor = \"a/x\"\nrange = [0, \"a/z\"]",
        );
        let values = values.unwrap();
        assert!(values.sensors().eq(["a/x", "a/y", "a/x", "a/z"]));
    }

    #[test]
    fn parts_are_sensors_with_colors() {
        const PARTS: Control = Control::Parts {
            at_least: 2,
            at_most: 3,
        };
        let read = |value: &str| {
            let properties = const { &[property("parts", PARTS, None)] };
            read(properties, &format!("parts = {value}"))
        };
        const X: &str = "{ sensor = \"a/x\", color = \"#010203\" }";
        const Y: &str = "{ sensor = \"a/y\", color = \"#01020304\" }";
        let values = read(&format!("[{X}, {Y}]")).unwrap();
        let part = |sensor: &str, color| Part {
            sensor: sensor.into(),
            color,
        };
        let expected = [part("a/x", [1, 2, 3, 255]), part("a/y", [1, 2, 3, 4])];
        assert_eq!(values.parts("parts"), expected);
        assert!(values.sensors().eq(["a/x", "a/y"]));
        assert!(read(&format!("[{X}, {Y}, {X}]")).is_ok());

        let number = "`parts` must have at least 2 and at most 3 parts";
        for (bad, message) in [
            ("[]".into(), number),
            (format!("[{X}]"), number),
            (format!("[{X}, {X}, {X}, {X}]"), number),
            (
                format!("[{X}, {}]", Y.replace("a/y", "y")),
                "\"y\" is not a sensor id of the form <group>/<sensor> in `parts`",
            ),
            (
                format!("[{X}, {}]", Y.replace("#01", "#0")),
                "bad color \"#0020304\": expected #rrggbb or #rrggbbaa in `parts`",
            ),
            (
                format!("[{X}, {}]", Y.replace("color", "colour")),
                "unknown field `colour`, expected `sensor` or `color` in `parts`",
            ),
            (
                format!("[{X}, {{ sensor = \"a/y\" }}]"),
                "missing field `color` in `parts`",
            ),
            (
                "5".into(),
                "invalid type: integer `5`, expected a sequence in `parts`",
            ),
        ] {
            assert_eq!(read(&bad).unwrap_err(), message, "{bad}");
        }
    }

    #[test]
    fn a_limit_is_a_number_or_a_sensor() {
        let read = |value: &str| {
            let properties = const { &[property("total", Control::Limit, Some("100"))] };
            read(properties, &format!("total = {value}"))
        };
        let fixed = read("7.5").unwrap();
        assert_eq!(fixed.limit("total"), &Limit::Number(7.5));
        assert_eq!(fixed.sensors().count(), 0);
        let sensor = read("\"a/z\"").unwrap();
        assert_eq!(sensor.limit("total"), &Limit::Sensor("a/z".into()));
        assert!(sensor.sensors().eq(["a/z"]));
        for (bad, message) in [
            ("inf", "`total` must be finite"),
            ("nan", "`total` must be finite"),
            ("true", "a number or a sensor id in `total`"),
            (
                "\"z\"",
                "\"z\" is not a sensor id of the form <group>/<sensor>",
            ),
        ] {
            assert_eq!(read(bad).unwrap_err(), message, "{bad}");
        }
    }

    #[test]
    fn image_sizes_are_checked() {
        let read = |value: &str| {
            let properties = const { &[property("size", Control::ImageSize, Some("\"auto\""))] };
            read(properties, &format!("size = {value}"))
        };
        assert_eq!(read("\"auto\"").unwrap().image_size("size"), None);
        let size = Size {
            width: 4096,
            height: 1,
        };
        let values = read("[4096, 1]").unwrap();
        assert_eq!(values.image_size("size"), Some(size));
        let form = "`size` must be \"auto\" or [width, height]";
        for (bad, message) in [
            ("[0, 5]", "`size` must not be zero"),
            ("[5000, 10]", "`size` must be at most 4096x4096"),
            ("[10, 70000]", "`size` must be at most 4096x4096"),
            ("\"big\"", form),
            ("[1, 2, 3]", form),
            ("[-1, 5]", form),
            ("30", form),
        ] {
            assert_eq!(read(bad).unwrap_err(), message, "{bad}");
        }
    }
}
