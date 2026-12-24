# Two-way bar: design

Date: 2026-12-24. Project: lil-rusty-screen (`lrs-theme`, and what the theme editor needs to know).

Items marked **(call)** were decided by the author of this document, not by the owner, and are open
to correction.

## Why

Some sensors come in pairs: download and upload, read and write. The owner picked a bar for such a pair from a
palette of ideas for the editor, and agreed on its look and settings.

## Goals

- A new element, `two_way_bar`, that shows two sensors in two halves of one bar, each animated like a bar.
- It can be solid or have a gap, sharp corners or capsules, any thickness, lie or stand, and grow from the
  middle or toward it.
- It sits next to the other meters in the *Meters* submenu.
- Existing themes look the same as before.

## Non-goals

- Labels, segments and the change trail: other elements and settings do that.
- One value with a sign that grows to either side of zero.
- A separate track color for each half.
- The editor's window.

## Approaches

1. **An element of its own. Chosen by the owner.** One box to move and resize, a middle that stays in place, and a
   shared scale. The shared code for a value (`meter.rs`) serves each half.
2. **Two bars side by side.** Works today without code, but every move, resize or turn has to be done twice, and
   the two scales cannot be tied together.
3. **A setting of the bar.** The bar would need a second sensor, range and color that mean nothing for a plain one.

## In a theme

```toml
[[element]]
type = "two_way_bar"
start_sensor = "net:4d36e972-e325-11ce-bfc1-08002be10318/down"
end_sensor = "net:4d36e972-e325-11ce-bfc1-08002be10318/up"
at = [20, 20]
size = [280, 18]
gap = 6
radius = 9
scale = "shared"
start_range = [0, 12500000]
start_color = "#46a0ff"
end_color = "#ffa046"
track = "#222734"
```

| Key | Default | Meaning |
|---|---|---|
| `start_sensor`, `end_sensor` | required | Start is the left half, or the bottom one of a vertical bar |
| `at`, `size`, `rotation` | as for a bar | The box around both halves |
| `gap` | 0 | Pixels between the halves, a whole number from 0 to 100 |
| `radius` | 0 | Rounding of every corner of both halves, from 0 to 1000. Large values give capsules |
| `start_range`, `end_range` | `[0, 100]` | As `range` of a bar: numbers or sensors |
| `scale` | `"own"` | `"shared"`: `start_range` counts for both halves, and `end_range` is ignored |
| `start_color`, `end_color` | required | The filled part of each half |
| `track` | transparent | The rest of both halves |
| `direction` | `"horizontal"` | Or `"vertical"` |
| `grow` | `"out"` | `"out"`: from the middle to the ends. `"in"`: from the ends to the middle |

A new element in the editor starts with a gap of 6 and a radius of 3.

- **The halves have equal length and whole pixels.** If the length without the gap is odd, the gap is one pixel wider
  than asked **(call)**. So a bar with `gap = 0` and an odd length has a gap of one pixel.
- **What does not fit is reduced**, never an error: the gap until each half is a pixel long, the radius to half the
  shorter side of a half. A bar that is one pixel long has halves of half a pixel.
- **All four corners of a half are rounded, also with `gap = 0`** **(call)**. Then the middle shows two small notches, but
  changing the gap never changes the shape of the halves.
- A sensor without a value leaves its half empty, and the other one goes on.

## Drawing

- The filled part is the track moved back to the value, cut by the track itself. So its moving end has the rounding of
  the track, and even a tiny value stays inside.
- An empty half shows nothing of its color, a full one nothing of the track. Where turned halves touch, they join
  without a seam.
- Each half has its own animation, and one that starts later also ends later. The reported area is the box around what
  changes in both; the scene then sends only the pixels in it that differ.
- Parts equal the whole, and nothing is drawn outside the bounds, as for every element.

## For the editor

No new kinds of controls. `radius` has round handles in the four corners of the whole box **(call)**.

## Tests

- **Value:** each half shows its own sensor; growing out and in; own and shared scale; a missing value.
- **Shape:** the middle stays in the middle for odd and even lengths; `vertical` is `horizontal` turned by -90.
- **Edges:** empty and full halves are clean, also rounded and turned; small values stay inside the track.
- **Changes:** every pixel that changes lies in the reported area, for each step of one half and of both in opposite
  ways. Halves that start at different times both finish. No marks stay over a card with a translucent color.
- **Limits:** extreme sizes, gaps, radii and positions do not panic.
- Bars, rings and segments behave as before: their tests pass unchanged.

## Done when

- A theme with the agreed looks is right in `--preview`.
- `just check` passes.
