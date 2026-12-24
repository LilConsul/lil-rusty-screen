# Stacked Bar Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Themes can show several sensors as the parts of one bar, with the rest of the whole as the track.

**Architecture:** A new kind, `stacked_bar`, keeps the ends of its parts as shares of the whole and moves them together with the easing of `Meter`. A separate file turns shares into places on whole pixels and finds what changed between two of them. `Placement` turns the box, as for bars.

**Tech Stack:** Rust 2024, no new dependencies.

**Spec:** `docs/superpowers/specs/2026-12-24-stacked-bar-design.md`

## Global Constraints

- Everything in `AGENTS.md` and `CONTRIBUTING.md` applies. Commits have the scope `theme` and no attribution lines.
- Comment only what is hard or important, and say why.
- Work only in `crates/lrs-theme` and `docs`. `scene.rs` does not need a change. Edits of shared files stay small: other kinds are added at the same time.
- Bars, rings and segments look and move as before: their tests pass unchanged. Only the pinned list of known types changes.
- Limits: 2 to 5 parts, `gap` a whole number from 0 to 100, `radius` from 0 to 1000. Defaults: `total` 100, gap 0, radius 0. A new element starts with a gap of 2 and a radius of 4.
- What does not fit is reduced, never an error.
- Nothing is drawn outside the bounds, parts equal the whole, and every pixel that changes lies in the area that `advance` returns.
- Builds and tests run on 4 cores with low priority. `just check` is clean at the end.

## Review Focus

1. A part that appears or disappears moves all others by a gap, and pixels stay behind → Task 3, `every_step_reports_what_it_changes`.
2. New values in the middle of an animation → Task 3, the same test with new values after a quarter of the way.
3. A part shorter than its rounding changes its shape at both ends → Task 2, `a_changed_radius_changes_both_ends`, and Task 3.
4. Turned parts without a gap show the background between them → Task 3, `turned_parts_without_a_gap_have_no_seams`.
5. A bar of 1 or 2 pixels with 5 parts → Task 2, `what_does_not_fit_is_reduced`, and Task 3, `extremes_do_not_panic`.

## Files

Inside `crates/lrs-theme/src/element/`:

| File | Responsibility |
|---|---|
| `property.rs`, exports in `mod.rs` and `lib.rs` | `Control::Parts` and `Control::Limit`, their values, sensors and messages |
| `meter.rs` | The easing and the reading of a number or a limit become functions |
| `stacked_bar/pieces.rs` (new) | Where parts and rest lie on the bar, and what changed between two states |
| `stacked_bar/mod.rs` (new) | `KIND` and the element: values, movement, colors |
| `mod.rs`, the pinned list in `theme.rs` | The list of kinds |

---

### Task 1: The settings

```rust
pub enum Control { /* ... */ Limit, Parts { at_least: usize, at_most: usize } }
pub struct Part { pub sensor: String, pub color: [u8; 4] }
impl Values { pub fn limit(&self, key: &str) -> &Limit; pub fn parts(&self, key: &str) -> &[Part]; }
```

- [ ] **Failing tests** in `property.rs`: `parts_are_sensors_with_colors` (values, `sensors()`, exact messages) and `a_limit_is_a_number_or_a_sensor`.
- [ ] **Implement.** Messages about a part end with the key, as in ``bad color "#12": expected #rrggbb or #rrggbbaa in `parts` ``.

### Task 2: The places

```rust
// stacked_bar/pieces.rs, in pixels along the bar
#[derive(Clone, Copy, PartialEq)]
pub(super) struct Piece { pub from: f64, pub to: f64, pub radius: f64 }
pub(super) struct Shape { pub length: u16, pub thickness: u16, pub gap: u16, pub radius: f64 }
impl Shape {
    /// One place for each part and one for the rest, `None` if it is not visible.
    pub fn pieces(&self, ends: &[f64]) -> Vec<Option<Piece>>;
}
/// The part of the bar that looks different.
pub(super) fn change(old: &[Option<Piece>], new: &[Option<Piece>]) -> Option<[f64; 2]>;
```

- [ ] **Failing tests:** `parts_share_the_length_without_gaps`, `invisible_parts_take_no_gap`, `small_parts_have_a_pixel`, `what_does_not_fit_is_reduced`, `only_moved_ends_change`, `a_changed_radius_changes_both_ends`.
- [ ] **Implement.**

### Task 3: The element

- [ ] **Failing tests** in `stacked_bar/mod.rs` for the *Tests* part of the design; per-step tests compare only the area around the element.
- [ ] **Implement.** In `meter.rs`, `position` uses `way_left(started, now)`, and `fraction` uses `number` and `limit`; the stacked bar uses all three.
- [ ] `cargo test -p lrs-theme`; expected: all pass.
- [ ] Commit `feat(theme): show several sensors as a stacked bar`.

### Task 4: Look at it

- [ ] A throwaway theme outside the repository with six looks, `--preview` with `--fake`. Look at the file.
- [ ] `just check`; expected: clean.
- [ ] The display itself is left to the owner: `--theme` without `--preview` opens its port.
