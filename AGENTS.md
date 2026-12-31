# AGENTS.md

lil-rusty-screen is a small, fast system monitor for Turing Smart Screen 3.5" and similar USB
displays, written in Rust for Windows. Sensors print to the console, and themes draw them on the
display.

Read [CONTRIBUTING.md](CONTRIBUTING.md) for the commit format. This file covers the rest.

## Commands

- `just check`: formatting, clippy and tests, the same as CI. Run it before calling work done.
- `just fmt`: format the code.
- `just run --list`: print every sensor once and exit. Add `--fake` to work without real hardware.
- `just run --theme themes/default --preview target/preview.png`: write one frame of a theme to a file.
  It needs no display.
- `just docs`: write the examples, tables and screenshots of `docs/components` and `docs/themes` again. Run it after
  changing a theme, an element kind or its properties, then explain new parameters in the last column by hand.
- `just screenshots`: take the pictures of the editor in `docs/` again. Run it after changing how the editor looks, and commit
  them in the same pull request. No window appears. The READMEs show what is on `main`, so keep the names of the files.
- `cargo test -p lrs-sensors <name>`: run part of the tests.

`just run` without `--list` or `--json` is a live view that never exits; do not wait for it.
`--theme` without `--preview` opens the display's serial port and never exits, and `--refresh`
opens it too, so ask the owner before you run them.

`just monitor` opens the port and never exits either. `--data <folder>` keeps it away from the
owner's settings.

`just package` makes the installer and the portable zip in `target/installer` and needs Inno Setup. The installer and the
monitor's `--stop` turn off the monitor that runs on this PC, so ask the owner before you run them.

`just installer-pictures` draws the pictures and the icon of the installer again. Run it after a change in `installer/art`. It needs Edge.

`just bump <patch|minor|major|0.2.0>` opens a pull request with a new version, and merging that publishes a release.
With `--notes <file>` its text goes into `CHANGELOG.md` and above the list of pull requests on the release.
`just release` publishes the version that `main` has now. Both are for the owner, who can also type `/release minor`:
the skill in `.claude/skills/release` writes the text, opens the pull request and watches the release. `just build` builds the programs.

`just editor --data target/data --fake` opens the theme editor until its window is closed. It never opens
the port itself, but *Show on display*, *Use on display* and *Start* start the monitor, which does.
*Start with Windows* puts a command with this `--data` into the registry.

`just channel status` (or `draft <theme folder>`, `redraw`, `stop`) talks to a monitor that is already
running, so it changes what the display shows. Give it the same `--data`.

## Layout

- `crates/lil-rusty-screen`: the console tool (`main.rs`), the background monitor (`src/bin/`) and what
  they share (`lib.rs`). Only the drawing loop in `show.rs` opens the display or draws on it; others
  put the state they want into its `Inbox`. In the monitor only `Control` fills it: files, clients, the
  tray and the loop's reports meet there.
- `crates/lrs-control`: `config.toml`, where the user's files are, and both ends of the channel between
  the monitor and other programs: a named pipe with one JSON message per line. It does not depend on
  the display. Raise `PROTOCOL` when an older program could not read a changed message; `hello`, `stop`
  and their answers never change.
- `crates/lrs-sensors`: sensor catalog. The model and rules are in the `src/lib.rs` docs; each
  Windows source is a `Collector` in `src/collectors/windows/`, registered in `default_collectors`.
- `crates/lrs-lcd`: display drivers (the `Display` trait and the revision A serial protocol). To
  support a new display, implement `Display` and add a `Model` to the list in `models()`; the
  program never names a model.
- `crates/lrs-theme`: theme files, value formatting, rendering and finding changed rectangles. To
  add an element kind, write one file in `src/element/` with its `KIND` and add it to
  `element_kinds()`; the loader and the scene never name a kind. Kinds that a menu shows together share
  a `KindGroup`, as in `src/element/shapes/`. A kind that can be turned has the shared `ROTATION`
  property and, if it has a box, draws through `Placement`. Kinds that show a value along a length
  share `src/element/meter.rs`.
- `crates/lrs-editor`: the theme editor, the only crate with GPUI. In `src/`:
  - `theme/`: the open theme. `document.rs` is its text, `editing.rs` the selection and undo, `edits.rs`
    what keys and buttons do, `catalog.rs` what can be added.
  - `screen/`: work with the pointer on the display's screen: zoom (`view.rs`), handles
    (`geometry.rs`), drags (`gesture.rs`) and the picture (`picture.rs`).
  - `storage/`: themes, pictures and `config.toml` on the disk, and themes on GitHub (`gallery.rs`).
  - `monitor/`: the connection to the monitor (`link.rs`) and what the user reads about it (`label.rs`).
  - `system/`: what comes from Windows: fonts, pointers, the recycle bin and starting with Windows.
  - `ui/`: the views: `window.rs`, the parts of the editor in `panels/`, the other pages in `pages/`,
    the fields in `controls/`, and `state.rs`, which they share. The other folders hold the logic and
    work without a window.

  It never names an element kind, a sensor or a display model: they come from the core with their
  properties, and anything unknown gets a text field. For a new `Control`, add a file in
  `src/ui/controls/` and a branch in `build`. Texts go through `t!` with their key in
  `locales/en.yml`; a language is one more file there, and the *Settings* page lists it by itself.
  Every search field uses `src/search.rs`.
  Icons are listed in `src/ui/icons.rs`. A pointer that Windows or GPUI lacks is in
  `src/screen/pointer.rs` and drawn in `src/system/pointers/drawing.rs`; a view asks for it through
  `src/ui/pointers.rs` while it is painted. Distances and corners come only from `src/ui/style.rs`
  (`space::S`, `round::S`); a test finds others.
- `xtask/`: the program behind `just package`, `just bump` and `just release`, also for `release.yml`. It is never published.
  A release builds the monitor with the profile `release` and the editor with `editor`, which is less optimized but much faster to build.
  There are no scripts for a particular shell: a recipe is one command, and anything longer goes here.
- `installer/`: `setup.iss` for Inno Setup, with the drawn pages in `look.iss`, the folder window in `folder.iss` and every text in `texts.iss`,
  in four languages. The pictures are cut from the sheets in `art/`, which `just installer-pictures` draws. High contrast gets the
  standard pages, which `/PLAIN=1` shows for a try, and `/LANG=uk` another language. In the portable zip, `portable.txt` makes `Paths::user` keep the user's files beside the programs. The installer
  stops the monitor with `--stop` and never kills it; its `AppId` never changes.
  An update starts it with `/SILENT`, and with `/EDITOR=<path>` if the editor has to open again.
- `crates/lrs-update`: asks GitHub for a newer release, remembers it in `updates.json` for both programs, and starts its installer.
  WinHTTP keeps more than 1 MB in a process, so the monitor uses it only in short processes of its own (`errand.rs`), and
  its build script delays the loading of the DLL. Never call `lrs_update::check` or `fetch` in the monitor itself.
- `crates/lrs-program`: puts the icon, name and version into the programs, from their build scripts.
- `crates/*/README.md`: what crates.io shows about each package, with whole addresses only; `lil-rusty-screen` uses the README of the
  repository. The examples in them run as documentation tests.
- `themes/`: one folder per theme, each with a `theme.toml`. Editors that people already have show what is on `main` here,
  so a merged theme is published at once. Only `default` is built into the programs, from the copy in
  `crates/lrs-control`; a test compares them.
- `docs/components/`: a page for each element kind, a gallery, and the themes behind the screenshots.
  `crates/lrs-theme/tests/component_docs.rs` keeps them true to the code.
- `docs/themes/`: a gallery of `themes/`. This and the one in the README are kept true by `crates/lrs-theme/tests/theme_docs.rs`. Its screenshots show made-up
  values.
- `docs/superpowers/specs/` and `docs/superpowers/plans/`: designs and plans, named
  `YYYY-MM-DD-<topic>.md`. They record decisions at that date; the code is the current truth.

Add a crate only when there is real code for it.

## Sensor rules

- A sensor the device can never provide is absent, with an `Output::note` saying why. A sensor
  with no value right now stays present with `None`.
- Missing hardware, drivers or DLLs become diagnostics, never panics or hard errors.
- Sensor ids are a public interface (`cpu/load/total`): do not rename them casually, and do not
  make one id a prefix of another (`load` next to `load/total`).
- A device with an id of its own also gets one by its role with `Output::alias` (`disk:system`, `disk:data`,
  `net:adapter`), so that a theme works on every computer. Themes in `themes/` use only those.
- Types from `windows` and `nvml-wrapper` stay out of the public API of `lrs-sensors`.
- A low memory footprint is a goal. NVML costs about 20 MB, so it stays opt-in (`--gpu-power`).
  Anything else that costly must be opt-in too, and its collector names it with `Output::offer`, so that
  the editor can offer it.
- Tests must pass on a machine without a GPU or display, because CI has neither.

## Display rules

- A 6-byte command and its pixels are separate writes: joined writes hang the display.
- Never send the reset command (101).
- Every pixel sent costs time, so only changed rectangles are sent.
- A pixel gets a wrong color if its rectangle has no pixel of the same color next to it in the row, so
  changes are sent with their neighbors (`needs_neighbors`).

## Code

- Use the newest stable Rust and the latest crate versions. Versions are set once, in the root
  `Cargo.toml`. Prefer the standard library or the Windows API to a new dependency.
- Write idiomatic Rust. Code, comments and documentation are in English.
- Comment only what is hard or important, and say why; let the code describe itself.
- Every `unsafe` block needs a `// SAFETY:` comment.
- Keep the README short; the owner extends it. crates.io shows it too, so its links are whole addresses.
