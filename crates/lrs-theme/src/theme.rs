use std::fmt;
use std::fs;
use std::ops::Range;
use std::path::{Component, Path, PathBuf};

use lrs_lcd::Size;
use serde::Deserialize;
use serde::de::DeserializeOwned;
use toml::Spanned;

use crate::template::{Template, check_id};

/// Bigger glyphs would take many megabytes to draw.
const MAX_FONT_SIZE: f32 = 1000.0;

#[derive(Debug, Clone, PartialEq)]
pub struct Theme {
    pub name: String,
    pub size: Size,
    pub background: Background,
    /// In drawing order: later ones go on top.
    pub elements: Vec<Element>,
}

/// Colors are RGBA.
#[derive(Debug, Clone, PartialEq)]
pub enum Background {
    Color([u8; 4]),
    Image(PathBuf),
}

#[derive(Debug, Clone, PartialEq)]
pub enum Element {
    Text(Text),
    Bar(Bar),
    Image(Image),
}

#[derive(Debug, Clone, PartialEq)]
pub struct Text {
    pub template: Template,
    /// The baseline, and the edge or center given by `align`.
    pub at: [i32; 2],
    pub align: Align,
    pub font: PathBuf,
    /// Pixels per em.
    pub font_size: f32,
    pub color: [u8; 4],
}

#[derive(Debug, Clone, PartialEq)]
pub struct Bar {
    pub sensor: String,
    pub at: [i32; 2],
    pub size: Size,
    pub range: [Limit; 2],
    pub color: [u8; 4],
    pub track: [u8; 4],
    /// The way the bar grows.
    pub direction: Direction,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Image {
    pub path: PathBuf,
    pub at: [i32; 2],
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Align {
    #[default]
    Left,
    Center,
    Right,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Direction {
    #[default]
    Right,
    Left,
    Up,
    Down,
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(untagged, expecting = "a number or a sensor id")]
pub enum Limit {
    Number(f64),
    Sensor(String),
}

#[derive(Debug)]
pub struct ThemeError {
    file: PathBuf,
    line: Option<usize>,
    reason: String,
}

impl fmt::Display for ThemeError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}:", self.file.display())?;
        if let Some(line) = self.line {
            write!(f, "{line}:")?;
        }
        write!(f, " {}", self.reason)
    }
}

impl std::error::Error for ThemeError {}

impl ThemeError {
    pub(crate) fn new(file: &Path, reason: impl fmt::Display) -> Self {
        Self {
            file: file.to_owned(),
            line: None,
            reason: reason.to_string(),
        }
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RawTheme {
    name: String,
    // A `Vec`, because an array here would silently drop extra items.
    size: Spanned<Vec<u16>>,
    background: Spanned<String>,
    #[serde(default)]
    element: Vec<Spanned<toml::Value>>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RawText {
    text: String,
    at: [i32; 2],
    #[serde(default)]
    align: Align,
    font: String,
    font_size: f32,
    color: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RawBar {
    sensor: String,
    at: [i32; 2],
    size: [u16; 2],
    range: Option<[Limit; 2]>,
    color: String,
    track: Option<String>,
    #[serde(default)]
    direction: Direction,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RawImage {
    path: String,
    at: [i32; 2],
}

impl Theme {
    pub fn load(dir: &Path, system_fonts: &Path) -> Result<Self, ThemeError> {
        let file = dir.join("theme.toml");
        let text = fs::read_to_string(&file).map_err(|err| ThemeError::new(&file, err))?;
        Self::parse(&text, dir, system_fonts)
    }

    /// `text` is a `theme.toml`, `dir` the folder of its images and fonts.
    pub fn parse(text: &str, dir: &Path, system_fonts: &Path) -> Result<Self, ThemeError> {
        let file = dir.join("theme.toml");
        let text = text.strip_prefix('\u{feff}').unwrap_or(text);
        let error = |span: Option<Range<usize>>, reason: String| ThemeError {
            file: file.clone(),
            line: span.map(|span| 1 + text[..span.start].matches('\n').count()),
            reason,
        };

        let raw: RawTheme =
            toml::from_str(text).map_err(|err| error(err.span(), err.message().into()))?;
        let size_span = raw.size.span();
        let size = <[u16; 2]>::try_from(raw.size.into_inner())
            .map_err(|_| "`size` must be [width, height]".to_owned())
            .and_then(non_zero)
            .map_err(|e| error(Some(size_span), e))?;
        let background_span = raw.background.span();
        let background = background(dir, raw.background.get_ref())
            .map_err(|e| error(Some(background_span), e))?;
        let elements = raw
            .element
            .into_iter()
            .map(|element| {
                let span = element.span();
                resolve_element(element.into_inner(), dir, system_fonts)
                    .map_err(|e| error(Some(span), e))
            })
            .collect::<Result<_, _>>()?;

        Ok(Self {
            name: raw.name,
            size,
            background,
            elements,
        })
    }
}

// Not a tagged enum: serde buffers those, and errors then lose the key they are about.
fn resolve_element(
    element: toml::Value,
    dir: &Path,
    system_fonts: &Path,
) -> Result<Element, String> {
    let toml::Value::Table(mut table) = element else {
        return Err("an element must be a table".into());
    };
    let kind = table.remove("type").ok_or("missing `type`")?;
    match kind.as_str() {
        Some("text") => fields::<RawText>(table)?
            .resolve(dir, system_fonts)
            .map(Element::Text),
        Some("bar") => fields::<RawBar>(table)?.resolve().map(Element::Bar),
        Some("image") => fields::<RawImage>(table)?.resolve(dir).map(Element::Image),
        Some(other) => Err(format!(
            "unknown `type` {other:?}: expected \"text\", \"bar\" or \"image\""
        )),
        None => Err("`type` must be a string".into()),
    }
}

fn fields<T: DeserializeOwned>(table: toml::Table) -> Result<T, String> {
    toml::Value::Table(table)
        .try_into()
        // Unlike `message`, the full text names the key, on a line of its own.
        .map_err(|err: toml::de::Error| err.to_string().trim_end().replace('\n', " "))
}

impl RawText {
    fn resolve(self, dir: &Path, system_fonts: &Path) -> Result<Text, String> {
        if !(self.font_size > 0.0 && self.font_size <= MAX_FONT_SIZE) {
            return Err(format!(
                "`font_size` must be above 0 and at most {MAX_FONT_SIZE}"
            ));
        }
        Ok(Text {
            template: Template::parse(&self.text)?,
            at: self.at,
            align: self.align,
            font: find_font(dir, system_fonts, &self.font)?,
            font_size: self.font_size,
            color: color(&self.color)?,
        })
    }
}

impl RawBar {
    fn resolve(self) -> Result<Bar, String> {
        check_id(&self.sensor)?;
        let range = self
            .range
            .unwrap_or([Limit::Number(0.0), Limit::Number(100.0)]);
        for limit in &range {
            match limit {
                Limit::Number(n) if !n.is_finite() => {
                    return Err("`range` limits must be finite".into());
                }
                Limit::Number(_) => {}
                Limit::Sensor(id) => check_id(id)?,
            }
        }
        Ok(Bar {
            sensor: self.sensor,
            at: self.at,
            size: non_zero(self.size)?,
            range,
            color: color(&self.color)?,
            track: self.track.map_or(Ok([0; 4]), |hex| color(&hex))?,
            direction: self.direction,
        })
    }
}

impl RawImage {
    fn resolve(self, dir: &Path) -> Result<Image, String> {
        Ok(Image {
            path: find_file(dir, &self.path)?,
            at: self.at,
        })
    }
}

fn non_zero([width, height]: [u16; 2]) -> Result<Size, String> {
    if width == 0 || height == 0 {
        return Err("`size` must not be zero".into());
    }
    Ok(Size { width, height })
}

fn color(text: &str) -> Result<[u8; 4], String> {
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

fn background(dir: &Path, value: &str) -> Result<Background, String> {
    if value.starts_with('#') {
        color(value).map(Background::Color)
    } else {
        find_file(dir, value).map(Background::Image)
    }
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

fn find_file(dir: &Path, name: &str) -> Result<PathBuf, String> {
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
    use std::fs;
    use std::path::{Path, PathBuf};

    use lrs_lcd::Size;

    use super::*;

    const SPEC_EXAMPLE: &str = r##"name = "Default"
size = [320, 480]            # wider than tall means landscape
background = "#0c0e14"       # or an image: "background.png"

[[element]]
type = "text"
text = "CPU"
at = [20, 112]
font = "segoeuib.ttf"
font_size = 26
color = "#828ca0"

[[element]]
type = "text"
text = "{cpu/load/total|0}%"
at = [300, 114]
align = "right"
font = "segoeuib.ttf"
font_size = 40
color = "#ebeef5"

[[element]]
type = "bar"
sensor = "cpu/load/total"
at = [20, 130]
size = [280, 18]
range = [0, 100]
color = "#46a0ff"
track = "#222734"
"##;

    const HEAD: &str = "name = \"T\"\nsize = [320, 480]\nbackground = \"#000000\"\n";

    struct Folder(PathBuf);

    impl Folder {
        fn new(name: &str) -> Self {
            let path =
                std::env::temp_dir().join(format!("lrs-theme-{}-{name}", std::process::id()));
            let _ = fs::remove_dir_all(&path);
            fs::create_dir_all(path.join("theme")).unwrap();
            fs::create_dir_all(path.join("fonts")).unwrap();
            Self(path)
        }

        fn dir(&self) -> PathBuf {
            self.0.join("theme")
        }

        fn fonts(&self) -> PathBuf {
            self.0.join("fonts")
        }

        fn file(&self, name: &str, content: &str) {
            fs::write(self.0.join(name), content).unwrap();
        }

        fn load(&self, toml: &str) -> Result<Theme, ThemeError> {
            self.file("theme/theme.toml", toml);
            Theme::load(&self.dir(), &self.fonts())
        }

        fn error(&self, toml: &str) -> String {
            self.load(toml).unwrap_err().to_string()
        }
    }

    impl Drop for Folder {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    fn image(path: &str) -> String {
        format!("{HEAD}[[element]]\ntype = \"image\"\npath = '{path}'\nat = [0, 0]\n")
    }

    fn text(font: &str) -> String {
        format!(
            "{HEAD}[[element]]\ntype = \"text\"\ntext = \"a\"\nat = [0, 0]\n\
             font = '{font}'\nfont_size = 12\ncolor = \"#ffffff\"\n"
        )
    }

    fn font_of(theme: &Theme) -> &Path {
        match &theme.elements[0] {
            Element::Text(text) => &text.font,
            other => panic!("not text: {other:?}"),
        }
    }

    #[test]
    fn spec_example_loads() {
        let folder = Folder::new("spec");
        folder.file("theme/segoeuib.ttf", "");
        let theme = folder.load(SPEC_EXAMPLE).unwrap();
        assert_eq!(theme.name, "Default");
        assert_eq!(
            theme.size,
            Size {
                width: 320,
                height: 480
            }
        );
        assert_eq!(theme.background, Background::Color([0x0c, 0x0e, 0x14, 255]));
        assert_eq!(theme.elements.len(), 3);
        let Element::Text(value) = &theme.elements[1] else {
            panic!("not text");
        };
        assert_eq!(
            value.template,
            Template::parse("{cpu/load/total|0}%").unwrap()
        );
        assert_eq!(value.at, [300, 114]);
        assert_eq!(value.align, Align::Right);
        assert!((value.font_size - 40.0).abs() < f32::EPSILON);
        assert_eq!(value.color, [0xeb, 0xee, 0xf5, 255]);
        assert_eq!(
            theme.elements[2],
            Element::Bar(Bar {
                sensor: "cpu/load/total".into(),
                at: [20, 130],
                size: Size {
                    width: 280,
                    height: 18
                },
                range: [Limit::Number(0.0), Limit::Number(100.0)],
                color: [0x46, 0xa0, 0xff, 255],
                track: [0x22, 0x27, 0x34, 255],
                direction: Direction::Right,
            })
        );
    }

    #[test]
    fn defaults_are_applied() {
        let folder = Folder::new("defaults");
        folder.file("fonts/a.ttf", "");
        let theme = folder.load(&text("a.ttf")).unwrap();
        let Element::Text(text) = &theme.elements[0] else {
            panic!("not text");
        };
        assert_eq!(text.align, Align::Left);
        let theme = folder
            .load(&format!(
                "{HEAD}[[element]]\ntype = \"bar\"\nsensor = \"a/b\"\nat = [-5, 0]\n\
                 size = [1, 1]\ncolor = \"#01020304\"\n"
            ))
            .unwrap();
        assert_eq!(
            theme.elements[0],
            Element::Bar(Bar {
                sensor: "a/b".into(),
                at: [-5, 0],
                size: Size {
                    width: 1,
                    height: 1
                },
                range: [Limit::Number(0.0), Limit::Number(100.0)],
                color: [1, 2, 3, 4],
                track: [0; 4],
                direction: Direction::Right,
            })
        );
        assert!(folder.load(HEAD).unwrap().elements.is_empty());
    }

    #[test]
    fn bar_options_are_read() {
        let folder = Folder::new("bar");
        let theme = folder
            .load(&format!(
                "{HEAD}[[element]]\ntype = \"bar\"\nsensor = \"a/b\"\nat = [0, 0]\n\
                 size = [1, 1]\ncolor = \"#FFffFF\"\nrange = [1.5, \"memory/total\"]\n\
                 direction = \"up\"\n"
            ))
            .unwrap();
        let Element::Bar(bar) = &theme.elements[0] else {
            panic!("not a bar");
        };
        assert_eq!(
            bar.range,
            [Limit::Number(1.5), Limit::Sensor("memory/total".into())]
        );
        assert_eq!(bar.direction, Direction::Up);
    }

    #[test]
    fn images_resolve_inside_the_theme() {
        let folder = Folder::new("images");
        folder.file("theme/a.png", "");
        let theme = folder
            .load(&image("a.png").replace("\"#000000\"", "\"a.png\""))
            .unwrap();
        let path = folder.dir().join("a.png");
        assert_eq!(theme.background, Background::Image(path.clone()));
        assert_eq!(
            theme.elements[0],
            Element::Image(Image { path, at: [0, 0] })
        );
    }

    #[test]
    fn bom_and_crlf_are_accepted() {
        let folder = Folder::new("bom");
        folder.file("theme/segoeuib.ttf", "");
        let toml = format!("\u{feff}{}", SPEC_EXAMPLE.replace('\n', "\r\n"));
        assert_eq!(folder.load(&toml).unwrap().elements.len(), 3);
    }

    #[test]
    fn errors_name_the_line() {
        let folder = Folder::new("lines");
        folder.file("fonts/a.ttf", "");
        let first = text("a.ttf");
        let line = first.lines().count() + 2;
        let bar =
            "type = \"bar\"\nsensor = \"a/b\"\nat = [0, 0]\nsize = [1, 1]\ncolor = \"#000000\"";
        let text = "type = \"text\"\ntext = \"a\"\nat = [0, 0]\nfont = \"a.ttf\"\n\
                    font_size = 1\ncolor = \"#000000\"";
        for (element, reason) in [
            (format!("{bar}\nwidth = 1"), "width"),
            (bar.replace("#000000", "#12"), "#12"),
            (bar.replace("#000000", "#+12345"), "#+12345"),
            (bar.replace("\"bar\"", "\"dial\""), "dial"),
            (bar.replace("type = \"bar\"\n", ""), "type"),
            (bar.replace("[1, 1]", "[0, 1]"), "size"),
            (bar.replace("a/b", "nogroup"), "nogroup"),
            (format!("{bar}\nrange = [0, \"total\"]"), "total"),
            (format!("{bar}\nrange = [0, inf]"), "range"),
            (text.replace("a.ttf", "b.ttf"), "b.ttf"),
            (text.replace("font_size = 1", "font_size = 0"), "font_size"),
            (
                text.replace("font_size = 1", "font_size = 1001"),
                "font_size",
            ),
            (text.replace("text = \"a\"", "text = \"{\""), "{"),
        ] {
            let message = folder.error(&format!("{first}\n[[element]]\n{element}\n"));
            assert!(
                message.contains(&format!("theme.toml:{line}: ")),
                "{message}"
            );
            assert!(message.contains(reason), "{message}");
        }
    }

    #[test]
    fn top_level_errors_name_the_line() {
        let folder = Folder::new("top");
        for (toml, expected) in [
            (HEAD.replace("#000000", "#zzzzzz"), "theme.toml:3: "),
            (HEAD.replace("#000000", "none.png"), "theme.toml:3: "),
            (HEAD.replace("320", "0"), "theme.toml:2: "),
            (HEAD.replace("320", "-1"), "theme.toml:2: "),
            (format!("{HEAD}speed = 1\n"), "theme.toml:4: "),
            (format!("{HEAD}oops\n"), "theme.toml:4: "),
            (HEAD.replace("480", "480, 999"), "theme.toml:2: "),
            (HEAD.replace(", 480", ""), "theme.toml:2: "),
        ] {
            let message = folder.error(&toml);
            assert!(message.contains(expected), "{message}");
        }
    }

    #[test]
    fn element_errors_name_the_key() {
        let folder = Folder::new("keys");
        let bar = "type = \"bar\"\nsensor = \"a/b\"\ncolor = \"#000000\"";
        for (keys, key) in [
            ("at = \"x\"\nsize = [1, 1]", "`at`"),
            ("at = [0, 0, 0]\nsize = [1, 1]", "`at`"),
            ("at = [0, 0]\nsize = [1, 1, 1]", "`size`"),
            ("at = [0, 0]\nsize = [1, 1]\nrange = [0, 1, 2]", "`range`"),
            (
                "at = [0, 0]\nsize = [1, 1]\ndirection = \"in\"",
                "`direction`",
            ),
        ] {
            let message = folder.error(&format!("{HEAD}[[element]]\n{bar}\n{keys}\n"));
            assert!(message.contains(key), "{message}");
            assert!(!message.contains('\n'), "{message}");
        }
        let message = folder.error(&format!(
            "{HEAD}[[element]]\n{bar}\nat = [0, 0]\nsize = [1, 1]\nrange = [0, true]\n"
        ));
        assert!(message.contains("a number or a sensor id"), "{message}");
        assert!(message.contains("`range`"), "{message}");
        assert!(!message.contains("Limit"), "{message}");
        assert!(!message.contains("untagged"), "{message}");
    }

    const BAR: &str =
        "type = \"bar\"\nsensor = \"a/b\"\nat = [0, 0]\nsize = [1, 1]\ncolor = \"#000000\"";
    const TEXT: &str = "type = \"text\"\ntext = \"a\"\nat = [0, 0]\nfont = \"a.ttf\"\nfont_size = 1\n\
                        color = \"#000000\"";
    const IMAGE: &str = "type = \"image\"\npath = \"none.png\"\nat = [0, 0]";

    #[test]
    fn element_messages_are_exact() {
        let folder = Folder::new("messages");
        folder.file("fonts/a.ttf", "");
        let add = |element: &str, line: &str| format!("{element}\n{line}");
        for (element, expected) in [
            (
                add(BAR, "width = 1"),
                "unknown field `width`, expected one of `sensor`, `at`, `size`, `range`, `color`, \
                 `track`, `direction`",
            ),
            (
                add(TEXT, "size = 1"),
                "unknown field `size`, expected one of `text`, `at`, `align`, `font`, `font_size`, \
                 `color`",
            ),
            (
                add(IMAGE, "size = [1, 1]"),
                "unknown field `size`, expected `path` or `at`",
            ),
            (BAR.replace("at = [0, 0]\n", ""), "missing field `at`"),
            (BAR.replace("type = \"bar\"\n", ""), "missing `type`"),
            (BAR.replace("\"bar\"", "5"), "`type` must be a string"),
            (
                BAR.replace("\"bar\"", "\"dial\""),
                "unknown `type` \"dial\": expected \"text\", \"bar\" or \"image\"",
            ),
            (
                BAR.replace("#000000", "#12"),
                "bad color \"#12\": expected #rrggbb or #rrggbbaa",
            ),
            (
                BAR.replace("\"#000000\"", "5"),
                "invalid type: integer `5`, expected a string in `color`",
            ),
            (BAR.replace("[1, 1]", "[0, 1]"), "`size` must not be zero"),
            (
                BAR.replace("[1, 1]", "[1, -1]"),
                "invalid value: integer `-1`, expected u16 in `size`",
            ),
            (
                BAR.replace("[0, 0]", "\"x\""),
                "invalid type: string \"x\", expected an array of length 2 in `at`",
            ),
            (
                BAR.replace("[0, 0]", "[0, 0, 0]"),
                "invalid length 3, expected fewer elements in array in `at`",
            ),
            (
                BAR.replace("a/b", "nogroup"),
                "\"nogroup\" is not a sensor id of the form <group>/<sensor>",
            ),
            (
                add(BAR, "range = [0, inf]"),
                "`range` limits must be finite",
            ),
            (
                add(BAR, "range = [0, true]"),
                "a number or a sensor id in `range`",
            ),
            (
                add(BAR, "direction = \"in\""),
                "unknown variant `in`, expected one of `right`, `left`, `up`, `down` in `direction`",
            ),
            (TEXT.replace("a.ttf", "b.ttf"), "file \"b.ttf\" not found"),
            (
                TEXT.replace("a.ttf", "../a.ttf"),
                "\"../a.ttf\" is outside the theme folder",
            ),
            (
                TEXT.replace("font_size = 1", "font_size = 0"),
                "`font_size` must be above 0 and at most 1000",
            ),
            (
                TEXT.replace("font_size = 1", "font_size = \"1\""),
                "invalid type: string \"1\", expected f32 in `font_size`",
            ),
            (
                TEXT.replace("text = \"a\"", "text = \"{\""),
                "`{` without `}`; write `{{` to print a brace",
            ),
        ] {
            let message = folder.error(&format!("{HEAD}[[element]]\n{element}\n"));
            let (_, message) = message.split_once("theme.toml:4: ").unwrap();
            assert_eq!(message, expected);
        }
    }

    #[test]
    fn text_is_parsed_without_a_file() {
        let folder = Folder::new("parse");
        folder.file("fonts/segoeuib.ttf", "");
        let parse = |text| Theme::parse(text, &folder.dir(), &folder.fonts());
        assert_eq!(parse(SPEC_EXAMPLE).unwrap().elements.len(), 3);
        let message = parse("oops").unwrap_err().to_string();
        assert!(message.contains("theme.toml:1: "), "{message}");
    }

    #[test]
    fn missing_theme_file_is_reported() {
        let folder = Folder::new("none");
        let error = Theme::load(&folder.dir(), &folder.fonts()).unwrap_err();
        assert!(error.to_string().contains("theme.toml: "), "{error}");
    }

    #[test]
    fn paths_outside_the_theme_are_rejected() {
        let folder = Folder::new("outside");
        folder.file("x.png", "");
        folder.file("x.ttf", "");
        let absolute = folder.0.join("x.png");
        for path in ["../x.png", "a/../../x.png", "C:/x.png", "/x.png"]
            .into_iter()
            .chain(absolute.to_str())
        {
            let message = folder.error(&image(path));
            assert!(message.contains("outside"), "{message}");
        }
        let message = folder.error(&text("../x.ttf"));
        assert!(message.contains("outside"), "{message}");
    }

    #[test]
    fn font_falls_back_to_the_system_folder() {
        let folder = Folder::new("fallback");
        folder.file("fonts/a.ttf", "");
        let theme = folder.load(&text("a.ttf")).unwrap();
        assert_eq!(font_of(&theme), folder.fonts().join("a.ttf"));

        folder.file("theme/a.ttf", "");
        let theme = folder.load(&text("a.ttf")).unwrap();
        assert_eq!(font_of(&theme), folder.dir().join("a.ttf"));
    }

    #[test]
    fn only_bare_font_names_use_the_system_folder() {
        let folder = Folder::new("bare");
        fs::create_dir(folder.fonts().join("sub")).unwrap();
        folder.file("fonts/sub/a.ttf", "");
        folder.file("fonts/a.png", "");
        assert!(folder.load(&text("sub/a.ttf")).is_err());
        assert!(folder.load(&image("a.png")).is_err());
    }
}
