# Ring: design

Date: 2026-12-24. Project: lil-rusty-screen (`lrs-theme`, and what the theme editor needs to know).

Items marked **(call)** were decided by the author of this document, not by the owner, and are open
to correction.

## Why

A theme can show a value as a number or as a straight bar. The owner wants round gauges too: a full circle, a
speedometer, a half circle. As in Figma, an arc can be limited from one angle to another, and its ends can
be rounded. A speedometer also has ticks, but no needle.

## Goals

- A new element, `ring`, that shows a sensor along an arc, animated like a bar.
- The arc goes from any angle to any other, in both directions.
- Ends from flat to fully round, by a number, for the track and for the filled part.
- Ticks along the arc, all alike or with every few of them longer.
- The bar and the ring share one submenu in the editor.
- Existing themes look the same as before.

## Non-goals

- Ovals, a needle, several values in one ring, a color that depends on the value. Two rings inside each other
  are two elements.
- Numbers next to the ticks and ticks outside the ring. Numbers can be placed as texts.
- A number in the middle: that is a text drawn over the ring, so its font and place are free.
- The editor's window.

## Approaches

1. **An element of its own. Chosen by the owner.** It has the sensor, range and colors of a bar, and settings
   that only make sense for an arc. What both do with a value moves to shared code.
2. **A bar with the look of a ring.** No new kind, but some settings of a bar would only work for a ring and the
   other way round, which is confusing in the panel.
3. **An arc as a setting of the ellipse, as in Figma.** Familiar, but shapes have no sensors and are drawn once.
   Its handles are still a good model and are used here.

A throwaway program drew arcs of several sizes, angles and roundings. The method below gave smooth edges for
all rings, close to the exact area. Only full slices (see `thickness`) with very large roundings were rough.
Ticks 1.5 pixels wide could be read well in rings of 100 to 150 pixels.

## In a theme

```toml
[[element]]
type = "ring"
sensor = "cpu/load/total"
at = [20, 20]
diameter = 120
thickness = 12
start = -135
end = 135
radius = 6
color = "#50d890"
track = "#222734"
```

| Key | Default | Meaning |
|---|---|---|
| `sensor`, `range`, `color`, `track` | as for a bar | As for a bar |
| `at` | required | Top left of the box around the whole circle, also when only a part of it is drawn |
| `diameter` | required | Of the outer edge, from 1 to 4096 |
| `thickness` | required | Above 0, at most 4096. From half the diameter on, the ring is a slice without a hole |
| `start`, `end` | 0, 360 | Degrees from the top, clockwise, from -360 to 360 |
| `radius` | 0 | Rounding of the ends, from 0 to 1000. Half the thickness makes them fully round |

- **From `start` to `end`:** the value grows from `start`. If `end` is less than `start`, it grows
  counterclockwise: `start = 135`, `end = -135` is the same gauge, filled from the right **(call)**.
- `start` and `end` must not be equal, and must be at most 360 apart. Anything else is an error that says so,
  with the line in the file, like other errors.
- There is no `rotation`: changing both angles turns the arc.
- **`radius` that does not fit is reduced**, as for rectangles, so a large number always gives round ends.
  Rounded ends stay inside the two angles and do not reach past them. The point of a slice stays sharp.
- **The filled part** has the same rounding at its moving end. At its start it follows the track. In a full
  circle, which has no ends, the filled part has two rounded ends of its own.
- An empty ring shows only its track, and a full one no track at all.

## Ticks

```toml
ticks = 20                   # parts of the arc; 0 draws none
long_every = 5
```

| Key | Default | Meaning |
|---|---|---|
| `ticks` | 0 | Into how many equal parts the ticks divide the arc, a whole number from 0 to 360 |
| `long_every` | 0 | Every such tick, counted from `start`, is twice as long **(call)**. 0 keeps all alike |
| `tick_length` | 5 | Above 0, at most 1000 |
| `tick_width` | 1.5 | Above 0, at most 100. Thinner than a pixel is fainter, as for lines |
| `tick_gap` | 4 | From the inner edge of the arc toward the center, from -4096 to 4096 |
| `tick_color` | `#8a93a8` | |

- An arc has a tick at both ends, so 10 parts have 11 ticks. In a full circle the first and the last are the
  same one.
- Ticks lie inside the ring, so turning them on does not change its size. Longer ones reach further toward the
  center and end there at the latest.
- **Segments:** a negative `tick_gap` moves the ticks onto the arc, and they are drawn over it. With
  `tick_gap = -12` and `tick_length = 12` on an arc 12 thick, ticks in the color of the background cut it into
  segments.
- Ticks do not depend on the value. A tick at an end is centered on its angle, so half of its width reaches past
  it; the bounds include that.

## Drawing

- **Smooth edges**, and no track showing through the outer edge of the filled part, as for turned bars. The
  opacity of a pixel comes from its distance to the outline, so nothing is kept in memory.
- **Steps:** the filled part grows by whole pixels measured along the outer edge, with the animation of a bar.
- **Ticks** are computed like the arc, from the distance to the nearest ones, with smooth edges.
- **Cost on the display:** only the part of the arc that the end passes over is reported as changed, not the
  whole box, and only pixels that differ are sent. For the ring above, one percent is about 30 pixels.
- **Parts equal the whole**, and nothing is drawn outside the bounds, as for every element. The bounds are the
  box around the visible arc and its ticks, not around the whole circle **(call)**.

Reading the value, its range and the animation is the same for a bar and a ring. It moves out of the bar into
code that both use, without a change in how bars look or move.

## For the editor

- **A submenu:** a new group, *Meters*, with the bar and the ring. The history graph joins it later.
- **The frame** is the upright square around the whole circle, and the ring's center is the point it turns
  around. Resizing changes the diameter.
- **Handles on the arc, as in Figma:** one at each end changes `start` or `end`, one on the inner edge changes
  the thickness, and round handles at the ends change `radius`. Shift keeps to steps of 15°. Dragging just
  outside a corner of the frame turns the arc by changing both angles **(call)**.
- In the core these are ordinary numbers with three new roles, *start*, *end* and *thickness*, next to the known
  *resize* and *round*. The element gives its corners for the round handles, as shapes do. A full circle has none, and the
  number stays in the panel.
- **Ticks** are set in the panel only. `ticks` and `long_every` must be whole numbers, so the core gets a control
  for those, *count*.

`2026-12-24-theme-editor-design.md` follows with the group, the handles and the roles.

## Tests

- **Angles:** a full circle, 270°, a half and a narrow arc light the right pixels and leave the gap empty;
  counterclockwise is the mirror image of clockwise.
- **Outline:** close to the exact area for several sizes, angles and roundings, with stated limits.
- **Ends:** flat ends stop at their angle, rounded ones stay inside it; a radius that is too large gives the same
  picture as half the thickness.
- **Value:** 0 has no pixel of the filled color, 100 none of the track, also at the edges. Very small and very
  large values look sensible in arcs and in full circles.
- **Changes:** every pixel that changes lies in the reported area, for each step up and down, in both
  directions, across the top and the angles where an arc is widest. After an animation the picture is the same
  as when the end value is drawn at once, also over a card.
- **Ticks:** their number in an arc and in a full circle, their angles in both directions, the long ones, their
  place for a positive and a negative gap; segments stay clean when the filled part moves under them.
- **Messages** for equal angles, angles too far apart, a number of ticks that is not whole, and numbers outside
  their limits.
- Parts equal the whole, nothing is drawn outside the bounds, extreme sizes and positions do not panic.
- Bars behave as before: their tests pass unchanged.

## Done when

- A theme with a full circle, a speedometer with long and short ticks, a half circle, a ring in segments, two
  rings inside each other and a slice looks right in `--preview` and on the owner's display, and the moving
  ends leave no marks.
- The default theme gives the same picture as before.
- `just check` passes.

## Left to the builder

Names in the code, where the shared code of bar and ring lives, how the angles are checked together, and how
rough large roundings of a slice may be.
