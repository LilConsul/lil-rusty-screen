# Digit Board Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Themes can show a value on a board of seven-segment digits, dot-matrix digits or flip cards.

**Architecture:** A new kind, `digit_board`. A pure function turns the text into places. The board knows where the places are and what changed; a style knows only how one place looks, in pixels from its own top left corner. `Placement` turns the board, and `Paint` colors it, with the lit part as the border.

**Tech Stack:** Rust 2024, no new dependencies.

**Spec:** `docs/superpowers/specs/2026-12-24-digit-board-design.md`

## Global Constraints

- Everything in `AGENTS.md` and `CONTRIBUTING.md` applies. Commits have the scope `theme` and no attribution lines.
- Comment only what is hard or important, and say why.
- Work only in `crates/lrs-theme` and `docs`. `scene.rs` does not need a change.
- Existing tests pass unchanged. Only the pinned list of known types changes.
- Limits: `cells` from 1 to 12, `height` from 8 to 480, `gap` from 0 to 100, `tilt` from 0 to 15.
- Nothing is drawn outside the bounds, parts equal the whole, and every pixel that changes lies in the area that `advance` returns.
- Builds and tests run on 4 cores with low priority. `just check` is clean at the end.

## Review Focus

1. A text that is too long, or a dot that cannot be seen, shows a wrong number → Task 1, `a_long_text_is_all_dashes`, and Task 2, `a_dot_is_visible_without_a_gap`.
2. A turning card leaves pixels behind → Task 3, `a_turn_reports_every_pixel_it_changes`, and `boards_leave_no_marks`.
3. A value that changes during a turn ends with the wrong digit, or never comes to rest → Task 3, `a_change_during_a_turn_ends_right`.
4. A broken font, or one without digits, asks for a huge glyph → Task 3, `odd_fonts_do_not_panic`.
5. A digit is not readable at a height of 16 → Task 4.

## Files

Inside `crates/lrs-theme/src/`:

| File | Responsibility |
|---|---|
| `element/digit_board/mod.rs` (new) | `KIND` and the element: places on the screen, dots and colons, changed area |
| `element/digit_board/places.rs` (new) | From a text to places |
| `element/digit_board/lamps.rs` (new) | Seven segments and the dot matrix: which parts are lit, distance to a part |
| `element/digit_board/cards.rs` (new) | Flip cards: characters as coverage, turning |
| `template.rs` | `may_show`: whether a text can hold one of some characters |
| `element/mod.rs`, `theme.rs` | The list of kinds, and the pinned one in a test |

---

### Task 1: Places

**Interfaces, produced:**

```rust
// places.rs
pub(super) enum Mark { Dot, Colon }
pub(super) struct Place { pub character: char, pub mark: Option<Mark> } // the mark is in the gap after it
pub(super) fn places(text: &str, cells: usize) -> Vec<Place>;           // always `cells` long
// template.rs
impl Template { pub(crate) fn may_show(&self, characters: &[char]) -> bool }
```

- [ ] **Step 1: Failing tests:** `texts_are_right_aligned`, `marks_take_no_place` (`1.5`, `12:34`, `.5`, `5.`, `1..2`), `a_long_text_is_all_dashes`; in `template.rs` `knows_what_it_may_show`.
- [ ] **Step 2:** `cargo test -p lrs-theme places`; expected: does not compile.
- [ ] **Step 3: Implement.** A mark after nothing or after another mark adds an empty place first, one at the end adds an empty place after it.
- [ ] **Step 4:** The tests pass.

### Task 2: Segments and dots

**Interfaces, produced:**

```rust
// lamps.rs
pub(super) struct Lamps;                                   // segments or dots
impl Lamps {
    pub fn segments(height: f64) -> Self;
    pub fn dots(height: f64) -> Self;
    pub fn width(&self) -> f64;                            // of a place, whole pixels
    pub fn pattern(&self, character: char) -> u64;         // a bit for each lit part
    pub fn nearest(&self, point: [f64; 2]) -> (u32, f32);  // the nearest part and the distance to it
}
```

- [ ] **Step 1: Failing tests:** `digits_differ`, `straight_edges_lie_on_whole_pixels`, `segments_do_not_touch`, `a_dot_is_visible_without_a_gap`, `the_size_does_not_depend_on_the_value`, `only_changed_places_are_reported`, `unknown_characters_are_empty`, `tilted_digits_stay_in_the_box`, `boards_report_every_pixel_they_change`, `parts_equal_the_whole`, `extremes_do_not_panic`, `limits_are_checked`.
- [ ] **Step 2: Implement** `lamps.rs` and the element with these two styles.
- [ ] **Step 3:** The tests pass.

### Task 3: Flip cards

**Interfaces, produced:**

```rust
// cards.rs
pub(super) struct Cards;
impl Cards {
    pub fn set(&mut self, cell: usize, character: char, now: Option<Instant>); // without `now` it does not turn
    pub fn advance(&mut self, cell: usize, now: Instant) -> Option<[f64; 2]>; // the rows that change
    pub fn moving_since(&self) -> Option<Instant>;
    pub fn color(&self, cell: usize, point: [f64; 2]) -> [u8; 4];
}
```

- [ ] **Step 1: Failing tests:** `a_card_turns_over`, `unchanged_cards_stay_still`, `a_turn_reports_every_pixel_it_changes`, `a_change_during_a_turn_ends_right`, `boards_leave_no_marks`, `odd_fonts_do_not_panic`.
- [ ] **Step 2: Implement.** At progress `t` the falling half has the height `|cos(πt)|`: before the middle of the turn it shows the old character above, after it the new one below.
- [ ] **Step 3:** The tests pass.
- [ ] **Step 4:** Commit `feat(theme): show values on a digit board`.

### Task 4: Look at it

- [ ] **Step 1:** A throwaway theme outside the repository with about six looks, some 16 pixels high; `--preview` with `--fake`. Look at the file, and at a card halfway through its turn.
- [ ] **Step 2:** `just check`; expected: clean.
- [ ] **Step 3:** The display itself is left to the owner: `--theme` without `--preview` opens its port.
