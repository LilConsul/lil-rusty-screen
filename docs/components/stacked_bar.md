# Stacked bar

![Stacked bar](images/stacked_bar.png)

Several sensors as parts of one whole, one after another. Use it to show what fills the memory. The rest up to `total`
has the color of `track`.

## Example

```toml
[[element]]
type = "stacked_bar"
parts = [
    { sensor = "memory/used", color = "#46a0ff" },
    { sensor = "memory/cache", color = "#3ecf8e" },
]
total = "memory/total"
at = [20, 20]
size = [280, 18]
gap = 2
radius = 4
track = "#222734"
```

## Parameters

| Parameter | Values | Default | Meaning |
|---|---|---|---|
| `parts` | 2 to 5 parts | required | In the order of the bar, each `{ sensor = "...", color = "..." }` |
| `total` | number or sensor id | `100` | The value of the whole bar. For sizes a sensor, such as `memory/total` |
| `at` | `[x, y]` | required | Top left corner, in pixels from the top left of the display |
| `size` | `[width, height]` | required | Size in pixels, before turning |
| `gap` | whole number up to 100 | `0` | Pixels between two parts |
| `radius` | number from 0 to 1000 | `0` | Rounding of the corners of each part |
| `track` | color | `"#00000000"` | Color of the rest |
| `direction` | `"right"`, `"left"`, `"up"`, `"down"` | `"right"` | From the first part to the last |
| `rotation` | number from -360 to 360 | `0` | Degrees clockwise around the center, see [rotation](common.md#rotation) |

## Looks

![Looks](images/stacked_bar-looks.png)

[Source](examples/stacked_bar-looks/theme.toml)

## Common mistakes

- **The first part fills the whole bar.** `total` is 100 by default, which is right only for percent.
- **The bar is empty.** The sensor in `total` has no value.
- **A part counts twice.** Parts are added up, so no sensor may contain another, as `memory/used` and `memory/total` do.
- **One part is a [bar](bar.md):**

```toml
# Error: `parts` must have at least 2 and at most 5 parts
[[element]]
type = "stacked_bar"
parts = [{ sensor = "memory/used", color = "#46a0ff" }]
total = "memory/total"
at = [20, 20]
size = [280, 18]
```
