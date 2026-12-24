# Segments: design

Date: 2026-12-24. Project: lil-rusty-screen (`lrs-theme`, and what the theme editor needs to know).

Items marked **(call)** were decided by the author of this document, not by the owner, and are open
to correction.

## Why

The owner picked a bar made of separate cells from a palette of ideas for the editor. After seeing six looks of it
(large, thin, tilted, dots, almost solid, vertical), the owner asked for all of them to be settings of one
block, not separate kinds.

## Goals

- A new element, `segments`, that shows a sensor as a row of cells, animated like a bar.
- Every look from the picture can be made with its settings: number of cells, gap, rounding, tilt, thickness,
  direction, and whether the last cell fills in part.
- It sits next to the bar and the ring in the *Meters* submenu.
- Existing themes look the same as before.

## Non-goals

- Different colors per cell, colors by value, cells of different heights.
- Cells along an arc: a ring with ticks does that.
- The change trail. It comes later as a setting of all meters.
- The editor's window.

## Approaches

1. **An element of its own. Chosen: the owner picked it as a block.** Its settings all make sense together, and
   the shared code for a value (`meter.rs`) already serves the bar and the ring.
2. **More settings of the bar.** No new kind, but gap, tilt and the last cell would mean nothing for a plain bar and
   clutter its panel.
3. **A bar with lines in the background color over it.** Needs no code, but gives neither rounding nor dots, and
   breaks over a picture.

## In a theme

```toml
[[element]]
type = "segments"
sensor = "cpu/load/total"
at = [20, 20]
size = [200, 18]
count = 14
gap = 5
radius = 2
tilt = 20
color = "#46a0ff"
track = "#222734"
```

| Key | Default | Meaning |
|---|---|---|
| `sensor`, `range`, `color`, `track`, `direction`, `rotation` | as for a bar | As for a bar. `up` and `down` give a vertical column |
| `at`, `size` | required | The box around all cells. Its side across the direction is the thickness |
| `count` | 10 | Number of cells, a whole number from 1 to 100 |
| `gap` | 4 | Pixels between two cells, a whole number from 0 to 100 |
| `radius` | 0 | Rounding of every cell, from 0 to 1000. Half the shorter side of a cell gives round ends, and dots if the cell is square |
| `tilt` | 0 | Degrees from -45 to 45. A positive one leans the top of the cells toward the growing end, or their left side in a column |
| `last` | `"whole"` | `"whole"`: a cell is lit or not. `"partial"`: the last one fills in part |

A new element in the editor starts with 10 cells, a gap of 4 and a radius of 2 **(call)**.

- **Everything stays inside the box.** Tilted cells get narrower to make room for the lean.
- **What does not fit is reduced** **(call)**: the radius as for rectangles, and the gap until a cell is a pixel wide.
  So resizing in the editor never ends in an error.
- **Whole pixels** **(call)**: without tilt and rotation the sides of the cells lie on whole pixels, so they are sharp.
  All gaps are equal, and cells may differ by one pixel in width.
- **`whole`** lights the nearest number of cells: 63 % of 10 cells is 6. A value close to 0 lights none.
- **`partial`** ends along the tilt of the cell, and the value does not move while it crosses a gap.

## Drawing

- Cells light up one after another during the animation of a bar; with `partial` the end glides through them.
- Edges are smooth, with the method of turned bars and shapes. No track shows through the edge of a lit cell.
- Only the cells that change are reported, and with `partial` only the part that the end passes over. A cell of 16 by
  18 pixels costs the display about 3.5 ms.
- Parts equal the whole, and nothing is drawn outside the bounds, as for every element.

## For the editor

No new kinds of controls: whole numbers, numbers, choices, size. `radius` has round handles in the corners of the
first cell **(call)**. `tilt` is set in the panel only.

## Tests

- **Cells:** the right number, equal gaps, the first and last reach the ends of the box; sharp edges without tilt.
- **Value:** 0 lights nothing, 100 everything; `whole` never lights a part of a cell, `partial` does.
- **Directions:** `up` is `right` turned by a quarter, `left` and `down` are their mirror images, also with a tilt.
- **Changes:** every pixel that changes lies in the reported area, for each step up and down, with tilt and rotation. After
  an animation the picture is the same as when the end value is drawn at once, also over a card.
- **Limits:** more cells than pixels, gaps and radii that do not fit, and extreme sizes and positions do not panic.
- **Messages** for a count of 0 or one that is not whole, and for numbers outside their limits.
- Bars and rings behave as before: their tests pass unchanged.

## Done when

- A theme with all six looks from the picture is right in `--preview` and on the owner's display, and the moving end
  leaves no marks.
- The default theme gives the same picture as before.
- `just check` passes.

## Left to the builder

Names in the code, how a cell's shape is shared with the rectangle, and how a point finds its cell.
