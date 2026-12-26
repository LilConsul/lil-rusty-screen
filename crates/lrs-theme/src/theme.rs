use std::fmt;
use std::fs;
use std::ops::Range;
use std::path::{Path, PathBuf};

use lrs_lcd::Size;
use serde::Deserialize;
use toml::Spanned;
use toml::de::DeTable;

use crate::element::property::{Folders, color, find_file, non_zero};
use crate::element::{Control, ElementKind, Values, element_kinds};

#[derive(Debug, Clone)]
pub struct Theme {
    pub name: String,
    pub size: Size,
    pub background: Background,
    pub about: About,
    /// In drawing order: later ones go on top.
    pub elements: Vec<ElementSpec>,
}

/// What people want to know about a theme. It does not change the picture.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct About {
    pub author: Option<String>,
    pub description: Option<String>,
    /// Who made the pictures and fonts, and their licenses.
    pub credits: Option<String>,
    pub version: Option<String>,
}

/// An element as the theme describes it.
#[derive(Debug, Clone)]
pub struct ElementSpec {
    pub kind: &'static ElementKind,
    pub values: Values,
}

impl PartialEq for ElementSpec {
    fn eq(&self, other: &Self) -> bool {
        std::ptr::eq(self.kind, other.kind) && self.values == other.values
    }
}

/// Colors are RGBA.
#[derive(Debug, Clone, PartialEq)]
pub enum Background {
    Color([u8; 4]),
    Image(PathBuf),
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

    pub fn file(&self) -> &Path {
        &self.file
    }

    pub fn line(&self) -> Option<usize> {
        self.line
    }

    pub fn reason(&self) -> &str {
        &self.reason
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RawTheme {
    name: String,
    // A `Vec`, because an array here would silently drop extra items.
    size: Spanned<Vec<u16>>,
    background: Spanned<String>,
    author: Option<String>,
    description: Option<String>,
    credits: Option<String>,
    version: Option<String>,
    #[serde(default)]
    element: Vec<Spanned<toml::Value>>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields, expecting = "a page must be a table")]
struct RawPage {
    #[serde(default)]
    element: Vec<toml::Value>,
}

/// Where Windows keeps its fonts.
pub fn system_fonts() -> PathBuf {
    let windows = std::env::var_os("WINDIR").unwrap_or_else(|| "C:\\Windows".into());
    Path::new(&windows).join("Fonts")
}

impl Theme {
    pub fn load(dir: &Path, system_fonts: &Path) -> Result<Self, ThemeError> {
        let file = dir.join("theme.toml");
        let text = fs::read_to_string(&file).map_err(|err| ThemeError::new(&file, err))?;
        Self::parse(&text, dir, system_fonts)
    }

    /// `text` is a `theme.toml`, `dir` the folder of its images and fonts.
    pub fn parse(text: &str, dir: &Path, system_fonts: &Path) -> Result<Self, ThemeError> {
        Self::parse_with(element_kinds(), text, dir, system_fonts)
    }

    /// Like [`Theme::parse`], with other element kinds than [`element_kinds`].
    pub fn parse_with(
        kinds: &'static [ElementKind],
        text: &str,
        dir: &Path,
        system_fonts: &Path,
    ) -> Result<Self, ThemeError> {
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
            .and_then(|size| non_zero("size", size))
            .map_err(|e| error(Some(size_span), e))?;
        let background_span = raw.background.span();
        let background = background(dir, raw.background.get_ref())
            .map_err(|e| error(Some(background_span), e))?;
        let folders = Folders {
            theme: dir,
            fonts: system_fonts,
        };
        let loader = Loader::new(kinds, folders);
        let elements = raw
            .element
            .into_iter()
            .enumerate()
            .map(|(index, element)| {
                let span = element.span();
                loader.element(element.into_inner()).map_err(|problem| {
                    let problem = problem.inside([Step::Key("element"), Step::Index(index)]);
                    let span = span_of(text, &problem.path).unwrap_or(span);
                    error(Some(span), problem.message)
                })
            })
            .collect::<Result<_, _>>()?;

        Ok(Self {
            name: raw.name,
            size,
            background,
            about: About {
                author: raw.author,
                description: raw.description,
                credits: raw.credits,
                version: raw.version,
            },
            elements,
        })
    }
}

/// A mistake in an element.
#[derive(Debug)]
pub(crate) struct Problem {
    /// The way to the table with the mistake, starting at the element.
    path: Vec<Step>,
    pub message: String,
}

#[derive(Debug, Clone, Copy)]
enum Step {
    Key(&'static str),
    Index(usize),
}

impl From<String> for Problem {
    fn from(message: String) -> Self {
        Self {
            path: Vec::new(),
            message,
        }
    }
}

impl From<&str> for Problem {
    fn from(message: &str) -> Self {
        message.to_owned().into()
    }
}

impl Problem {
    fn inside(mut self, steps: [Step; 2]) -> Self {
        self.path.splice(..0, steps);
        self
    }
}

/// Where the table at the end of `path` is. Values that were already read no longer know their place, so
/// this reads the text again.
fn span_of(text: &str, path: &[Step]) -> Option<Range<usize>> {
    let (&Step::Key(first), rest) = path.split_first()? else {
        return None;
    };
    let theme = DeTable::parse(text).ok()?;
    let mut found = theme.get_ref().get(first)?;
    for step in rest {
        found = match *step {
            Step::Key(key) => found.get_ref().get(key)?,
            Step::Index(index) => found.get_ref().get(index)?,
        };
    }
    Some(found.span())
}

/// Reads elements, also those on the pages of another one.
#[derive(Clone, Copy)]
pub(crate) struct Loader<'a> {
    kinds: &'static [ElementKind],
    pub folders: Folders<'a>,
    is_on_page: bool,
}

impl<'a> Loader<'a> {
    pub fn new(kinds: &'static [ElementKind], folders: Folders<'a>) -> Self {
        Self {
            kinds,
            folders,
            is_on_page: false,
        }
    }

    fn element(self, element: toml::Value) -> Result<ElementSpec, Problem> {
        let toml::Value::Table(mut table) = element else {
            return Err("an element must be a table".into());
        };
        let key = table.remove("type").ok_or("missing `type`")?;
        let key = key.as_str().ok_or("`type` must be a string")?;
        let kinds = self.kinds;
        let kind = kinds
            .iter()
            .find(|kind| kind.key == key)
            .ok_or_else(|| format!("unknown `type` {key:?}: expected {}", list(kinds)))?;
        let has_pages = |kind: &ElementKind| {
            let mut controls = kind.properties.iter().map(|property| property.control);
            controls.any(|control| matches!(control, Control::Pages { .. }))
        };
        if self.is_on_page && has_pages(kind) {
            return Err(format!("a {key} cannot be on a page of another element").into());
        }
        // A key or a value may hold a line break, but a message is one line.
        let values =
            Values::read_with(kind.properties, table, self).map_err(|problem| Problem {
                message: problem.message.replace('\n', " "),
                ..problem
            })?;
        if let Some(check) = kind.check {
            check(&values)?;
        }
        Ok(ElementSpec { kind, values })
    }

    /// Reads the pages under `key`.
    pub fn pages(
        self,
        key: &'static str,
        pages: Vec<toml::Value>,
    ) -> Result<Vec<Vec<ElementSpec>>, Problem> {
        let loader = Self {
            is_on_page: true,
            ..self
        };
        let page = |(index, page): (usize, toml::Value)| {
            let place = [Step::Key(key), Step::Index(index)];
            let raw: RawPage = page
                .try_into()
                .map_err(|err: toml::de::Error| Problem::from(err.message()).inside(place))?;
            let elements = raw.element.into_iter().enumerate();
            elements
                .map(|(index, element)| {
                    loader.element(element).map_err(|problem| {
                        let on_page = [Step::Key("element"), Step::Index(index)];
                        problem.inside(on_page).inside(place)
                    })
                })
                .collect()
        };
        pages.into_iter().enumerate().map(page).collect()
    }
}

/// `"a", "b" or "c"`
fn list(kinds: &[ElementKind]) -> String {
    let keys: Vec<_> = kinds.iter().map(|kind| format!("{:?}", kind.key)).collect();
    match &keys[..] {
        [first @ .., last] if !first.is_empty() => format!("{} or {last}", first.join(", ")),
        _ => keys.concat(),
    }
}

fn background(dir: &Path, value: &str) -> Result<Background, String> {
    if value.starts_with('#') {
        color(value).map(Background::Color)
    } else {
        find_file(dir, value).map(Background::Image)
    }
}

#[cfg(test)]
mod tests {
    use std::fs;
    use std::path::{Path, PathBuf};

    use lrs_lcd::Size;

    use super::*;
    use crate::element::Limit;
    use crate::template::Template;

    #[test]
    fn a_theme_says_who_made_it() {
        let start = "name = \"A\"\nsize = [1, 1]\nbackground = \"#000000\"\n";
        let parse = |text: &str| Theme::parse(text, Path::new(""), Path::new(""));
        assert_eq!(parse(start).unwrap().about, About::default());
        let about = "author = \"a\"\ndescription = \"b\"\ncredits = \"c\"\nversion = \"1.0\"\n";
        let [author, description, credits, version] =
            ["a", "b", "c", "1.0"].map(|text| Some(text.to_owned()));
        let expected = About {
            author,
            description,
            credits,
            version,
        };
        let theme = parse(&[start, about].concat()).unwrap();
        assert_eq!(theme.about, expected);
        let error = parse(&[start, "version = 1.0\n"].concat()).unwrap_err();
        assert_eq!(error.line(), Some(4));
    }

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
        theme.elements[0].values.file("font")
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
        let kinds: Vec<_> = theme.elements.iter().map(|e| e.kind.key).collect();
        assert_eq!(kinds, ["text", "text", "bar"]);
        let text = &theme.elements[1].values;
        let template = Template::parse("{cpu/load/total|0}%").unwrap();
        assert_eq!(text.template("text"), &template);
        assert_eq!(text.position("at"), [300, 114]);
        assert_eq!(text.choice("align"), "right");
        assert_eq!(text.number("font_size"), 40.0);
        assert_eq!(text.color("color"), [0xeb, 0xee, 0xf5, 255]);
        let bar = &theme.elements[2].values;
        assert_eq!(bar.sensor("sensor"), "cpu/load/total");
        assert_eq!(bar.position("at"), [20, 130]);
        let size = Size {
            width: 280,
            height: 18,
        };
        assert_eq!(bar.size("size"), size);
        let range = [Limit::Number(0.0), Limit::Number(100.0)];
        assert_eq!(bar.range("range"), &range);
        assert_eq!(bar.color("color"), [0x46, 0xa0, 0xff, 255]);
        assert_eq!(bar.color("track"), [0x22, 0x27, 0x34, 255]);
        assert_eq!(bar.choice("direction"), "right");
    }

    #[test]
    fn defaults_are_applied() {
        let folder = Folder::new("defaults");
        folder.file("fonts/a.ttf", "");
        let theme = folder.load(&text("a.ttf")).unwrap();
        assert_eq!(theme.elements[0].values.choice("align"), "left");
        let theme = folder
            .load(&format!(
                "{HEAD}[[element]]\ntype = \"bar\"\nsensor = \"a/b\"\nat = [-5, 0]\n\
                 size = [1, 1]\ncolor = \"#01020304\"\n"
            ))
            .unwrap();
        let bar = &theme.elements[0].values;
        assert_eq!(bar.sensor("sensor"), "a/b");
        assert_eq!(bar.position("at"), [-5, 0]);
        let size = Size {
            width: 1,
            height: 1,
        };
        assert_eq!(bar.size("size"), size);
        let range = [Limit::Number(0.0), Limit::Number(100.0)];
        assert_eq!(bar.range("range"), &range);
        assert_eq!(bar.color("color"), [1, 2, 3, 4]);
        assert_eq!(bar.color("track"), [0; 4]);
        assert_eq!(bar.choice("direction"), "right");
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
        let bar = &theme.elements[0].values;
        let range = [Limit::Number(1.5), Limit::Sensor("memory/total".into())];
        assert_eq!(bar.range("range"), &range);
        assert_eq!(bar.choice("direction"), "up");
        assert_eq!(bar.color("color"), [255; 4]);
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
        assert_eq!(theme.elements[0].kind.key, "image");
        assert_eq!(theme.elements[0].values.file("path"), path);
        assert_eq!(theme.elements[0].values.position("at"), [0, 0]);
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
    const RING: &str = "type = \"ring\"\nsensor = \"a/b\"\nat = [0, 0]\ndiameter = 9\n\
                        thickness = 2\ncolor = \"#000000\"";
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
                 `track`, `direction`, `rotation`, `trail`, `trail_rise_color`, \
                 `trail_fall_color`, `trail_threshold`, `trail_delay`",
            ),
            (
                add(TEXT, "size = 1"),
                "unknown field `size`, expected one of `text`, `at`, `align`, `font`, `font_size`, \
                 `color`, `rotation`",
            ),
            (
                add(IMAGE, "width = 1"),
                "unknown field `width`, expected one of `path`, `at`, `size`, `rotation`",
            ),
            (BAR.replace("at = [0, 0]\n", ""), "missing field `at`"),
            (BAR.replace("type = \"bar\"\n", ""), "missing `type`"),
            (BAR.replace("\"bar\"", "5"), "`type` must be a string"),
            (
                BAR.replace("\"bar\"", "\"dial\""),
                "unknown `type` \"dial\": expected \"text\", \"digit_board\", \"bar\", \"ring\", \"segments\", \"two_way_bar\", \"stacked_bar\", \"image\", \"rectangle\", \"ellipse\", \"line\", \"triangle\" or \"carousel\"",
            ),
            (
                add(RING, "start = 90\nend = 90"),
                "`start` and `end` must differ, by at most 360",
            ),
            (
                add(RING, "start = 270\nend = -135"),
                "`start` and `end` must differ, by at most 360",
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
            (
                add(BAR, "direction = \"a\\nb\""),
                "unknown variant `a b`, expected one of `right`, `left`, `up`, `down` in `direction`",
            ),
            (
                add(BAR, "\"a\\nb\" = 1"),
                "unknown field `a b`, expected one of `sensor`, `at`, `size`, `range`, `color`, \
                 `track`, `direction`, `rotation`, `trail`, `trail_rise_color`, \
                 `trail_fall_color`, `trail_threshold`, `trail_delay`",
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
