# Themes on the display: design

Date: 2026-12-24. Project: lil-rusty-screen (`lrs-sensors`, `lrs-lcd`, binary `lil-rusty-screen`).

Items marked **(call)** were decided by the author of this document, not by the owner, and are open
to correction.

## Why

Sensors work, but only print to the console. The owner wants them on a Turing Smart Screen 3.5",
described by a theme file, with a background process so light that nobody notices it. This is a
rewrite of the idea of turing-smart-screen-python, not a port.

## Goals

- A theme file describes the picture; the program draws it with live sensor values.
- Bars glide to a new value for a fraction of a second, then the program sleeps again.
- Only pixels that changed go to the display.
- Sensors with different intervals update independently: a new value redraws only its elements.
- Another display model is one more driver. Themes and drawing do not know the protocol.
- With a theme, only the collectors it uses are started: no thread, no reads, no memory for the rest.
- Room for a music visualizer later, without changing the structure.

## Non-goals (this round)

- Turning the screen off while Windows sleeps. The owner wants it, with a switch, and moved it to a
  later round; see "Screen off during sleep".
- Drivers other than revision A.
- Music capture and a spectrum element. Gauges, line graphs, clock and date elements.
- A theme editor, reloading a theme while running, and importing Python themes.
- A built-in mode that cycles colors against image retention; a separate small tool does it for now.
- Tray icon, start with Windows, running without a console window.
- Reading only the needed sensors inside one collector. Whole collectors are switched on or off.

## Anti-goals (a failure even if it works)

- Constant redrawing or polling while nothing changes.
- A picture that lags behind the values because old frames are queued.
- A crash because the display is unplugged, busy or hung.
- Each element computing by itself what to erase and what to send.

## What was measured

On the owner's display (revision A, USB `1A86:5722`), with throwaway programs, 2026-12-24:

| Measurement | Result |
|---|---|
| Speed | about 12 µs per pixel, 163 KB/s |
| Full frame, 320×480 | 1.92 s |
| Extra cost of one small rectangle | about 0.13 ms, the same as 11 pixels |
| Budget at 30 frames/s | about 2700 pixels per frame |
| Baud rate, 115200 or 2000000 | no difference |
| Three sensors with gliding bars | 29 to 30 frames/s, 4 to 10 KB/s |
| 20 spectrum bars, merged into large rectangles | 6 frames/s |
| 20 spectrum bars, exact changes only | 14 frames/s |

Two consequences:

1. **The 6-byte command must be a separate write from the pixels.** When both were sent in one
   write, every second rectangle often finished three times faster than possible, and the display
   later hung until it was unplugged. With separate writes, 5195 small rectangles and two spectrum
   runs passed. The display had also been replugged in between, so the cause is very likely but not
   proven.
2. **Exact changes matter.** The way rectangles are merged more than doubled the frame rate.

## Approaches considered

1. **Frame in memory.** Elements draw into a common picture; the program compares it with what the
   display already shows and sends the difference. Overlap, transparency and backgrounds work for
   every element at no extra effort. Cost: copies of the frame in memory. **Chosen by the owner.**
2. **Elements send their own changes.** Slightly less memory, but every element must work out what to
   erase, and overlap and transparency become hard.
3. **HTML themes in an embedded browser.** Rejected: far too much memory for a background process.

## Structure

```text
lrs-sensors ──values──> lrs-theme ──changed rectangles──> lrs-lcd ──> USB
                    (elements, drawing, diff)         (driver per model)
             the binary owns the loop that connects them
```

- `lrs-theme` (new crate): theme file, elements, drawing and comparison. No Windows code and no
  knowledge of protocols.
- `lrs-lcd`: a `Display` trait, the revision A driver, port detection and the serial port. No
  knowledge of themes.
- `lil-rusty-screen`: arguments, the main loop, reconnecting.

## Theme file

A theme is a folder with `theme.toml` and its images and fonts. TOML **(call)**: easy to write by
hand and strict about types.

```toml
name = "Default"
size = [320, 480]            # wider than tall means landscape
background = "#0c0e14"       # or an image: "background.png"

[[element]]
type = "text"
text = "CPU"
at = [20, 112]
font = "segoeuib.ttf"
font_size = 26
color = "#828ca0"

[[element]]
type = "text"
text = "{cpu/load/total|0}%"
at = [300, 114]
align = "right"
font = "segoeuib.ttf"
font_size = 40
color = "#ebeef5"

[[element]]
type = "bar"
sensor = "cpu/load/total"
at = [20, 130]
size = [280, 18]
range = [0, 100]
color = "#46a0ff"
track = "#222734"
```

- **Elements this round:** `text`, `bar` and `image` **(call)**. A bar fills from the left; optional
  `direction = "right" | "left" | "up" | "down"`.
- **Order:** elements are drawn in file order, later ones on top.
- **Text position:** `at` is the baseline and the `left`, `center` or `right` edge given by `align`.
- **Colors:** `#rrggbb` or `#rrggbbaa`.
- **Sensors** use the full id, `<group>/<sensor>`. In text, `{id}` prints the value with a readable
  unit, the way the console does (that formatting moves from the binary into `lrs-theme`);
  `{id|1}` prints the bare number with that many decimals; `{id|gb.1}` also converts bytes (`kb`, `mb`, `gb`, `tb`, powers of 1024). The separator is `|`
  because ids may contain `:`. `{{` and `}}` print braces.
- **A bar's upper limit** may be a sensor: `range = [0, "memory/total"]`.
- **No value:** text shows `--`, a bar is empty. An id missing from the catalog after warm-up also
  gives one warning on the console; it is not an error, because devices come and go.
- **Fonts and images** are looked up in the theme folder. A font not found there is looked up in the
  Windows fonts folder, so the project ships no fonts **(call)**. Paths that leave the theme folder
  are rejected.
- **Errors:** an unknown key, bad color or missing file stops the start with the file, line where
  known, and reason.
- A theme whose `size` does not match the display, in either orientation, is an error. Scaling is out
  of scope.

The repository gets one theme, `themes/default/`, close to the demo the owner saw: CPU, GPU and RAM,
each with a large percentage, a bar and a line of details. The catalog has no RAM percentage today, so
the memory collector gets a new sensor, `memory/load`.

## Drawing

The renderer keeps two frames:

- **static**: background and elements that never change, drawn once;
- **shown**: what the display has now, or "unknown" before the first frame and after a reconnect.

When an element changes, its old and new bounds become dirty. For each dirty area the renderer
copies the static layer into a small scratch buffer, draws the elements that touch the area, and
compares the result with **shown** in the display's own color format, so changes the display cannot
show are not sent. The differing pixels become rectangles.

**Merging rectangles.** Two rectangles are joined only when that is not slower: when the area of the
joined rectangle is at most the sum of both areas plus the display's cost of one command, in pixels.
The driver supplies that cost: 11 for revision A. The search must stay cheap; the exact algorithm is
the builder's choice.

**Animation.** Only bars animate. A bar moves from where it is now to the new value in 400 ms and
slows down at the end; a value arriving on the way redirects it from its current position. Numbers
change at once. The position is computed from the clock, never from a frame count.

**Dependencies (call).** Rectangles are filled by our own code. Glyphs come from a rasterizer that
reads outlines on demand (such as `ab_glyph`), since one that prepares the whole font up front
costs memory on large Windows fonts. Images are PNG only. An anti-aliased path library is
considered when gauges are added.

## Main loop

One thread draws and sends. It sleeps until one of these happens:

- a collector publishes values;
- the next animation frame is due, about 30 per second (30 ms between frames, two Windows timer ticks);
- a reconnect attempt is due;
- the program is asked to stop.

On waking it reads the **latest** values, updates elements, draws and sends. Sending blocks until the
display accepts the data, and the next frame starts from the current state. A slow display therefore
lowers the frame rate, and intermediate frames are never queued. A large area is sent in strips of at
most about 0.1 s each (320×20 on revision A), and the loop checks for a stop request between them.

**Change in `lrs-sensors`.** Today a reader can only poll `snapshot()`. `Sensors` gets a way to wait
for a publication with a timeout, and for another thread to interrupt that wait. Publishing values
equal to the previous ones does not wake anyone.

**Only the needed collectors.** Requested by the owner. Each collector can tell from a sensor id
whether it may provide it, before touching any hardware (`cpu/...`, `disk:.../...`). With `--theme`,
the program starts only those the theme mentions. The console modes still start all of them.

Measured on 2026-12-24 with every collector running and the console table: 10.2 MB of private memory
and about 1.2% of one core. With simulated sensors: 1.6 MB and 0.15%. Almost all of the cost is
therefore the sensors. By CPU time, `processes`, `network`, `disk-io` and `volume`, which the default
theme does not use, take about 40% of what the collectors spend.

**Music later.** It becomes an ordinary collector with a short interval that publishes a series
(`Kind::Spectrum` already exists), plus a `spectrum` element. In silence values stop changing and
drawing stops.

## Display drivers

The `Display` trait covers: size, color format, how it is updated, orientation, brightness, screen on
and off, and drawing a rectangle of pixels. "How it is updated" is one of:

- **rectangles**, with the cost of one command in pixels;
- **full frame only**, where the renderer passes the whole frame when anything changed.

This was checked against the drivers of the Python project, so that the trait fits them:

| Display | Update | Colors | Note |
|---|---|---|---|
| Turing 3.5" (A) | rectangles | RGB565, little-endian | this round |
| Xuanfang (B) | rectangles | RGB565, big-endian | Python waits 50 ms after each one: very high command cost |
| Turing 2.1" to 8.8" (C) | full frame, then line updates | 24 or 32 bits | rotation in software |
| Kipye (D) | rectangles | RGB565, big-endian | landscape rotation in software |
| WeAct | rectangles | RGB565, little-endian | |
| Turing USB models | full frame only | PNG, or JPEG when too large | not a serial port |

**Adding a display** means one driver and one entry in the list of models in `lrs-lcd`: its name, size,
how to find it and how to open it. The program goes through that list and never names a model itself.

Drawing therefore uses 8 bits per color, and the driver converts. Software rotation belongs to the
driver.

**Revision A specifics**

- Find the port by serial number `USB35INCHIPSV2`, else by VID/PID. `--port` overrides it.
- 115200 baud, RTS/CTS flow control.
- Command and pixels are separate writes, and a test checks the write boundaries.
- Orientation is a 16-byte command that includes the size. Brightness is inverted: 0 is brightest.
- Never send `Reset`: it makes the port disappear, and is not needed.
- `encode_command` and the RGB565 conversion in `lrs-lcd` stay.

The serial port uses the Windows API directly **(call)**, following the project rule on dependencies.
The driver writes to anything that implements `io::Write`, so tests need no hardware.

## Failures

| Situation | Behavior |
|---|---|
| Display not found, unplugged, or the PC slept | One message; retry every 2 s; then orientation, brightness and a full frame again |
| Port used by another program | The same, and the message says another monitor may be running |
| Display stops accepting data (no progress for 5 s) | Close the port and say to unplug the display and plug it in again; keep retrying |
| Ctrl+C or console closed | Finish the current rectangle, turn the screen off, exit |

Turning the screen off on exit **(call)** avoids old numbers that look live. Closing the port in the
middle of a rectangle must be avoided, because the display would treat the next command as pixels.

## Command line

- `--theme <folder>`: show the theme on the display. Without it the program behaves as today **(call)**.
- `--port <COMx>`, `--brightness <0-100>`: default 20, as in the Python project, because this display
  gets hot when bright.
- `--preview <file.png>`: with `--theme`, warm up, write one frame to a file and exit. It needs no
  display and is also useful with `--fake`.
- `--theme` cannot be combined with `--list` or `--json`.

## Done when

- The default theme runs on the owner's display with bars gliding at 25 frames/s or more, and no
  leftovers of old digits.
- With no value changing, nothing is drawn and nothing is sent.
- Unplugging and replugging the display recovers without a restart.
- With the default theme, the whole program uses at most 12 MB of private memory and 1% of one core on
  average (today's console mode: 10.2 MB and about 1.2%). Both are targets **(call)**: measure them,
  and report if they are missed.
- Collectors the theme does not use are not running.
- `just check` passes on a machine without a display or GPU.

## Tests

- **Drawing:** after any sequence of value changes, a model screen that applies the sent rectangles
  equals a full redraw. This is the most important test.
- **Merging:** separate small changes stay separate, and a high command cost joins them.
- **Animation:** start, end, redirect on the way, and no frame scheduled at rest.
- **Theme file:** the default theme loads; each kind of mistake gives a clear error.
- **Driver:** exact bytes and write boundaries; recovery after a failed write.
- **Sensors:** waiting wakes on a changed value, not on an equal one, and can be interrupted.

## Left to the builder

Names and signatures, the merging algorithm, the glyph cache, the exact crates (latest versions), and
the order of work. A sensible order: driver, theme file and drawing with `--preview`, waiting in
`lrs-sensors`, main loop, then failures.

## Screen off during sleep

Added after the first round, on by default; `--keep-on` switches it off. A tray menu or settings
file can expose the same option later.

- **When:** Windows sleeps, is locked or turns its monitors off (the owner's choice). Logoff and
  shutdown stop the program as Ctrl+C does, also with `--keep-on`.
- **Going dark:** finish the current strip, turn the screen off and close the port. The suspend
  message is held until that is done, because Windows allows only about two seconds.
- **While dark:** nothing is drawn or sent.
- **Coming back:** connect as after an unplug: orientation, brightness, screen on, full frame. The old
  picture may show for a moment. Drawing before turning the screen on needs a check that the display
  accepts pixels while it is off.

Windows reports these events to a hidden top-level window on its own thread; a message-only window
does not get power and shutdown messages. This lives in the binary.

## Pixel shift

A still theme left traces on the owner's display. The whole picture therefore moves a little, on by
default; `--no-shift` switches it off. The numbers are the author's **(call)**.

- **Walk:** one pixel left, right, up or down every 3 minutes, through all 81 offsets of at most 4
  pixels from the picture's place, then the same way back. One pass takes about 4 hours. The
  start depends on the time of day and moves on by 61 steps each day. A fixed start would favor a few
  offsets on a PC restarted daily, and so would the clock alone: there and back takes exactly 8 hours.
- **Drawing:** the renderer keeps the picture unmoved and applies the offset to what it sends, so
  there is no second frame. A step compares the picture at the old and new offsets and sends the
  difference: with the default theme 13,000 to 15,000 pixels in about 320 rectangles. Measured on the
  owner's display, a step takes 0.2 s, and a full frame 1.85 s.
- **Edge:** the uncovered edge repeats the nearest pixels, which also continues a background image.
  Themes should keep 4 pixels free at each edge; whatever is there is cut off at times.
- **While dark or disconnected:** no steps and no wake-ups. An overdue step is made with the full
  frame after connecting.
- `--preview` shows the picture unmoved.
