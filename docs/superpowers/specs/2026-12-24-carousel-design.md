# Carousel: design

Date: 2026-12-24. Project: lil-rusty-screen (`lrs-theme`, and what the theme editor needs to know).

Items marked **(call)** were decided by the author of this document, not by the owner, and are open
to correction.

## Why

The display is small, and not every value is worth a place all the time. The owner asked for a special block that
turns pages by itself and can hold anything. The owner saw a mockup, then a draft on the display, because it was not
clear that the display is fast enough, and approved both.

## Goals

- A new element, `carousel`: a frame with pages that take turns by time. A page holds any elements, one or several.
- Kinds added later work inside without a change in the carousel.
- One frame for all pages. What reaches outside is cut off. Positions inside count from the top left of the frame, so
  moving the carousel moves everything in it.
- Settings: how long a page stays, a change at once or as a wipe from left to right, dots that show the current page.
- Hidden pages send nothing to the display, and the program sleeps between changes.
- Existing themes look and behave the same as before.

## Non-goals

- A sliding change: it would draw the whole frame again at every step.
- A carousel inside a carousel. It is an error with a clear message.
- Rotation, turning pages by hand, a different time for each page.
- A background of its own: a rectangle below or on each page does that.
- Editing pages in the editor's window.

## Approaches

1. **An element that holds elements. Chosen: the owner's idea.** The scene sees one element more. The trait
   `Element` gets two methods with defaults, because until now nothing changed by time alone.
2. **`page = 2` on every element, turned by the scene.** No nesting in the file, but every kind and the scene would
   know about pages, there would be one set of pages for the whole screen, and nothing would cut or move them together.
3. **Several themes that take turns.** Needs only a timer in the program, but changes the whole screen, about 2 s each
   time, and also what is the same on every page.

## In a theme

```toml
[[element]]
type = "carousel"
at = [40, 60]
size = [240, 84]
seconds = 5
transition = "wipe"
dots = "show"
dot_color = "#ebeef5"
dot_track = "#222734"

[[element.page]]
[[element.page.element]]
type = "bar"
sensor = "cpu/load/total"
at = [10, 58]
size = [220, 16]
color = "#46a0ff"

[[element.page]]
```

| Key | Default | Meaning |
|---|---|---|
| `at`, `size` | required | The frame |
| `seconds` | 5 | How long a page stays after it is fully shown **(call)**, from 1 to 3600 |
| `transition` | `"wipe"` **(call)** | `"cut"`: at once |
| `dots` | `"show"` **(call)** | `"hide"`: no dots |
| `dot_color`, `dot_track` | `"#ebeef5"`, `"#222734"` **(call)** | The dot of the current page, and the others |
| `page` | required | From 1 to 12 pages, each with any number of `element`. A page may be empty |

A new carousel in the editor has two empty pages **(call)**.

- **Dots** are 6 pixels wide, 6 apart and 4 above the bottom edge, in the middle, on top of the page **(call)**. If
  they do not fit, they get smaller. A single page has none **(call)**.
- **One page** never changes, and is a way to cut elements at a frame.
- **Mistakes** inside a page name the file and the line of the element, or of the page, that they are in.
- **Sensors** of all pages count as sensors of the theme, so their collectors run all the time.
- Pictures of hidden pages stay in memory: a full-screen one takes about 0.6 MB.

## Changing pages

- The next page is made ready first: its bars and rings are at rest at the current values, so nothing grows from an old
  value.
- **During a wipe** the new page is left of the edge and the old one right of it, each over what is below the
  carousel and never one over the other, so translucent colors stay right. The dots belong to the pages, so they change
  as the edge passes them **(call)**.
- Both pages stand still meanwhile. Values that arrive wait until the end of the wipe.
- Only the strip that the edge passed is drawn again.
- Pages that look the same are changed without a wipe **(call)**.
- **After a long pause**, such as a PC that slept, there is one change, and then the time starts again.
- **After a theme is loaded again** the carousel starts with its first page **(call)**.

**Length of a wipe:** at least 0.4 s, and at least 14 microseconds for each pixel that differs between the two pages.
The display takes about 12 microseconds a pixel, so the edge never waits for it and moves evenly. Measured with the draft:

| Frame | Pixels that differ | At once | As a wipe |
|---|---|---|---|
| 240x84, usual content on a common background | about 8000 | 0.1 s | 0.4 s |
| 300x170, the same | about 13000 | 0.17 s | 0.4 s |
| 320x480, full-screen pictures | 153600 | 1.85 s | 2.2 s |

The pixels are counted by drawing both pages once at the start of the wipe. With the area instead of the count, a
300x170 frame would take 0.7 s for no reason.

## In the scene

The scene sleeps until new values come or something moves, and draws an element without sensors only once. A
carousel of texts and pictures breaks both rules, so an element can now say:

- that it changes by itself (`is_timed`), so the scene keeps it apart from the fixed background;
- when it has to be asked next although nothing moves (`next_change`). The scene wakes up exactly then. There is no
  polling.

Both have defaults that fit every other kind. A carousel with one page, or outside the screen, never wakes the scene.

## For the editor

A new control for pages, which the editor shows as plain text until it has a proper one. The preview shows the first page
and turns pages like the display.

## Tests

- Every kind looks the same on a page as outside at the same place.
- During and after a wipe the picture is the new page left of the edge and the old one right of it, also over a card and
  with translucent colors. The patches sent give the same picture as drawing everything.
- A strip is not wider than the way of the edge. Dots follow the page.
- The scene wakes only when a page is due or something moves; one page never wakes it. After a long pause one page
  turns.
- Hidden pages take new values and appear at rest. Values that arrive during a wipe show after it.
- Taking over from another scene, a display that lost its picture and the pixel shift work in the middle of a wipe.
- Wrong keys and values inside a page name the right line; a carousel in a carousel and wrong numbers of pages are refused.
- Extreme sizes and positions do not panic.

## Done when

- Pictures of several moments are right, and the owner has seen the carousel on the display.
- The default theme gives the same picture as before.
- `just check` passes.

## Left to the builder

Names in the code, and how the loader finds the line of a nested element.
