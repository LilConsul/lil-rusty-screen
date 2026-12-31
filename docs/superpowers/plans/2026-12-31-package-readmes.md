# READMEs of the packages and screenshots of the editor: implementation plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Every package on crates.io says what it is and leads to the project, and one command takes the pictures of the editor again.

**Architecture:** Each package gets its own `README.md`; the examples in three of them run as documentation tests. An
example program of `lrs-editor` opens the real window with made-up sensors and saves what GPUI drew.

**Tech Stack:** Rust, GPUI through `gpui-kit` 1.1.0 (its feature `test-support`), `image`, `just`.

**Spec:** [2026-12-31-package-readmes-design.md](../specs/2026-12-31-package-readmes-design.md)

## Global Constraints

- Links and pictures in READMEs are whole addresses. Install lines have no version.
- The libraries say that they are at 0.1 and may change. Every README ends with the license.
- Pictures: `docs/editor.png` and `docs/editor-themes.png`, 1180 × 860, English, made-up names and values.
- The command does not read the user's settings, connect to a monitor, open a port or ask GitHub.
- No new dependency. Comments only for what is hard, and `// SAFETY:` on every `unsafe`.
- The owner works on this PC: `CARGO_BUILD_JOBS=4` and a low priority for builds and tests. `just check` before each
  pull request. Do not push or open one without the owner's word.

## Review Focus

- A display scaled to 125% or 150%: the pictures would get another size. The command stops and says so (Task 4).
- The owner's editor or monitor is running: the command works and disturbs neither (Task 4).
- The mouse is where the window opens: no button may look hovered (Task 4).
- The PC has no Turing display: `cargo test` still passes, because that example is only compiled (Task 1).
- `cargo package` of `lrs-editor`: an example that needs files of another package must not be in it (Task 4).

## Pull request 1: branch `docs/package-readmes`

### Task 1: READMEs of the three useful libraries

**Files:**
- Create: `crates/lrs-sensors/README.md`, `crates/lrs-lcd/README.md`, `crates/lrs-theme/README.md`
- Modify: `src/lib.rs` of the three

- [ ] **Step 1: Include the READMEs as tests**, at the end of the imports of each `lib.rs`:

```rust
#[cfg(doctest)]
#[doc = include_str!("../README.md")]
struct Readme;
```

- [ ] **Step 2: See it fail.** `cargo test -p lrs-sensors -p lrs-lcd -p lrs-theme --doc --locked`: the files are missing.

- [ ] **Step 3: Write the READMEs.** All three have this frame:

````markdown
# <name>

<One sentence.> A part of [lil-rusty-screen](https://github.com/LilConsul/lil-rusty-screen), a small system monitor
for USB smart screens.

```sh
cargo add <name>
```

<example, then notes>

The version is 0.1, so the interface may still change.

## License

[GPL-3.0-or-later](https://github.com/LilConsul/lil-rusty-screen/blob/main/LICENSE)
````

`lrs-sensors`: "Reads the hardware sensors of a Windows PC: processor, graphics card, memory, disks, network and
processes." Notes: only Windows has sensors, elsewhere the list is empty; `Options::gpu_power_watts` loads NVML, which
costs about 20 MB, so it is off by default; the feature `serde` makes the readings serializable.

```rust
use std::time::Duration;

use lrs_sensors::{Options, Sensors, default_collectors};

let sensors = Sensors::start(default_collectors(&Options::default()));
// The first readings.
sensors.wait(0, Some(Duration::from_secs(2)));
for group in sensors.snapshot().groups {
    println!("{}", group.name);
    for sensor in group.sensors {
        println!("  {}/{}: {:?} {}", group.id, sensor.id, sensor.value, sensor.kind.unit());
    }
}
```

`lrs-lcd`: "Draws on USB smart screens." Notes: a list with the one display that works, Turing Smart Screen 3.5"
(revision A), 320 × 480; finding and opening it needs Windows; only one program can use a display at a time; for a
driver of one's own: a command and its pixels are separate writes, joined ones hang the display, and command 101
(reset) must never be sent. The example is `rust,no_run`:

```rust
use lrs_lcd::{Rect, models};

fn main() -> std::io::Result<()> {
    for model in models() {
        let Some(port) = model.find()? else { continue };
        let mut display = model.open(&port, false)?;
        display.set_brightness(50)?;
        let rect = Rect { x: 20, y: 20, width: 100, height: 50 };
        display.draw(rect, &[0xff, 0x8a, 0x4c].repeat(100 * 50))?;
    }
    Ok(())
}
```

`lrs-theme`: "Draws themes: text files that say what a small display shows." Notes: `Theme::load` reads the folder of a
theme, `Frame::write_png` saves a picture, `Scene::render` returns only the changed parts; links to
`https://github.com/LilConsul/lil-rusty-screen/blob/main/docs/components/README.md` and
`https://github.com/LilConsul/lil-rusty-screen/tree/main/themes`.

```rust
use std::{path::Path, time::Instant};

use lrs_sensors::{Group, GroupKind, Kind, Snapshot};
use lrs_theme::{ANIMATION, Scene, Theme, system_fonts};

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let text = r##"
        name = "Load"
        size = [320, 480]
        background = "#0c0e14"

        [[element]]
        type = "bar"
        sensor = "cpu/load/total"
        at = [20, 20]
        size = [280, 18]
        color = "#46a0ff"
        track = "#222734"
    "##;
    let theme = Theme::parse(text, Path::new("."), &system_fonts())?;
    let mut scene = Scene::new(theme, lrs_lcd::models()[0].info)?;

    let mut cpu = Group::new("cpu", GroupKind::Cpu, "Processor");
    cpu.number("load/total", "Load", Kind::Load, Some(50.0));
    let now = Instant::now();
    scene.set_values(&Snapshot { groups: vec![cpu], diagnostics: vec![] }, now);
    scene.render(now + ANIMATION);

    // The bar is blue up to its middle.
    assert_eq!(scene.frame().pixel(100, 29), [0x46, 0xa0, 0xff]);
    assert_eq!(scene.frame().pixel(220, 29), [0x22, 0x27, 0x34]);
    Ok(())
}
```

- [ ] **Step 4: See it pass.** The command of step 2: three README tests, the one of `lrs-lcd` as `compile`. If an
  example does not match the code, the code is right: change the example.
- [ ] **Step 5: Commit** `docs: add READMEs to the libraries`.

### Task 2: READMEs of the other packages

**Files:**
- Create: `crates/lrs-control/README.md`, `crates/lrs-program/README.md`, `crates/lrs-editor/README.md`
- Modify: `crates/lrs-editor/Cargo.toml` (remove `readme.workspace = true`), `AGENTS.md`

- [ ] **Step 1: Write them.** `lrs-control` and `lrs-program` have the name, two sentences and the license, without an
  install line:
  - "The settings of lil-rusty-screen, and the channel between its monitor and its editor." / "Puts the icon, name and
    version of lil-rusty-screen into its programs when they are built."
  - Both: "It is a part of [lil-rusty-screen](https://github.com/LilConsul/lil-rusty-screen) and made only for its
    programs."

  `lrs-editor`: the name; "The theme editor of [lil-rusty-screen](…), a small system monitor for USB smart screens.";
  the picture `https://raw.githubusercontent.com/LilConsul/lil-rusty-screen/main/docs/editor.png`; the installer of the
  [latest release](https://github.com/LilConsul/lil-rusty-screen/releases/latest) as the easy way; then
  `cargo install --locked lil-rusty-screen lrs-editor`, because the editor needs the monitor to use the display, and
  that the program is called `lil-rusty-screen-editor`; the license.
- [ ] **Step 2: Add to the layout in `AGENTS.md`:** each crate has a README for crates.io, except `lil-rusty-screen`,
  which uses the one of the repository; whole addresses only; the examples run as tests.
- [ ] **Step 3: Check the packages.** For each of the seven, `cargo package -p <name> --list` contains `README.md`.
- [ ] **Step 4: `just check`** passes. Open every link of the six READMEs once.
- [ ] **Step 5: Commit** `docs: add READMEs to the editor and the internal packages`. Show the owner the texts and ask
  before pushing. The pull request says "Part of #76".

## Pull request 2: branch `feat/editor-screenshots`, from `docs/package-readmes`

### Task 3: Check that GPUI returns the picture

**Files:**
- Create: `crates/lrs-editor/examples/screenshots.rs`

- [ ] **Step 1: Write the smallest version:** `gpui_kit::application().with_assets(Icons)`, `ui::init`, a window with
  the options of `ui::open` and `EditorWindow::new` with `themes/crimson-hour`, wait one second, then
  `window.render_to_image()` into `target/editor.png`, then `cx.quit()`.
- [ ] **Step 2: Run it and look at the picture.** `cargo run -p lrs-editor --example screenshots`. It must show the
  whole window with its title bar, text, icons and the theme, in the right colors.
- [ ] **Step 3: Decide.** If something is missing, stop and go back to the owner with the approaches of the spec.
  Otherwise go on; this version is not committed.

### Task 4: `just screenshots`

**Files:**
- Create: `crates/lrs-theme/tests/sample/mod.rs`
- Modify: `crates/lrs-theme/tests/theme_docs.rs`, `crates/lrs-editor/examples/screenshots.rs`,
  `crates/lrs-editor/Cargo.toml`, `justfile`

**Interfaces:**
- Consumes: `EditorWindow::{new, state}`, `State::{use_files, set_values}`, `state::open_theme`, the button
  `page-themes`, `TestWindowExt::click`.
- Produces: `pub fn sample() -> Snapshot` in `tests/sample/mod.rs`; the recipe `screenshots`.

- [ ] **Step 1: Move `sample` and `group`** of `theme_docs.rs` into `tests/sample/mod.rs`. The example includes it with
  `#[path = "../../lrs-theme/tests/sample/mod.rs"] mod sample;`. `cargo test -p lrs-theme` still passes.
- [ ] **Step 2: Finish the example.**
  - The data folder is a new temporary one, removed at the end also after an error. It gets copies of the folders in
    `themes/` and a `config.toml` with `theme = "crimson-hour"`.
  - Values come from `sample()`. Its groups get names that a reader understands: "Processor", "Graphics card",
    "Memory", "System disk", "Second disk", "Local disk (C:)", "Local disk (D:)", "Network", "System", "Processes".
  - No `set_gallery`, `read_sensors`, `connect` or `first_instance`: they reach GitHub, the hardware, the monitor and
    the owner's editor.
  - The locale is set to `en`.
  - The window opens where the mouse cannot be over it, outside all displays. If Windows does not draw it there, open
    it on the display and move no pointer; then look for hovered buttons in step 4.
  - If `window.scale_factor()` is not 1, it ends with exit code 1 and "set the scale of the display to 100 %".
  - Wait until the animation of the values is over, save `docs/editor.png`, click `page-themes`, wait until the cards of
    all themes have their pictures, save `docs/editor-themes.png`. A failed step ends with an error and never hangs.
- [ ] **Step 3: Add the recipe and the exclusion.**

```just
# Take the screenshots of the editor again. A window appears for a moment
screenshots:
    cargo run --locked -p lrs-editor --example screenshots
```

  In `crates/lrs-editor/Cargo.toml`: `exclude = ["examples"]`, with a comment that the example needs files of the
  repository.
- [ ] **Step 4: Check.**
  - Run it twice: `git hash-object docs/editor.png docs/editor-themes.png` gives the same hashes.
  - Look at both: 1180 × 860, no hovered button, no name from this PC, Crimson Hour on the first, three cards on the
    second.
  - Run it once while an editor started with `just editor --data target/data --fake` is open: the same pictures, and
    that editor stays as it is. Close only that one.
  - `cargo package -p lrs-editor --list` has no `examples/`.
- [ ] **Step 5: Commit** `feat(editor): take the screenshots with a command`, with both pictures.

### Task 5: The rule and the second picture

**Files:**
- Modify: `AGENTS.md`, `.github/pull_request_template.md`, `CONTRIBUTING.md`, `crates/lrs-editor/README.md`

- [ ] **Step 1: `AGENTS.md`,** in the commands: "`just screenshots`: take the pictures of the editor in `docs/` again.
  Run it after changing how the editor looks, and commit them in the same pull request. The READMEs show what is on
  `main`, so keep the names of the files. A window appears for a moment."
- [ ] **Step 2: The checklist of the pull request template:** "- [ ] `just screenshots` was run if the editor looks
  different". `CONTRIBUTING.md`, under *Before opening a pull request*: one sentence that says the same.
- [ ] **Step 3: The README of `lrs-editor`** shows `docs/editor-themes.png` under the first picture, as a whole address
  on `main`.
- [ ] **Step 4: `just check`** passes. If #79 or the new header is on `main` by now, rebase and run `just screenshots`
  again.
- [ ] **Step 5: Commit** `docs: keep the screenshots of the editor up to date`. Ask the owner before pushing. The pull
  request says "Part of #76"; the issue stays open until the pages on crates.io were checked after a release.
