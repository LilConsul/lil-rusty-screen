# Ellipse

![Ellipse](images/ellipse.png)

An ellipse, or a circle if both sides of `size` are equal. Use it for dots, badges and the middle of a [ring](ring.md).

## Example

```toml
[[element]]
type = "ellipse"
at = [20, 20]
size = [140, 90]
color = "#46a0ff"
```

## Parameters

| Parameter | Values | Default | Meaning |
|---|---|---|---|
| `at` | `[x, y]` | required | Top left corner, in pixels from the top left of the display |
| `size` | `[width, height]` | required | Size in pixels, before turning |
| `color` | color | required | Color of the inside, see [colors](common.md#colors) |
| `border` | color | `"#00000000"` | Color of the border, which lies inside the shape. Transparent means no border |
| `border_width` | number above 0, up to 100 | `2` | Thickness of the border in pixels. Shows only with a `border` color |
| `rotation` | number from -360 to 360 | `0` | Degrees clockwise around the center, see [rotation](common.md#rotation) |

## Looks

![Looks](images/ellipse-looks.png)

[Source](examples/ellipse-looks/theme.toml)

## Common mistakes

- **It is not in the place of its center.** `at` is the top left corner of the box around it. For a circle around
  `(160, 100)` with a diameter of 40, write `at = [140, 80]`.
- **A circle that shows a value** is a [ring](ring.md).
- **A radius instead of a size:**

```toml
# Error: unknown field `radius`, expected one of `at`, `size`, `color`, `border`, `border_width`, `rotation`
[[element]]
type = "ellipse"
at = [20, 20]
size = [40, 40]
radius = 20
color = "#46a0ff"
```
