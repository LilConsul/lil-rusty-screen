# Two-way bar

![Two-way bar](images/two_way_bar.png)

Two sensors in the two halves of one bar. Use it for pairs, such as download and upload, or CPU and GPU.

The *start* is the left half, or the lower one if the bar is vertical.

## Example

```toml
[[element]]
type = "two_way_bar"
start_sensor = "cpu/load/total"
end_sensor = "gpu0/load/total"
at = [20, 20]
size = [280, 18]
gap = 6
radius = 3
start_color = "#46a0ff"
end_color = "#ffa046"
track = "#222734"
```

## Parameters

| Parameter | Values | Default | Meaning |
|---|---|---|---|
| `start_sensor` | sensor id | required | Sensor of the left or lower half, see [sensors](common.md#sensors) |
| `end_sensor` | sensor id | required | Sensor of the right or upper half |
| `at` | `[x, y]` | required | Top left corner, in pixels from the top left of the display |
| `size` | `[width, height]` | required | Size of both halves together, before turning |
| `gap` | whole number up to 100 | `0` | Pixels between the halves |
| `radius` | number from 0 to 1000 | `0` | Rounding of the corners |
| `scale` | `"own"`, `"shared"` | `"own"` | `own` uses both ranges, `shared` uses `start_range` for both halves |
| `start_range` | `[from, to]`, each a number or a sensor id | `[0, 100]` | [Range](common.md#range) of the start sensor |
| `end_range` | `[from, to]`, each a number or a sensor id | `[0, 100]` | [Range](common.md#range) of the end sensor. Unused with `scale = "shared"` |
| `start_color` | color | required | Color of the start half |
| `end_color` | color | required | Color of the end half |
| `track` | color | `"#00000000"` | Color of the empty part |
| `direction` | `"horizontal"`, `"vertical"` | `"horizontal"` | How the bar lies |
| `grow` | `"out"`, `"in"` | `"out"` | `out` fills from the middle, `in` from the outer ends |
| `rotation` | number from -360 to 360 | `0` | Degrees clockwise around the center, see [rotation](common.md#rotation) |
| `trail` | `"off"`, `"rise"`, `"fall"`, `"both"` | `"off"` | Which sharp changes leave a [trail](common.md#trail) |
| `trail_rise_color` | color | `"#ff5a5a"` | Color of the trail after a rise |
| `trail_fall_color` | color | `"#ebeef5"` | Color of the trail after a fall |
| `trail_threshold` | number from 0 to 100 | `10` | The smallest change that leaves a trail, in percent of the range |
| `trail_delay` | number from 0 to 5 | `0.6` | Seconds until the trail starts to catch up |

## Looks

![Looks](images/two_way_bar-looks.png)

[Source](examples/two_way_bar-looks/theme.toml)

## Common mistakes

- **Both halves of a network bar are always full.** Its sensors give bytes per second, and the default range is for
  percent. For 100 Mbit/s write `start_range = [0, 12500000]` and `scale = "shared"`.
- **The halves cannot be compared.** With `scale = "own"` each has its own range. Use `shared` if both sensors measure the
  same thing.
- **A direction of a plain bar:**

```toml
# Error: unknown variant `up`, expected `horizontal` or `vertical` in `direction`
[[element]]
type = "two_way_bar"
start_sensor = "cpu/load/total"
end_sensor = "gpu0/load/total"
at = [20, 20]
size = [18, 200]
start_color = "#46a0ff"
end_color = "#ffa046"
direction = "up"
```
