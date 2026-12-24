# Change Trail Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Bars, rings, segments and two-way bars can show a sharp change for a moment in another color.

**Architecture:** `Meter` gets a second, slow edge and tells the kinds where the filled part and its trail end. `Paint` learns a second border next to the first, and `Meter::color` puts both together, so that a kind only says how deep a point lies in a part of a given length. `advance` returns the steps that any of the two edges passed, so the changed areas of the kinds stay as they are.

**Tech Stack:** Rust 2024, no new dependencies.

**Spec:** `docs/superpowers/specs/2026-12-24-change-trail-design.md`

## Global Constraints

- Everything in `AGENTS.md` and `CONTRIBUTING.md` applies. Commits have the scope `theme` and no attribution lines.
- Comment only what is hard or important, and say why.
- Work only in `crates/lrs-theme` and `docs`. `scene.rs` does not change.
- Other kinds are built at the same time: `Meter::new`, `with_keys`, `filled` and `steps` keep working for them. A kind asks for a trail with `with_trail`.
- Without a trail the pictures are the same to the last bit. All tests that exist pass unchanged, apart from two messages in `theme.rs` that list all keys of a bar.
- Limits: `trail_threshold` from 0 to 100, `trail_delay` from 0 to 5. Defaults 10 and 0.6.
- Builds and tests run on 4 cores with low priority.

## Review Focus

1. A value that comes at an unlucky moment leaves a trail that never ends, or an edge jumps → `edges_never_jump_and_always_arrive`.
2. The color of a trail changes while its edges rest, and nothing is reported → the same test, and `trails_are_clean` of each kind.
3. A change of exactly the threshold is missed because of rounding → `the_threshold_itself_is_sharp`.
4. The track shines through between the filled part and the trail → `neighbors_leave_no_gap` in `smooth.rs`.
5. A translucent filled part changes its look when the trail under it ends → `a_trail_does_not_shine_through` in `bar.rs`.

## Files

Inside `crates/lrs-theme/src/`:

| File | Responsibility |
|---|---|
| `element/meter.rs` | The five properties, the slow edge, `Meter::color` |
| `smooth.rs` | `Paint::beside`: a second border |
| `element/bar.rs`, `ring/mod.rs`, `segments/mod.rs`, `two_way_bar.rs` | List the properties, draw the third color |
| `element/mod.rs`, `theme.rs` | Test help: a trail of any kind, step by step. The messages that list the keys of a bar |

---

### Task 1: The two edges

**Interfaces, produced:**

```rust
// meter.rs
pub(super) const TRAIL: Property; // and TRAIL_RISE_COLOR, TRAIL_FALL_COLOR, TRAIL_THRESHOLD, TRAIL_DELAY
impl Meter {
    pub fn with_trail(self, values: &Values) -> Self;
    pub fn filled(&self) -> u16;                // where the normal color ends
    pub fn trail(&self) -> (u16, [u8; 4]);      // where the trail ends, `filled()` without one
    /// `depth`: how deep the point lies in a part that is filled that many steps.
    pub fn color(&self, paint: &Paint, outer: f32, depth: impl Fn(u16) -> f32) -> [u8; 4];
}

// smooth.rs
pub(crate) struct Beside { pub color: [u8; 4], pub inner: f32 }
impl Paint { pub(crate) fn beside(&self, edges: Edges, second: Beside) -> [u8; 4]; }
```

- [ ] **Step 1: Failing tests** in `meter.rs` and `smooth.rs`, as in the spec under *Edges*, *Always* and *Colors*.
- [ ] **Step 2:** `cargo test -p lrs-theme meter`; expected: does not compile.
- [ ] **Step 3: Implement.** The slow edge is a way from one place to another, and a time at which it leaves for the newest value. That time is applied exactly, not at the next frame, so that the result does not depend on when frames are drawn.
- [ ] **Step 4:** `cargo test -p lrs-theme`; expected: all pass.

### Task 2: The four kinds

- [ ] **Step 1: Failing tests** in each kind: every changed pixel is reported on the way of a rise and a fall; no marks over a card; parts equal the whole; and the ones of the review focus.
- [ ] **Step 2: Implement.** The rule for an empty and a full part, which three kinds repeat, moves to `Meter::color`.
- [ ] **Step 3:** `cargo test -p lrs-theme`; expected: all pass.

### Task 3: Look at it

- [ ] **Step 1:** A throwaway program outside the repository draws a rise and a fall of every kind at 0, 200, 500, 800 and 1100 ms. Look at the pictures.
- [ ] **Step 2:** `--preview` of the default theme and of earlier looks gives the same files as `origin/main`.
- [ ] **Step 3:** The commands of `just check`; expected: clean.
- [ ] **Step 4:** Commit `feat(theme): leave a trail after a sharp change`.
- [ ] **Step 5:** The display itself is left to the owner: `--theme` without `--preview` opens its port.
