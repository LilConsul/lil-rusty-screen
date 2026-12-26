# Bar

![Bar](images/bar.png)

A plain bar that fills with a sensor's value. Use it for loads and for how full something is. For rounded ends use
[segments](segments.md) with `count = 1` and `last = "partial"`.

## Example

```toml
[[element]]
type = "bar"
sensor = "cpu/load/total"
at = [20, 20]
size = [280, 18]
color = "#46a0ff"
track = "#222734"
```

## Parameters

| Parameter | Values | Default | Meaning |
|---|---|---|---|
| `sensor` | sensor id | required | What to show, see [sensors](common.md#sensors) |
| `at` | `[x, y]` | required | Top left corner, in pixels from the top left of the display |
| `size` | `[width, height]` | required | Size in pixels, before turning |
| `range` | `[from, to]`, each a number or a sensor id | `[0, 100]` | The values at which it is empty and full, see [range](common.md#range) |
| `color` | color | required | Color of the filled part |
| `track` | color | `"#00000000"` | Color of the empty part |
| `direction` | `"right"`, `"left"`, `"up"`, `"down"` | `"right"` | The way the filled part grows |
| `rotation` | number from -360 to 360 | `0` | Degrees clockwise around the center, see [rotation](common.md#rotation) |
| `trail` | `"off"`, `"rise"`, `"fall"`, `"both"` | `"off"` | Which sharp changes leave a [trail](common.md#trail) |
| `trail_rise_color` | color | `"#ff5a5a"` | Color of the trail after a rise |
| `trail_fall_color` | color | `"#ebeef5"` | Color of the trail after a fall |
| `trail_threshold` | number from 0 to 100 | `10` | The smallest change that leaves a trail, in percent of the range |
| `trail_delay` | number from 0 to 5 | `0.6` | Seconds until the trail starts to catch up |

## Looks

![Directions](images/bar-directions.png)

[Source](examples/bar-directions/theme.toml)

With `trail = "both"`, a moment after a sharp change:

![Trails](images/bar-trail.png)

[Source](examples/bar-trail/theme.toml)

## Common mistakes

- **The bar is always full.** The default range is for percent. A sensor in bytes needs its own, for example
  `range = [0, "memory/total"]` for `memory/used`.
- **The empty part is invisible.** `track` is transparent by default.
- **A standing bar fills to the right.** A tall `size` does not turn it. Add `direction = "up"`.
- **A side of zero pixels:**

```toml
# Error: `size` must not be zero
[[element]]
type = "bar"
sensor = "cpu/load/total"
at = [20, 20]
size = [280, 0]
color = "#46a0ff"
```
