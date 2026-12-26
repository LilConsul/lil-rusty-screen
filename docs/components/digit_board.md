# Digit board

![Digit board](images/digit_board.png)

A text on a board with a fixed number of places, like a digital clock or an old station board. Use it for a large number
that should not move when its digits change.

The text stands at the right end. A dot or a colon needs no place: it goes into the gap between two.

## Example

```toml
[[element]]
type = "digit_board"
text = "{cpu/load/total|0}"
at = [20, 20]
height = 80
color = "#46a0ff"
unlit = "#1b202c"
```

## Parameters

| Parameter | Values | Default | Meaning |
|---|---|---|---|
| `text` | text with `{sensor}` | required | The text. `{sensor}` becomes a value, see [values in a text](common.md#values-in-a-text) |
| `at` | `[x, y]` | required | Top left corner, in pixels from the top left of the display |
| `style` | `"segments"`, `"dots"`, `"flip"` | `"segments"` | Seven segments, a matrix of 5x7 dots, or cards that turn over |
| `cells` | whole number up to 12 | `3` | Number of places, at least 1 |
| `height` | number from 8 to 480 | required | Height in pixels. The width follows from it, `cells` and `gap` |
| `gap` | whole number up to 100 | `4` | Pixels between two places. It gets wider by itself if the text can have a dot or a colon |
| `tilt` | number from 0 to 15 | `0` | Degrees to the right. Only for `segments` |
| `color` | color | required | Color of the lit parts, or of the letters on cards |
| `unlit` | color | `"#00000000"` | Color of the parts that are off. Not for `flip` |
| `card` | color | `"#222734"` | Color of the cards. Only for `flip` |
| `font` | font file | `"segoeuib.ttf"` | Font of the cards, see [fonts](common.md#fonts). Only for `flip` |
| `rotation` | number from -360 to 360 | `0` | Degrees clockwise around the center, see [rotation](common.md#rotation) |

## Looks

![Styles](images/digit_board-styles.png)

[Source](examples/digit_board-styles/theme.toml)

What each style can show:

| Style | Characters |
|---|---|
| `segments` | `0` to `9`, `-`, `°`, `C`, `F` |
| `dots` | the same and `%` |
| `flip` | everything in its font |

Other characters leave their place empty.

## Common mistakes

- **It shows only dashes.** The text has more characters than `cells`. A part of a number would be a wrong number, so none
  of it is shown. For a load that reaches 100 use `cells = 3`.
- **A long text with a unit does not fit.** `{cpu/load/total}` is `72.0 %` with a space and a sign. Write
  `{cpu/load/total|0}`.
- **`%` is missing.** Seven segments cannot show it. Use `style = "dots"` or a [text](text.md) next to the board.
- **No places at all:**

```toml
# Error: `cells` must be at least 1
[[element]]
type = "digit_board"
text = "{cpu/load/total|0}"
at = [20, 20]
cells = 0
height = 80
color = "#46a0ff"
```
