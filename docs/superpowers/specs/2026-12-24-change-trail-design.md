# Change trail: design

Date: 2026-12-24. Project: lil-rusty-screen (`lrs-theme`, and what the theme editor needs to know).

Items marked **(call)** were decided by the author of this document, not by the owner, and are open
to correction.

## Why

A bar that jumps from 80 to 30 looks a moment later as if it had always been at 30. Fighting games solve this with a
trail: the lost piece of the health bar stays visible for a moment in another color. The owner tried a mockup of this
for sensors, approved it, and asked for everything to be a setting, the direction too.

## Goals

- The bar, the ring, the segments and the two-way bar can leave a trail after a sharp change, with the same settings.
- **Fall:** the filled part drops at once, the lost piece stays in the trail color, then shrinks to the new value.
- **Rise:** the gained piece appears at once in the trail color, then the normal color catches up.
- Small changes leave no trail.
- Off by default: existing themes give the same pictures at the same cost.

## Non-goals

- A trail in the stacked bar, which has many colors already, or for text.
- A trail with a color for each part of a longer history: there is one trail at a time.

## Approaches

1. **Two edges in the shared code for a value (`Meter`). Chosen.** A fast edge moves as today, a slow one waits and then
   follows with the same easing. The normal color reaches to the lower one, the trail lies between them. Every kind
   gets it at once and only draws a third color.
2. **An element of its own, drawn under a transparent meter.** Needs no change of the kinds, but two elements would have
   to be moved and resized together, and a rise needs the trail above the meter, not under it.
3. **Fading the piece out instead of moving the edge.** Every pixel of the piece would be sent in every frame. A
   moving edge sends each pixel once.

## In a theme

```toml
[[element]]
type = "bar"
sensor = "cpu/load/total"
at = [20, 20]
size = [280, 18]
color = "#46a0ff"
track = "#222734"
trail = "both"
```

The keys are the same in all four kinds, after their other ones:

| Key | Default | Meaning |
|---|---|---|
| `trail` | `"off"` | Which changes leave a trail: `"off"`, `"rise"`, `"fall"` or `"both"` |
| `trail_rise_color` | `"#ff5a5a"` | The gained piece **(call)**. For load and temperature a rise is the alarming one |
| `trail_fall_color` | `"#ebeef5"` | The lost piece **(call)** |
| `trail_threshold` | 10 | Percent of the range, from 0 to 100 **(call)**. A change of at least this much leaves a trail |
| `trail_delay` | 0.6 | Seconds, from 0 to 5 **(call)**, from the change until the slow edge starts |

- The threshold compares a value with the one before it, not with the animated edge.
- The slow edge needs the 0.4 s of every animation after the delay. With the default the trail is gone 1 s after the
  change, when most sensors have their next value.
- With a delay of 0 both edges move together, so there is nothing to see.
- Where the colors are translucent, the track shows through the trail as it does through the normal color.

## A new value while a trail is visible

No edge ever jumps: whatever comes, both go on from where they are **(call, all of this part)**.

| New value | What happens |
|---|---|
| Sharp, same direction | The fast edge goes on to the new value. If the slow one is still waiting, it keeps its time, and the trail grows. If it is already moving, it finishes its way to the value before and waits there for a new delay. So under a steady climb the normal color always keeps following |
| Sharp, other direction | The trail takes the color of the new direction and the edges swap their roles: after a rise from 20 to 80 and a fall to 50, the normal color goes from 20 to 50, and the piece up to 80 waits and shrinks |
| Sharp, but the edges have not come that far | A rise to a value below both edges still makes the filled part shorter on the screen. It counts as a small change |
| Small, or of a direction without a trail | Both edges get the new goal. A waiting slow edge keeps its time |

- If the fast edge comes back past the slow one, the trail is over.
- The first value after a start, and one that comes back after the sensor had none, leave no trail. A sensor that loses
  its value empties at once, as today, together with its trail.

## Drawing

- The trail is drawn as a longer filled part under the normal one. So its end has the same rounding, tilt or whole
  cells, and stays right however short the trail or the filled part is.
- In one pixel each color gets the share that it covers. So neither the track nor the trail shows through where they
  meet or at the outline, and translucent colors do not change when the trail ends.
- With `last = "whole"` a trail of segments consists of whole cells. Each half of a two-way bar has its own trail.
- An edge that rests reports nothing. While the fast edge moves only its strip is reported, then only that of the slow
  one, and the whole trail only when its color changes.

## In the scene

The scene knows only whether something moves, so it asks for frames also during the delay. They send nothing. The
carousel, which is being built at the same time, brings a way to wake the scene at a given time; the delay can use it
once both are merged **(call)**.

## For the editor

No new kinds of controls: a choice, two colors and two numbers, at the end of the panel.

## Tests

- **Edges:** rise and fall at chosen moments; each direction alone; the threshold; the first, a lost and a returned
  value; every row of the table above.
- **Always:** with random values, times and settings no edge jumps, every change of the picture is reported, and the
  trail is over one delay and one animation after the last value.
- **Colors:** no track between the filled part and its trail or at the outline, translucent colors keep their look.
- **Changes:** for all four kinds every changed pixel lies in the reported area, with all directions, rotation, tilt
  and rounding. No marks stay over a card.
- **Segments** have trails of whole cells, and the halves of a two-way bar do not disturb each other.
- **Delay:** the scene sends nothing while the slow edge waits.
- The tests that exist pass unchanged, apart from two messages that list all keys of a bar.

## Done when

- Pictures of a rise and a fall at several moments look right for each kind.
- The default theme and the looks of the earlier elements give the same pictures as before.
- `just check` passes.
