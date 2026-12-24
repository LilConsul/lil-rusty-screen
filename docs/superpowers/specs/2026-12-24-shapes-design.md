# Shapes: design

Date: 2026-12-24. Project: lil-rusty-screen (`lrs-theme`, and what the theme editor needs to know).

Items marked **(call)** were decided by the author of this document, not by the owner, and are open
to correction.

## Why

A theme can only have text, bars and images, so a card, a divider or a circle has to be drawn in
another program and added as a PNG. The owner wants simple shapes in the theme itself, offered in the
editor as one submenu and as comfortable to round and turn as in Figma.

This is the first of a series, one pull request each: shapes, turning of text, bars and images, ring,
color by value, history graph, date and time, grid of cores, showing by condition, animated pet, spectrum, player with
cover art, pages.

## Goals

- Four new kinds: rectangle, ellipse, line, triangle, with a fill and a border.
- Corners rounded all together or each on its own.
- Any shape turned by any angle.
- Smooth edges, on any background and with transparent colors.
- The editor builds the *Shapes* submenu from the core's list, without naming a shape in its code.

## Non-goals

- Gradients, shadows, dashed lines, free contours.
- Turning text, bars and images: the next pull request.
- Changing one shape into another with a switch.
- Colors that follow a sensor: that is a later pull request, for all elements.
- The editor's window. It does not exist yet; this work gives it the data and extends its design.

## Approaches

1. **Each shape is a kind, and a kind may belong to a group. Chosen by the owner.** Every shape has
   only its own properties, and the submenu follows from the groups. A rectangle cannot be turned into
   an ellipse with one switch.
2. **One kind `shape` with a choice of form.** Easy to switch, but the panel shows properties that do
   nothing, such as the corners of a circle, and the submenu has to be written in the editor.
3. **Free contours, as in SVG.** Draws anything, but needs a path parser and an editor of points.

## In a theme

```toml
[[element]]
type = "rectangle"
at = [12, 80]
size = [296, 110]
color = "#171b26"
radius = 16                  # or [16, 16, 0, 0]
border = "#2c3346"
border_width = 2
```

Every shape has `at` and `size`, required as in a bar, and these:

| Key | Kinds | Default | Meaning |
|---|---|---|---|
| `color` | all | required | Fill; for a line, its color. `#00000000` leaves only the border |
| `border` | all but line | transparent | Border color |
| `border_width` | all but line | 2 | Above 0, at most 100. The border lies inside the shape |
| `radius` | rectangle | 0 | One number, or four: top left, top right, bottom right, bottom left |
| `radius` | triangle | 0 | One number for all corners **(call)** |
| `direction` | triangle | `up` | Where it points: `up`, `right`, `down`, `left` |
| `direction` | line | `down` | From left to right it goes `down` or `up` |
| `thickness` | line | 2 | Above 0, at most 100 |
| `rotation` | all | 0 | Degrees clockwise around the center of the box, from -360 to 360 |

- **A radius** is from 0 to 1000. Radii that do not fit are reduced together, in proportion, until they
  do, as in CSS. So `radius = 1000` makes a pill, and never an error. A triangle's radius is limited by
  the largest circle inside it.
- **A triangle** has its base on one side of its box and its tip in the middle of the opposite side.
- **A line** joins two opposite corners of its box, has round ends and stays inside the box. Its
  thickness is limited by the shorter side, so `size = [280, 2]` is a level divider.
- **A turned shape** keeps its `at` and `size`: they describe the box before turning. Its corners may then
  reach outside that box.
- **Order:** elements are drawn in the order of the file, as today, so a card goes before its text.

## Groups

`ElementKind` gets an optional group: a key and an English name, like a kind itself, so that the editor
can translate it. The four shapes are in the group *Shapes* (`shapes`). Text, bar and image have none.

The group is only for menus. It is not written in a theme, and moving a kind to another group later
breaks nothing. *Meters*, for the bar, ring and graph, comes when there is more than one **(call)**.

## Rounding in the editor

```text
┌──────────────────────┐      Corners   [ 16 ] [⛶]
│ ◦                  ◦ │
│                      │      with ⛶ pressed:
│ ◦                  ◦ │      ╭ [ 16 ]  [ 16 ] ╮
└──────────────────────▪      ╰ [  0 ]  [  0 ] ╯
```

- A selected rectangle or triangle shows a round handle in each corner. Dragging one toward the center
  rounds all corners, as in Figma. With Alt, only that corner of a rectangle; a triangle has one radius
  for all three.
- The panel has one field for all corners and, for a rectangle, a button that opens four. Four equal numbers are saved as
  one.
- While dragging, the radius stops where it no longer fits, and its number is shown.
- Handles are hidden on a shape too small to hold them.

In the core this is a new control, *corners* (one number or four), and a new role of a property, *round*,
next to *move* and *resize*. The triangle's radius is an ordinary number with the same role.

The corners of a triangle are not the corners of its box, so the element itself says where they are: for
each corner, its point and the way its handle moves as the radius grows. The handle stands in the center
of the rounding. The editor draws handles for whatever element gives corners, so a later kind gets them
for free.

`Control::Number` can only exclude its lower limit today. It must also be able to include it, for a
radius of 0. Messages about existing properties stay as they are.

## Turning in the editor

- The pointer turns into a rotation arrow just outside a corner of the selected shape, and dragging there
  turns the shape around its center. Shift keeps to steps of 15°, as in Figma. The panel has a field for
  the angle.
- The selection frame and all its handles turn with the shape. Resizing keeps the opposite corner in its
  place on the screen.
- Snapping uses the upright box around the turned shape.

In the core this is an ordinary number with a new role, *rotate*. The frame is the box of the *move* and
*resize* properties, turned by it, so the editor needs nothing else from the element.

## Drawing

- **Smooth edges:** each pixel's opacity comes from its distance to the outline. This is written in
  `lrs-theme` as one private module with no new dependency, and the ring will reuse it.
- **Whole pixels stay sharp:** a rectangle with `radius = 0` gives exactly what filling its box gives. So
  does a quarter turn: where the turned box would lie half a pixel off, it moves by that half **(call)**.
- **No fringe:** along a border, the fill's color must not show through the smoothed outer edge.
- **Parts equal the whole:** drawing any part of a shape gives the same pixels as cutting that part out
  of the whole shape. The scene redraws only pieces, for example under a moving bar.
- **Cost:** a shape has no sensor, so it is sent once and never again by itself. It uses no memory for
  its pixels.

## Changes to the theme editor design

`2026-12-24-theme-editor-design.md` gets the submenu, the corner handles, turning, the group, the new
control and roles. Shapes leave its list of non-goals.

## Tests

- The tests for every kind cover the new ones: they load from their initial values, draw inside their
  bounds, and have consistent descriptions. Kinds with the same group key have the same group name.
- Sharp rectangle equals a filled box; parts equal the whole for each shape, also when the shape reaches
  outside the screen.
- Radii: one number equals four equal ones; too large ones are reduced; each corner is where it should
  be; negative, infinite, three or five numbers are errors with the line.
- Handles: for each corner of both kinds, the center of the rounding is where the element says.
- Turning: a quarter turn of a sharp rectangle is a filled box; a triangle that points up, turned by 90°, is
  one that points right; handles turn with the shape.
- Curves and turned edges are close to a reference made by averaging many points per pixel.
- An opaque border over an opaque fill leaves no fill color on the outer edge.
- A box of 1×1 and extreme coordinates neither panic nor overflow.

## Done when

- A theme with cards, dividers, circles and arrows looks right in `--preview` and on the owner's display.
- The default theme gives the same picture as before.
- `just check` passes.

## Left to the builder

Names in the code, the distance formulas, initial sizes and colors of a new shape, and how close the
curves must be to the reference.
