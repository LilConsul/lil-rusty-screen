# Theme Gallery Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** The editor shows the themes of the GitHub repository and adds one with a click.

**Architecture:** `themes/index.json`, written by `just docs`, lists the files of each theme. `storage/gallery.rs` reads and
checks it and adds a theme; `system/web.rs` downloads; a view of its own draws the cards below the user's themes.

**Tech Stack:** Rust, GPUI, WinHTTP and CNG through the `windows` crate, `serde_json`.

**Spec:** `docs/superpowers/specs/2026-12-26-first-release-design.md`, section *Themes*

## Global Constraints

- No new crates; versions stay in the root `Cargo.toml`. Every `unsafe` has a `// SAFETY:` comment.
- Texts go through `t!` with a key in `locales/en.yml`; distances and corners come from `ui/style.rs`.
- Tests pass without a network. At most 64 files, 8 MB for a file, 32 MB for a theme.
- The user's files are never replaced.

## Review Focus

- A path in the list that leaves the folder (`../x`, `C:\x`, `con.png`): the theme is refused. Task 2.
- A changed file that does not match the list yet: nothing is added, and the text says to try again later. Task 2.
- A theme for a newer program: nothing is added, and the text says why. Task 2.
- No network, or a page of a hotel network instead of the list: a text and *Try again*, never a panic. Tasks 1 to 3.
- The page is left while a theme is being added: it is added whole or not at all. Task 3.

### Task 1: Downloads

**Files:** create `crates/lrs-editor/src/system/web.rs`; modify `system/mod.rs`, `crates/lrs-editor/Cargo.toml`

**Produces:** `web::get(url: &str, limit: usize) -> Result<Vec<u8>, String>`, `web::sha256(bytes: &[u8]) -> String`

- [ ] Tests with a local `TcpListener`: a body arrives whole; status 404 is an error with the number; more than `limit`
  bytes is an error; a closed port is an error; `sha256(b"abc")` is `ba7816bf…15ad`.
- [ ] Implement with WinHTTP: system proxy, 10 s to connect, 15 s to receive, TLS for `https`.

### Task 2: The list and adding a theme

**Files:** create `crates/lrs-editor/src/storage/gallery.rs`, `themes/index.json`; modify `storage/mod.rs`,
`storage/themes.rs` (`new_folder` becomes `pub(super)`), `justfile`

**Produces:** `Index { format, themes: Vec<Entry> }`, `Entry { folder, name, size: [u16; 2], files: Vec<File> }`,
`File { path, bytes, sha256 }`; `Gallery::new(base, fetch)`, `list() -> Result<Vec<Entry>, String>`,
`picture(&Entry) -> Result<Vec<u8>, String>`, `add(&Paths, &Entry) -> Result<String, String>`

- [ ] Tests: a theme is added with all files; again gets the folder with `-2`; a wrong hash, a failed download and an
  unknown element leave no folder; each bad path is refused; HTML instead of JSON is an error.
- [ ] Implement. Test `index_is_up_to_date` and ignored test `write_index`, which `just docs` runs. Text files are hashed
  with LF, as GitHub serves them.

### Task 3: The page

**Files:** create `crates/lrs-editor/src/ui/pages/gallery.rs`; modify `ui/pages/mod.rs`, `ui/pages/themes.rs`,
`ui/mod.rs`, `lib.rs` (`--themes`, debug builds only), `screen/picture.rs`, `locales/en.yml`

**Produces:** `GalleryView::new(state, cx)`, `set_source(Gallery)`, `show(window, cx)`, `set_folders(Vec<String>, cx)`

- [ ] Tests: cards appear and *Add* makes a card above; an added theme says so; a failed list shows *Try again*, which
  works; a failed theme gives a notice; nothing is asked before the page is opened.
- [ ] Implement.

### Task 4: Documentation and the whole

**Files:** `docs/themes/README.md`, `AGENTS.md`

- [ ] *Use a theme* and *Add a theme* describe the gallery. `just docs`, then `just check`.
- [ ] Start the editor with `--data target/data --fake --themes http://127.0.0.1:<port>` and add a theme.
