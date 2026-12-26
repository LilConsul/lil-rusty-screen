# Component docs: design

Date: 2026-12-26. Project: lil-rusty-screen (`docs/components`, and a test in `lrs-theme`).

Items marked **(call)** were decided by the author of this document, not by the owner, and are open
to correction.

## Why

The owner asked for a reference of every component of a theme, with screenshots, definitions and the right way to
write each one. It is for people who edit `theme.toml` by hand.

## Goals

- `docs/components/README.md` is a gallery: a screenshot, a name and one line for each of the 13 kinds.
- One page for each kind: screenshot, what it is for, a minimal example, a table of parameters, variants with
  screenshots, and common mistakes. `common.md` has what kinds share.
- Screenshots are real pictures of the themes in `examples/`, which the program can also show.
- A test fails when a kind has no page, a table differs from the code, or an example does not load.
- `just docs` writes what the code knows: the example and the table of each page, a first page for a new kind,
  and all screenshots. The owner asked for this after the first design.

## Non-goals

- Animations, a page for each sensor, translations.
- Comparing screenshots in tests: they depend on the fonts of Windows.

## Approaches

1. **One file.** Easy to search, but far too long with 13 tables and their pictures.
2. **A gallery and a file for each kind. The owner picked this one.**
3. **Everything generated from the code.** Never out of date, but the code does not know when to use a kind or what
   goes wrong. Its good part is in the chosen way: tables and examples are generated.

## How

- **(call)** One integration test file, `crates/lrs-theme/tests/component_docs.rs`, holds both the checks and an
  ignored test that writes the screenshots, so that both use the same sample values.
- **(call)** `just docs` replaces the sections *Example* and *Parameters* of a page. Only the last column of the table,
  what a parameter means, is written by hand and kept; a test fails while it is empty.
- **(call)** Every `toml` block of a page is loaded. One that starts with `# Error: ` must fail with just that message.
- **(call)** Examples have the size of the display; the screenshots are cut around what is drawn.
