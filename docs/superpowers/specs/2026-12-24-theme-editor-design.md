# Theme editor: design

Date: 2026-12-24. Project: lil-rusty-screen (a new editor program, plus changes in `lrs-theme`,
`lrs-sensors` and `lil-rusty-screen`).

Items marked **(call)** were decided by the author of this document, not by the owner, and are open
to correction.

## Why

Themes are TOML files edited by hand, and every setting is a command-line flag. The owner wants a
comfortable, good-looking program to build themes by dragging, change settings and start the
monitor, without paying for it in memory every day: when the editor is closed, only the light
program that draws on the display remains.

Below, **monitor** is that light background program and **editor** is the new one.

## Goals

- A separate editor program built with GPUI. The monitor never loads it.
- Drag sensors and elements onto a picture of the display, move and resize them, set a background.
- The preview is drawn on the PC and matches the display pixel for pixel.
- One click shows the draft on the real display, sending only what differs from what it shows.
- Settings are in a `config.toml` that the monitor reads and applies while running.
- A new element kind, sensor or display model added to the core appears in the editor by itself.
- English interface, ready for translation into other languages.

## Non-goals (this round)

- Editing themes with AI. The owner wants it later; see "Room for later".
- Line graphs and spectrum elements. Shapes are designed in `2026-12-24-shapes-design.md`, the ring in
  `2026-12-24-ring-design.md`.
- New display drivers; scaling a theme to another display size.
- A layer list, grouping, multiple selection.
- An installer, updates, sharing themes. Some sensor ids name one particular disk or network card,
  so a theme may need its sensors picked again on another PC.
- Translations other than English.

## Anti-goals (a failure even if it works)

- The monitor grows because of the editor: a GUI dependency, or work done while no editor is open.
- The preview and the display disagree, because the editor draws elements in its own way.
- Adding an element kind means writing a panel for it in the editor.
- Saving a theme or the settings destroys comments the user wrote in the file.
- The editor opens the display's port and competes with the monitor for it.

## Approaches considered

**How the editor and the monitor talk**

1. **Files, plus a direct channel. Chosen by the owner.** Settings and themes are files that the
   monitor watches. Commands and status go through a local channel. Costs a small protocol; the
   editor always knows whether the display shows the draft, and why not.
2. **Files only.** Less code, but the editor cannot learn whether a draft arrived, and "redraw"
   would be a file acting as a signal.
3. **The editor draws on the display itself** while the monitor lets go of the port. Needs no
   channel for drafts, but the screen blinks at each handover and a crash can leave the port busy.

**Interface library**

1. **GPUI 0.3.0 with GPUI Kit 1.1.0, both from crates.io (call).** The owner chose GPUI and suggested
   pinning a commit. GPUI has since moved to its own repository and publishes releases, and GPUI Kit,
   which has the ready-made inputs, color picker, lists and dialogs, requires exactly `gpui =0.3.0`.
   Versions are exact in the root `Cargo.toml`, since GPUI breaks its API between releases.
2. **GPUI pinned to a commit.** Newest fixes, but GPUI Kit would not fit and every control would be
   written by hand.

## Programs and crates

| Program | What it is |
|---|---|
| `lil-rusty-screen.exe` | The console tool, as today |
| `lil-rusty-screen-monitor.exe` | **(call)** Runs in the background with a tray icon and no console window |
| `lil-rusty-screen-editor.exe` | The editor |

The first two are built from the crate `lil-rusty-screen` and share the drawing loop. The monitor
needs its own program because Windows opens a console window for a console program started at logon.

- `lrs-editor` (new crate): the editor. The only crate that depends on GPUI.
- `lrs-control` (new crate, **call**): paths, `config.toml` and the channel's messages, used by both
  sides. It depends on neither GPUI nor the display.
- `cargo run` and `just run` keep starting the console tool (`default-members` in the workspace);
  `just editor` and `just monitor` start the others.

## Files

Everything is in `%APPDATA%\lil-rusty-screen\` **(call)**, so each program finds it wherever it was
started from:

```text
config.toml
monitor.log
themes/
  default/theme.toml
  my-theme/theme.toml, background.png, ...
```

When there is no `themes` folder, the first program that needs it creates it with the default theme,
which is built into the program. An existing folder is never overwritten.

```toml
theme = "default"            # a folder in themes/

[display]
model = "auto"               # or a model's name
port = "auto"                # or "COM3"
brightness = 20
pixel_shift = true           # moves the picture a little against image retention

[display.off_when]
sleep = true
locked = true
monitors_off = true

[sensors]
# ping = "1.1.1.1"

[editor]
language = "en"
```

- Every key is optional; the values above are the defaults, and `ping` is off. A missing file means
  all defaults.
- **Who writes:** the editor, and the user by hand. The monitor only reads.
- **Writing** keeps comments, order and unknown keys, and replaces the file in one step, so a reader
  never sees half of it.
- **Mistakes:** the monitor keeps the last good settings and reports the file, line and reason.
  An unknown key is a warning, not an error.
- **Pixel shift** is on `main` now; `display.pixel_shift` is its switch, also on the settings page.
- **GPU power in watts has no switch.** It costs about 20 MB, and is loaded only while the shown theme
  uses that sensor.
- **Console tool:** `--theme` takes its defaults from this file, and flags win over it. `--keep-on`
  sets all three `off_when` switches to false. It has no tray icon, channel or file watching.

## Monitor

**Applying changes.** It watches the config file and the folder of the theme it shows, waits until
writing has settled (about 0.2 s), and applies the result without a restart:

| Change | Effect |
|---|---|
| Theme, or a file of the shown theme | Load it; send only the pixels that differ |
| Brightness | Set it on the open display |
| Model, port, or a theme with another orientation | Reconnect and draw everything |
| `off_when` | Takes effect at once, also while the display is dark |
| Ping, or a theme that needs other collectors | Start and stop only the collectors that differ |

If the new theme does not load, the old one stays and the error is reported.

**Switching themes without a full redraw.** Today a scene compares frames only with its own previous
frame. A new scene of the same size must take over what the display shows now and compare with that.
A changed theme then costs only its changed pixels: moving the CPU bar takes about 0.1 s, a new
background about 2 s, which is the limit of the display.

**Collectors.** `Sensors` gets its collectors once, at start. It must be able to add and remove them
while running, so that sensors used by both themes keep their values instead of showing `--` for the
three seconds of warm-up.

**Tray icon.** It belongs to the hidden window that already listens for sleep and locking.

- Menu: *Open editor*, *Turn display off* / *Turn display on*, *Exit*. A double click opens the editor.
- *Turn display off* is one more reason to be dark next to sleep and locking. It lasts until it is
  turned on again or the monitor restarts.
- The tooltip gives the state in one line: the theme's name, or the problem.
- The icon comes back after Windows Explorer restarts.

**One at a time.** A second monitor exits at once. If the console tool holds the port, the monitor
behaves as it does today when the port is busy.

**Log.** Messages that the console tool prints go to `monitor.log`, started anew on each launch and
limited to 256 KB **(call)**.

## Channel

A named pipe, open only to the current user and never over the network. Messages are JSON, one per
line, UTF-8, at most 1 MB. The monitor must not assume that it has only one client.

| Request | Meaning |
|---|---|
| `hello` | Protocol version. The reply has the monitor's version and full status |
| `show_draft` | The text of a `theme.toml`, and the folder its images and fonts are in |
| `show_saved` | Drop the draft and show the theme from `config.toml` |
| `redraw` | Send the whole frame again (the *Reset* button) |
| `stop` | Turn the display off and exit |

Each request gets `ok` or an error with a message and, for a theme, the line. Without being asked, the
monitor sends its **status** whenever it changes: the display (connected with model and port, not
found, port busy, not responding, or dark and why), what is shown (saved theme or draft, and whether
all its pixels have been sent), and the current config or theme error.

- **A draft lives as long as the connection that sent it.** If the editor closes or crashes, the
  monitor returns to the saved theme. The latest draft wins.
- While a draft is shown, changes to the saved theme's files do not replace it, except that a saved
  file equal to the draft ends the draft.
- A draft that does not fit the display is refused with an error, and the picture stays as it was.
- `redraw` never uses the display's reset command (101), which makes it disappear from USB.
- With no client connected the channel only waits: no polling.

## Editor

```text
┌ Editor  Themes  Settings      ● Display is up to date  Undo Reset Save [Show on display] ┐
├──────────────────────────────────────────────────┬───────────────────────────────────────┤
│              ┌────────────────────┐              │ Elements   [Aa Text] [▬ Bar] [▧ Image] │
│              │  lil-rusty-screen  │              │ [Find a sensor                      ]  │
│              │ CPU            12% │              │ CPU                                    │
│              │ ███░░░░░░░░░░░░░░░ │              │   Load                           12 %  │
│              │ 3.97 GHz           │              │   Clock                      3.97 GHz  │
│              │ GPU           ┌───┐│              │ GPU ...                                │
│              │ █████████░░░░ │48%││ <- selected  ├───────────────────────────────────────┤
│              │ 51 °C 727 MHz └───▪│              │ Text                                   │
│              │ RAM            79% │              │   Text   {gpu0/load/total|0}%          │
│              │ ██████████████░░░░ │              │   Size   40     Color  #ebeef5         │
│              └────────────────────┘              │   [Bring forward] [Send back] [Delete] │
└──────────────────────────────────────────────────┴───────────────────────────────────────┘
```

The owner approved this look from a clickable mockup: a dark window, the screen on the left, and what
can be added on the right. Properties are always visible under the list **(call)**.

**Figma is the model** for how the canvas and the properties panel look and behave: handles, number fields,
and what Alt and Shift do. Where this document does not say how something works, do what Figma does. The
two halves of the window stay as approved **(call)**.

### Editor page

- **Right, top:** element kinds, then every sensor grouped by device, with live values and a search
  field. The list comes from the sensor catalog.
- **Groups:** kinds of one group, such as *Shapes* or *Meters*, share one button that opens a submenu with them. It
  stands where the first kind of the group is in the list. Kinds without a group have their own button.
- **Dropping a sensor** creates a text with its value. *Turn into a bar* converts it when the sensor
  is a number, and likewise for later kinds that show one sensor.
- **Costly sensors** (GPU power) are listed without loading them, with their cost: `+20 MB`. For this
  `lrs-sensors` names its optional sensors and their cost, on PCs that can have them. Both programs
  load such a sensor only while the shown theme uses it.
- **Dropping an image** asks for its file; canceling adds nothing.
- **Right, bottom:** properties of the selected element. With nothing selected: the theme's name and
  background, a color or an image.
- **Moving** snaps to the edges and centers of the screen and of other elements, showing the line it
  snapped to; Alt turns that off. An element cannot be dragged completely off the screen **(call)**.
- **Resizing** uses a corner handle: width and height of bars, images and shapes, font size of text.
- **An arc** has a handle at each end for its angle and one on the inner edge for its thickness. Shift keeps to
  steps of 15°.
- **Rounding** uses round handles, drawn where the element says its corners are. Dragging one changes all
  corners; with Alt only that one, if the element has a radius for each. In the panel, one field sets all
  corners and a button opens four.
- **Turning** starts just outside a corner of an element that can be turned; Shift keeps to steps of 15°. The
  frame and its handles turn too, and resizing keeps the opposite corner in place. The panel has the angle.
  The element itself gives the corners of its frame and the point it turns around: text turns around its
  `at`, everything else around its center.
- **Keys:** arrows move by 1 pixel and Shift+arrows by 10, Delete, Ctrl+Z, Ctrl+Y, Ctrl+D to duplicate,
  Ctrl+S.
- **A bad value** in a field, such as an unfinished `{cpu/lo`, is explained under the field. The
  preview keeps the last good state.

**Buttons**

- **Show on display** sends the draft and starts the monitor first if it is not running. The label
  beside it says whether the display shows this version, an older one, or what the problem is.
- **Reset** redraws the whole display, about 2 s, to clear leftovers.
- **Save** writes the theme. If its draft is on the display, the theme also becomes the active one in
  `config.toml` **(call)**; otherwise closing the editor would bring back a different theme.
- **Closing, or opening another theme, with unsaved changes** asks: save, discard or cancel. After
  discarding, the display returns to the saved theme.

### Themes page

Cards with a picture, the name and the size. Actions: new, rename, duplicate, delete (after a question,
to the recycle bin), edit, and use on the display (sets `theme` in the config).

- *New* asks for a name, a display model and an orientation. The model list comes from `lrs-lcd`, and
  the model and orientation give the size. The folder is created at once, so a theme always has a place
  for its images.
- A theme that does not fit the connected display is marked, and one that does not load shows the
  file, line and reason.

### Settings page

- **General:** whether the monitor is running, with *Start* / *Stop*; *Start with Windows*; language.
- **Display:** model, port, brightness.
- **Turn the display off when:** the PC sleeps, Windows is locked, monitors turn off.
- **Sensors:** ping host.

Changes are saved and applied at once; there is no Save button here. *Start with Windows* is not in
`config.toml`, because Windows itself stores it (the `Run` key of the current user); the switch shows
the real state, including when the user turned it off in Task Manager.

## Element kinds are plug-in points

The owner wants to invent new kinds of elements later and have the editor offer them without real
changes to it. So an element kind becomes an interface in `lrs-theme`, listed in one place, the way
display models already are in `lrs-lcd` (`Display` and `models()`).

Today a kind is spread over about ten `match` arms in `theme.rs` and `scene.rs`. After this change it
is one file and one line in the list. The names below are a sketch, not a requirement:

```rust
/// What a kind is: read by the theme loader and by the editor.
pub struct Kind {
    pub key: &'static str,                  // "bar", the `type` in theme.toml
    pub name: &'static str,                 // "Bar"
    pub group: Option<Group>,               // key and name of its submenu, such as "Shapes"
    pub properties: &'static [Property],
    pub build: fn(&Values, &mut Assets) -> Result<Box<dyn Element>, ThemeError>,
}

pub struct Property {
    pub key: &'static str,                  // "color"
    pub name: &'static str,                 // "Color"
    pub control: Control,                   // Color, Sensor, Number { min, max }, Choice(..), ...
    pub default: Option<&'static str>,      // `None`: the user must give it
    pub role: Role,                         // Plain, Move, Resize, Round (the corners), Rotate, Start, End, Thickness
}

/// One element on the screen: used only by `Scene`.
pub trait Element {
    fn sensors(&self) -> Vec<String>;
    fn set_values(&mut self, snapshot: &Snapshot, now: Instant);
    fn advance(&mut self, now: Instant) -> Option<Rect>;   // what has to be drawn again
    fn is_moving(&self) -> bool;
    fn bounds(&self) -> Rect;                              // for snapping
    fn selection(&self) -> Option<Selection>;              // the frame's corners and its turning point
    fn corners(&self) -> Vec<Corner>;                      // for the round handles; often none
    fn draw(&self, target: &mut Frame, area: Rect);
}

pub fn kinds() -> &'static [Kind];
```

**One description, two readers.** The loader checks a theme against `properties`: unknown and missing
keys, types and limits, with the line of the mistake as today. The editor builds its controls from the
same list. They cannot disagree, because there is no second list.

**What the editor does with it**

- The list of kinds, the properties panel and the defaults of a new element come from `kinds()`.
- It edits the theme as a TOML document, setting keys of a table, and never names a kind in its code.
  Dropping a sensor uses the first kind that has a text property, and *Turn into ...* offers every
  kind with a required sensor property.
- The preview gives the text of that document to the same loader and `Scene` that the monitor uses, so
  a new kind is drawn correctly without the editor knowing how.
- Overlapping elements: the topmost one is selected.

**What a new element costs**

| New in the core | Change in the editor |
|---|---|
| A kind that uses existing controls | None |
| A property on an existing kind | None |
| A new sensor or display model | None |
| A new sort of control, such as a gradient | That one control, then every kind can use it |

Controls in the first version: text with sensors, number, color, choice, switch, sensor, number or
sensor, image file, font, position, size, corners, count. A control the editor does not know is shown as a
plain text field **(call)**, so an unusual element can still be edited before it gets a proper one.

**Limits.** Kinds are compiled in: the monitor and the editor are built and shipped together, and a new
kind reaches both with the next build. Loading elements from separate files while running is not
planned; the interface leaves room for a kind that runs a script, if that is ever wanted.

Tests: every kind built from its defaults loads and draws inside its bounds (an image also needs a
file), and a kind that exists only in a test is listed, edited, saved and drawn by the editor's code.

**Additions to the theme format**

- `image` gets an optional `size`; the picture is scaled smoothly to it when the theme loads. Without
  `size` it is drawn as it is, as today.
- The loader accepts theme text together with a folder, not only a folder.

**Images.** The core reads PNG only. The editor accepts PNG, JPEG and WebP, converts them, and copies
the result into the theme's folder. A background is scaled and cropped to fill the screen
**(call)**. If the changes are discarded, files copied since the last save are removed.

**Edited elsewhere.** If the open theme's file changes on disk, the editor reloads it, or asks first
when there are unsaved changes.

## Sensors in the editor

The editor reads all sensors itself with `lrs-sensors` while it is open; the monitor reads only what
its theme needs. Both read the same hardware at that time, which is acceptable. `--fake` works for the
editor too, for development.

## Languages

- One file per language, built into the editor. Adding a language means adding a file; the language
  list is made from the files.
- Element kinds, properties and sensors are translated by their ids. Anything without a translation
  shows the English name from the core, so new things in the core never break the interface.
- The core, theme files and messages from the theme loader stay in English.
- GPUI Kit translates its own controls with `rust-i18n`, so the editor uses the same **(call)**.

## Failures

| Situation | Behavior |
|---|---|
| Monitor is not running | The label says so; *Show on display* starts it |
| Monitor program not found next to the editor | A message with the path that was tried |
| Monitor has another protocol version | A message that offers to restart it |
| Connection lost | The editor reconnects; the draft counts as not shown |
| Display missing, busy or hung | The label gives the reason; the draft appears when it returns |
| Theme or config cannot be written | A message; nothing is lost in the editor |
| Second editor started | The first one comes to the front |

## Room for later

- **AI:** themes are text, the element descriptions can be exported as a reference for a model, the
  editor reloads files changed from outside, and the channel can show a draft from any program.
- **Other displays:** a driver and an entry in the model list of `lrs-lcd`; both programs read that list.
- **Gauges and graphs:** they reuse the smooth edges that shapes bring to the core.

## Order of work

Three stages, each with its own plan and pull request. The owner asked for the refactoring first:

1. **Element interface:** text, bar and image move to the interface in `lrs-theme`. Themes, pictures
   and error messages stay as they are.
2. **Core:** `config.toml`, applying changes while running, switching scenes by difference, the
   monitor program with its tray icon, and the channel. Useful alone: settings and themes edited by
   hand apply at once.
3. **Editor:** image size in `lrs-theme`, then the three pages.

The pixel shift work changes the same files (`scene.rs`, `show.rs`, `args.rs`) and is not on `main`
yet. Stage 1 starts from `main` after it is merged, or takes on the conflicts knowingly.

## Done when

**Stage 1**

- The default theme gives the same picture, byte for byte, as before the change.
- Adding a kind takes one new file and one line in the list, shown by a kind that exists only in a test.

**Stage 2**

- Editing `config.toml` or the shown theme in Notepad changes the display without a restart, and a
  mistake leaves the old picture and is reported with its line.
- Switching between two themes that differ in one element sends only that element's area.
- With the default theme and no client, the monitor uses at most 1 MB of private memory more than the
  console tool showing the same theme, and at most 1% of one core on average. Both are targets
  **(call)**: measure them, and report if they are missed.
- With no value changing, nothing is drawn, sent or polled.

**Stage 3**

- Starting from an empty theme, the default theme can be rebuilt with the mouse and the properties
  panel alone.
- The preview equals the output of `--preview` for the same values.
- Dragging stays smooth: 60 frames per second on the owner's PC.
- A test element kind that exists only in `lrs-theme` appears in the editor and can be edited.
- After the editor closes, no process or thread of it remains, and the monitor's memory returns to
  what it was.

After every stage `just check` passes on a machine without a display or GPU, and `AGENTS.md` describes
the new crates and commands.

## Tests

- **Config:** defaults, each kind of mistake, and that writing keeps comments and unknown keys.
- **Switching scenes:** a model screen that applies the sent rectangles equals a full redraw of the new
  theme. This is the most important test of stage 2.
- **Channel:** both ends in one test without a display: draft, disconnect, bad theme, version mismatch,
  an oversized message.
- **Element kinds:** the tests named in "Element kinds are plug-in points", and the existing theme
  tests pass unchanged in meaning after the move to the interface.
- **Editing:** add, move, resize, undo and save are plain functions on the document, tested without a
  window. Only a few tests open one, headless.
- **Languages:** every key used in the code exists in the English file.

## Left to the builder

Names and signatures, message details, how files are watched, how undo stores its steps, caching of
fonts and images while dragging, icons, exact spacing and colors, and whether CI needs a separate job
or more time for GPUI.
