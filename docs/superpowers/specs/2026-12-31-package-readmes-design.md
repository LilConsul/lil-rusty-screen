# READMEs of the packages and screenshots of the editor: design

Date: 2026-12-31. Issue: #76, a part of #75.

Items marked **(call)** were decided by the author of this document, not by the owner, and are open
to correction.

## Why

Five libraries are on crates.io with one line of description. A visitor should get to the main project at once,
and somebody who can use a library in another project should see how. The pages show pictures of the editor, so
these must not fall behind the editor.

## Goals

- Every package has a README that says what it is and links to lil-rusty-screen.
- `lrs-sensors`, `lrs-lcd` and `lrs-theme` also have one short example, which CI compiles.
- `just screenshots` takes the pictures of the editor again, the same on every run.
- A rule says when to run it.

## Non-goals

- Full documentation of the libraries: docs.rs has it.
- Comparing screenshots in CI: they depend on the fonts of Windows.
- The failed build of `lrs-control` on docs.rs. It is a separate problem.
- Publishing. The texts reach crates.io with the next release, which is the owner's.

## Approaches

For the READMEs:

1. Only links everywhere. Nothing to maintain, but nobody sees how to use a library.
2. **Links, and one example in the three useful libraries. Chosen by the owner.**

For keeping the screenshots true:

1. A rule in `AGENTS.md` and the pull request template. Cheap, but pictures taken by hand differ each time.
2. A command. The same picture each time, but more code, and somebody still has to run it.
3. **Both. Chosen by the owner.**

For how the command takes a picture:

1. **An example of `lrs-editor` opens the window and GPUI returns its picture (`Window::render_to_image`) (call).**
   It can fill in made-up values and choose the page, and needs no new dependency.
2. `xtask` starts the editor and copies its window from the screen. The editor would need new flags for the page,
   other windows could get into the picture, and it fails while the owner's editor is open, because only one runs.
3. GPUI without a window. GPUI 0.3.0 cannot do this on Windows.

## READMEs

Each is `crates/<name>/README.md`; Cargo finds it by itself. Links and pictures are whole addresses. Install lines
are `cargo add <name>`, without a version that would get old.

| Package | Text |
|---|---|
| `lrs-sensors` | What it reads, an example that prints the sensors, NVML costs about 20 MB and is opt-in, Windows only |
| `lrs-lcd` | Which display works, an example that finds it and draws a rectangle, a command and its pixels are separate writes and must not be joined |
| `lrs-theme` | What a theme is, an example that draws one into a frame, a link to the components |
| `lrs-control`, `lrs-program` | Two sentences: a part of lil-rusty-screen, made for its programs |
| `lrs-editor` | The screenshots, `cargo install --locked lrs-editor`, a link to the installer |
| `lil-rusty-screen` | Keeps the README of the repository |

All begin with the name, one sentence and a link to the project. The libraries say that they are at 0.1 and may
change. All end with the license. `lrs-editor` loses `readme.workspace = true`.

The examples are documentation tests: each of the three libraries includes its README under `#[cfg(doctest)]`, so
that docs.rs keeps its own text. The one that opens a display is `no_run`. The theme example has its theme in the
text and no fonts or files, so it runs everywhere.

## Screenshots

`just screenshots` runs `crates/lrs-editor/examples/screenshots.rs` and writes:

- `docs/editor.png`: the page *Editor* with the theme Crimson Hour. The README of the repository shows it too.
- `docs/editor-themes.png`: the page *Themes*.

Rules:

- The size of the window is that of a new editor, 1180 × 860, in English.
- Sensors have made-up names and values, so nothing of the owner's PC gets into the pictures **(call)**.
- Its files are in a temporary folder with copies of `themes/`. It does not read the user's settings, connect to a
  monitor, open a port or ask GitHub, and it works while the editor is open.
- A window may appear for a moment.
- The names of the files never change. The READMEs show what is on `main`, so new pictures appear on crates.io
  without a release.

To check first, before the rest of the command is written: that `render_to_image` returns the whole window with its
text and icons. If not, come back to the approaches.

## The rule

- `AGENTS.md`: `just screenshots` in the list of commands, "Run it after changing how the editor looks, and commit
  the pictures in the same pull request", and a line about the READMEs of the packages in the layout.
- `.github/pull_request_template.md`: one more item, "Screenshots are taken again if the editor looks different".

## Pull requests

1. The READMEs. The one of `lrs-editor` shows `docs/editor.png`, which exists.
2. The command, the rule, both pictures, and the second picture in the README of `lrs-editor`.

Neither has to wait for #79 or the new header **(call)**: whichever is merged later takes the pictures again, as the
rule says.

## Done when

- `cargo package --list` shows a README for each package, and `just check` passes with the examples.
- Two runs of `just screenshots` give the same pictures.
- After the next release, the pages on crates.io show the texts, links and pictures.
