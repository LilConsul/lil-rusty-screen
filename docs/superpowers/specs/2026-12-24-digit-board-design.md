# Digit board: design

Date: 2026-12-24. Project: lil-rusty-screen (`lrs-theme`, and what the theme editor needs to know).

Items marked **(call)** were decided by the author of this document, not by the owner, and are open
to correction.

## Why

Numbers in a font look like any other program. The owner picked a digit board from a palette of ideas for the
editor and saw it in three styles: seven-segment digits, a dot matrix, and flip cards as in old station boards.

## Goals

- A new element, `digit_board`, that shows a text of a template in one of these styles.
- The owner's settings: style, height of the digits, gap between them, tilt for seven segments, colors, and whether
  unlit parts are visible.
- On flip cards a digit that changes turns over with an animation.
- A colon works, for clocks later.
- Existing themes look the same as before.

## Non-goals

- A sensor for the time.
- Letters in the first two styles, apart from the units C and F.
- Cards that run through all digits in between, as real station boards do.
- The editor's window.

## Approaches

1. **One element with a style. Chosen: the owner saw it as one block.** Text, places, height, gap and colors
   mean the same in every style.
2. **Three elements.** Every panel would show only settings that matter, but switching the look would mean
   making the element again.
3. **Special fonts for the text element.** Needs no code for digits, but gives neither unlit parts nor cards nor a
   fixed size, and the fonts would have to be shipped.

## In a theme

```toml
[[element]]
type = "digit_board"
text = "{cpu/load/total|0}"
at = [20, 20]
cells = 3
style = "segments"
height = 60
tilt = 8
color = "#46a0ff"
unlit = "#1b202c"
```

| Key | Default | Meaning |
|---|---|---|
| `text` | required | A template, as for a text |
| `at`, `rotation` | required, 0 | The top left corner, and degrees around the center |
| `style` | `"segments"` | `"segments"`, `"dots"` or `"flip"` |
| `cells` | 3 | Number of places, a whole number from 1 to 12 |
| `height` | required | Pixels from 8 to 480, rounded to a whole one. All other measures follow from it |
| `gap` | 4 | Pixels between two places, a whole number from 0 to 100 |
| `tilt` | 0 | Degrees from 0 to 15 to the right. Only seen with `"segments"` |
| `color` | required | Lit parts, or the characters on cards |
| `unlit` | transparent | Unlit parts of `"segments"` and `"dots"` |
| `card` | `"#222734"` | Background of a card, only for `"flip"` **(call: visible by default)** |
| `font` | `"segoeuib.ttf"` | Only for `"flip"`, found like the font of a text. It has a default, because the other styles need none **(call)** |

A new element in the editor shows `{cpu/load/total|0}` with a height of 60 and dark unlit parts **(call)**. It has no
percent sign, because seven segments cannot show one.

## Places

- The text is right-aligned. **The size of the board never depends on the values.**
- **A dot or a colon takes no place** **(call)**: it stands in the gap after its digit, as on real displays. A narrow
  place of its own would move the digits, or the size, whenever a dot comes or goes.
- If the template can give a dot or a colon, the gaps are at least as wide as one needs, even with `gap = 0`
  **(call)**. A decimal point that is too small to see would be a wrong number. "Can give" is known when the theme
  loads: a literal with one, a number with decimals, or a readable value, such as `{memory/used}`.
- A dot or colon without a character on one side gets an empty place there: `.5` and `5.` take two places **(call)**.
- **A text that is too long shows a dash in every place**, never a part of a number.
- Without a value the text is that of a text element: `--`.

| Style | Characters besides digits, minus and space |
|---|---|
| `segments` | `°`, `C`, `F` |
| `dots` | `%`, `°`, `C`, `F` |
| `flip` | Everything the font has **(call)**. A wide one is squeezed to fit its card |

Any other character is an empty place.

## Drawing

- **Segments:** six-sided bars with pointed ends and a small gap between them. The thickness is a whole number of
  pixels, and without a tilt or rotation straight edges lie on whole pixels.
- **Dots:** round, 5 by 7.
- **Cards:** rounded corners and a darker line across the middle. Digits of every font get the same height.
- The board gets wider by the lean of tilted digits, so that nothing leaves its box.
- **Rotation works for all styles:** a character on a card is kept as a picture of its coverage, which can be read at
  any point.

## Changes

- `segments` and `dots` switch at once.
- **A card turns in the usual `ANIMATION` time:** the upper half folds down to the middle, then the new lower half
  comes down from there. Cards whose character stays do not move.
- **A new value during a turn** replaces the character that is coming, and the turn ends on time **(call)**. A second
  turn after the first would lag behind.
- Only the box around the places that changed is reported, and during a turn only the rows that the falling half
  passes.

## For the editor

No new kinds of controls or roles. `height` is resized like a font size: one number, one handle.

## Tests

- **Text to places:** alignment, dots and colons, too long, no value.
- **Characters:** the ten digits differ from each other in every style; unknown ones are empty.
- **Size:** the same for every value; whole-pixel edges; gaps wide enough for a dot.
- **Changes:** every pixel that changes lies in the reported area, for each step of a turn; unchanged cards are not
  reported; a value that changes during a turn ends right; no marks stay behind.
- **Parts equal the whole**, rotated ones too, and extreme sizes and positions do not panic.
- **Messages** for a count of 0 and for numbers outside their limits.

## Done when

- A theme with all three styles, large and 16 pixels high, is readable in `--preview`.
- The default theme gives the same picture as before.
- `just check` passes.

## Left to the builder

Names in the code, exact proportions, and how a card is drawn while it turns.
