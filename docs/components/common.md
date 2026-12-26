# What all components share

[All components](README.md)

## A theme

A theme is a folder with a `theme.toml`, its pictures and its fonts. The file starts with settings of the theme, and then each
`[[element]]` is one component:

```toml
name = "My theme"
size = [320, 480]        # [480, 320] for a display on its side
background = "#0c0e14"   # or a picture as large as `size`: "background.png"
author = "You"           # this and what follows may be left out
description = "What it looks like and shows"
credits = "Picture: name, address, license"
version = "1.0"

[[element]]
type = "text"
text = "CPU"
at = [20, 60]
font = "segoeuib.ttf"
font_size = 26
color = "#ebeef5"

[[element]]
type = "bar"
sensor = "cpu/load/total"
at = [20, 80]
size = [280, 18]
color = "#46a0ff"
```

`author`, `description`, `credits` and `version` are texts for people. The editor shows them on the page *Themes*.

`type` says which component it is. The other parameters are on its page; those without a default are required. A mistake
is reported with its line, and an unknown parameter is a mistake too.

Elements are drawn in the order of the file: later ones lie on top.

## Position and size

Everything is in pixels. `[0, 0]` is the top left corner of the display, `x` grows to the right and `y` down. `at` is the
top left corner of a component, except for a [text](text.md), where it is on the baseline. Positions may be negative, and
what is outside the display is cut off.

The monitor moves the whole picture by a few pixels from time to time, so that it leaves fewer traces. Keep about
4 pixels free at the edges, or something may be cut off for a while.

## Colors

`"#rrggbb"`, or `"#rrggbbaa"` with the opacity at the end: `ff` is opaque, `80` half transparent and `00` invisible. There
are no color names.

## Sensors

A sensor id has a group and a name: `cpu/load/total`, `gpu0/temp/core`, `memory/used`. They depend on the computer. This
prints all of yours:

```powershell
cargo run -- --list
```

Without its group an id does not load:

```toml
# Error: "load" is not a sensor id of the form <group>/<sensor>
[[element]]
type = "bar"
sensor = "load"
at = [20, 20]
size = [280, 18]
color = "#46a0ff"
```

An id that is well formed but does not exist is no mistake, as another computer may have it. A text then shows `--`, and a
bar or a ring stays empty.

## Values in a text

In a [text](text.md) and on a [digit board](digit_board.md) `{...}` becomes a value:

| Written | Shown | |
|---|---|---|
| `{cpu/load/total}` | `72.0 %` | with its unit |
| `{cpu/load/total\|0}` | `72` | only the number, with 0 to 9 decimals |
| `{memory/used}` | `9.9 GB` | the unit that fits |
| `{memory/used\|gb.1}` | `9.9` | in `kb`, `mb`, `gb` or `tb`, each 1024 of the one before |
| `{system/uptime}` | `1d 02:03:04` | |
| `{{` and `}}` | `{` and `}` | the braces themselves |

(In the file the `|` has no backslash.) A sensor without a value gives `--`.

```toml
# Error: unknown format "%.1": expected 0 to 9 decimals, as in `1` or `gb.1`
[[element]]
type = "text"
text = "{cpu/load/total|%.1}"
at = [20, 60]
font = "segoeuib.ttf"
font_size = 26
color = "#ebeef5"
```

## Range

`range = [from, to]` gives the values at which a bar, a ring or segments are empty and full. The default `[0, 100]` is
right for percent. Values outside are shown as empty or full.

Each end is a number or a sensor. `[0, "memory/total"]` always fits the computer:

```toml
[[element]]
type = "bar"
sensor = "memory/used"
range = [0, "memory/total"]
at = [20, 20]
size = [280, 18]
color = "#46a0ff"
```

The first value must be the lower one, or nothing is filled. To fill the other way use `direction`, or `start` and `end`
of a ring. Sizes are in bytes, throughput in bytes per second, clocks in MHz and temperatures in °C.

## Trail

With a trail, a sharp change of a value stays visible for a moment in another color. [Bar](bar.md), [ring](ring.md),
[segments](segments.md) and [two-way bar](two_way_bar.md) have it.

![Trails](images/bar-trail.png)

`trail` chooses the changes: `"rise"`, `"fall"` or `"both"`. A change smaller than `trail_threshold` percent of the range
leaves none. After `trail_delay` seconds the trail catches up.

## Rotation

`rotation` turns a component clockwise by degrees, from -360 to 360. It turns around the center of `at` and `size`, a text
around `at`. A ring and a carousel cannot be turned.

![Rotation by 0, 30 and -90 degrees](images/rotation.png)

[Source](examples/rotation/theme.toml)

## Fonts

`font` is the name of a font file, not of a font: `"segoeuib.ttf"`, not `"Segoe UI Bold"`. The theme's folder comes first,
then the fonts of Windows (`C:\Windows\Fonts`). Put a font that not every Windows has into the theme's folder.

```toml
# Error: file "Segoe UI Bold" not found
[[element]]
type = "text"
text = "CPU"
at = [20, 60]
font = "Segoe UI Bold"
font_size = 26
color = "#ebeef5"
```
