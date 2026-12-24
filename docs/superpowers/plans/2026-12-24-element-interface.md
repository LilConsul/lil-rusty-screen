# Element Interface Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Adding a theme element kind takes one new file and its registration in `element/mod.rs`, and the kind describes its own properties, so that the loader today and the editor later both read that description.

**Architecture:** `ElementKind` describes a kind (key, name, properties, how to build it). The loader reads a TOML table into `Values` by that description alone, and `Scene` holds `Box<dyn Element>`. The enums `theme::Element` and `scene::Layer`, the `Raw*` structs and their `match` arms go away. Nothing the user sees changes.

**Tech Stack:** Rust 1.100 (edition 2024), `toml` 1.2.3, `serde` 1.0.230, `ab_glyph` 0.2.33. No new dependencies.

**Spec:** `docs/superpowers/specs/2026-12-24-theme-editor-design.md`, stage 1 ("Element kinds are plug-in points" and "Order of work")

## Global Constraints

- Existing themes load as before, pictures stay the same byte for byte, and error messages keep their wording (table in Task 1).
- `just check` passes after every task, on a machine without a display or GPU.
- No other crate changes, except the tests of `crates/lil-rusty-screen/src/show.rs`.
- Existing test assertions stay as they are. Only the way tests build elements may change, and only in Task 3.
- `lrs-theme` contains no Windows code. `ab_glyph` and `toml` types stay out of its public API.
- Code, comments and messages in English. Few comments: only what is hard or surprising, in one or two lines. Rustdoc only where name and signature are not enough.
- Commits follow CONTRIBUTING.md and carry no attribution lines.
- Pull request #4 (pixel shift) changes `scene.rs` and its tests. Before Task 1, run `git fetch origin`; if it is merged, rebase this branch onto `origin/main`, and treat its tests like the others. If not, start anyway: only `Scene`'s fields, `render` and three tests overlap.

## Review Focus

1. A theme with many texts in one font must keep one copy of the font in memory → Task 3, `a_font_is_read_once`.
2. A whole or a fractional number is fine for `font_size`; `nan` and `inf` are refused → Task 2, `numbers_may_be_whole_or_not`.
3. A coordinate too big for the program is an error with the line, not a crash or a wrong place → Task 2, `huge_coordinates_are_refused`.
4. A text that shows nothing (only spaces) has no bounds and does not panic → Task 3, `blank_text_has_no_bounds`.
5. An element partly off the screen reports its real place, not the visible part, or the editor would move it wrongly → Task 3, `bounds_reach_outside_the_screen`.

## Files

| File in `crates/lrs-theme/src` | Responsibility |
|---|---|
| `element/mod.rs` (new) | `Element`, `ElementKind`, `Area`, the list `element_kinds()` |
| `element/property.rs` (new) | `Property`, `Control`, `Role`, `Limit`; TOML table to `Values` |
| `element/text.rs` | Text: description and drawing (drawing moves from `text.rs`) |
| `element/bar.rs` (new) | Bar: description and drawing (drawing moves from `scene.rs`) |
| `element/image.rs` (new) | Image: description and drawing |
| `assets.rs` (new) | `Assets`: fonts and pictures shared by a scene (moves from `scene.rs`) |
| `theme.rs` | `Theme`, `Background`, `ThemeError`: the file around the elements |
| `scene.rs` | `Scene` only: what to draw again and what to send |

---

### Task 1: Pin today's behavior

**Files:**
- Modify: `crates/lrs-theme/src/theme.rs`
- Create: `crates/lrs-theme/tests/default_theme.rs`

**Interfaces:**
- Produces: `pub fn Theme::parse(text: &str, dir: &Path, system_fonts: &Path) -> Result<Theme, ThemeError>`. `dir` is where images and fonts are looked up; errors name `dir/theme.toml`. `Theme::load` reads the file and calls it.

- [ ] **Step 1: Write the test of exact messages** in the tests of `theme.rs`, named `element_messages_are_exact`. Each case is one `[[element]]` after `HEAD`, so every message starts with `theme.toml:4: `. Compare the whole rest of the message. `BAR`, `TEXT` and `IMAGE` are:

```rust
const BAR: &str = "type = \"bar\"\nsensor = \"a/b\"\nat = [0, 0]\nsize = [1, 1]\ncolor = \"#000000\"";
const TEXT: &str = "type = \"text\"\ntext = \"a\"\nat = [0, 0]\nfont = \"a.ttf\"\nfont_size = 1\ncolor = \"#000000\"";
const IMAGE: &str = "type = \"image\"\npath = \"none.png\"\nat = [0, 0]";
```

| Change to the element | Message |
|---|---|
| BAR + `width = 1` | ``unknown field `width`, expected one of `sensor`, `at`, `size`, `range`, `color`, `track`, `direction` `` |
| TEXT + `size = 1` | ``unknown field `size`, expected one of `text`, `at`, `align`, `font`, `font_size`, `color` `` |
| IMAGE + `size = [1, 1]` | ``unknown field `size`, expected `path` or `at` `` |
| BAR without `at` | ``missing field `at` `` |
| BAR without `type` | ``missing `type` `` |
| BAR, `type = 5` | `` `type` must be a string `` |
| BAR, `type = "dial"` | ``unknown `type` "dial": expected "text", "bar" or "image"`` |
| BAR, `color = "#12"` | `bad color "#12": expected #rrggbb or #rrggbbaa` |
| BAR, `color = 5` | ``invalid type: integer `5`, expected a string in `color` `` |
| BAR, `size = [0, 1]` | `` `size` must not be zero `` |
| BAR, `size = [1, -1]` | ``invalid value: integer `-1`, expected u16 in `size` `` |
| BAR, `at = "x"` | ``invalid type: string "x", expected an array of length 2 in `at` `` |
| BAR, `at = [0, 0, 0]` | ``invalid length 3, expected fewer elements in array in `at` `` |
| BAR, `sensor = "nogroup"` | `"nogroup" is not a sensor id of the form <group>/<sensor>` |
| BAR + `range = [0, inf]` | `` `range` limits must be finite `` |
| BAR + `range = [0, true]` | ``a number or a sensor id in `range` `` |
| BAR + `direction = "in"` | ``unknown variant `in`, expected one of `right`, `left`, `up`, `down` in `direction` `` |
| TEXT, `font = "b.ttf"` | `file "b.ttf" not found` |
| TEXT, `font = "../a.ttf"` | `"../a.ttf" is outside the theme folder` |
| TEXT, `font_size = 0` | `` `font_size` must be above 0 and at most 1000 `` |
| TEXT, `font_size = "1"` | ``invalid type: string "1", expected f32 in `font_size` `` |
| TEXT, `text = "{"` | `` `{` without `}`; write `{{` to print a brace `` |

- [ ] **Step 2: Run it.** `cargo test -p lrs-theme element_messages_are_exact`. Expected: PASS, because it describes the current code. If a message differs, correct the table to what the program prints today.

- [ ] **Step 3: Write the failing test** `text_is_parsed_without_a_file` in `theme.rs`: `Theme::parse(SPEC_EXAMPLE, &folder.dir(), &folder.fonts())` with only `fonts/segoeuib.ttf` present gives 3 elements, and `Theme::parse("oops", ...)` gives an error containing `theme.toml:1: `. Run it. Expected: FAIL, no function `parse`.

- [ ] **Step 4: Split `Theme::parse` out of `Theme::load`.** The BOM is stripped in `parse`. Run `cargo test -p lrs-theme`. Expected: PASS.

- [ ] **Step 5: Write `tests/default_theme.rs`** with one test, `default_theme_keeps_its_picture`. It uses only `Theme::load`, `Scene::new` with `lrs_lcd::models()[0].info`, `set_values`, `render` and `frame`, so it survives the refactoring unchanged. Fonts come from `%WINDIR%\Fonts`, as in `scene.rs`. The snapshot:

| Group | Values |
|---|---|
| `cpu` | `load/total` 50 (`Kind::Load`), `clock/effective` 4000 (`Kind::Clock`) |
| `gpu0` | `load/total` 25, `temp/core` 51 (`Kind::Temperature`), `clock/core` 727 |
| `memory` | `load` 75, `used` 12e9 (`Kind::Data`), `total` 16e9 |

Render at `now` and at `now + ANIMATION`, write the frame to `concat!(env!("CARGO_TARGET_TMPDIR"), "/default-theme.png")`, then assert:

```rust
for (x, y, color) in [
    (159, 140, [0x46, 0xa0, 0xff]), // CPU, 50% of 280 pixels from x = 20
    (160, 140, [0x22, 0x27, 0x34]),
    (89, 270, [0x5a, 0xdc, 0x8c]),  // GPU, 25%
    (90, 270, [0x22, 0x27, 0x34]),
    (229, 400, [0xff, 0x96, 0x46]), // RAM, 75%
    (230, 400, [0x22, 0x27, 0x34]),
    (0, 0, [0x0c, 0x0e, 0x14]),
] {
    assert_eq!(scene.frame().pixel(x, y), color, "({x}, {y})");
}
```

- [ ] **Step 6: Run it and keep the picture for later.** `cargo test -p lrs-theme --test default_theme`. Expected: PASS. Then `cp target/tmp/default-theme.png target/tmp/default-theme-before.png`, and look at the picture once.

- [ ] **Step 7: Run `just check`, then commit** `test(theme): pin messages and the default picture`.

---

### Task 2: Describe the kinds, and load by the description

**Files:**
- Create: `crates/lrs-theme/src/element/{mod,property,text,bar,image}.rs`
- Modify: `crates/lrs-theme/src/theme.rs`, `crates/lrs-theme/src/lib.rs`

**Interfaces:**
- Consumes: `Template::parse`, `template::check_id`.
- Produces, all public and exported from `lib.rs` unless marked:

```rust
// element/mod.rs
#[derive(Debug)]
pub struct ElementKind {
    /// The `type` in `theme.toml`.
    pub key: &'static str,
    pub name: &'static str,
    pub properties: &'static [Property],
}
pub fn element_kinds() -> &'static [ElementKind]; // text, bar, image

// element/property.rs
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
    Number { above: f64, at_most: f64 },
    Color,
    /// Keys with their English names.
    Choice(&'static [(&'static str, &'static str)]),
    Image,
    Font,
    Position,
    Size,
}
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Role { Plain, Move, Resize }

/// The checked properties of one element, in the order of its description.
#[derive(Debug, Clone, PartialEq)]
pub struct Values(/* private */);
impl Values {
    pub(crate) fn read(properties: &'static [Property], table: toml::Table, folders: Folders<'_>) -> Result<Self, String>;
    /// Every sensor id in templates, sensors and ranges, in order, repeats included.
    pub fn sensors(&self) -> impl Iterator<Item = &str>;
    // Each panics if the description has no such key of that type: a bug in the kind.
    pub fn template(&self, key: &str) -> &Template;
    pub fn sensor(&self, key: &str) -> &str;
    pub fn range(&self, key: &str) -> &[Limit; 2];
    pub fn number(&self, key: &str) -> f64;
    pub fn color(&self, key: &str) -> [u8; 4];
    pub fn choice(&self, key: &str) -> &'static str;
    pub fn file(&self, key: &str) -> &Path; // Image and Font
    pub fn position(&self, key: &str) -> [i32; 2];
    pub fn size(&self, key: &str) -> Size;
}
#[derive(Clone, Copy)]
pub(crate) struct Folders<'a> { pub theme: &'a Path, pub fonts: &'a Path }
```

`Limit`, `color`, `non_zero`, `inside`, `find_file` and `find_font` move from `theme.rs` to `property.rs`; `theme.rs` keeps using them for the top level of the file. `theme::Element`, `Text`, `Bar` and `Image` stay until Task 3 and are filled from `Values`.

- [ ] **Step 1: Write the failing tests** in `property.rs`, reading small tables against a property list made in the test:

```rust
#[test]
fn numbers_may_be_whole_or_not() {
    // Control::Number { above: 0.0, at_most: 1000.0 }, key "n"
    assert_eq!(read("n = 12").unwrap().number("n"), 12.0);
    assert_eq!(read("n = 12.5").unwrap().number("n"), 12.5);
    for bad in ["n = nan", "n = inf", "n = -1", "n = 1000.5"] {
        assert_eq!(read(bad).unwrap_err(), "`n` must be above 0 and at most 1000");
    }
}

#[test]
fn huge_coordinates_are_refused() {
    // Control::Position, key "at"
    assert!(read("at = [3000000000, 0]").unwrap_err().ends_with("in `at`"));
    assert_eq!(read("at = [-2147483648, 2147483647]").unwrap().position("at"), [i32::MIN, i32::MAX]);
}

#[test]
fn a_missing_key_takes_its_default() {
    // "size" without a default, "range" with the default "[0, 100]"
    assert_eq!(read("size = [1, 2]").unwrap().range("range"), &[Limit::Number(0.0), Limit::Number(100.0)]);
    assert_eq!(read("").unwrap_err(), "missing field `size`");
}

#[test]
fn sensors_come_from_every_property() {
    // "text" Template, "sensor" Sensor, "range" Range
    let values = read("text = \"{a/x} {a/y}\"\nsensor = \"a/x\"\nrange = [0, \"a/z\"]").unwrap();
    assert!(values.sensors().eq(["a/x", "a/y", "a/x", "a/z"]));
}
```

- [ ] **Step 2: Run them.** `cargo test -p lrs-theme property`. Expected: FAIL, the module does not exist.

- [ ] **Step 3: Implement `property.rs`.** Check unknown keys first, then read the properties in order. To keep the wording of Task 1:
  - Convert each value alone with `toml::Value::try_into` to the type the old `Raw*` field had (`String`, `f32`, `[i32; 2]`, `[u16; 2]`, `[Limit; 2]`), and append `` in `<key>` `` to `Error::message()`. Checks of our own (color, sensor id, files, zero size) add nothing.
  - A `Number` is read as `f32`, checked, and kept as `f64`.
  - A `Choice` is read as a `String`. For a wrong one, write serde's sentence: `` unknown variant `in`, expected one of `right`, ... in `direction` ``. This is the one place where the wording may improve: `direction = 5` now says `` expected a string in `direction` ``.
  - The list of expected keys is `` `a` or `b` `` for two and `` one of `a`, `b`, `c` `` for more.
  - Defaults go through the same reading as values from the file.

- [ ] **Step 4: Describe the kinds**, each as `pub(crate) const KIND: ElementKind` in its file. The order is that of the messages in Task 1.

| Kind | Key, name | Control, role | `default` | `initial` |
|---|---|---|---|---|
| `text`, Text | `text`, Text | `Template`, Plain | | `"Text"` |
| | `at`, Position | `Position`, Move | | `[20, 40]` |
| | `align`, Align | `Choice` left Left, center Center, right Right; Plain | `"left"` | |
| | `font`, Font | `Font`, Plain | | `"segoeuib.ttf"` |
| | `font_size`, Size | `Number` above 0, at most 1000; Resize | | `26` |
| | `color`, Color | `Color`, Plain | | `"#ebeef5"` |
| `bar`, Bar | `sensor`, Sensor | `Sensor`, Plain | | `"cpu/load/total"` |
| | `at`, Position | `Position`, Move | | `[20, 20]` |
| | `size`, Size | `Size`, Resize | | `[200, 18]` |
| | `range`, Range | `Range`, Plain | `[0, 100]` | |
| | `color`, Color | `Color`, Plain | | `"#46a0ff"` |
| | `track`, Track | `Color`, Plain | `"#00000000"` | `"#222734"` |
| | `direction`, Direction | `Choice` right Right, left Left, up Up, down Down; Plain | `"right"` | |
| `image`, Image | `path`, File | `Image`, Plain | | |
| | `at`, Position | `Position`, Move | | `[20, 20]` |

- [ ] **Step 5: Load through the description.** In `theme.rs`, find the kind by `type` in `element_kinds()`, call `Values::read`, and build the old `Element` from the values. The list in ``unknown `type` `` comes from `element_kinds()`. Delete `RawText`, `RawBar`, `RawImage` and `fields`.

- [ ] **Step 6: Run `cargo test -p lrs-theme`.** Expected: PASS, with no existing test changed.

- [ ] **Step 7: Run `just check`, then commit** `refactor(theme): load elements by their descriptions`.

---

### Task 3: Elements behind a trait

**Files:**
- Create: `crates/lrs-theme/src/assets.rs`
- Modify: `crates/lrs-theme/src/element/*.rs`, `scene.rs`, `theme.rs`, `lib.rs`; tests of `crates/lil-rusty-screen/src/show.rs`
- Delete: `crates/lrs-theme/src/text.rs`

**Interfaces:**
- Consumes: everything Task 2 produces, `Theme::parse` from Task 1.
- Produces:

```rust
// element/mod.rs
/// One element on the screen. If its values name no sensor, it is drawn once and never changes.
pub trait Element: Send {
    fn set_values(&mut self, _snapshot: &Snapshot, _now: Instant) {}
    /// Moves to `now` and returns the area that may look different since the last call.
    fn advance(&mut self, _now: Instant) -> Option<Rect> { None }
    /// When the running animation started, `None` at rest.
    fn moving_since(&self) -> Option<Instant> { None }
    /// Everything it covers now, also off the screen; `None` if it shows nothing.
    fn bounds(&self) -> Option<Area>;
    /// Draws the part inside `area` into `target`, a frame of just that area.
    fn draw(&self, target: &mut Frame, area: Rect);
}
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Area { pub at: [i32; 2], pub size: Size }

// new field of ElementKind; `Size` is the screen's
pub build: fn(&Values, &mut Assets, Size) -> Result<Box<dyn Element>, ThemeError>,

// theme.rs; `Theme::elements` becomes Vec<ElementSpec>
#[derive(Debug, Clone)]
pub struct ElementSpec { pub kind: &'static ElementKind, pub values: Values }

// assets.rs; the struct is public, its methods are not
impl Assets {
    pub(crate) fn font(&mut self, path: &Path) -> Result<FontArc, ThemeError>;
    pub(crate) fn picture(&mut self, path: &Path) -> Result<Arc<Picture>, ThemeError>;
}
```

`Theme` no longer derives `PartialEq`. `lib.rs` exports `Area`, `Assets`, `Element` (the trait), `ElementKind`, `ElementSpec`, `element_kinds`, `Property`, `Control`, `Role`, `Values`, `Limit`, and no longer `Align`, `Bar`, `Direction`, `Image`, `Text`.

- [ ] **Step 1: Let tests build elements from TOML.** In the tests of `scene.rs`, the helpers return the text of one `[[element]]`, and `theme(elements: Vec<String>)` joins them and calls `Theme::parse` with the Windows fonts folder:

```rust
fn text(template: &str, at: [i32; 2], align: &str, color: &str) -> String; // arial.ttf, font_size 30
fn bar(sensor: &str, at: [i32; 2], size: [u16; 2], color: &str, more: &str) -> String; // `more`: extra lines
```

  Tests with image files pass their folder as the theme folder. Do the same in `show.rs` for its one bar. In `theme.rs`, read `elements[n].kind.key` and the getters of `values`. Every assertion about behavior stays.

- [ ] **Step 2: Write the failing tests** for bounds and assets. `build(toml)` parses one element and calls its kind's `build` for a 120×160 screen:

```rust
// element/bar.rs
#[test]
fn bounds_reach_outside_the_screen() {
    let bar = build("type = \"bar\"\nsensor = \"a/x\"\nat = [-20, 150]\nsize = [100, 30]\ncolor = \"#ff0000\"");
    let size = Size { width: 100, height: 30 };
    assert_eq!(bar.bounds(), Some(Area { at: [-20, 150], size }));
}

// element/text.rs, font arial.ttf
#[test]
fn blank_text_has_no_bounds() {
    assert_eq!(build(&label("   ", [10, 50])).bounds(), None);
}
#[test]
fn text_bounds_move_with_the_text() {
    let [near, far] = [[10, 50], [-300, 9000]].map(|at| build(&label("Hg", at)).bounds().unwrap());
    assert_eq!(near.size, far.size);
    assert_eq!([near.at[0] - 10, near.at[1] - 50], [far.at[0] + 300, far.at[1] - 9000]);
}

// assets.rs
#[test]
fn a_font_is_read_once() {
    // Copy arial.ttf to a temporary file, load it, delete the file, load it again.
    assert!(assets.font(&path).is_ok());
}
```

- [ ] **Step 3: Run them.** `cargo test -p lrs-theme`. Expected: FAIL to compile, no trait `Element`.

- [ ] **Step 4: Move the code.**
  - `Assets` goes to `assets.rs`; `relative` and `on_screen` go to `element/mod.rs`; `scene::Bar` and `scene::Image` to their files; `text.rs` to `element/text.rs` with its test. The drawing and animation code itself does not change.
  - Each kind's `build` reads its `Values` into fields of its own struct. `Align` and `Direction` become private enums of their kinds, made from the `choice` key.
  - A kind that needs the screen size keeps it from `build`.
  - `Scene` holds `Vec<Box<dyn Element>>`, collects ids with `Values::sensors`, and uses `moving_since` in `next_frame`. Delete `Layer`, `element_sensors` and `theme::{Element, Text, Bar, Image}`.

- [ ] **Step 5: Run `cargo test --workspace`.** Expected: PASS.

- [ ] **Step 6: Compare the picture.** `cmp target/tmp/default-theme-before.png target/tmp/default-theme.png`. Expected: no output, the files are equal.

- [ ] **Step 7: Check that kinds are named only in their own files.** `grep -rnE '"(text|bar|image)"' crates/lrs-theme/src --include=*.rs`. Expected: outside of tests, only the three `KIND` constants.

- [ ] **Step 8: Run `just check`, then commit** `refactor(theme): put elements behind a trait`.

---

### Task 4: Prove that a new kind needs only its own file

**Files:**
- Modify: `crates/lrs-theme/src/element/mod.rs` (tests), `crates/lrs-theme/src/theme.rs`, `AGENTS.md`

**Interfaces:**
- Consumes: the trait and descriptions from Tasks 2 and 3.
- Produces: `pub(crate) fn Theme::parse_with(kinds: &'static [ElementKind], text: &str, dir: &Path, system_fonts: &Path) -> Result<Theme, ThemeError>`; `Theme::parse` calls it with `element_kinds()`.

- [ ] **Step 1: Write the failing test** `a_new_kind_needs_only_its_description` in `element/mod.rs`. The test module defines `Stripes`, a kind that no other code knows: key `stripes`, properties `sensor` (`Sensor`), `at` (`Position`, Move), `size` (`Size`, Resize), `color` (`Color`), `gap` (`Number` above 0, at most 50, default `2`). It fills every row whose offset from the top is a multiple of `gap + 1`, once its sensor has a value.

```rust
let theme = |more: &str| Theme::parse_with(&[STRIPES], &format!("{HEAD}[[element]]\ntype = \"stripes\"\n\
    sensor = \"a/x\"\nat = [10, 20]\nsize = [30, 9]\ncolor = \"#ff0000\"\n{more}"), dir, dir);
let mut scene = Scene::new(theme("").unwrap(), info).unwrap();
assert!(scene.sensors().eq(["a/x"]));
// After `a/x` gets a value and a render:
for (y, is_filled) in [(20, true), (21, false), (22, false), (23, true), (29, false)] {
    assert_eq!(scene.frame().pixel(15, y) == [255, 0, 0], is_filled, "{y}");
}
let message = theme("gap = 51").unwrap_err().to_string();
assert!(message.ends_with("theme.toml:4: `gap` must be above 0 and at most 50"), "{message}");
```

- [ ] **Step 2: Run it.** `cargo test -p lrs-theme a_new_kind`. Expected: FAIL, no function `parse_with`.

- [ ] **Step 3: Add `Theme::parse_with`.** Run the test again. Expected: PASS without any other change in `src`. If something else had to change, the interface has a gap: fix it there.

- [ ] **Step 4: Write the tests that hold for every kind**, over `element_kinds()` and `STRIPES`:
  - `new_elements_load_and_stay_inside_their_bounds`: an element made of `initial`, else `default`, of every property, and a 10×10 `a.png` for a property with neither, loads and builds. After values for its sensors and `advance` past the animation, it changes at least one pixel of a 320×480 frame and none outside `bounds()`.
  - `descriptions_are_consistent`: keys of kinds are unique; within a kind, property keys are unique and never `type`; names are not empty; exactly one property has the role `Move`, and its control is `Position`; at most one has `Resize`.

- [ ] **Step 5: Run `cargo test -p lrs-theme`.** Expected: PASS. A failure here is a mistake in a description from Task 2: correct the description.

- [ ] **Step 6: Tell the next developer.** In `AGENTS.md`, extend the `crates/lrs-theme` line of the layout: `To add an element kind, write one file in src/element/ with its KIND and add it to element_kinds(); the loader and the scene never name a kind.`

- [ ] **Step 7: Check the real program once.** `just run --theme themes/default --preview target/preview.png` needs no display. Expected: exit code 0 and a picture with live values.

- [ ] **Step 8: Run `just check`, then commit** `test(theme): prove that a new kind needs one file`.

---

## Left for the editor stage

`Scene` does not report bounds yet: static elements are merged into the background there, and what the editor needs is clearer once it exists. The optional `size` of images and the `switch` and `number or sensor` controls from the spec also wait for their first user.

From the review of this stage, before the editor relies on them:

- `Control::Number` checks and stores the value after a round trip through `f32`: a limit of `0.1` refuses `0.1`, and `12.3` reads back as `12.300000190734863`. Harmless for `font_size`, whose limits are exact. Fix it before a second numeric property.
- `descriptions_are_consistent` does not read a `default` that also has an `initial`, so a broken one panics only when a user omits the key.
- The size of `Text::bounds` has no exact test: bounds that are too big pass.
- Another crate cannot test with its own kind while `Theme::parse_with` is `pub(crate)`, and `ThemeError` needs accessors for its line and reason.
