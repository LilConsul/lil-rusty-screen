# Text

![Text](images/text.png)

One line of text, with or without sensor values. Use it for names, numbers and units.

`{cpu/load/total}` puts a value into the text, with its unit. `{cpu/load/total|0}` puts only the number, here without
decimals. All forms are in [values in a text](common.md#values-in-a-text).

## Example

```toml
[[element]]
type = "text"
text = "CPU {cpu/load/total|0}%"
at = [20, 60]
font = "segoeuib.ttf"
font_size = 40
color = "#ebeef5"
```

## Parameters

| Parameter | Values | Default | Meaning |
|---|---|---|---|
| `text` | text with `{sensor}` | required | The text. `{sensor}` becomes a value |
| `at` | `[x, y]` | required | A point on the **baseline**, the line that letters stand on. Which point of the text it is depends on `align` |
| `align` | `"left"`, `"center"`, `"right"` | `"left"` | Which part of the text is at `at`: its left end, center or right end |
| `font` | font file | required | A file name, see [fonts](common.md#fonts) |
| `font_size` | number above 0, up to 1000 | required | Pixels per em. Digits are about 0.7 of it high |
| `color` | color | required | Color, see [colors](common.md#colors) |
| `rotation` | number from -360 to 360 | `0` | Degrees clockwise around `at` |

## Looks

![Alignment](images/text-align.png)

[Source](examples/text-align/theme.toml)

The line marks the `x` of `at`, which is the same for all three.

## Common mistakes

- **The text is cut off at the top of the display.** `at` is the baseline, not the top left corner. With `font_size = 40`
  the text needs a `y` of about 40.
- **A number jumps when it gets another digit.** Use `align = "right"`, so that it grows to the left.
- **`72.0 %%` instead of `72%`.** Without a format the value brings its own unit. Write `{cpu/load/total|0}%` or
  `{cpu/load/total}`, but not `{cpu/load/total}%`.
- **It shows `--`.** The sensor has no value now, or there is no sensor with this id.
- **`font` is missing.** It has no default:

```toml
# Error: missing field `font`
[[element]]
type = "text"
text = "CPU"
at = [20, 60]
font_size = 26
color = "#ebeef5"
```
