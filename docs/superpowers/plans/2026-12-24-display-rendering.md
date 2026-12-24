# Themes on the Display Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** `lil-rusty-screen --theme themes/default` draws a theme with live sensor values on a Turing 3.5" display, sending only changed pixels.

**Architecture:** `lrs-lcd` gains a `Display` trait, the revision A driver and a Windows serial port. A new crate, `lrs-theme`, loads a theme, keeps the frame the display shows and returns changed rectangles. The binary owns one loop that sleeps until values change or an animation frame is due.

**Tech Stack:** Rust 1.100 (edition 2024), `windows` 0.101, `ab_glyph` 0.2.33, `toml` 1.2.3, `png` 0.18.1, `serde` 1.0.230.

**Spec:** `docs/superpowers/specs/2026-12-24-display-rendering-design.md`

## Global Constraints

- Newest stable Rust, latest crate versions, set once in the root `Cargo.toml`. No other new dependencies.
- `just check` passes after every task, on a machine without a display or GPU.
- Code, comments and messages in English. Few comments: the code describes itself through names and types. Comment only what is hard or surprising (a hardware quirk, a non-obvious algorithm or invariant), in one or two lines. No comments that restate code, no section banners, no comments on tests whose name says it. Rustdoc only where a name and signature are not enough, usually one line. Every `unsafe` block keeps a short `// SAFETY:` comment, because clippy requires it.
- `windows` types stay out of public APIs. `lrs-theme` contains no Windows code.
- The 6-byte command and the pixels are always separate writes. `Reset` (101) is never sent.
- Animation 400 ms, at most 30 frames/s, computed from the clock. Default brightness 20. Reconnect every 2 s. Write timeout 5 s.
- Revision A: 320×480, RGB565 little-endian, command cost 11 pixels, strips of at most 6400 pixels.
- Commits follow CONTRIBUTING.md, carry no attribution lines, and are made on a branch from `origin/main`.

## Review Focus

1. A theme saved by Notepad with a BOM and CRLF line ends loads normally → Task 3, `bom_and_crlf_are_accepted`.
2. An element partly or fully outside the screen is clipped, never a panic → Task 5, `elements_outside_the_screen_are_clipped`.
3. Text the font cannot show (an emoji or Cyrillic in a device name) draws a placeholder glyph → Task 5, `unknown_characters_do_not_panic`.
4. A value outside the range, or a limit that is missing or not above the minimum, gives a full or empty bar → Task 5, `bar_fill_is_clamped`.
5. Ctrl+C during the first 2-second frame stops after the current strip, not mid-rectangle → Task 8, `stop_during_a_frame_finishes_the_strip`.

## Files

| File | Responsibility |
|---|---|
| `crates/lrs-lcd/src/lib.rs` | `Size`, `Rect`, `PixelFormat`, `Update`, `Info`, `Display`; module exports |
| `crates/lrs-lcd/src/rev_a.rs` | Revision A protocol (existing encoding moves here) |
| `crates/lrs-lcd/src/serial.rs` | Windows serial port and port detection |
| `crates/lrs-theme/src/theme.rs` | `theme.toml` to validated `Theme` |
| `crates/lrs-theme/src/template.rs` | Text with `{sensor}` placeholders |
| `crates/lrs-theme/src/format.rs` | Readable values, moved from the binary |
| `crates/lrs-theme/src/frame.rs` | RGB pixels: fill, blend, PNG in and out |
| `crates/lrs-theme/src/diff.rs` | Changed pixels to rectangles |
| `crates/lrs-theme/src/scene.rs` | Elements, animation, rendering |
| `crates/lil-rusty-screen/src/show.rs` | Main loop and reconnecting |
| `crates/lil-rusty-screen/src/stop.rs` | Ctrl+C and console close |
| `themes/default/theme.toml` | The default theme |

> Before Task 1: `git fetch origin && git switch -c feat/display-themes origin/main`, then commit the spec and this plan: `docs: design and plan for themes on the display`.

---

### Task 1: Revision A driver

**Files:** Modify `crates/lrs-lcd/src/lib.rs`; create `crates/lrs-lcd/src/rev_a.rs` with its tests.

**Interfaces:**
- Consumes: the existing `Command`, `encode_command`, `rgb888_to_rgb565_le` (move them to `rev_a.rs`, with their tests).
- Produces:

```rust
pub struct Size { pub width: u16, pub height: u16 }          // Copy, Eq, Debug
pub struct Rect { pub x: u16, pub y: u16, pub width: u16, pub height: u16 }  // Copy, Eq, Debug
pub enum PixelFormat { Rgb565 }                              // non_exhaustive, Copy
impl PixelFormat { pub fn quantize(self, rgb: [u8; 3]) -> [u8; 3] }  // drops bits the display ignores
pub enum Update { Rects { command_cost: u32, max_pixels: u32 }, FullFrame }  // Copy
pub struct Info { pub size: Size, pub format: PixelFormat, pub update: Update }  // size in portrait
pub trait Display {
    fn info(&self) -> Info;
    fn set_brightness(&mut self, percent: u8) -> io::Result<()>;
    fn set_screen(&mut self, on: bool) -> io::Result<()>;
    /// `rgb` is `rect.width * rect.height * 3` bytes, row by row.
    fn draw(&mut self, rect: Rect, rgb: &[u8]) -> io::Result<()>;
}
pub struct RevA<W: Write> { .. }
impl<W: Write> RevA<W> {
    pub const INFO: Info;
    pub fn new(port: W, landscape: bool) -> io::Result<Self>;  // sends the orientation
}
```

- [ ] **Step 1: Write failing tests** using a `Recorder(Rc<RefCell<Vec<Vec<u8>>>>)` writer that stores each `write` call separately:

```rust
// portrait_orientation / landscape_orientation: the only write made by `new`
[0,0,0,0,0,121,100,1,64,1,224,0,0,0,0,0]
[0,0,0,0,0,121,102,1,224,1,64,0,0,0,0,0]
// brightness_is_inverted: set_brightness(20), (100), (0); 101 is clamped to 100
[51,0,0,0,0,110]   [0,0,0,0,0,110]   [63,192,0,0,0,110]
// screen_on_off: true => [0,0,0,0,0,109], false => [0,0,0,0,0,108]
// command_and_pixels_are_separate_writes: draw(Rect{x:10,y:20,width:2,height:1}, &[255,0,0, 0,0,255])
assert_eq!(writes[1..], [encode_command(DisplayBitmap,10,20,11,20).to_vec(), vec![0x00,0xF8,0x1F,0x00]]);
// draw_rejects_bad_input: a rectangle outside the screen for the orientation, an empty one, or a
// wrong pixel count => ErrorKind::InvalidInput and nothing written
// quantize_drops_invisible_bits
assert_eq!(PixelFormat::Rgb565.quantize([15, 7, 15]), [8, 4, 8]);
```

- [ ] **Step 2:** Run `cargo test -p lrs-lcd`. Expected: does not compile.
- [ ] **Step 3:** Implement the items above. `draw` makes exactly two `write_all` calls, and a comment there explains why (a joined write hung the display).
- [ ] **Step 4:** Run `cargo test -p lrs-lcd` and `just lint`. Expected: pass.
- [ ] **Step 5:** Commit `feat(lcd): add the display trait and revision A driver`.

### Task 2: Serial port and the list of display models

**Files:** Create `crates/lrs-lcd/src/serial.rs` (`#[cfg(windows)]`) and `crates/lrs-lcd/src/model.rs`; modify both `Cargo.toml` files (`windows` for `lrs-lcd`, features `Win32_Devices_Communication`, `Win32_Devices_DeviceAndDriverInstallation`).

**Interfaces:**
- Produces: `pub struct SerialPort` implementing `Write`, `pub fn SerialPort::open(name: &str) -> io::Result<SerialPort>`, and the only place that knows which displays exist:

```rust
/// One supported display. A new display is a driver plus one entry in `models()`.
pub struct Model { pub name: &'static str, pub info: Info, /* private: find and open functions */ }
impl Model {
    pub fn find(&self) -> io::Result<Option<String>>;  // the port, for example "COM4"
    pub fn open(&self, port: &str, landscape: bool) -> io::Result<Box<dyn Display>>;
}
pub fn models() -> &'static [Model];  // now only "Turing Smart Screen 3.5\""; on other systems find gives None
```

- [ ] **Step 1: Write failing tests** for the pure part, `fn usb_id(instance: &str) -> Option<UsbId>` and `fn pick(ports: &[(UsbId, String)]) -> Option<&str>`:

```rust
let id = usb_id(r"USB\VID_1A86&PID_5722\USB35INCHIPSV2").unwrap();
assert_eq!((id.vid, id.pid, id.serial.as_str()), (0x1A86, 0x5722, "USB35INCHIPSV2"));
assert!(usb_id(r"ACPI\PNP0501\0").is_none());
// serial_number_wins: a port with only matching VID/PID listed first, the serial match second => second
// vid_pid_is_the_fallback; other_devices_are_ignored => None
// models_are_consistent: every model has a unique name and its info equals its driver's INFO
// open_missing_port_is_not_found: SerialPort::open("COM250") => ErrorKind::NotFound
```

- [ ] **Step 2:** Run `cargo test -p lrs-lcd serial`. Expected: does not compile.
- [ ] **Step 3:** Implement. Detection: SetupAPI over present `GUID_DEVINTERFACE_COMPORT` devices, instance id plus the `PortName` value of the device's registry key. Open `\\.\<name>` exclusively, 115200 8N1, RTS/CTS hardware flow control; take the remaining line settings from `serialport` 4.10.1 (`src/windows/dcb.rs`), which is what the measurements used. `WriteTotalTimeoutConstant` is 5000; a write that moves 0 bytes is `ErrorKind::TimedOut`, and a partial write returns its count, so `write_all` fails only after 5 s without progress. The handle closes on drop.
- [ ] **Step 4:** Run `cargo test -p lrs-lcd` and `just lint`. Expected: pass.
- [ ] **Step 5:** Commit `feat(lcd): detect and open displays through a list of models`.

### Task 3: Theme file

**Files:** Create `crates/lrs-theme/{Cargo.toml,src/lib.rs,src/theme.rs,src/template.rs,src/format.rs}`; modify the root `Cargo.toml`; move `value` and its helpers and tests out of `crates/lil-rusty-screen/src/format.rs`, which then calls `lrs_theme::format::value`.

**Interfaces:**
- Consumes: `lrs_lcd::Size`, `lrs_sensors::{Snapshot, Sensor, Kind, Value}`.
- Produces:

```rust
pub fn format::value(kind: Kind, value: Option<&Value>) -> String;       // unchanged behavior
pub fn find<'a>(snapshot: &'a Snapshot, id: &str) -> Option<&'a Sensor>;  // splits at the first '/'

pub struct Template; // PartialEq, Debug
impl Template {
    pub fn parse(text: &str) -> Result<Self, String>;
    pub fn render(&self, snapshot: &Snapshot) -> String;
    pub fn sensors(&self) -> impl Iterator<Item = &str>;     // empty for static text
}
pub struct Theme { pub name: String, pub size: Size, pub background: Background, pub elements: Vec<Element> }
pub enum Background { Color([u8; 4]), Image(PathBuf) }
pub enum Element {
    Text(Text),   // template, at: [i32; 2], align: Align, font: PathBuf, font_size: f32, color: [u8; 4]
    Bar(Bar),     // sensor: String, at: [i32; 2], size: Size, range: [Limit; 2], color, track: [u8; 4], direction: Direction
    Image(Image), // path: PathBuf, at: [i32; 2]
}
pub enum Limit { Number(f64), Sensor(String) }
impl Theme { pub fn load(dir: &Path, system_fonts: &Path) -> Result<Theme, ThemeError>; }
pub struct ThemeError; // Display: "<file>:<line>: <reason>", without the line when unknown
```

TOML keys are those of the spec's example; image elements use `path`. Optional keys and defaults: `align = "left"`, `direction = "right"`, `range = [0, 100]`, `track` transparent.

- [ ] **Step 1: Write failing tests** (temporary folders under `std::env::temp_dir()`):

```rust
// template, with memory/used = 8_589_934_592 bytes and cpu/load/total = 12.34
"{cpu/load/total|0}%"        => "12%"
"{memory/used|gb.1} GB"      => "8.0 GB"
"{memory/used}"              => "8.0 GB"
"{{x}} {nope/x} {nope/x|1}"  => "{x} -- --"
// parse errors: "{cpu/load", "a } b", "{}", "{nogroup}", "{a/b|x}", "{a/b|gb}"
// theme
// spec_example_loads: the spec's TOML with a font file present; checks size, element count, colors
// defaults_are_applied
// bom_and_crlf_are_accepted
// errors_name_the_line: for each of an unknown key, `color = "#12"`, an unknown `type`, a missing
//   font, and a zero `size` in the second element, the message contains "theme.toml:<line of [[element]]>"
// paths_outside_the_theme_are_rejected: "../x.png", "C:/x.png"
// font_falls_back_to_the_system_folder; the theme folder wins when both have it
```

- [ ] **Step 2:** Run `cargo test -p lrs-theme`. Expected: does not compile.
- [ ] **Step 3:** Implement. Read `element` as `Vec<toml::Spanned<toml::Value>>` and convert each one separately, because serde loses positions inside tagged enums; unknown keys are errors. Strip a leading BOM.
- [ ] **Step 4:** Run `just check`. Expected: pass, including the moved formatting tests.
- [ ] **Step 5:** Add the scope `theme` (`lrs-theme`) to CONTRIBUTING.md. Commit `feat(theme): load theme files`.

### Task 4: Frame and changed rectangles

**Files:** Create `crates/lrs-theme/src/frame.rs`, `crates/lrs-theme/src/diff.rs`.

**Interfaces:**
- Consumes: `lrs_lcd::{Rect, Size}`.
- Produces:

```rust
pub struct Frame; // Clone, PartialEq
impl Frame {
    pub fn new(size: Size, color: [u8; 3]) -> Self;
    pub fn size(&self) -> Size;
    pub fn pixel(&self, x: u16, y: u16) -> [u8; 3];
    pub fn blend(&mut self, x: i32, y: i32, color: [u8; 4]);      // ignores pixels outside
    pub fn fill(&mut self, x: i32, y: i32, size: Size, color: [u8; 4]);  // clipped
    pub fn draw(&mut self, x: i32, y: i32, image: &Picture);      // clipped, alpha-blended
    pub fn copy_rect(&self, rect: Rect) -> Vec<u8>;               // RGB rows, for `Display::draw`
    pub fn write_png(&self, path: &Path) -> io::Result<()>;
}
pub struct Picture; // RGBA8
impl Picture { pub fn load(path: &Path) -> io::Result<Self>; pub fn size(&self) -> Size; }
/// Rectangles covering every `(x, y)` in `area` for which `changed` is true.
pub fn changed_rects(area: Rect, command_cost: u32, changed: impl Fn(u16, u16) -> bool) -> Vec<Rect>;
```

- [ ] **Step 1: Write failing tests:**

```rust
// blend_mixes_by_alpha: white at alpha 128 over black => [128,128,128]; alpha 0 and 255 exact
// fill_is_clipped: x = -5 and a size past the edge change only pixels on the screen
// png_round_trip; loads_common_png_types: palette, gray, 16-bit, RGB and RGBA all become RGBA8
// diff, on a 100x100 area:
// nothing_changed => []
// one_pixel => [Rect{x:5,y:7,width:1,height:1}]
// solid_block => exactly one rect equal to the block
// distant_changes_stay_separate: single pixels at (0,0) and (99,99), cost 11 => 2 rects
// high_cost_joins: the same two pixels, cost 50_000 => 1 rect
// neighbor_bars_stay_exact: 11-px bars with a 4-px gap, 30 rows tall, cost 11 => one exact rect each
// covers_everything: 200 pseudo-random patterns from a fixed-seed xorshift; every changed pixel is covered
```

- [ ] **Step 2:** Run `cargo test -p lrs-theme`. Expected: does not compile.
- [ ] **Step 3:** Implement. `changed_rects` works in two passes. First it stacks runs with the same left and right edge on consecutive rows into exact rectangles. Then it goes through those from the top and joins each into an earlier one while `area(union) <= area(a) + area(b) + command_cost`; an earlier rectangle stops being a candidate once `width * empty rows below it > command_cost`, which keeps the search short. Joining runs row by row instead would glue neighboring bars together. Overlapping results are allowed.
- [ ] **Step 4:** Run `just check`. Expected: pass.
- [ ] **Step 5:** Commit `feat(theme): draw into a frame and find changed rectangles`.

### Task 5: Scene

**Files:** Create `crates/lrs-theme/src/scene.rs`. Tests use `arial.ttf` from the Windows fonts folder, so the repository needs no font.

**Interfaces:**
- Consumes: Tasks 1, 3 and 4.
- Produces:

```rust
pub struct Patch { pub rect: Rect, pub rgb: Vec<u8> }
pub struct Scene;
impl Scene {
    pub fn new(theme: Theme, info: Info) -> Result<Self, ThemeError>;  // loads assets; checks size in either orientation
    pub fn landscape(&self) -> bool;
    pub fn set_values(&mut self, snapshot: &Snapshot, now: Instant);
    pub fn next_frame(&self) -> Option<Instant>;   // None when nothing moves
    pub fn render(&mut self, now: Instant) -> Vec<Patch>;
    pub fn invalidate(&mut self);                  // the display's content is unknown
    pub fn frame(&self) -> &Frame;                 // what the display shows after the last patches
    pub fn missing<'a>(&'a self, snapshot: &Snapshot) -> Vec<&'a str>;  // ids absent from the catalog, once each
}
```

- [ ] **Step 1: Write failing tests:**

```rust
// patches_reproduce_the_frame: over 100 pseudo-random value changes at random times, with overlapping
//   translucent bars and texts, a model screen that applies the patches equals, after quantizing, a
//   fresh Scene given the same values and rendered after its animation ends (compare at rest)
// first_render_covers_the_screen, in strips: each patch has at most 6400 pixels
// same_values_render_nothing: set_values twice with equal data => next_frame None, render empty
// shorter_text_leaves_nothing_behind: "100%" then "7%" equals a fresh render of "7%"
// bar_glides: 0 -> 100 over 400 ms: at 0 ms empty; at 200 ms more than half and not full (slows down
//   at the end); at 400 ms full and next_frame None
// bar_redirects_from_its_current_position: a new target at 200 ms causes no jump in that frame
// frames_are_capped: while moving, next_frame is 33 ms after the last render
// static_element_above_a_bar_stays_on_top
// full_frame_displays_get_one_patch: Update::FullFrame => one full-size patch, or none when unchanged
// invalidate_sends_everything_again
// wrong_size_is_an_error; landscape: size [480, 320] is accepted for revision A
// elements_outside_the_screen_are_clipped: at [-50,-50], [10000,10000], [i32::MAX, 0]
// unknown_characters_do_not_panic: "🎧 Наушники"
// bar_fill_is_clamped: 150 of 100 => full; -5 => empty; range [5,5], [10,0] or a missing limit => empty
// no_value: text "--", bar empty at once, without gliding
```

- [ ] **Step 2:** Run `cargo test -p lrs-theme scene`. Expected: does not compile.
- [ ] **Step 3:** Implement. Easing: `1 - (1 - t)^3`. The static layer is the background plus the static elements that come before the first dynamic one; later static elements are redrawn with their area, which keeps file order right. Dirty area: old bounds joined with new. Compare quantized colors against the shown frame. Split rectangles into row strips of at most `max_pixels`. Fonts are shared between elements by path.
- [ ] **Step 4:** Run `just check`. Expected: pass.
- [ ] **Step 5:** Commit `feat(theme): render themes with gliding bars`.

### Task 6: Waiting for values and starting only the needed collectors

**Files:** Modify `crates/lrs-sensors/src/{runtime.rs,lib.rs,collector.rs}` and every collector in `crates/lrs-sensors/src/collectors/`.

**Interfaces:**
- Produces:

```rust
impl Sensors {
    /// Blocks until the generation differs from `seen` or `timeout` passes; returns the current one.
    pub fn wait(&self, seen: u64, timeout: Option<Duration>) -> u64;  // starts at 0
    pub fn waker(&self) -> Waker;
}
#[derive(Clone)] pub struct Waker;
impl Waker { pub fn wake(&self); }  // advances the generation
trait Collector {
    /// Whether this collector may provide `id`, judged by the id alone, without reading hardware.
    fn may_provide(&self, id: &str) -> bool;  // required, so a new collector cannot forget it
}
/// Drops the collectors that provide none of `ids`.
pub fn only_for<'a>(collectors: Vec<Box<dyn Collector>>, ids: impl Iterator<Item = &'a str> + Clone)
    -> Vec<Box<dyn Collector>>;
```

- [ ] **Step 1: Write failing tests** with the existing `Scripted` collector:

```rust
// wait_returns_on_a_new_value; wait_times_out and returns `seen`
// equal_values_do_not_wake: a constant collector every 10 ms advances the generation once
// losing_a_device_wakes: a collector going inactive advances the generation
// waker_interrupts_an_endless_wait, from another thread
// a_change_before_wait_is_not_lost: returns immediately when the generation already differs
// only_for_keeps_what_the_ids_need, on default_collectors with a ping target; compare names:
//   ["cpu/load/total", "gpu0/temp/core", "memory/load"] => cpu, memory, gpu
//   ["disk:0/temp"] => disk-io and disk-health (the owner of the group is needed too)
//   ["vol:c/used"] => volume;  [] and ["nope/x"] => none;  ["cpux/load"] => none
// every_published_id_is_claimed: for each collector, every id it publishes in one collect passes may_provide
// memory: "load" has Kind::Load, lies in 0..=100, and equals used / total * 100 within 0.1
```

- [ ] **Step 2:** Run `cargo test -p lrs-sensors`. Expected: does not compile.
- [ ] **Step 3:** Implement with one shared `Mutex<u64>` and `Condvar`. Publish into the slot first, then advance the generation, and only if groups or extensions changed. Add `memory/load` ("Load", computed from used and total). Match the group part of the id exactly (`cpu`) or by prefix (`gpu` plus digits, `disk:`, `vol:`, the network prefix); `wifi` claims only `/wifi/` sensors of network groups. Document all three in the crate docs.
- [ ] **Step 4:** Run `just check`. Expected: pass.
- [ ] **Step 5:** Commit `feat(sensors): wait for changes and start only needed collectors`.

### Task 7: Default theme and preview

**Files:** Create `themes/default/theme.toml`; modify `crates/lil-rusty-screen/{Cargo.toml,src/args.rs,src/main.rs}`.

**Interfaces:**
- Consumes: `lrs_lcd::models`, `only_for`, plus `Scene::sensors(&self) -> impl Iterator<Item = &str> + Clone` (add it here: every id the theme mentions, limits included).
- Produces: `Args.display: Option<DisplayArgs>` with `DisplayArgs { theme: PathBuf, port: Option<String>, brightness: u8, preview: Option<PathBuf> }`.

- [ ] **Step 1: Write failing tests:** `--theme x` gives brightness 20 and no port or preview; every flag is parsed; errors for `--theme` with `--list` or `--json`, for `--port`, `--brightness` or `--preview` without `--theme`, for a repeated flag, a missing value, and brightness `101` or `x`. In `main.rs`, `default_theme_loads` builds a `Scene` from `themes/default` with the info of the first model, `model_choice` checks the rule below with fake lookups, and `default_theme_needs_three_collectors` checks that `only_for` keeps `cpu`, `memory` and `gpu`.
- [ ] **Step 2:** Run `cargo test -p lil-rusty-screen`. Expected: does not compile.
- [ ] **Step 3:** Implement. The system fonts folder is `%WINDIR%\Fonts`. The binary never names a display model: it takes the first model that is connected and whose size fits the theme in either orientation, else the first that fits (so a preview works without a display), else fails with the theme's size and the supported sizes. With a theme, start only the collectors `only_for` keeps; `--fake` is not filtered. Until Task 8, `--theme` without `--preview` exits with the error `showing a theme on the display is not available yet`. Preview waits `WARM_UP`, sets the values, renders 400 ms later so bars are at rest, and writes the PNG. The theme, with `segoeuib.ttf` and background `#0c0e14`, has the title `lil-rusty-screen` and three blocks 130 px apart:

| Label | Number | Bar (280×18 at x 20, track `#222734`) | Details |
|---|---|---|---|
| CPU | `{cpu/load/total\|0}%` | `cpu/load/total`, `#46a0ff` | `{cpu/clock/effective}` |
| GPU | `{gpu0/load/total\|0}%` | `gpu0/load/total`, `#5adc8c` | `{gpu0/temp/core}  {gpu0/clock/core}` |
| RAM | `{memory/load\|0}%` | `memory/load`, `#ff9646` | `{memory/used} / {memory/total}` |

- [ ] **Step 4:** Run `just check`, then `cargo run -- --theme themes/default --preview target/preview.png`. Open the PNG. Expected: three blocks with real values, no clipped or overlapping text.
- [ ] **Step 5:** Commit `feat(cli): preview a theme as an image`.

### Task 8: Main loop

**Files:** Create `crates/lil-rusty-screen/src/{show.rs,stop.rs}`; modify `crates/lil-rusty-screen/src/main.rs`.

**Interfaces:**
- Consumes: `Sensors::{wait, waker, snapshot}`, `Scene`, `Display`, and the chosen `Model` (`find` unless `--port` is given, then `open`).
- Produces:

```rust
pub struct Show<'a> {
    pub sensors: &'a Sensors,
    pub scene: Scene,
    /// Opens the display and sets orientation, brightness and screen on.
    pub connect: &'a mut dyn FnMut() -> io::Result<Box<dyn Display>>,
    pub stop: &'a AtomicBool,
    pub log: &'a mut dyn FnMut(&str),
    pub retry: Duration,
}
impl Show<'_> { pub fn run(self) }  // returns when `stop` is set
pub fn stop::install(waker: Waker) -> &'static AtomicBool;
pub fn stop::finished();            // lets a pending console close proceed
```

- [ ] **Step 1: Write failing tests** with a fake `Display` that records calls and can fail:

```rust
// draws_then_sleeps: constant values => a full frame, then no more draws during 200 ms
// changed_value_is_drawn
// reconnects_and_redraws_everything: the third draw fails => connect is called again after `retry`,
//   then patches cover the whole screen
// repeated_failures_log_once: connect fails five times with the same error => one message
// stop_during_a_frame_finishes_the_strip: stop set inside the second draw => no third draw,
//   the last call is set_screen(false), and run returns
// stop_while_disconnected_returns_promptly: within 500 ms with retry = 1 h (stop sets the flag and wakes)
// missing_sensor_warns_once, after WARM_UP
```

- [ ] **Step 2:** Run `cargo test -p lil-rusty-screen show`. Expected: does not compile.
- [ ] **Step 3:** Implement. The wait timeout is the earliest of the next frame, the next retry and the missing-sensor check. After a failed draw: drop the display, `scene.invalidate()`, retry later. Check `stop` between patches. Messages by error kind: not found, "display not found, waiting for it"; `PermissionDenied`, "COM4 is used by another program; another monitor may be running"; `TimedOut`, "the display stopped responding: unplug it and plug it in again"; otherwise the error itself. The console handler sets the flag and wakes the loop; for close, logoff and shutdown events it then waits up to 4 s for `finished()`, because Windows ends the process as soon as it returns.
- [ ] **Step 4:** Run `just check`. Expected: pass.
- [ ] **Step 5:** Commit `feat(cli): show a theme on the display`.

### Task 9: Check on the real display and document

**Files:** Modify `README.md`, `AGENTS.md`; the spec if a measurement contradicts it.

The owner closes the Python monitor first. Ask before opening the port.

- [ ] **Step 1:** Run the release build with `--theme themes/default` for 60 s under a changing CPU load. The owner confirms: correct colors and orientation, gliding bars, no leftovers of digits.
- [ ] **Step 2:** The owner unplugs and replugs the display. Expected: one message, then the picture returns. Press Ctrl+C. Expected: the screen goes dark; a second start works without replugging.
- [ ] **Step 3:** Measure frame rate while a bar moves (target at least 25 frames/s), then private memory and CPU time over 60 s with the default theme. Targets for the whole program: at most 12 MB and 1% of one core (console mode before this work: 10.2 MB and about 1.2%). List the threads by name to confirm that only `cpu`, `memory` and `gpu` run. Report misses; do not hide them.
- [ ] **Step 4:** README: replace the "drawing comes next" note with the `--theme` command. AGENTS.md: update the intro, add `lrs-theme` and `themes/` to the layout, add `--preview` to the commands, and state the separate-writes rule.
- [ ] **Step 5:** Run `just check`. Commit `docs: describe themes and the display`.
