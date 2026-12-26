# Triangle

![Triangle](images/triangle.png)

A triangle with two equal sides that fills its box. Use it for arrows and marks.

## Example

```toml
[[element]]
type = "triangle"
at = [20, 20]
size = [100, 86]
color = "#46a0ff"
```

## Parameters

| Parameter | Values | Default | Meaning |
|---|---|---|---|
| `at` | `[x, y]` | required | Top left corner, in pixels from the top left of the display |
| `size` | `[width, height]` | required | Size in pixels, before turning |
| `color` | color | required | Color of the inside, see [colors](common.md#colors) |
| `direction` | `"up"`, `"right"`, `"down"`, `"left"` | `"up"` | Where the tip points |
| `radius` | number from 0 to 1000 | `0` | Rounding of the corners, reduced to what fits |
| `border` | color | `"#00000000"` | Color of the border, which lies inside the shape. Transparent means no border |
| `border_width` | number above 0, up to 100 | `2` | Thickness of the border in pixels. Shows only with a `border` color |
| `rotation` | number from -360 to 360 | `0` | Degrees clockwise around the center of the box. For quarter turns use `direction` |

## Looks

![Looks](images/triangle-looks.png)

[Source](examples/triangle-looks/theme.toml)

## Common mistakes

- **The sides are not equal.** For three equal sides the height is 0.87 of the width: `size = [100, 87]`.
- **`size` seems swapped.** It is the box on the display: for `left` and `right` the base is as long as the height.
- **A direction that does not exist:**

```toml
# Error: unknown variant `north`, expected one of `up`, `right`, `down`, `left` in `direction`
[[element]]
type = "triangle"
at = [20, 20]
size = [100, 86]
color = "#46a0ff"
direction = "north"
```
