# Stacked bar: design

Date: 2026-12-24. Project: lil-rusty-screen (`lrs-theme`, and what the theme editor needs to know).

Items marked **(call)** were decided by the author of this document, not by the owner, and are open
to correction.

## Why

Some values are parts of one whole: used, cached and free memory. Separate bars do not show that they belong together.
The owner picked a bar that shows several sensors one after another, after seeing its look and its settings.

## Goals

- A new element, `stacked_bar`: 2 to 5 parts, each with its own sensor and color, and the rest of the whole as the
  track.
- The whole is a number or a sensor, such as the total memory.
- Gap, rounding, size, direction and rotation are settings.
- All parts move together, like a bar does.
- It sits next to the bar, the ring and the segments in the *Meters* submenu.
- Existing themes look the same as before.

## Non-goals

- Labels, a legend, a change trail, segments inside the parts.
- A lower limit other than 0: parts of a whole have none.
- The editor's window. It gets the description of the settings only.

## Approaches

1. **An element of its own with a list of parts. Chosen.** One element knows all values, so its parts cannot overlap or
   drift apart during an animation.
2. **Keys for each part** (`sensor1`, `color1`, up to 5). Needs no new control, but clutters the panel, and parts cannot
   be moved or removed without renaming the others.
3. **Several bars over each other.** Needs no code, but each bar would need a sensor that already holds the sum of the
   parts before it, and gaps and rounding are impossible.

For the gaps:

1. **The gaps are taken off the length first, and the parts share what is left. Chosen (call).** Shares stay true and a
   small part stays visible. When a part appears or disappears, the others make room for its gap at once.
2. **Each gap is cut out of the part after it.** Nothing moves when a part appears, but every part looks smaller than it
   is, and one that is shorter than the gap is never seen.

## In a theme

```toml
[[element]]
type = "stacked_bar"
parts = [
    { sensor = "memory/used", color = "#46a0ff" },
    { sensor = "memory/cache", color = "#3ecf8e" },
]
total = "memory/total"
at = [20, 20]
size = [280, 18]
gap = 2
radius = 4
track = "#222734"
```

| Key | Default | Meaning |
|---|---|---|
| `parts` | required | From 2 to 5 parts in the order of the bar, each with a `sensor` and a `color` |
| `total` | 100 | The whole: a number or a sensor |
| `at`, `size` | required | The box of the bar. Its side across the direction is the thickness |
| `gap` | 0 | Pixels between two parts and before the rest, a whole number from 0 to 100 |
| `radius` | 0 | Rounding of every part and of the rest, from 0 to 1000 |
| `track`, `direction`, `rotation` | as for a bar | `track` is the color of the rest |

A new element in the editor starts with used and cached memory out of the total **(call)**, a gap of 2 and a radius of 4.

- **Values:** negative, missing and NaN values count as 0 and do not hide the other parts. If the parts add up to more
  than the total, the later ones are cut at the end of the bar.
- **Total:** one that is missing or not above 0 shows only the track. As for a bar without a value, this happens at once,
  without an animation **(call)**. A written `total = 0` is not an error, like a `range` of `[5, 5]` **(call)**.
- **Visible parts:** a part, or the rest, is visible from half a pixel, the limit at which a bar shows its first one, and
  is then at least one pixel long **(call)**. An invisible one takes no gap.
- **What does not fit is reduced:** a radius to half the shorter side of its part, and the gap until every visible part
  has a pixel.
- **Whole pixels:** parts begin and end on whole pixels, so without rotation and at quarter turns they are sharp.

## Movement

The ends of all parts, as shares of the whole, move from the shown to the new places with the same easing in the usual
400 ms. So they keep their order at every moment, also when one part grows while another shrinks or a new value comes
during the animation.

The reported area goes from the first boundary that moved to the last one, with the rounding next to them. A boundary
that stays, such as the start of the first part, is not reported.

## For the editor

- `Control::Parts { at_least, at_most }`: a list of parts, each a sensor and a color. `Values::parts()` reads it.
- `Control::Limit`: a number or a sensor, for `total`. `Values::limit()` reads it. **(call)**
- `radius` has round handles in the corners of the whole bar **(call)**: a single part may be too short for them. Each
  handle has the radius of the part in that corner.

## Tests

- **Places:** shares, gaps between visible parts only, cutting at the end, small parts, what does not fit.
- **Values:** negative, missing, NaN and too large ones; a total that is a sensor, missing, 0 or negative.
- **Directions and quarter turns** equal each other as for the bar; edges are sharp; turned parts without a gap have no
  seams.
- **Changes:** every pixel that changes lies in the reported area at each step, also when one part grows while another
  shrinks and when values change during an animation; the end equals a picture drawn at once. An end that does
  not move is not reported.
- **Messages** for a wrong number of parts, wrong keys, sensors and colors in a part, and a total that is not finite.
- Bars, rings and segments behave as before: their tests pass unchanged.

## Done when

- A theme with six looks is right in `--preview`.
- `just check` passes.
- The owner has seen it move on the display.
