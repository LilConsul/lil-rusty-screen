# Two-way Bar Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Themes can show two sensors in the two halves of one bar.

**Architecture:** A new kind, `two_way_bar`, holds one `Meter` and one `Paint` for each half and one shape for both. The geometry works in coordinates from where a half starts to grow; `Placement` turns the box, as for bars. `scene.rs` asks `moving_since` only whether anything moves, so the earlier start of the two halves is enough, and `advance` returns the box around both changes.

**Tech Stack:** Rust 2024, no new dependencies.

**Spec:** `docs/superpowers/specs/2026-12-24-two-way-bar-design.md`

## Global Constraints

- Everything in `AGENTS.md` and `CONTRIBUTING.md` applies. Commits have the scope `theme` and no attribution lines.
- Comment only what is hard or important, and say why.
- Work only in `crates/lrs-theme` and `docs`. `scene.rs` does not need a change.
- Other kinds are added at the same time: edits of `meter.rs`, `mod.rs` and `theme.rs` stay minimal.
- Limits: `gap` a whole number from 0 to 100, `radius` from 0 to 1000. Defaults 0 and 0; a new element starts with 6 and 3.
- Builds and tests run on 4 cores with low priority.

## Review Focus

1. One half stops the animation or hides the change of the other → `both_halves_finish`, `every_changed_pixel_is_reported`.
2. A small value in a capsule reaches outside the track → `small_values_stay_inside_the_track`.
3. An odd length blurs the middle → `the_middle_stays_in_the_middle`.
4. Turned halves without a gap show a seam → `turned_halves_have_no_seam`.

## Files

Inside `crates/lrs-theme/src/`:

| File | Responsibility |
|---|---|
| `element/two_way_bar.rs` (new) | `KIND`, the shape of a half, the element |
| `element/meter.rs` | `Meter::with_keys` reads other keys than `sensor` and `range` |
| `element/segments/mod.rs` | `join`, the color of a pixel under two neighbors, is shared |
| `element/mod.rs`, `theme.rs` | The list of kinds, and the test that pins it |

---

### Task 1: The element

- [ ] **Step 1: Failing tests** in `two_way_bar.rs`: those of the review focus, and `each_half_shows_its_sensor`, `halves_can_grow_inward`, `a_scale_can_be_shared`, `vertical_is_horizontal_turned`, `a_moving_end_has_the_rounding_of_the_track`, `empty_and_full_halves_have_clean_edges`, `a_missing_value_empties_only_its_half`, `no_marks_are_left`, `parts_equal_the_whole`, `handles_stand_in_the_corners`, `extremes_do_not_panic`.
- [ ] **Step 2:** `cargo test -p lrs-theme two_way`; expected: unknown type `two_way_bar`.
- [ ] **Step 3: Implement.** A half is a rounded box; its filled part ends in the same rounding at the value. The end is not drawn for an empty or a full half, as it would be smoothed along the outline.
- [ ] **Step 4:** `cargo test -p lrs-theme`; expected: all pass, the tests of the other kinds unchanged.

### Task 2: Look at it

- [ ] **Step 1:** A throwaway theme outside the repository: solid, gap, capsules, thin, inward, vertical, turned; `--preview` with `--fake`. Look at the file.
- [ ] **Step 2:** The commands of `just check`; expected: clean.
- [ ] **Step 3:** Commit `feat(theme): show two sensors as a two-way bar`.
- [ ] **Step 4:** The display itself is left to the owner: `--theme` without `--preview` opens its port.
