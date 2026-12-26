# Ring

![Ring](images/ring.png)

A sensor's value along a circle or a part of it, with ticks if wanted. Use it for a gauge, with a [text](text.md) in the
middle.

Angles are in degrees clockwise from the top: 0 is up, 90 right, -90 left.

## Example

```toml
[[element]]
type = "ring"
sensor = "cpu/load/total"
at = [20, 20]
diameter = 120
thickness = 12
start = -135
end = 135
radius = 6
color = "#46a0ff"
track = "#222734"
```

## Parameters

| Parameter | Values | Default | Meaning |
|---|---|---|---|
| `sensor` | sensor id | required | What to show, see [sensors](common.md#sensors) |
| `at` | `[x, y]` | required | Top left corner of the square around the full circle |
| `diameter` | number from 1 to 4096 | required | Outer diameter in pixels |
| `thickness` | number above 0, up to 4096 | required | From the outer edge to the inner one, in pixels |
| `start` | number from -360 to 360 | `0` | Angle at which it is empty |
| `end` | number from -360 to 360 | `360` | Angle at which it is full. Less than `start` means that it fills counterclockwise |
| `radius` | number from 0 to 1000 | `0` | Rounding of the ends. Half of `thickness` makes them round |
| `range` | `[from, to]`, each a number or a sensor id | `[0, 100]` | The values at which it is empty and full, see [range](common.md#range) |
| `color` | color | required | Color of the filled part |
| `track` | color | `"#00000000"` | Color of the empty part |
| `ticks` | whole number up to 360 | `0` | Into how many parts ticks divide the arc. 0 means no ticks |
| `long_every` | whole number up to 360 | `0` | Every how many ticks one is twice as long. 0 means none |
| `tick_length` | number above 0, up to 1000 | `5` | Length in pixels |
| `tick_width` | number above 0, up to 100 | `1.5` | Width in pixels |
| `tick_gap` | number from -4096 to 4096 | `4` | From the inner edge of the ring to the ticks. Negative puts them on the ring |
| `tick_color` | color | `"#8a93a8"` | Color of the ticks |
| `trail` | `"off"`, `"rise"`, `"fall"`, `"both"` | `"off"` | Which sharp changes leave a [trail](common.md#trail) |
| `trail_rise_color` | color | `"#ff5a5a"` | Color of the trail after a rise |
| `trail_fall_color` | color | `"#ebeef5"` | Color of the trail after a fall |
| `trail_threshold` | number from 0 to 100 | `10` | The smallest change that leaves a trail, in percent of the range |
| `trail_delay` | number from 0 to 5 | `0.6` | Seconds until the trail starts to catch up |

## Looks

![Looks](images/ring-looks.png)

[Source](examples/ring-looks/theme.toml)

| Look | Settings |
|---|---|
| Full circle | nothing, as `start = 0` and `end = 360` |
| Gauge with ticks | `start = -135`, `end = 135`, `ticks = 10`, `long_every = 5` |
| Half circle | `start = -90`, `end = 90` |

## Common mistakes

- **`rotation` is unknown.** Turn a ring with `start` and `end`.
- **Something is in the wrong place under a half circle.** `at` and `diameter` always describe the full circle, also the
  part that is not drawn.
- **The arc has no length, or more than a circle:**

```toml
# Error: `start` and `end` must differ, by at most 360
[[element]]
type = "ring"
sensor = "cpu/load/total"
at = [20, 20]
diameter = 120
thickness = 12
start = -270
end = 270
color = "#46a0ff"
```
