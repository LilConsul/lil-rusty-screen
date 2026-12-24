# Turning Text, Bars and Images Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Text, bars and images can be turned by any angle with `rotation`, as shapes can, and every element tells a future editor where its selection frame is.

**Architecture:** The code that places a turned box moves from the shapes into `placement.rs`, and shapes, bars and images share it. A bar reuses the mixing of a fill with its border (`Paint`), an image mixes its four nearest pixels, and text turns the contours of its letters before they are drawn. Without a turn, each kind keeps today's drawing code.

**Tech Stack:** Rust 2024, no new dependencies.

**Spec:** `docs/superpowers/specs/2026-12-24-rotate-elements-design.md`

## Global Constraints

- Everything in `AGENTS.md` and `CONTRIBUTING.md` applies. Commits follow Conventional Commits with the scope `theme` and have no attribution lines.
- Comment only what is hard or important, and say why.
- Work only in `crates/lrs-theme`, `AGENTS.md` and `docs`. `scene.rs` does not need a change.
- `rotation` is in degrees clockwise, from -360 to 360, 0 by default. Text turns around `at`, bars and images around their center.
- Without `rotation`, and with 0, 360 and -360, every kind gives the same pixels as before. `tests/default_theme.rs` passes unchanged.
- Error messages stay as they are, except that the lists of known fields end with `rotation`.
- Nothing is drawn outside an element's bounds, and drawing a part gives the same pixels as cutting that part out of the whole.
- `just check` is clean after every task.

## Review Focus

1. The value of a turned bar changes: the pixels it leaves are drawn again, with no marks → Task 3, `a_turned_bar_leaves_no_marks`.
2. Turned text gets shorter ("100%" to "5%"): nothing of the old text stays → Task 4, `turned_text_leaves_no_marks`.
3. A PNG whose transparent pixels are black inside gets no dark rim when turned → Task 2, `a_turned_image_keeps_its_color`.
4. An empty turned bar has no colored line at its start, and a full one no track line around it → Task 3, `a_turned_bar_has_clean_edges`.
5. A turned element far off the screen, or as large as the format allows, does not panic → `turned_extremes_do_not_panic` in Tasks 2, 3 and 4.

## Files

| File | Responsibility |
|---|---|
| `placement.rs` (new) | `Turn` and `Placement`: from the box to the screen and back, bounds, the selection frame, the loop over pixels |
| `element/property.rs` | The shared `ROTATION` property, the description of `Role::Rotate` |
| `element/mod.rs` | `Selection`, `Element::selection()`, test helpers for every kind |
| `element/shapes/mod.rs` | Loses `Placement` and `ROTATION`, uses the shared ones |
| `frame.rs` | `Picture::sample` |
| `element/{image,bar,text}.rs` | Turning of one kind each |

Paths in this table are inside `crates/lrs-theme/src/`.

---

### Task 1: One placement for all, and the selection frame

**Files:**
- Create: `crates/lrs-theme/src/placement.rs`
- Modify: `element/mod.rs`, `element/property.rs`, `element/shapes/mod.rs` and the four shapes, `lib.rs`

**Interfaces:**
- Produces, exported from `lib.rs`:

```rust
/// The frame that an editor draws around an element, in pixels of the screen.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Selection {
    /// Clockwise, starting with the one that is top left before turning.
    pub corners: [[f64; 2]; 4],
    /// The point it turns around.
    pub pivot: [f64; 2],
}

pub trait Element: Send {
    // ...
    /// `None` if it shows nothing. By default the upright bounds and their center.
    fn selection(&self) -> Option<Selection> { /* from bounds() */ }
}
```

- Produces, inside the crate:

```rust
// element/property.rs: moved from the shapes unchanged
pub(crate) const ROTATION: Property;

// placement.rs
pub(crate) struct Turn { /* sine, cosine */ }
impl Turn {
    pub fn new(degrees: f64) -> Self;            // exact at quarter turns, as today
    pub fn is_upright(&self) -> bool;            // 0, 360 and -360
    pub fn apply(&self, point: [f64; 2]) -> [f64; 2];   // clockwise on the screen, around [0, 0]
}

pub(crate) struct Placement { /* center, turn, size */ }
impl Placement {
    pub fn new(at: [i32; 2], size: Size, degrees: f64) -> Self;   // with the half pixel, as today
    pub fn is_upright(&self) -> bool;
    pub fn turn(&self, direction: [f64; 2]) -> [f64; 2];
    pub fn to_box(&self, x: f64, y: f64) -> [f64; 2];
    pub fn to_screen(&self, point: [f64; 2]) -> [f64; 2];
    /// Distance from a point of the box to its edge, negative inside.
    pub fn to_edge(&self, point: [f64; 2]) -> f32;
    /// The smallest upright box of whole pixels around the part of the box between two points.
    pub fn around(&self, from: [f64; 2], to: [f64; 2]) -> Area;
    pub fn bounds(&self) -> Area;                // around the whole box
    pub fn selection(&self) -> Selection;
    /// Blends into `target`, a frame of just `area`, what `color` gives for the centers of pixels in the box.
    pub fn draw(&self, target: &mut Frame, area: Rect, color: impl Fn([f64; 2]) -> [u8; 4]);
}
```

- Produces for the tests of later tasks, in `element::tests` as `pub(crate)`: `SCREEN` and `draw(&dyn Element, Rect) -> Frame`, moved from the tests of the shapes, and

```rust
/// Draws tiles of 7x11 and compares each with the same part of the whole.
pub(crate) fn assert_parts_equal_the_whole(element: &dyn Element, name: &str);
/// Shows `values` of the sensor `a/x` one after another, each with its animation, and compares the end
/// with a new scene that only ever showed the last one. `elements` is TOML.
pub(crate) fn assert_leaves_no_marks(elements: &str, values: &[f64]);
```

Both are today's code from `parts_equal_the_whole` and `a_bar_moves_over_a_card_without_seams`, which then only call them. The first bar of that test, which keeps the card out of the background picture, belongs in the helper: every caller needs it.

- [ ] **Step 1: Write the failing tests** in `placement.rs`:
  - `a_selection_turns_with_its_box`: `at = [10, 20]`, size 40×10. At 0 the corners are `[[10, 20], [50, 20], [50, 30], [10, 30]]`, at 90 `[[35, 5], [35, 45], [25, 45], [25, 5]]`; the pivot is `[30, 25]` both times.
  - `a_part_of_the_box_has_its_own_bounds`: the same box. `around([0, 0], [10, 10])` is `[10, 20]` 10×10 at 0, and `[25, 5]` 10×10 at 90.
  - `full_turns_are_upright`: 0, 360 and -360 are upright; 90, -90, 180 and 0.5 are not.
- [ ] **Step 2: Extend `new_elements_load_and_stay_inside_their_bounds`** in `element/mod.rs`: a kind with a property of the role `Rotate` is also checked with `rotation` 30 and 90 instead of its default. Upright, `selection()` has the corners of `bounds()` and its center for every kind.
- [ ] **Step 3:** In `descriptions_are_consistent`, drop the rule that `Rotate` needs a `Resize` of the type `Control::Size`: text and images break it from now on.
- [ ] **Step 4:** Run `cargo test -p lrs-theme`. Expected: does not compile, `placement` and `selection` are missing.
- [ ] **Step 5: Implement.** Move the code; `Shape` draws through `Placement::draw` and still passes `f32` to `edges`, so its pixels stay the same. `Shape::selection` is the one of its placement. `to_edge` measures like a rectangle without radii: the negative distance to the nearest of the four sides, with no rounding at the corners outside. The description of `Role::Rotate` becomes: `Degrees clockwise. The element's selection() has the point it turns around.` The half pixel is explained where `Placement::new` adds it.
- [ ] **Step 6:** `just check`. Expected: clean, and no assertion of the existing shape tests has changed.
- [ ] **Step 7:** Commit `refactor(theme): share the placement of turned boxes`.

### Task 2: Images turn

**Files:**
- Modify: `crates/lrs-theme/src/element/image.rs`, `frame.rs`, `theme.rs` (pinned message)

**Interfaces:**
- Consumes: `Placement`, `ROTATION`, `SCREEN`, `draw`, `assert_parts_equal_the_whole`.
- Produces: `Picture::sample(&self, point: [f64; 2]) -> [u8; 4]`, `pub(crate)`: the color at a point in pixels from the top left, mixed from the four nearest pixels. Beyond the picture its edge pixels continue.

`sample` mixes colors multiplied by their opacity and divides by the mixed opacity at the end, or the color of transparent pixels would show. With zero opacity the result is `[0; 4]`. At the center of a pixel it returns exactly that pixel, so quarter turns need no code of their own.

- [ ] **Step 1: Write the failing tests.** In `image.rs`, pictures are PNG files in a `Folder`, encoded with `png` where they need transparency; `element::tests::build` gets the folder as a parameter or a sibling function.
  - `quarter_turns_move_pixels`: pictures of 3×2, 4×2 and 3×3, every pixel different, one of them half transparent, at `[10, 10]`. For 90, 180 and 270 the drawn frame equals one made by blending each source pixel at its turned place. At 90, 3×2 lands on `[11, 10]` as 2×3, and the pixel `(x, y)` on `(11 + 1 - y, 10 + x)`.
  - `a_turned_image_keeps_its_color`: 20×20, all pixels `[200, 100, 50]`, but the left half is `[0, 0, 0, 0]`. Turned by 30 on a background of `[200, 100, 50]` the frame stays all `[200, 100, 50]`; on black, something is lit.
  - `a_turned_image_has_smooth_edges`: 20×20, white, at `[50, 50]`, turned by 45, on black: some pixels are between 40 and 215, and (60, 60) is white.
  - `full_turns_change_nothing`: `rotation` 0, 360 and -360 give the same frame as no `rotation`.
  - `parts_equal_the_whole`: turned by 30, reaching outside the screen.
  - `turned_extremes_do_not_panic`: `at` of `[i32::MIN, i32::MAX]` and the opposite, turned by 45, `draw` of an 8×8 part.
- [ ] **Step 2:** Run `cargo test -p lrs-theme image`. Expected: failures about the unknown field `rotation`.
- [ ] **Step 3: Implement.** `Image` keeps a `Placement`. Upright it calls `target.draw` as today; turned, the opacity of `sample` is multiplied by `(0.5 - to_edge).clamp(0, 1)`. The pinned message becomes `` unknown field `size`, expected one of `path`, `at`, `rotation` ``.
- [ ] **Step 4:** `just check`. Expected: clean.
- [ ] **Step 5:** Commit `feat(theme): turn images`.

### Task 3: Bars turn

**Files:**
- Modify: `crates/lrs-theme/src/element/bar.rs`, `theme.rs` (pinned messages)

**Interfaces:**
- Consumes: `Placement`, `ROTATION`, `Paint`, `Edges`, the test helpers.

A turned bar is a `Paint` whose border is the filled part: `Paint { color: track, border: color }`. `outer` is `to_edge`. `inner` is how deep the point lies in the filled part, measured along the direction from its end: for `right`, `filled - x`. An empty bar has `inner` = `f32::NEG_INFINITY` and a full one `f32::INFINITY`, or the smooth end would show outside the box.

`advance` returns, for a turned bar, `around` the strip between the old and the new end, grown by half a pixel on all four sides, because a smooth edge reaches that far. If the end has not moved it returns `None`, as today.

- [ ] **Step 1: Write the failing tests** in `bar.rs`. Bars are red on a blue track, on black, fed with `a/x` and advanced past the animation.
  - `quarter_turns_equal_the_other_direction`: 41×10 at `[30, 40]`, value 30. For each direction and each of 90, 180 and 270, the frame equals that of an upright bar whose direction is as many steps further in `right, down, left, up`. At 90 and 270 the upright bar is 10×41 at `[46, 25]`; at 180 it has the same box.
  - `a_turned_bar_has_clean_edges`: 60×12, turned by 30, for each direction: with the value 100 no pixel has any blue, with 0 none has any red, with 50 both colors are there.
  - `a_turned_bar_leaves_no_marks`: `assert_leaves_no_marks` with values 0, 90, 10, 100, 0 and 40, for bars turned by 30, 90 and -7 over a rounded card, with a half transparent color.
  - `full_turns_change_nothing`, `parts_equal_the_whole` (turned by 30, half filled, reaching outside the screen).
  - `turned_extremes_do_not_panic`: sizes of 1 and 65535 at both extreme positions, turned by 45, values 0, 50 and 100, `advance` and `draw` of an 8×8 part.
- [ ] **Step 2:** Run `cargo test -p lrs-theme bar`. Expected: failures about the unknown field `rotation`.
- [ ] **Step 3: Implement.** Upright bars keep `strip`, `fill` and the area they return today. The two pinned lists of known fields end with `` `direction`, `rotation` ``.
- [ ] **Step 4:** `just check`. Expected: clean.
- [ ] **Step 5:** Commit `feat(theme): turn bars`.

### Task 4: Text turns

**Files:**
- Modify: `crates/lrs-theme/src/element/text.rs`, `theme.rs` (pinned message)

**Interfaces:**
- Consumes: `Turn`, `ROTATION`, `Selection`, the test helpers.
- Produces, private to the file: `fn turned(font: &FontArc, glyph: &OutlinedGlyph, turn: &Turn) -> Option<OutlinedGlyph>`.

`lay_out` stays as it is: it gives upright glyphs and leaves out those that are too large, so a turn never changes which glyphs appear. `turned` takes the glyph's curves from `font.outline`, turns every point of them and the glyph's position around `[0, 0]`, sets the outline's bounds from the turned points and builds a new glyph with `OutlinedGlyph::new`. Two things are easy to get wrong:

- `y` grows upward in a font, so a point there becomes `(cosine * x + sine * y, -sine * x + cosine * y)`.
- `ab_glyph` expects the largest `y` in `bounds.min.y` and the smallest in `bounds.max.y`.

A glyph without curves is left out. Upright text uses the glyphs of `lay_out` directly. The turned glyphs are kept until the text changes, and with them the upright box around the letters, which `selection()` turns around `at`.

- [ ] **Step 1: Write the failing tests** in `text.rs`, with Arial at 30 pixels as in the existing ones.
  - `a_quarter_turn_moves_pixels`: "g8%" in white at `[60, 80]`. For 90, the pixel at `(60 + x, 80 + y)` upright is at `(59 - y, 80 + x)`, for 180 at `(59 - x, 79 - y)`, for 270 at `(60 + y, 79 - x)`, within 2 per channel. A throwaway program measured a difference of 0.01 before rounding.
  - `turned_text_keeps_its_anchor`: "HH" and "HHHH" at `[60, 80]`, turned by 90. `left`: the top of both bounds is the same within 1. `right`: the bottom. `center`: the sum of top and bottom, within 2.
  - `a_selection_turns_around_the_anchor`: "Hg" at `[60, 80]`, turned by 90. With `[left, top]` of the upright bounds, the first corner is `[60 - (top - 80), 80 + (left - 60)]`; the pivot is `[60, 80]`. Blank text has no selection.
  - `turned_text_leaves_no_marks`: `assert_leaves_no_marks` with the text `{a/x|0}%`, values 100, 5 and 42, turned by 30 and -90, for all three alignments.
  - `huge_glyphs_are_skipped` also checks a turned text: with the broken font it has no bounds. Do not draw it.
  - `full_turns_change_nothing`, `parts_equal_the_whole` (turned by 30, half transparent, reaching outside the screen), `turned_extremes_do_not_panic` (both extreme positions, turned by 45).
- [ ] **Step 2:** Run `cargo test -p lrs-theme text`. Expected: failures about the unknown field `rotation`.
- [ ] **Step 3: Implement.** The pinned list of known fields ends with `` `color`, `rotation` ``.
- [ ] **Step 4:** `just check`. Expected: clean.
- [ ] **Step 5:** Commit `feat(theme): turn text`.

### Task 5: Look at the result

**Files:**
- Modify: `AGENTS.md`
- Create, not committed: `target/rotate/theme.toml` and a picture for it

- [ ] **Step 1:** Write a theme of 320×480 with a label along the left edge (-90) and one along the right (90), a rounded card turned by -8 with a text and a bar turned by the same angle on it, bars turned by 90 and 30, a PNG with transparent parts turned by 20 and by 90, and small text of 14 pixels at 7, 20 and 45 degrees.
- [ ] **Step 2:** Run `just run --theme target/rotate --preview target/rotate.png --fake` and look at the picture: sharp letters, smooth edges, no rims. Do the same for `themes/default` here and on `origin/main` and compare the files: they are the same.
- [ ] **Step 3:** In the `crates/lrs-theme` item of `AGENTS.md`, after the sentence about `KindGroup`: `A kind that can be turned has the shared ROTATION property and draws through Placement.`
- [ ] **Step 4:** `just check`, then commit `docs: say how a kind turns`.
- [ ] **Step 5:** Show the picture to the owner and ask before showing the theme on the display, because that opens its port. On the display, check that the moving bar on the slanted card leaves no marks.
