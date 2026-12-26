# The pointer and small comforts of the theme editor: design

Date: 2026-12-25. Project: lil-rusty-screen (`lrs-editor`).

Items marked **(call)** were decided by the author of this document, not by the owner, and are open
to correction.

## Why

The owner does not like how turning feels: the pointer is a crosshair with an unclear icon beside it.
It should be as in Figma, and resizing should always show a diagonal arrow. There are more such small
things, so the owner asked for a list and chose groups A and B of it.

The aim, as the author understands it: whoever knows Figma does not have to guess what the mouse will do.

## Goals

The owner's two points:

- One pointer for turning, a curved double arrow that turns with the element.
- A diagonal arrow at every corner, whatever the proportions of the element.

Group A:

1. Hands that can be seen while the screen or an item of the library is dragged.
2. The pointer keeps its look when a drag leaves the canvas.
3. The value beside the pointer is never cut off.
4. Shift and Alt act at once during a drag, without moving the mouse.

Group B:

5. A frame around the element that a click would select.
6. Resizing from the sides.
7. Snapping while resizing.
8. Alt resizes from the center.
9. Space and the mouse move the screen.
10. Copy, cut and paste.
11. A menu for the right button.
12. Numbers change by dragging the name of their row.

## Non-goals

- A list of layers, selecting several elements, aligning them, and Alt+drag for a copy. The owner left
  them for later. Alt therefore still turns snapping off while moving.
- Pasting pictures from the clipboard.
- Turning an element over by dragging a side past the opposite one. It stops at one pixel, as now.
- Changes to themes, the core or the monitor.

**It would be a failure if** the pointer lagged behind the hand or flickered, or if a drag that works
today gave another result without a new key being held. Snapping while resizing is the one intended
exception.

## Constraints

- GPUI has a fixed set of pointers. On Windows it shows a plain arrow for both hands and has none for
  turning.
- GPUI answers `WM_SETCURSOR` with its own pointer. During a drag it captures the mouse, and Windows
  sends no `WM_SETCURSOR` then.
- The editor names no element kind. Everything is found by `Role` and `Control`, as now.
- Texts go through `t!` and `locales/en.yml`. Distances come from `ui/style.rs`.

## Approaches

1. **Real Windows pointers. Chosen by the owner.** The editor draws the pictures itself and gives them to
   Windows. No lag, no cutting at the edge, right at every scale. It needs a little `unsafe` code that
   answers `WM_SETCURSOR` before GPUI does.
2. **A picture on the canvas in place of the pointer.** Easier to draw, but a frame behind the hand and
   cut off at the edge. GPUI cannot hide the pointer, so the message has to be caught anyway.
3. **Only the pointers that Windows has.** Hardly any code, but no curved arrow, no hands, and resizing
   arrows in four directions only.

## Pointers

A new module in `src/system/` owns the pointers. The rest of the editor asks for one of these:

| Pointer | Where | Direction |
|---|---|---|
| Resize | corners and sides | corners: halfway between the two sides that meet there, so 45° to them; sides: across the side |
| Turn | just outside a corner | the curve bends around the corner and faces away from the center |
| Open hand | Space is held; over an item of the library | none |
| Closed hand | the screen or an item is being dragged | none |

Everything else keeps the pointers of GPUI, also the pointing hand on the handles for rounding.

- Resize and turn follow the element's rotation, also while it is being turned. Angles are rounded to 5°
  **(call)**, so that at most 72 pictures of a kind exist. Each is made when first needed and kept.
- They look like Figma's: black with a white edge, so that they show on any background. The hot spot is
  the middle of the picture.
- The size is the one Windows uses for pointers at the scale of the window's monitor. Moving the
  window to another monitor makes new ones.
- The window procedure is subclassed. While one of our pointers is wanted, it answers `WM_SETCURSOR` for
  the client area; otherwise GPUI answers. A change is also set directly, because the message does not
  come during a drag.
- During a drag the pointer stays as it was at the press, wherever the mouse goes. It returns to normal
  on release, on Escape and when the window loses the mouse.
- The icon beside the pointer goes away. The angle in degrees stays.
- If Windows refuses to make a pointer, the closest one of GPUI is used. No message.

## On the canvas

**Frame on hover.** A thin line in the color of the selection, without handles, around the topmost element
under the pointer, if it is not the selected one. This is the element that a click selects. It is not shown
during a drag, while the screen is moved, or over a handle of the selected element.

**Sides.** Elements with a box (`Resize::Box`) can be resized from their four sides. A side has no handle of
its own, only the pointer changes, as in Figma. It can be grabbed 4 px of the PC's screen to each side of
the line **(call)**. Corners and handles for rounding win over sides, sides over the element itself and over
turning. Elements that are resized by one number, such as text, keep their single corner.

**Keys while resizing.**

| Keys | Corner | Side |
|---|---|---|
| none | the opposite corner stays | the opposite side stays |
| Shift | keeps the proportions | keeps the proportions; the other sides grow equally |
| Alt | the center stays | the center stays, both sides move |
| Shift+Alt | both | both |

For text and other elements with one number, which already grow around their own point, the keys change nothing.

**Snapping while resizing.** The dragged side or corner snaps to the same lines as a moved element, at the
same distance, and shows them. Only for boxes at a multiple of 90°, because the sides of others are not
parallel to the lines **(call)**. With Shift, the nearer line decides and the other side follows from the
proportions. With Alt held there is no snapping, as while moving; there is no other key to turn it off
**(call)**.

**Keys during a drag.** Pressing or releasing Shift or Alt repeats the last step of the drag with the new keys.

**Space.** While Space is held and the canvas has the focus, the left button moves the screen instead of
elements. Letting go of Space during such a move does not end it; the button does. Space pressed during
another drag does nothing. In a text field it types a space. It is forgotten when the window loses the focus.

**The value beside the pointer** moves to the other side of the pointer where there is no room for it.

## Clipboard

- Ctrl+C, Ctrl+X and Ctrl+V on the canvas. In a text field they still act on the text.
- The clipboard gets the element as text, as it stands in `theme.toml`, with its unknown keys. So it can be
  pasted into a file too, and back from there.
- Pasting adds every element of such text on top of the others and selects the last one. It is one step to
  undo.
- Pasted elements keep their place. If an element of the same kind is already exactly there, they move by 10 pixels like a
  duplicate, as often as needed **(call)**.
- Text that is not an element is ignored. An element that does not load, for example because its picture
  is not in this theme, changes nothing, and the reason appears in the line for messages.

## Menu

The right button selects what is under it and opens a menu. If the selected element is under the pointer, it
stays selected, even below another one.

- On an element: Cut, Copy, Paste here, Duplicate, Bring forward, Send back, Delete.
- Elsewhere on the canvas: Paste here, Show the whole screen. The selection is cleared.

"Paste here" puts the center of what is pasted at the place of the click. It is gray when the clipboard has no
element. Shortcuts stand beside the names. Escape closes only the menu. The right button does nothing during
a drag.

## Numbers

Dragging the name of a row changes its number, as dragging X and Y does today. This holds for `Number`,
`Count` and the single radius of `Corners`; pairs keep their own labels.

- One pixel is 1, with Shift 10. Changing the key during the drag does not make the number jump.
- The number stops at the limits of its property and shows no error there. For X and Y too.
- One drag is one step to undo.
- The pointer over such a name is the horizontal arrow, and stays so until the button is released.
- Every field with a number, also those of pairs, has two small arrows at its end, one above the other
  (asked for by the owner later). A click changes the number by 1, with Shift by 10, and stops at the same
  limits, as do the keys Up and Down. A field that holds a sensor has none.

## How it is delivered

Two pull requests **(call)**:

1. Pointers and canvas: the owner's two points and 1 to 9.
2. Clipboard, menu and numbers: 10 to 12.

## Tests

- Without a window, in `geometry` and `gesture`: the directions of pointers for wide, high and turned
  elements; which grip wins; every row of the table of keys, also for turned boxes; snapping of sides and
  corners.
- With the test window: hover, Space, keys during a drag, clipboard, menu, dragging the names of rows.
- The pictures of the pointers: not empty, inside their square, and different for different angles. That
  Windows takes them is tested too, because CI runs on Windows.
- By hand: how the pointers look and feel, at 100% and at another scale. The author shows the owner
  screenshots of the pointers before the first pull request.
- `just check`, with few cores. The display is not needed.

## Left to the builder

How the pictures are drawn (a new dependency only if the standard library and Windows are not enough), the
exact curve, how the value finds its room, and how the row's name reaches its field.
