# Theme Gallery Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** The editor shows the themes of GitHub repositories, adds them with a click and offers new versions.

**Architecture:** `storage/gallery.rs` lists the themes of a repository, keeps downloads in `%TEMP%`, and adds and updates
themes; `system/web.rs` downloads; a view of its own draws the cards below the user's themes.

**Tech Stack:** Rust, GPUI, WinHTTP and CNG through the `windows` crate, `serde_json`.

**Spec:** `docs/superpowers/specs/2026-12-26-first-release-design.md`, section *Themes*

## Global Constraints

- No new crates; versions stay in the root `Cargo.toml`. Every `unsafe` has a `// SAFETY:` comment.
- Texts go through `t!` with a key in `locales/en.yml`; distances and corners come from `ui/style.rs`.
- Tests pass without a network. At most 64 files, 8 MB for a file, 32 MB for a theme.
- A file that the user has changed is never replaced.

## Review Focus

- A path that leaves the folder (`../x`, `C:/x`, `con.png`) is not taken. Task 2.
- A file that changes on GitHub while it is read: nothing is added, and the text says to try again. Task 2.
- The user changes a theme after the card offered *Update*: their file stays. Task 3.
- No network, a private repository, or the limit of GitHub: a text and *Refresh*, never a panic. Tasks 2 and 4.
- A repository in `config.toml` that is no `owner/name`: it is ignored, and the rest works. Task 4.

### Task 1: About a theme

**Files:** `crates/lrs-theme/src/theme.rs`, `crates/lrs-editor/src/ui/panels/properties.rs`,
`crates/lrs-editor/src/theme/document.rs`, `themes/*/theme.toml`, `docs/components/common.md`

**Produces:** `Theme::about: About { author, description, credits, version: Option<String> }`

- [ ] Tests: all four are read; a number as `version` is an error with its line; an empty field removes its key.

### Task 2: Themes of a repository

**Files:** create `system/web.rs`, `storage/gallery.rs`

**Produces:** `web::get(url, limit) -> Result<Vec<u8>, web::Problem>`, `web::git_hash(&[u8]) -> String`,
`Repository::parse(&str) -> Option<Repository>`, `Gallery::list(&Repository) -> Result<Vec<Listed>, String>`,
`Gallery::download(&Listed) -> Result<PathBuf, String>`

- [ ] Tests: names and kinds of files, a wrong hash, a second download without the network, other texts than JSON.

### Task 3: Adding and updating

**Files:** `storage/gallery.rs`, `storage/themes.rs`

**Produces:** `installed(&Paths) -> Vec<Installed>`, `Listed::step(&[Installed]) -> Step`
(`Add`, `Added`, `Update(folder)`, `AddNewVersion`), `Gallery::add(&Paths, &Listed) -> Result<String, String>`,
`Gallery::update(&Paths, &Listed, folder) -> Result<(), String>`

- [ ] Tests: each step; an update removes files that are gone; a changed theme is not replaced; a copy has no origin.

### Task 4: The page

**Files:** create `ui/pages/gallery.rs`; modify `ui/pages/themes.rs`, `ui/pages/mod.rs`, `ui/mod.rs`, `storage/settings.rs`,
`locales/en.yml`

- [ ] Tests: cards appear and *Add* makes a theme; a failed list can be asked again; another repository is added, kept in
  `config.toml` and removed; nothing is asked before the page is opened.

### Task 5: Documentation and the whole

- [ ] `docs/themes/README.md` and `AGENTS.md`. `just docs`, `just check`.
- [ ] Start the editor with `--data target/data --fake` and add a theme from the real repository.
