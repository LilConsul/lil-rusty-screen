# Layer List Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** The editor shows the elements of a theme as a list of layers that can be selected and dragged, and moves the selected one with `Ctrl+]`, `Ctrl+[`, `]` and `[`.

**Architecture:** The order of the file stays the only order. `edits.rs` gets the moves, without a window. A new view, `ui/layers.rs`, draws the rows and turns a drop into one move; `ui/library.rs` shows it in a tab next to the sensors. The list never keeps the keyboard focus: it hands it to the canvas, so every key of the canvas works after a click in the list and is bound only once.

**Tech Stack:** Rust 2024, GPUI through `gpui-kit` 1.1.0, no new dependencies.

**Spec:** `docs/superpowers/specs/2026-12-25-layer-list-design.md`

## Global Constraints

- Everything in `AGENTS.md` and `CONTRIBUTING.md` applies. Commits have the scope `editor` and no attribution lines.
- Comment only what is hard or important, and say why.
- Work only in `crates/lrs-editor` and `docs`. The theme format, `lrs-theme` and the monitor do not change.
- The editor never names an element kind in its code, outside of tests.
- Texts go through `t!` with a key in `locales/en.yml`.
- Work on the branch `denys/feat/layer-list` in its own worktree. Another session works in `.claude/worktrees/theme-editor`: do not touch it. Do not push.
- The owner uses this PC meanwhile. Start every build and test in PowerShell with this line, which holds it to 4 cores at low priority:

```powershell
$p = Get-Process -Id $PID; $p.PriorityClass = 'BelowNormal'; $p.ProcessorAffinity = 0xF; $env:CARGO_BUILD_JOBS = 4; $env:RUST_TEST_THREADS = 4
```

## Review Focus

1. The theme changes while a row is being dragged (Ctrl+Z, or another program writes the file): the drop does nothing, instead of moving another element → Task 3, `a_drop_after_a_change_does_nothing`.
2. After a click on a tab or a row, keys still act on the element, and Tab does not wander through the panels → Task 2, `keys_work_after_a_click_in_the_list`.
3. Dragging a sensor or a kind while *Layers* is open shows no line and moves no layer → Task 3, `other_drags_leave_the_layers_alone`.
4. A text with a line break, or a very long one, stays one row of the same height → Task 2, `a_row_is_one_line`.
5. New sensor values arrive every second: a list that the user scrolled stays where it is → Task 2, `values_do_not_scroll_the_list`.

## Files

| File | Responsibility |
|---|---|
| `src/edits.rs` | `Restack`, one step or all the way; `restack` from one place to another |
| `src/ui/canvas.rs` | Actions and keys for the four moves; Escape ends a drag first |
| `src/ui/properties.rs` | The two buttons use `Restack` |
| `src/catalog.rs` | `detail`: what tells an element apart in a row |
| `src/ui/layers.rs` (new) | The list: rows, selection, dragging, scrolling |
| `src/ui/library.rs` | The tabs *Sensors* and *Layers* |
| `src/ui/window.rs` | Passes the focus of the canvas on |
| `locales/en.yml` | New texts |

Paths are inside `crates/lrs-editor/`.

---

### Task 1: Moves and keys

**Files:**
- Modify: `src/edits.rs`, `src/ui/canvas.rs`, `src/ui/properties.rs`, `locales/en.yml`
- Test: in `src/edits.rs` and `src/ui/window.rs`

**Interfaces:**
- Consumes: `Document::move_to(from, to)`, which keeps comments with their element; `Editing::change(None, …)`, which makes one undo step.
- Produces, in `edits.rs`:

```rust
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Restack { Forward, Back, ToFront, ToBack }

impl Editing {
    /// Replaces `restack_selected(to_front: bool)`.
    pub fn restack_selected(&mut self, by: Restack);
    /// Moves an element to the place `to` of the theme and selects it. The same place changes nothing,
    /// not even the selection.
    pub fn restack(&mut self, from: usize, to: usize);
}
```

- [ ] **Step 1: Write the failing test** in `edits.rs`, and change `a_copy_is_selected_and_restacked` to the enum:

```rust
#[test]
fn an_element_goes_all_the_way() {
    for from in 0..3 {
        for (by, to) in [
            (Restack::ToFront, 2),
            (Restack::ToBack, 0),
            (Restack::Forward, (from + 1).min(2)),
            (Restack::Back, from.saturating_sub(1)),
        ] {
            let mut editing = open();
            editing.select(Some(from));
            let (start, place) = (editing.document().text(), at(&editing, from));
            editing.restack_selected(by);
            assert_eq!(editing.selected(), Some(to), "{from} {by:?}");
            assert_eq!(at(&editing, to), place);
            // No step at the front or the back.
            assert_eq!(editing.can_undo(), from != to);
            editing.undo();
            assert_eq!(editing.document().text(), start);
        }
    }
}
```

- [ ] **Step 2: Write the failing test** in `window.rs`. `х` and `ї` are Cyrillic letters:

```rust
#[gpui_kit::test]
async fn brackets_restack_the_selected_element(cx: &mut TestAppContext) {
    let rig = Rig::open(&[BOX, EMPTY, FAR].concat(), cx).await;
    rig.edit(cx, |editing| editing.select(Some(0)));
    // Ukrainian and Russian layouts have letters on these keys.
    for (key, place) in [
        ("ctrl-]", 1), ("]", 2), ("ctrl-[", 1), ("[", 0),
        ("ctrl-ї", 1), ("ї", 2), ("ctrl-х", 1), ("х", 0),
        ("ctrl-ъ", 1), ("ъ", 2),
    ] {
        rig.act(cx, |_, window, cx| window.press(key, cx));
        assert_eq!(rig.read(cx, |editing| editing.selected()), Some(place), "{key}");
        assert_eq!(rig.at(place, cx), [100, 100], "{key}");
    }
    let text = rig.text(cx);
    rig.act(cx, |_, window, cx| {
        window.click("search", cx);
        for key in ["[", "ctrl-[", "х", "ctrl-ї"] {
            window.press(key, cx);
        }
    });
    assert_eq!(rig.text(cx), text);
}
```

  In `properties.rs`, add `brackets_can_be_typed`: with nothing selected, `fill(&rig, "name", "a]х", cx)` makes the theme's name `a]х`, and the elements stay as they were.
- [ ] **Step 3: Run** `cargo test -p lrs-editor`. Expected: it does not compile, because `Restack` is missing.
- [ ] **Step 4: Implement.** In `canvas.rs`, add the actions `Forward`, `Backward`, `ToFront`, `ToBack` in the context of the canvas, handled through `Canvas::key` like `Duplicate`. Bind each to every name of its key: `[` and `х`; `]`, `ї` and `ъ`. The comment there says why: Windows names a key by the letter of the current layout. In `properties.rs`, *forward* and *back* pass `Restack::Forward` and `Restack::Back`. Texts: `properties.forward: "Bring forward (Ctrl+])"`, `properties.back: "Send back (Ctrl+[)"`.
- [ ] **Step 5: Run** `cargo test -p lrs-editor`. Expected: PASS, also `buttons_change_the_selected_element`.
- [ ] **Step 6: Commit** `feat(editor): restack elements with the keyboard`.

### Task 2: The list in a tab

**Files:**
- Create: `src/ui/layers.rs`
- Modify: `src/catalog.rs`, `src/ui/library.rs`, `src/ui/window.rs`, `src/ui/mod.rs`, `locales/en.yml`
- Test: in `src/catalog.rs` and `src/ui/layers.rs`

**Interfaces:**
- Consumes: `Editing::select`, `library::kind_name(kind)`, `Canvas::focus_handle(cx)`; in tests `window::tests::{Rig, BOX}`, for which `EMPTY` and `FAR` become `pub`.
- Produces:

```rust
// catalog.rs: the first property with one of `Control::Template`, `Sensor` or `Image`, as it is
// written, with line breaks as spaces. Empty without one.
pub fn detail(document: &Document, index: usize) -> String;

// layers.rs
pub const ROW_HEIGHT: Pixels = px(28.0);
pub struct Layers { state: Entity<State>, canvas: FocusHandle, scroll: ScrollHandle, selected: Option<usize>, … }
impl Layers { pub fn new(state: Entity<State>, canvas: FocusHandle, cx: &mut Context<Self>) -> Self; }

// library.rs gets the focus too, and a private `enum Tab { Sensors, Layers }`
pub fn new(state: Entity<State>, canvas: FocusHandle, window: &mut Window, cx: &mut Context<Self>) -> Self;
```

- Ids for tests: the tab bar `library-tabs` (its tabs are `0` and `1`), the scrolling list `layers`, a row `layer-{index}` with the index in the theme, the text for an empty theme `no-layers`.

- [ ] **Step 1: Write the failing test** `rows_tell_elements_apart` in `catalog.rs`, over a document with these elements: a text `{cpu/load/total|0}%` gives exactly that; a bar gives its sensor id; a text `"a\nb"` gives `a b`; a rectangle gives an empty string; a kind made in the test, with a `Control::Sensor` property under the key `source`, gives the value of `source`.
- [ ] **Step 2: Write the failing tests** in `layers.rs`, with a helper `open_layers(&rig, cx)` that clicks the second tab:
  - `the_front_is_the_first_row`: with `[BOX, EMPTY, FAR]`, the tops of `layer-2`, `layer-1`, `layer-0` grow in this order; the same holds after adding, duplicating, deleting and undo, and there are always as many rows as elements.
  - `a_click_selects_a_covered_element`: `[BOX, BOX]`, a click on `layer-0` gives `selected() == Some(0)`.
  - `the_canvas_marks_the_row_and_scrolls_to_it`: 60 copies of `BOX`; selecting 0 on the state brings the bounds of `layer-0` inside those of `layers`, and selecting 59 those of `layer-59`. The same when the element was selected before the tab was opened. Selecting never opens the tab: before the click on it, `try_find("layers")` is `None`.
  - `values_do_not_scroll_the_list`: 60 elements with 0 selected; after scrolling `layers` up and `State::set_values`, the top of `layer-59` has not moved.
  - `keys_work_after_a_click_in_the_list`: after a click on the tab alone, `tab` selects element 0; after a click on `layer-1`, `right` moves element 1 by a pixel, `]` brings it to the front, `ctrl-d` copies it and `delete` removes the copy.
  - `a_row_is_one_line`: texts of 500 letters and with `\n` have rows of `ROW_HEIGHT` that are no wider than the list.
  - `a_theme_without_elements_says_so`: `no-layers` is there, and gone after adding an element.
- [ ] **Step 3: Run** `cargo test -p lrs-editor -- catalog layers`. Expected: it does not compile, because `detail` and `Layers` are missing.
- [ ] **Step 4: Implement.**
  - The tabs are a `TabBar` of the kit in place of the heading *Sensors*. The search field belongs to the *Sensors* tab. The tab is not remembered after closing the editor.
  - A click on a tab focuses that tab, so its handler gives the focus to the canvas. So does a click on a row, after selecting.
  - A row has the name of the kind, then its detail in the dim color, cut with an ellipsis. The selected one has the background `secondary_hover` and a bar in the color `SELECTION` on its left.
  - Rows are the direct children of the scrolling element, so that `ScrollHandle::scroll_to_item` finds them. `Layers` observes the state and calls it only when the selected index differs from `self.selected`.
  - Texts: `library.layers: "Layers"`, `library.no-layers: "No elements yet"`.
- [ ] **Step 5: Run** `cargo test -p lrs-editor`. Expected: PASS, also the older tests of the library and the panels.
- [ ] **Step 6: Commit** `feat(editor): list the layers of a theme`.

### Task 3: Dragging

**Files:**
- Modify: `src/ui/layers.rs`, `src/ui/library.rs`, `src/ui/canvas.rs`
- Test: in `src/ui/layers.rs`

**Interfaces:**
- Consumes: `Editing::restack(from, to)` from Task 1; `Layers`, `ROW_HEIGHT` and the ids from Task 2.
- Produces, private to `layers.rs`, except that `library::Ghost` becomes `pub(super)`:

```rust
/// What the pointer carries. A type of its own, so that the canvas does not accept it.
struct Layer(usize);

/// In `Layers`, from the start of a drag: the element and the theme's text at that time.
dragged: Option<(usize, String)>,

/// The gap between rows that is nearest to `y`, counted from the top of the first row.
fn gap(y: Pixels, rows: usize) -> usize;
/// The new place in the theme of the element `from`, dropped into `gap`. The first row is the last element.
fn place(from: usize, gap: usize, rows: usize) -> usize {
    let row = rows - 1 - from;
    rows - 1 - (gap - usize::from(gap > row))
}
```

- [ ] **Step 1: Write the failing tests:**
  - `gaps_and_places`: `gap` of -5, 13, 15, 43 and 500 px with 3 rows is 0, 0, 1, 2, 3; and for 4 rows, for every `from` and every gap, `place` equals what removing the row and inserting it into the reversed list gives.
  - `a_dropped_row_changes_the_order_in_one_step`: `[BOX, EMPTY, FAR]`; dragging `layer-0` to the upper quarter of `layer-2` makes the kinds `text, rectangle, rectangle`, with element 2 selected and at `[100, 100]`; one `ctrl-z` restores the exact text. Dragging `layer-2` below the last row moves it to 0.
  - `a_drag_to_nowhere_changes_nothing`: with element 1 selected, dropping `layer-0` into the gap above and the gap below itself, on the canvas, and pressing Escape before the button is released. Each time the text, the selection and `can_undo()` stay as they were.
  - `a_drop_after_a_change_does_nothing`: press and move, then undo an earlier change through the state, then release: the text is that after the undo.
  - `other_drags_leave_the_layers_alone`: dragging `kind-text` over the list shows no `drop-line`, and dropping it there leaves the text as it was. This is also so right after a layer was dragged.
  - `the_line_shows_the_gap`: with `[BOX, EMPTY, FAR]`, while `layer-0` is held over the upper quarter of `layer-1`, `drop-line` lies at the top of `layer-1`, within 2 px; it is gone after the drop and after Escape.
  - `the_edge_scrolls_a_long_list`: 60 elements; `layer-59` held 5 px above the lower edge of `layers`, without moving the pointer: after 20 frames `layer-59` has gone up, and a drop there moves it to the gap that is under the pointer now.
- [ ] **Step 2: Run** `cargo test -p lrs-editor layers`. Expected: it does not compile, because `gap` and `place` are missing.
- [ ] **Step 3: Implement.**
  - The start of a drag (the constructor given to `on_drag`) fills `dragged` and gives the focus to the canvas, so that Escape arrives there. `Canvas::cancel` first tries `cx.stop_active_drag(window)` and returns if that ended a drag; so it gets `window`, and Escape now also ends the drag of a kind or a sensor.
  - `render` clears `dragged` if `cx.has_active_drag()` is false. GPUI draws the window again at the end of each drag, so an old one never meets the next drag.
  - No gap is stored: `render` and the drop compute it from `window.mouse_position()` and the scroll offset, and there is none outside the list. So scrolling under a pointer that rests stays right.
  - The line `drop-line` is drawn over the rows, 2 px high in the color `SELECTION`, and is not one of the rows' siblings that `scroll_to_item` counts. It is left out where the drop would change nothing.
  - The drop compares the text in `dragged` with the document and does nothing if they differ; otherwise it calls `restack(from, place(…))`.
  - Within 20 px of the upper or lower edge, the list scrolls by 6 px per frame. `on_drag_move::<Layer>` starts this, and `cx.on_next_frame` goes on until the pointer leaves the edge, the drag ends or the list does. Only one such chain runs at a time.
- [ ] **Step 4: Run** `cargo test -p lrs-editor`. Expected: PASS.
- [ ] **Step 5: Commit** `feat(editor): drag layers to restack them`.

### Task 4: Try it, and describe it

**Files:**
- Modify: `README.md`, `docs/editor.png`

- [ ] **Step 1: Run** `just check`. Expected: no warnings, all tests pass.
- [ ] **Step 2: Try it** with `just editor --data target/editor --fake` in the background. This opens no port as long as *Show on display* is not pressed. Check that rows can be read at the smallest width of the column (240 px), that the line follows the pointer without lag, and that the four keys work in the English, Ukrainian and Russian layouts. A test cannot press real keys, so ask the owner to try the layouts if you cannot switch them yourself.
- [ ] **Step 3: Describe it.** In the section *Theme editor* of the README, after the sentence about the mouse wheel: "The tab *Layers* lists the elements from front to back; drag them there, or press `Ctrl+]` and `Ctrl+[`, and `]` and `[` for all the way." Renew `docs/editor.png` with the *Layers* tab open, at the size of the old picture.
- [ ] **Step 4: Commit** `docs: describe the layer list`.
- [ ] **Step 5:** Ask for the review of the whole branch. The pull request waits for that of the editor and for the owner's request.
