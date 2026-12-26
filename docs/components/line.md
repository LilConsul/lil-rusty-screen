# Line

![Line](images/line.png)

A straight line with round ends, from one corner of its box to the opposite one. Use it to separate parts of a theme.

## Example

```toml
[[element]]
type = "line"
at = [20, 20]
size = [280, 2]
color = "#828ca0"
```

## Parameters

| Parameter | Values | Default | Meaning |
|---|---|---|---|
| `at` | `[x, y]` | required | Top left corner of the box around the line |
| `size` | `[width, height]` | required | Size of the box. Flat for a horizontal line, narrow for a vertical one |
| `color` | color | required | Color, see [colors](common.md#colors) |
| `thickness` | number above 0, up to 100 | `2` | Pixels, but never more than the shorter side of `size` |
| `direction` | `"down"`, `"up"` | `"down"` | From the left end to the right one: `down` or `up` |
| `rotation` | number from -360 to 360 | `0` | Degrees clockwise around the center, see [rotation](common.md#rotation) |

## Looks

![Looks](images/line-looks.png)

[Source](examples/line-looks/theme.toml)

## Common mistakes

- **A horizontal line stays thin.** The box limits it. For 6 pixels write `thickness = 6` and also `size = [280, 6]`.
- **A line that should be horizontal is slanted.** It joins the corners of its box, so the height of the box must be
  equal to `thickness`.
- **There are no two points.** Use `at` and `size`: from `(20, 30)` to `(120, 80)` is `at = [20, 30]` and
  `size = [100, 50]`.
- **A height of zero:**

```toml
# Error: `size` must not be zero
[[element]]
type = "line"
at = [20, 20]
size = [280, 0]
color = "#828ca0"
```
