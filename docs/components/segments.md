# Segments

![Segments](images/segments.png)

A bar made of separate cells. Use it where a [bar](bar.md) looks too plain, or for a rounded bar.

## Example

```toml
[[element]]
type = "segments"
sensor = "cpu/load/total"
at = [20, 20]
size = [280, 18]
radius = 2
color = "#46a0ff"
track = "#222734"
```

## Parameters

| Parameter | Values | Default | Meaning |
|---|---|---|---|
| `sensor` | sensor id | required | What to show, see [sensors](common.md#sensors) |
| `at` | `[x, y]` | required | Top left corner, in pixels from the top left of the display |
| `size` | `[width, height]` | required | Size of all cells together, before turning |
| `count` | whole number up to 100 | `10` | Number of cells, at least 1 |
| `gap` | whole number up to 100 | `4` | Pixels between two cells |
| `radius` | number from 0 to 1000 | `0` | Rounding of the corners of a cell |
| `tilt` | number from -45 to 45 | `0` | Degrees by which the cells lean |
| `last` | `"whole"`, `"partial"` | `"whole"` | `whole` lights only whole cells, `partial` also a part of the last one |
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

![Looks](images/segments-looks.png)

[Source](examples/segments-looks/theme.toml)

A bar with rounded ends is a single cell that fills in part. The edge of the filled part stays straight:

```toml
[[element]]
type = "segments"
sensor = "cpu/load/total"
at = [20, 20]
size = [280, 18]
count = 1
last = "partial"
radius = 9
color = "#46a0ff"
track = "#222734"
```

## Common mistakes

- **It moves in jumps.** That is `last = "whole"`: with 10 cells one is 10 % of the range. Use more cells or
  `last = "partial"`.
- **Some cells are a pixel longer than others.** They end on whole pixels. Choose a length of
  `count * cell + (count - 1) * gap` pixels. For round dots a cell must be as long as it is thick, and `radius` half of that.
- **No cells:**

```toml
# Error: `count` must be at least 1
[[element]]
type = "segments"
sensor = "cpu/load/total"
at = [20, 20]
size = [280, 18]
count = 0
color = "#46a0ff"
```
