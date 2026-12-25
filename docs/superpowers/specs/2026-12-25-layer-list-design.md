# Layer list: design

Date: 2026-12-25. Project: lil-rusty-screen (`lrs-editor` only).

Items marked **(call)** were decided by the author of this document, not by the owner, and are open
to correction.

## Why

The owner wants to place elements over each other comfortably in the editor. Today *Bring forward* and
*Send back* move an element by one place among all elements of the theme. If its neighbor in that order
lies elsewhere on the screen, nothing seems to happen. The order is not shown anywhere, and an element
that is completely covered can only be reached with Tab.

## Goals

- See the order of all elements, and change it by dragging.
- Select any element from the list, also one that is covered, empty or off the screen.
- One step forward or back, and all the way to the front or the back, from the keyboard.

## Non-goals

- A `z` property, or any other change of the theme format, `lrs-theme` or the monitor.
- Hiding, locking, renaming, grouping, selecting several elements.
- The elements on the pages of a carousel: the carousel is one row.

## Approaches

1. **A list whose order is the order of the file. Chosen by the owner.** Later elements are drawn on top,
   as today. A drag moves one element in the file and leaves the others alone.
2. **A number `z` in the theme, which the list changes.** Comfortable for those who edit a theme by hand,
   because its elements can stay in any order. But then the number and the file both decide, equal
   numbers need a rule, and a drag may have to renumber other elements.
3. **Only better buttons and keys.** Least work, but the order stays invisible.

## In the window

```text
Elements   [Text] [Meters v] [Image] [Shapes v]
------------------------------------------------
[ Sensors ] [ Layers ]
  Text    89%                <- front
  Bar     cpu/load/total     <- selected
  Image   card.png           <- back
------------------------------------------------
Bar        (properties of the selected element)
```

- **Place:** a tab next to *Sensors*. The kinds stay above it and the properties below it. The editor
  starts with *Sensors* **(call)**.
- **Order:** the front element is the first row, as in Figma.
- **A row** shows the name of the kind and what tells the element apart: its text, its sensor or its file
  **(call)**. This comes from the controls of its properties; the list never names a kind. An element
  without any of them shows only its kind.
- **Selection** is the same as on the canvas. A click on a row selects the element there, and a selection on
  the canvas marks the row and scrolls it into view. It does not switch the tab **(call)**.
- **Dragging** a row shows a line where it will land. Dropping it there is one undo step, and the element
  stays selected. Dropping it in its old place or outside the list, or pressing Escape, changes nothing.
  Near the edge of a long list, dragging scrolls it.
- **No elements:** the list says so in one line.

## Keys

| Key | Does |
|---|---|
| `Ctrl+]` | One step forward |
| `Ctrl+[` | One step back |
| `]` | To the front |
| `[` | To the back |

- They work while the canvas or the list has the focus, never in a text field. In the list, Delete, Ctrl+D
  and Tab do the same as on the canvas **(call)**.
- One step is one row of the list. At the front or the back nothing happens, and no undo step is made.
- They belong to the physical keys. In the Ukrainian layout Windows reports `х` and `ї` for them, so binding
  only `[` and `]` would not work there. Checked on 2026-12-25 with the layouts of the owner's PC.
- The buttons *Bring forward* and *Send back* stay, and their tooltips name the keys.

## Must stay true

- Comments above an element move with it; all other text of the file stays as it is.
- New texts are in `locales/en.yml`.

## Tests

- To the front and to the back, from every place; at the end no undo step is made.
- Dropping a row in every gap, up and down, gives the expected order, and one undo restores the file exactly.
- The list is the reverse of the theme's order, also after adding, duplicating, deleting and undo.
- A click selects a covered element. A selection on the canvas marks its row.
- The keys work on the canvas and in the list, and type a character in a text field.
- The keys are recognized under the names that the Ukrainian layout gives them.
- A kind that exists only in the test gets a proper row.

## Branch

`denys/feat/layer-list` starts at `7d01a80` of `theme-editor-window`, because the editor is not in `main`
yet. Its pull request comes after the editor's **(call)**.

## Left to the builder

How a row is drawn, the look of the line, the scrolling speed, and how the physical keys are bound.
