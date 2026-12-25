# Editor Pointer and Comforts Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** The mouse in the theme editor behaves as in Figma: clear pointers, resizing from every side, snapping, and the usual keys, clipboard, menu and number dragging.

**Architecture:** `screen/` decides without a window what the pointer grabs, what a drag means and which pointer belongs to it. `system/pointers/` draws our pointers and gives them to Windows through a window subclass. The views only ask for a pointer while they paint; after the frame the last request wins. Clipboard and menu are thin views over `Editing`.

**Tech Stack:** Rust (edition of the workspace), GPUI Kit 1.1.0 (GPUI 0.3.0), `windows` 0.101, `toml_edit` 0.25.22, `raw-window-handle` 0.6.2 (new as a direct dependency, already in `Cargo.lock` through GPUI).

**Spec:** `docs/superpowers/specs/2026-12-25-editor-pointer-design.md`

**Scope:** two pull requests.

| Part | Tasks | Branch | What the user gets |
|---|---|---|---|
| 1. Pointer and canvas | 1–7 | `worktree-editor-polish` | the owner's two points and 1–9 of the spec |
| 2. Clipboard, menu, numbers | 8–11 | a new one from a fresh `origin/main` after part 1 is merged | 10–12 of the spec |

## Global Constraints

- `just check` passes after every task, on a machine without a display or GPU. No test shows a real window or touches the real clipboard.
- The owner works on this PC: run cargo with `CARGO_BUILD_JOBS=4 RUST_TEST_THREADS=4` and below normal priority. `just editor` opens a window until it is closed; run it only with `--data target/data --fake`, and never press *Show on display*.
- No file in `lrs-editor/src` names an element kind. Tests may.
- Every `unsafe` block has a `// SAFETY:` comment. Comments only for what is hard or important.
- Texts go through `t!` with a key in `locales/en.yml`. Distances and corners come from `ui/style.rs`; its test enforces it.
- Commits follow `CONTRIBUTING.md`, scope `editor`. Push and open pull requests only when the owner says so.
- Alt still turns snapping off while moving. A drag that works today gives the same result without a new key, except for snapping while resizing.

## Review Focus

1. An element disappears (Delete, undo, a reload from the disk) while the pointer rests on it: no panic, and no frame stays behind. Test in Task 6.
2. Elements only a few pixels large: the middle still moves them, although their sides can be grabbed now. Test in Task 2.
3. Alt pressed and released during a drag: Windows gives a lone Alt to the window's menu, but the drag must go on. Test in Task 5, and by hand in Task 7.
4. Pasted text that is a whole `theme.toml`, has CRLF line ends, or writes `element = [{...}]`: its elements are added, its name and background are ignored. Test in Task 8.
5. A number between the steps, such as 0.5 with a limit "above 0": dragging left must not make it jump up. Test in Task 10.

## Files

| File | Responsibility |
|---|---|
| `src/screen/geometry.rs` | grips including sides, resizing with keys, snapping of edges, directions |
| `src/screen/gesture.rs` | uses them in a drag; which element a click would select |
| `src/screen/pointer.rs` (new) | `Pointer`: which one, at which angle |
| `src/system/pointers/mod.rs` (new) | handles of Windows, the subclass, the cache |
| `src/system/pointers/drawing.rs` (new) | the pictures, as pixels |
| `src/ui/pointers.rs` (new) | what the views call while painting |
| `src/ui/panels/canvas.rs` | hover, Space, keys in a drag, value label, clipboard, menu |
| `src/ui/panels/library.rs` | hands |
| `src/theme/document.rs`, `edits.rs` | an element as text, and pasting it |
| `src/ui/controls/*`, `src/ui/panels/properties.rs` | dragging the name of a row |

All paths are in `crates/lrs-editor/`.

---

## Part 1: pointer and canvas

### Task 1: Which pointer, at which angle

**Files:** Create `src/screen/pointer.rs`; modify `src/screen/mod.rs`, `src/screen/geometry.rs`, `src/screen/gesture.rs`, `src/ui/panels/canvas.rs`.

**Interfaces:**
- Changes: `Grip::Turn` becomes `Grip::Turn(usize)`, the corner nearest to the pointer. New `Grip::Side(usize)`: 0 top, 1 right, 2 bottom, 3 left, before turning; nothing returns it until Task 2.
- Produces: `geometry::direction(frame: &[Point; 4], grip: Grip) -> Option<f64>`: degrees clockwise from the right, pointing out of the element, `-180.0..=180.0`; `None` for `Body` and `Round`.
- Produces in `pointer.rs`:

```rust
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Pointer {
    /// Degrees in steps of 5, below 180.
    Resize(u16),
    /// Degrees in steps of 5, below 360: where the corner points.
    Turn(u16),
    OpenHand,
    ClosedHand,
}
impl Pointer {
    pub fn of(grip: Grip, frame: &[Point; 4]) -> Option<Self>;
    /// For when Windows refuses ours.
    pub fn closest(self) -> CursorStyle;
}
```

- [ ] **Step 1: Write the failing tests** in `pointer.rs`, with frames of real elements as `geometry`'s tests make them (move `selected` to a `pub(crate)` test helper).

```rust
#[test]
fn corners_are_diagonal_whatever_the_proportions() {
    for size in [[200, 10], [100, 100], [10, 200]] {
        let frame = selected([50, 50], size, 0.0).corners;
        let pointers = [0, 1, 2, 3].map(|corner| Pointer::of(Grip::Corner(corner), &frame));
        assert_eq!(pointers, [45, 135, 45, 135].map(|angle| Some(Pointer::Resize(angle))));
        let turns = [0, 1, 2, 3].map(|corner| Pointer::of(Grip::Turn(corner), &frame));
        assert_eq!(turns, [225, 315, 45, 135].map(|angle| Some(Pointer::Turn(angle))));
    }
}

#[test]
fn pointers_turn_with_the_element() {
    let frame = selected([50, 50], [200, 10], 32.0).corners;
    assert_eq!(Pointer::of(Grip::Corner(2), &frame), Some(Pointer::Resize(75)));
    assert_eq!(Pointer::of(Grip::Side(1), &frame), Some(Pointer::Resize(30)));
    assert_eq!(Pointer::of(Grip::Side(0), &frame), Some(Pointer::Resize(120)));
    assert_eq!(Pointer::of(Grip::Turn(2), &frame), Some(Pointer::Turn(75)));
    assert_eq!(Pointer::of(Grip::Body, &frame), None);
    // 178 rounds to 180, which is 0 again.
    let frame = selected([50, 50], [100, 100], 178.0).corners;
    assert_eq!(Pointer::of(Grip::Side(1), &frame), Some(Pointer::Resize(0)));
}
```

- [ ] **Step 2:** Run `cargo test -p lrs-editor pointer`. Expected: does not compile, `Pointer` is missing.
- [ ] **Step 3: Implement.** A corner's direction is the sum of the unit vectors from its two neighbors to it; a side's is the normal of `Quad`. `closest`: `Resize` picks the nearest of the four arrows of GPUI (moves `resize_cursor` here), `Turn` is `Crosshair`, hands are `OpenHand` and `ClosedHand`. `Canvas::cursor` uses `Pointer::of(..).closest()`, so corners are diagonal from now on. Update the tests that name `Grip::Turn`: `[162.0, 40.0]` in `grips_have_their_places` is `Turn(1)`.
- [ ] **Step 4:** Run `cargo test -p lrs-editor`. Expected: PASS.
- [ ] **Step 5: Commit** together with the spec and this plan: `fix(editor): show a diagonal arrow at every corner`.

### Task 2: Resizing from the sides, with Shift and Alt

**Files:** Modify `src/screen/geometry.rs`, `src/screen/gesture.rs`.

**Interfaces:**
- Produces: `geometry::way(grip: Grip) -> Option<Point>`: from the center to the grip before turning, each part -1, 0 or 1.
- Changes: `resized(old: &Selection, degrees: f64, way: Point, by: Point, keys: Resizing) -> ([i32; 2], Size)`, where `by` is how far the pointer went, in pixels of the display, and `pub struct Resizing { pub keeps_ratio: bool, pub from_center: bool }`.
- `Drag::Resize` holds `way: Point` instead of `corner`.

- [ ] **Step 1: Write the failing tests.** In `geometry.rs`:

```rust
#[test]
fn sides_can_be_grabbed() {
    // 50..150 both ways, `Resize::Box`, turns, round handles.
    for (point, expected) in [
        ([153.0, 100.0], Some(Grip::Side(1))),
        ([147.0, 100.0], Some(Grip::Side(1))),
        ([145.0, 100.0], Some(Grip::Body)),
        ([155.0, 100.0], None),
        ([100.0, 47.0], Some(Grip::Side(0))),
        ([100.0, 153.0], Some(Grip::Side(2))),
        ([47.0, 100.0], Some(Grip::Side(3))),
        ([152.0, 48.0], Some(Grip::Corner(1))),
        ([64.0, 136.0], Some(Grip::Round(3))),
        ([158.0, 42.0], Some(Grip::Turn(1))),
    ] {
        assert_eq!(grip(&handles, point), expected, "{point:?}");
    }
    // By one number, or not at all: no sides.
    handles.resize = Resize::Number;
    assert_eq!(grip(&handles, [147.0, 100.0]), Some(Grip::Body));
}

#[test]
fn keys_decide_what_stays() {
    let old = selected([100, 100], [100, 80], 0.0);
    let resized = |way, keeps_ratio, from_center| {
        resized(&old, 0.0, way, [20.0, 10.0], Resizing { keeps_ratio, from_center })
    };
    let [corner, side] = [[1.0, 1.0], [1.0, 0.0]];
    assert_eq!(resized(corner, false, false), ([100, 100], size(120, 90)));
    assert_eq!(resized(corner, true, false), ([100, 100], size(120, 96)));
    assert_eq!(resized(corner, false, true), ([80, 90], size(140, 100)));
    assert_eq!(resized(corner, true, true), ([80, 84], size(140, 112)));
    assert_eq!(resized(side, false, false), ([100, 100], size(120, 80)));
    assert_eq!(resized(side, true, false), ([100, 92], size(120, 96)));
    assert_eq!(resized(side, false, true), ([80, 100], size(140, 80)));
    assert_eq!(resized(side, true, true), ([80, 84], size(140, 112)));
}

#[test]
fn a_turned_side_follows_the_pointer() {
    let old = selected([100, 100], [100, 80], 90.0);
    let keys = Resizing { keeps_ratio: false, from_center: false };
    // Its right side is at the bottom now.
    assert_eq!(resized(&old, 90.0, [1.0, 0.0], [0.0, 20.0], keys), ([90, 110], size(120, 80)));
    // Never less than a pixel.
    assert_eq!(resized(&old, 90.0, [1.0, 0.0], [0.0, -500.0], keys).1, size(1, 80));
}
```

  Extend `small_and_turned_elements_can_be_grabbed`: at every zoom the middle of the selected 1 × 1 dot stays `Grip::Body`, and the middle of its frame's right side is `Grip::Side(1)`. Extend `the_opposite_corner_stays` with the four sides (the opposite side's middle stays) and, for `from_center`, that the center moves by at most 0.75.

  In `gesture.rs`, `sides_and_alt_resize`: with `a_box("")`, a drag from `[200.0, 140.0]` to `[215.0, 170.0]` with `NONE` gives `size = [115, 80]`, `at = [100, 100]`; undone, with `ALT` it gives `[130, 80]` at `[85, 100]`. A text whose corner is dragged gives the same `font_size` with `NONE`, `ALT` and `SHIFT`.

- [ ] **Step 2:** Run `cargo test -p lrs-editor screen`. Expected: does not compile, `Resizing` is missing.
- [ ] **Step 3: Implement.** Order in `grip`: corners, round handles, sides, body, turning. Sides reach `REACH` (4 px of the PC's screen) to both sides of the line, and only along its length. In `resized`: `by` turned back by `degrees`; each side with a `way` grows by `way * by`, twice that `from_center`; with `keeps_ratio` the largest factor of the sides that have a `way` counts for both; then sizes are rounded and clamped to `1..=LONGEST_SIDE`. The new center is the old one `from_center`, otherwise the opposite point (`old center - way * old half`) plus `way * new half`, both turned. The rounding of `at` for elements on their side stays as it is.
- [ ] **Step 4:** Run `cargo test -p lrs-editor`. Expected: PASS, the old tests too.
- [ ] **Step 5: Commit:** `feat(editor): resize elements from their sides and center`.

### Task 3: Snapping while resizing

**Files:** Modify `src/screen/geometry.rs`, `src/screen/gesture.rs`.

**Interfaces:**
- Produces: `geometry::snap_edges(edges: [Option<i32>; 2], others: &[Area], screen: Size, zoom: f64) -> [Option<(i32, Guide)>; 2]`: for each axis how far its edge has to move, and the line. `snap` and it share the search for the nearest line.
- `Drag::Resize` also holds `others: Vec<Area>`.

- [ ] **Step 1: Write the failing test** `edges_snap_while_resizing` in `gesture.rs`. The box is `a_box` with a second rectangle, size `[40, 40]`.

```rust
// (rotation of the box, `at` of the other, from, to, keys) -> (at, size, guides)
(0, [230, 300], [200, 140], [227, 140], NONE)  -> ([100, 100], [130, 80], [Guide::X(230)])
(0, [230, 300], [200, 140], [227, 140], SHIFT) -> ([100, 88], [130, 104], [Guide::X(230)])
(0, [230, 300], [200, 140], [227, 140], ALT)   -> ([73, 100], [154, 80], [])
// Only the line across is near, and the proportions follow it.
(0, [230, 300], [200, 180], [227, 180], SHIFT) -> ([100, 100], [130, 104], [Guide::X(230)])
// On its side, the box covers 110..190 across and 90..190 down.
(90, [230, 200], [150, 190], [150, 197], NONE) -> ([95, 105], [110, 80], [Guide::Y(200)])
```

  And at a rotation of 30 no drag of any corner or side returns a guide.

- [ ] **Step 2:** Run `cargo test -p lrs-editor edges_snap`. Expected: FAIL, the size is `[127, 80]`.
- [ ] **Step 3: Implement** in `Drag::Resize`, only if `degrees % 90.0 == 0.0` and Alt is up:
  1. Compute the result without snapping, and from it the edges that move on the screen (`way` turned by `degrees`).
  2. Ask `snap_edges`. Without Shift, add each offset to `by`.
  3. With Shift, keep only the axis whose offset is smallest. Set `by` so that this edge lies on the line, and `by` of the other axis so that the proportions stay.
  4. Compute the result again, and return the guides that were used.
- [ ] **Step 4:** Run `cargo test -p lrs-editor`. Expected: PASS. If an older resize test now snaps, move its target away from the line; do not change what it checks.
- [ ] **Step 5: Commit:** `feat(editor): snap sides and corners while resizing`.

### Task 4: Our own pointers

**Files:** Create `src/system/pointers/mod.rs`, `src/system/pointers/drawing.rs`, `src/ui/pointers.rs`; modify `src/system/mod.rs`, `src/ui/mod.rs`, `src/ui/window.rs`, `src/ui/panels/canvas.rs`, `src/ui/panels/library.rs`, both `Cargo.toml`.

New features of `windows` for the editor: `Win32_Graphics_Gdi`, `Win32_UI_HiDpi`, `Win32_UI_Shell`, and `Win32_UI_Input_KeyboardAndMouse` if `GetCapture` needs it.

**Interfaces:**
- Consumes: `Pointer` from Task 1.
- Produces: `drawing::draw(pointer: Pointer, side: u32) -> Vec<[u8; 4]>`: RGBA rows from the top, alpha not multiplied in.
- Produces: `system::pointers::Pointers`, with `new()`, `attach(&mut self, window: HWND)` and `show(&mut self, pointer: Option<Pointer>)`.
- Produces in `ui/pointers.rs`, on a GPUI global:
  - `want(pointer: Pointer, window: &mut Window, cx: &mut App)`: call it while painting; the last call of a frame wins.
  - `settle(window: &mut Window, cx: &mut App)`: called once by the root view while painting; applies the wish after the frame with `window.defer`, because the ghost of a drag is painted after the root.
  - `shown(cx: &App) -> Option<Pointer>`: for tests.

- [ ] **Step 1: Write the failing tests.** In `drawing.rs`, for sides 32, 48 and 64 and each of `Resize(0)`, `Resize(45)`, `Turn(0)`, `Turn(315)`, `OpenHand`, `ClosedHand`:
  - there are opaque black and opaque white pixels, and the outermost rows and columns are empty;
  - only for the arrows: no black pixel (alpha 255, all channels below 40) touches an empty one: the white edge is closed;
  - `Resize(0)` equals its mirror image from left to right, and `Turn(0)` its mirror image from top to bottom;
  - all six pictures differ.

  In `mod.rs`: `windows_takes_every_pointer` makes the handle for the same six at 32 and 48 pixels, and checks with `GetIconInfo` that it is a pointer (`fIcon` is false) and that its hot spot is the middle. A second request for the same pointer and size gives the same handle, another size a different one.

  In `window.rs` tests: with `BOX` selected, `shown` is
  - `Some(Turn(315))` at `[210.0, 90.0]`, `Some(Resize(135))` at `[200.0, 100.0]`, `Some(Resize(0))` at `[200.0, 140.0]`, `None` at `[150.0, 140.0]`;
  - unchanged while a side is dragged to a place over the side column, and `None` after the release there;
  - `Some(ClosedHand)` while the middle button moves the screen;
  - `Some(OpenHand)` over `kind-text`, and `Some(ClosedHand)` while it is dragged.

- [ ] **Step 2:** Run `cargo test -p lrs-editor pointer`. Expected: does not compile, `drawing` is missing.
- [ ] **Step 3: Draw.** Every shape is a signed distance, in units of a 32-pixel square and turned around its middle: black where it is at most 0, white up to 1.25 further, with smooth edges.
  - Resize: a line 2 wide and two arrowheads, 18 long in all.
  - Turn: an arc of 90° with radius 8 and an arrowhead at each end. Its bulge faces the given direction, and its bounding box is centered.
  - Hands: unions of capsules for the fingers and a rounded palm; the closed one has short fingers. These are white inside with a black line, as in Windows.
- [ ] **Step 4: Give them to Windows.**
  - `CreateIconIndirect` with a 32-bit DIB and an empty mask, `fIcon` false, hot spot in the middle. The side is `GetSystemMetricsForDpi(SM_CXCURSOR, GetDpiForWindow(window))`, asked again at every `show`, so another monitor gets its own size. Cache by `(Pointer, side)`; `DestroyCursor` when `Pointers` is dropped, after `RemoveWindowSubclass`.
  - The subclass answers `WM_SETCURSOR` with `HTCLIENT` in the low word of `lparam` if a pointer is wanted: `SetCursor`, return 1. Everything else goes to `DefSubclassProc`. It reads the wanted handle from a `Cell` in a `Box` that lives as long as the subclass.
  - `show` with a new pointer also calls `SetCursor` at once if the window has the capture or the mouse is over its client area. `show(None)` posts a `WM_SETCURSOR` to the window, so that GPUI answers with its own.
  - `attach` gets the `HWND` through `raw_window_handle::HasWindowHandle` when the first frame settles. The test window has none: then only the wish is kept.
  - If a handle cannot be made, behave as for `None`.
- [ ] **Step 5: Use them.**
  - `Canvas` asks for `Pointer::of(grip, frame)` when its hitbox is hovered, and always during a gesture or while the screen is held. It keeps the grip of the press, and the frame is the current one, so the arrow turns with the element. It sets `closest()` for GPUI as before.
  - Remove the icon branch of `beside_pointer`.
  - `Library::draggable` asks for `OpenHand` while hovered, `Ghost` for `ClosedHand`.
  - `EditorWindow::render` gets a last child without a size that calls `settle`.
- [ ] **Step 6:** Run `cargo test -p lrs-editor`. Expected: PASS.
- [ ] **Step 7: Look at them.** Write the six pictures at 32 and 64 pixels, enlarged eight times on light and dark ground, to `target/pointers.png` (an ignored test may do it). Show it to the owner and wait for their yes; change only `drawing.rs` until they are content.
- [ ] **Step 8: Commit:** `feat(editor): draw pointers for turning, resizing and dragging`.

### Task 5: Keys during a drag, and Space

**Files:** Modify `src/ui/panels/canvas.rs`.

**Interfaces:** `Canvas` gets `last: Option<Point<Pixels>>`, the last place of the pointer during a gesture, and `has_space: bool`.

- [ ] **Step 1: Write the failing tests** in `window.rs`:

```rust
async fn keys_act_during_a_drag_without_moving(..)
// BOX; press at [200, 140], move to [215, 170], then change_modifiers(alt) without a move:
// size [130, 80], at [85, 100]. change_modifiers(none): size [115, 80], at [100, 100].
// The gesture is still on: a move to [220, 170] gives [120, 80], and the release ends it. One undo restores BOX.

async fn space_moves_the_screen(..)
// Space down, drag from [150, 140] by 40, -25 px of the window: `on_screen([150, 140])` moved by exactly that,
// the theme's text is unchanged, nothing is selected. Pointer: OpenHand before the press, ClosedHand during it.
// Space up before the button: the screen still follows. After the release a drag moves the element again.

async fn space_is_forgotten(..)
// Space down, then the window is deactivated and activated: a drag moves the element.
// Space during a drag of an element does nothing to it or to the screen.
// Space typed in "search" ends up in the field, and a drag on the canvas then moves the element.
```

- [ ] **Step 2:** Run `cargo test -p lrs-editor during_a_drag space`, one name at a time. Expected: FAIL.
- [ ] **Step 3: Implement.** A `ModifiersChangedEvent` with a gesture and a `last` sets `moved_to` to it with the new keys and calls `follow`. `KeyDownEvent` and `KeyUpEvent` of `space` on the stage set `has_space`; repeats and presses during a gesture are ignored. `press` calls `hold` if `has_space`. The flag is cleared by the release of the key, by `cx.observe_window_activation` and when the canvas loses the focus.
- [ ] **Step 4:** Run `cargo test -p lrs-editor`. Expected: PASS.
- [ ] **Step 5: Commit:** `feat(editor): react to keys during a drag and move the screen with space`.

### Task 6: The frame on hover, and the value label

**Files:** Modify `src/screen/gesture.rs`, `src/ui/panels/canvas.rs`.

**Interfaces:** Produces `gesture::hinted(editing: &Editing, point: Point, zoom: f64) -> Option<usize>`: the element that a click would select, if it is not selected yet; `None` over a handle, a side or the place for turning.

- [ ] **Step 1: Write the failing tests.** In `gesture.rs`, `a_hint_shows_what_a_click_selects`: `BOX`-like element 0 at 100..200 × 100..180, element 1 on top of it at `[150, 120]`, size `[20, 20]`.
  - Nothing selected: `[110, 110]` → `Some(0)`, `[160, 130]` → `Some(1)`, `[10, 10]` → `None`.
  - Element 0 selected: `[110, 170]` → `None`, `[160, 130]` → `Some(1)`, `[200, 100]` (corner) → `None`, `[210, 90]` (turning) → `None`.
  - For every point with `Some(i)`, a press and release there selects `i`.

  In `window.rs`, with `Canvas::hint(&self) -> Option<usize>` for the last frame:
  - over an element it is `Some`, during a drag, a pan, with Space down and after the pointer left the canvas it is `None`;
  - with the pointer resting on the element, `delete` after selecting it with Tab, and `ctrl-z` after adding one, do not panic and leave no hint for a missing element.
  - `the_value_stays_in_the_window`: a drag to a place 5 px from the right and the bottom edge of the window shows `value` with its bounds inside the window, and not under the pointer.
- [ ] **Step 2:** Run `cargo test -p lrs-editor hint` and `cargo test -p lrs-editor the_value`. Expected: does not compile, then FAIL.
- [ ] **Step 3: Implement.** `prepare` computes the hint anew in each frame from the mouse position, so it cannot be stale; `moved` calls `notify` when it changes. `paint` strokes the element's `geometry::frame` 1 px wide in `SELECTION`, below the frame of the selected one. The value label becomes `deferred(anchored())` at the pointer with an offset of `space::L`; GPUI then switches the corner where there is no room. The position is kept inside the window first.
- [ ] **Step 4:** Run `cargo test -p lrs-editor`. Expected: PASS.
- [ ] **Step 5: Commit:** `feat(editor): show what a click would select`.

### Task 7: Finish part 1

**Files:** Modify `AGENTS.md`; possibly `docs/editor.png`.

- [ ] **Step 1:** In `AGENTS.md`, add to the paragraph about `lrs-editor`: a view that needs a pointer Windows lacks asks `ui/pointers.rs` for it while painting; pictures are in `src/system/pointers/drawing.rs`.
- [ ] **Step 2:** Run `just check` with few cores. Expected: PASS.
- [ ] **Step 3: By hand,** with `just editor --data target/data --fake`, at 100% and at 150%: every pointer on a wide, a high and a turned element; a drag out of the window and back; Alt pressed and released during a drag (the drag goes on, no menu opens); Alt+Tab with Space down; the borders between the panels and the text fields still have their usual pointers; no flicker while a sensor updates. Write down what was not checked.
- [ ] **Step 4: Commit** `docs: say where the editor's pointers come from`, then use superpowers:finishing-a-development-branch. Pushing and the pull request need the owner's yes.

---

## Part 2: clipboard, menu and numbers

Starts from a fresh `origin/main` after part 1 is merged.

### Task 8: Copy, cut and paste

**Files:** Modify `src/theme/document.rs`, `src/theme/edits.rs`, `src/ui/panels/canvas.rs`.

**Interfaces:**
- `Document::element_text(&self, index: usize) -> String`: one `[[element]]` with its unknown keys, without the comments above it, also if the theme writes elements inline.
- `Document::fragment(text: &str, kinds: &'static [ElementKind]) -> Result<Option<Document>, String>`: `Ok(None)` if `text` is not TOML or has no `element`; `Err` if an element's type is unknown.
- `Document::append(&mut self, from: &Document)`: adds its elements on top, in order.
- `Editing::paste(&mut self, text: &str, center: Option<Point>) -> Result<bool, String>`: `false` if there was no element. Selects the last one.
- Actions `Copy`, `Cut`, `Paste` in the context `Canvas`: `ctrl-c`, `ctrl-x`, `ctrl-v`. `Canvas::paste(&mut self, center: Option<Point>, cx)`, used by Task 9 too.

- [ ] **Step 1: Write the failing tests.** In `edits.rs`:
  - `a_copy_can_be_pasted`: an element with `mood = "good"` (an unknown key) and a comment behind a value: the text begins with `[[element]]` and contains both. Pasted into another theme, the element is there with the same `at`; pasted again it is 10 further both ways, and a third time 20. Each paste is one undo step.
  - An element of another kind at the same place does not move it.
  - `pasting_at_a_place`: two elements that together cover 100..200 × 100..180, with the center `[50, 60]`, cover 0..100 × 20..100 and keep their distance. One undo removes both.
  - `text_from_elsewhere`: `"hello"`, `""`, `"a = 1"` → `Ok(false)`, nothing changes. A whole theme with CRLF line ends → its elements are added, name and background stay. `element = [{ type = "rectangle", ... }]` → added.
  - An unknown type, and an image whose file is missing → `Err`, and text, selection and undo are unchanged.

  In `window.rs`, with GPUI's test clipboard: `ctrl-c`, `ctrl-v` gives two elements; `ctrl-x` removes and `ctrl-v` brings back; a failing paste shows `notice`; `ctrl-v` in `search` types there and adds nothing; during a drag none of the keys does anything.
- [ ] **Step 2:** Run `cargo test -p lrs-editor past`. Expected: does not compile.
- [ ] **Step 3: Implement.** `paste` works on the document like `add_at`, with one `Run::Drag` for adding and moving. If the second change fails, `cancel(Run::Drag)` takes the first one back. Failures go to `State::tell`.
- [ ] **Step 4:** Run `cargo test -p lrs-editor`. Expected: PASS.
- [ ] **Step 5: Commit:** `feat(editor): copy, cut and paste elements`.

### Task 9: The menu of the right button

**Files:** Modify `src/ui/panels/canvas.rs`, `locales/en.yml`.

**Interfaces:** Actions `Forward`, `Backward` and `PasteHere([f64; 2])` (`no_json`, like `Nudge`). Consumes `Canvas::paste`.

New texts: `menu.cut: "Cut"`, `menu.copy: "Copy"`, `menu.paste-here: "Paste here"`, `menu.duplicate: "Duplicate"`, `menu.forward: "Bring forward"`, `menu.back: "Send back"`, `menu.delete: "Delete"`, `menu.whole: "Show the whole screen"`.

- [ ] **Step 1: Write the failing tests** in `window.rs`, finding items by their text or id as the kit's test support allows:
  - a right click on an unselected element selects it and shows seven items; *Duplicate* leaves two elements;
  - on a place where another element covers the selected one, the selection stays;
  - on empty ground the selection is cleared and there are two items; *Paste here* is disabled with an empty clipboard, and with a copied element puts its center within 1 px of the click;
  - Escape closes the menu, and the element stays selected;
  - a right click during a drag opens nothing, and the drag goes on.
- [ ] **Step 2:** Run `cargo test -p lrs-editor menu`. Expected: FAIL, no menu.
- [ ] **Step 3: Implement** with the kit's `ContextMenuExt::context_menu` on the stage. Its builder runs when the menu opens: it takes the place of the mouse, selects through `gesture::target`, and returns the empty menu during a gesture, which the kit does not show. Items carry actions and `action_context(focus)`, so that the shortcuts appear by themselves. Whether *Paste here* is enabled comes from `Document::fragment` with the text of the clipboard.
- [ ] **Step 4:** Run `cargo test -p lrs-editor`. Expected: PASS.
- [ ] **Step 5: Commit:** `feat(editor): open a menu with the right button`.

### Task 10: Numbers follow the name of their row

**Files:** Modify `src/ui/controls/mod.rs`, `field.rs`, `number.rs`, `corners.rs`, `pair.rs`, every other place that makes a `Built`, and `src/ui/panels/properties.rs`.

**Interfaces:**
- `Built` gets `pub number: Option<Rc<dyn Fn(&App) -> Option<Entity<Field>>>>`: the field that the row's name changes. Set for `Number`, `Count` and `Corners`, for the last one only while it shows one radius.
- `controls::Limits { lowest: Lowest, at_most: f64 }`; `number::build` and `Field` take `Option<Limits>`. `Count` is `AtLeast(0.0)` to its `at_most`, `Corners` `AtLeast(0.0)` to its own.
- `Field::handle(field: &Entity<Field>, label: Stateful<Div>) -> Stateful<Div>`: makes `label` drag the number. The labels of pairs use it too.

- [ ] **Step 1: Write the failing tests** in `properties.rs`. The row's label has the id `row-<name>`.
  - `a_rows_name_changes_its_number`: text, `row-Size` dragged by 12 px: `font_size` 20 → 32; one undo gives 20.
  - Shift from the start, 3 px: 50. Shift pressed after 5 px and then 2 px more: 20 + 5 + 20 = 45, and pressing it alone changes nothing.
  - By −300 px: the lowest value that loads, no `font_size-problem`; back to the start in the same drag: 20.
  - A property `AtLeast(0)` stops exactly at 0, one with `at_most` exactly there.
  - A number of 0.5 with the limit `Above(0)`, dragged left by 5 px: still 0.5.
  - `at-0-label` dragged far to the right stops without `at-0-problem`.
  - `row-Corners` changes one radius; after `split-corners` it changes nothing. `row-Color` changes nothing.
- [ ] **Step 2:** Run `cargo test -p lrs-editor rows_name`. Expected: FAIL, the number stays.
- [ ] **Step 3: Implement.** The drag keeps the last place of the mouse and the exact sum, so a changed Shift counts only from then on. The shown number is that sum within the limits, where `Above(least)` means `min(start, floor(least) + 1)` as the lowest. A value that the theme refuses is dropped without a message, and the last good one stays. `Editing::end_run` at the press and at the release makes one drag one step. The row's name shows the horizontal arrow only if `number` gives a field; while dragging, `set_window_cursor_style` keeps it.
- [ ] **Step 4:** Run `cargo test -p lrs-editor`. Expected: PASS.
- [ ] **Step 5: Commit:** `feat(editor): change numbers by dragging their names`.

### Task 11: Finish part 2

- [ ] **Step 1:** Run `just check` with few cores. Expected: PASS.
- [ ] **Step 2: By hand:** copy from the editor into a text editor and back; the menu near each edge of the window; dragging a name past the edge of the window; the pointer after a menu closes.
- [ ] **Step 3:** Use superpowers:finishing-a-development-branch. Pushing and the pull request need the owner's yes.
