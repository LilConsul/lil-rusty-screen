# Rectangle

![Rectangle](images/rectangle.png)

A box with sharp or rounded corners. Use it as a card behind other elements, or as a frame.

## Example

```toml
[[element]]
type = "rectangle"
at = [20, 20]
size = [200, 90]
color = "#222734"
radius = 12
```

## Parameters

| Parameter | Values | Default | Meaning |
|---|---|---|---|
| `at` | `[x, y]` | required | Top left corner, in pixels from the top left of the display |
| `size` | `[width, height]` | required | Size in pixels, before turning |
| `color` | color | required | Color of the inside, see [colors](common.md#colors) |
| `radius` | number from 0 to 1000, or four of them | `0` | Rounding of the corners, one number or `[top left, top right, bottom right, bottom left]` |
| `border` | color | `"#00000000"` | Color of the border, which lies inside the shape. Transparent means no border |
| `border_width` | number above 0, up to 100 | `2` | Thickness of the border in pixels. Shows only with a `border` color |
| `rotation` | number from -360 to 360 | `0` | Degrees clockwise around the center, see [rotation](common.md#rotation) |

## Looks

![Looks](images/rectangle-looks.png)

[Source](examples/rectangle-looks/theme.toml)

| Look | Settings |
|---|---|
| Only a border | `color = "#00000000"` and a `border` |
| Pill | `radius` of half the height or more: it is reduced to what fits |
| Half transparent | a color with two more digits: `"#ffa04680"` |

## Common mistakes

- **It covers the other elements.** Later elements are drawn on top, so a card goes before what lies on it.
- **`border_width` does nothing.** `border` is transparent by default. Set its color too.
- **A color by name:**

```toml
# Error: bad color "red": expected #rrggbb or #rrggbbaa
[[element]]
type = "rectangle"
at = [20, 20]
size = [200, 90]
color = "red"
```
