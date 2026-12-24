# Turning text, bars and images: design

Date: 2026-12-24. Project: lil-rusty-screen (`lrs-theme`, and what the theme editor needs to know).

Items marked **(call)** were decided by the author of this document, not by the owner, and are open
to correction.

## Why

Shapes can be turned by any angle, the other elements cannot. The owner wants to turn everything, as in
Figma: a label along the edge of the screen, a slanted bar on a slanted card.

## Goals

- `rotation` for text, bars and images, with the same meaning as for shapes.
- Turned text is as sharp as upright text.
- Themes without `rotation` give the same picture as before, byte for byte.
- The editor can draw the selection frame of any turned element without knowing its kind.

## Non-goals

- Text along a curve, mirroring, slanting.
- An angle that follows a sensor.
- A size for images, and round ends for bars.
- The editor's window.

## Approaches

1. **Each kind turns itself. Chosen by the owner.** Text turns the contours of its letters, a bar is
   computed like a rectangle, and an image mixes neighboring pixels. Sharp, and needs no extra memory. The
   work is done in three places, and a later kind has to support turning itself.
2. **Draw an element into a picture and turn that.** One piece of code for all kinds, but small text gets
   blurred, which shows on a display this small, and the pictures need memory.
3. **Quarter turns only.** Simple and sharp, but shapes would turn by any angle and text would not.

A throwaway program drew text of 14 to 40 pixels at nine angles by turning the contours: it is sharp at all
of them, and the font library in use is enough.

## In a theme

```toml
[[element]]
type = "text"
text = "CPU {cpu/load/total|0}%"
at = [30, 240]
font = "segoeuib.ttf"
font_size = 18
color = "#ebeef5"
rotation = -90               # along the left edge, from bottom to top
```

`rotation` is in degrees clockwise, from -360 to 360, and 0 by default, as for shapes.

| Kind | Turns around | Quarter turns |
|---|---|---|
| `text` | its point `at` | The same contours, turned exactly |
| `bar` | the center of its box | Sharp edges, as for a rectangle |
| `image` | its center | Exact pixels, nothing is mixed |

- **Text turns around `at`**, which is on the baseline, at the start, middle or end of the line as `align`
  says. The center of the line would move whenever "5%" becomes "100%", and turned text would jump.
- **A bar's** `direction` is the one before turning. A bar that grows to the `right`, turned by 90°, grows
  down.
- **The half pixel:** a bar or an image that would lie between pixels after a quarter turn moves by half a
  pixel, as shapes do.

## Drawing

- **Bars** have smooth edges when turned. The track must not show through the outer edge of the filled part,
  like the fill under a border. The bar still grows by whole pixels of its length, so nothing changes in when
  and how often it is drawn.
- **Images** mix the four nearest pixels. Transparent pixels must not leave a dark or colored rim, and the
  edge of the image is smooth.
- **Parts equal the whole**, as for shapes: a turned element under a moving bar leaves no seams.
- **Cost on the display:** only pixels that differ are sent, as today. At quarter turns a bar costs as much as
  an upright one; a slanted one was measured at 1.4 to 2 times that, because its smooth end covers more pixels
  and the changes fit rectangles less well. One such bar still glides at 30 frames per second.

The code that places a turned box moves out of the shapes, so that bars and images use the same one.

## For the editor

*Rotate* now means a turn around a point that depends on the kind, so the editor cannot compute the frame from
the properties. The element tells it instead: the four corners of its selection frame on the screen, starting
with the one that is top left before turning, and the point it turns around. For text the frame is the box
around the letters before turning. An element that cannot turn gives its upright bounds, so a kind without
rotation needs no code for this **(call)**. Text without letters has no frame, as it has no bounds.

The editor draws the frame and its handles from these corners, for shapes too. This replaces the sentence of
`2026-12-24-shapes-design.md` that computes the frame from the *move* and *resize* properties.

`2026-12-24-theme-editor-design.md` follows: turning leaves its list of non-goals, and the frame comes from
the element.

## Tests

- Without `rotation`, and with 0, 360 and -360, each kind gives the same pixels as before; the tests of the
  default theme pass unchanged.
- **Text:** 90° equals the upright picture turned by a quarter, up to rounding of the opacity; the anchor stays
  in place for all three alignments when the text gets longer; a glyph that is too large is still left out,
  also when turned; when the text changes, no pixel of the old one remains.
- **Bar:** each direction with each quarter turn fills the right end; at another angle an opaque filled part
  shows no track on its outer edge; an animation ends in the same picture as drawing the end value at once.
- **Image:** quarter turns move pixels exactly, with even and odd sizes; an image of one color keeps that color
  up to its smooth edge, also next to transparent pixels.
- For every kind: parts equal the whole when turned, nothing is drawn outside the bounds, and the frame's
  corners and turning point are where they should be.
- Extreme positions, sizes and angles do not panic.

## Done when

- A theme with a label along the edge, a slanted card with text and a bar on it, and a turned image looks right
  in `--preview` and on the owner's display, and the moving bar leaves no marks.
- The default theme gives the same picture as before.
- `just check` passes.

## Left to the builder

Names in the code, where the shared code lives, how the bar's smooth edge is computed, and how the letters'
contours are kept while the text does not change.
