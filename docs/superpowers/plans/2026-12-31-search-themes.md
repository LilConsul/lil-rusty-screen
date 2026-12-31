# Search and Collapse Themes Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** On the page *Themes*, the user's themes and each repository can be collapsed, and a field searches all of them.

**Architecture:** `ThemesPage` owns the search field and passes the words to `GalleryView`, which tells it what it
found. What is collapsed is only in `config.toml`, read and changed through `State`. Matching is a small module that the list
of sensors uses too.

**Tech Stack:** Rust, GPUI through `gpui-kit`, `toml_edit`.

**Spec:** `docs/superpowers/specs/2026-12-31-search-themes-design.md`

## Global Constraints

- Only `crates/lrs-editor` changes, besides one line in `AGENTS.md`. No new crates.
- Texts go through `t!` with a key in `locales/en.yml`; distances and corners come from `ui/style.rs`.
- Tests pass without a network. Searching and collapsing send no requests.
- Every word of the search must be somewhere, in any order and any case.
- Few comments, and only for what is hard or important.
- Builds and tests run on 4 cores with low priority: the owner works on this PC. In PowerShell, first
  `$env:CARGO_BUILD_JOBS=4; $env:RUST_TEST_THREADS=4; (Get-Process -Id $PID).PriorityClass='BelowNormal'`.

## Review Focus

- `config.toml` is broken when an arrow is clicked: a notice says so, the file stays, nothing collapses. Task 3.
- Only spaces in the field: the page looks as without a search. Task 1 and 4.
- `config.toml` names a repository in other letters than `editor.repositories`: it is still collapsed. Task 2.
- A theme is renamed during a search so that it no longer matches: the name is saved, and the card goes. Task 4.
- A theme is added from GitHub while *My themes* is collapsed: it stays collapsed, and its number grows. Task 3.

### Task 1: Matching words

**Files:** create `src/search.rs` (in `lib.rs` too); modify `src/theme/catalog.rs`, `AGENTS.md` (one line in *Layout*)

**Produces:** `#[derive(Clone, Default)] pub struct Search`, `Search::new(text: &str) -> Self`,
`Search::is_empty(&self) -> bool`, `Search::finds(&self, texts: &[&str]) -> bool`. An empty search finds everything.

- [ ] Test `every_word_is_somewhere` in `search.rs`:

```rust
let finds = |text: &str| Search::new(text).finds(&["Crimson Hour", "A rainy night", "Їжак"]);
assert!(finds("") && finds("NIGHT crim") && finds("їЖАК"));
assert!(!finds("crimson day"));
// A word does not go over the end of a text.
assert!(!finds("houra"));
assert!(Search::new("  ").is_empty() && !Search::new(" a ").is_empty());
```

- [ ] Run `cargo test -p lrs-editor search`: it does not compile. Implement it, and use it in `catalog::sensors` in place of the
  code there; the signature of `sensors` stays. Run again: this and `the_search_finds_names_and_ids` pass.
- [ ] Commit `refactor(editor): share the search of the sensor list`.

### Task 2: Remember what is collapsed

**Files:** `src/storage/settings.rs`, `src/ui/state.rs`

**Produces:**
- in `settings.rs`: `#[derive(Debug, Clone, PartialEq)] pub enum Part { Mine, Of(Repository) }` with
  `Part::parse(&str) -> Option<Self>` (`mine` or what `Repository::parse` takes), `Display`, and
  `Part::is(&self, &Self) -> bool`, which compares repositories with `Repository::is`;
  `Settings::collapsed(&self) -> &[Part]`, from `editor.collapsed`. It is a field of `Content`, because
  `Settings::set` does not write what leaves `Content` equal.
- in `state.rs`: `State::is_collapsed(&self, &Part) -> bool` and
  `State::set_collapsed(&mut self, part: &Part, is_collapsed: bool, cx: &mut Context<Self>)`, which writes the list
  through `set_config`, removes the key when the list is empty, and calls `tell` with a problem.

- [ ] Test `what_is_collapsed_is_read_from_the_config` in `settings.rs`: with
  `collapsed = ["mine", "A/b", "no name", 3]` in `[editor]`, `collapsed()` has two parts, and one of them `is` the
  repository `a/B`; with `collapsed = 1` and without the key it is empty, and `problem()` is `None`.
- [ ] Test `collapsing_is_kept_in_the_config` in `state.rs`, with a `Desk`: collapsing `Mine` and `a/b` writes
  `collapsed = ["mine", "a/b"]`; a new `Settings::load` has both; opening `A/B` leaves `["mine"]`; opening
  `Mine` removes the word `collapsed` from the file.
- [ ] Run `cargo test -p lrs-editor collaps`: they fail. Implement, run again: they pass.
- [ ] Commit `feat(editor): remember collapsed themes in the settings`.

### Task 3: Collapse the user's themes and repositories

**Files:** `src/ui/pages/mod.rs`, `src/ui/pages/themes.rs`, `src/ui/pages/gallery.rs`, `locales/en.yml`

**Consumes:** `Part`, `State::is_collapsed`, `State::set_collapsed`.

**Produces:** in `pages/mod.rs`, `fn arrow(part: &Part, is_open: bool) -> Button`: small, ghost,
`icons/chevron-down.svg` or `icons/chevron-right.svg`, the id `collapse-{part}`, a tooltip. The caller adds the click.

**Texts:** `themes.mine: "My themes"`, `themes.collapse: "Hide the themes"`, `themes.expand: "Show the themes"`,
`gallery.new-versions: "New versions: %{count}"` (one text for every number, so that it can be translated).

The heading of the user's themes is above their cards: arrow, name, number. The one of a repository is: arrow, link, number once the list is
here, new versions in `theme.warning` if there are any, and the button to remove it. The new versions are the cards whose
`step` is `Update` or `AddNewVersion`. Ids for tests: `count-{part}` and `new-versions-{part}`. Collapsed parts
draw no cards and no line such as `failed-…`; `load` does not change. `remove_repository` also opens the part, after the
repository is out of the settings.

- [ ] Test `the_users_themes_can_be_collapsed` in `themes.rs`: a click on `collapse-mine` hides `theme-a` and `theme-b`
  and keeps `count-mine`; leaving the page and coming back changes nothing; a second click shows them.
- [ ] Test `a_broken_config_collapses_nothing` in `themes.rs`: write `theme = = 1` to the config, click `collapse-mine`:
  there is a notice, the file is the same, and `theme-a` is still there.
- [ ] Test `a_collapsed_repository_tells_new_versions` in `gallery.rs`: add `red` from our repository, collapse `mine` and the
  repository, put `version = "2"` on GitHub and press `refresh-gallery`: `gallery-{OURS}/red` and `theme-red`
  are not seen, `new-versions-{OURS}` is. Before the change on GitHub it is not.
- [ ] Test `a_theme_added_to_collapsed_ones_is_counted` in `gallery.rs`: collapse `mine`, add `red`: `theme-red` is not seen,
  and `page.cards` of `ThemesPage` has three cards (a `#[cfg(test)]` way to count them is fine).
- [ ] Test `a_removed_repository_is_not_remembered_as_collapsed` in `gallery.rs`: collapse `a/b`, remove it: the
  config does not contain `a/b`.
- [ ] Run `cargo test -p lrs-editor collaps`: the new ones fail. Implement, then run `cargo test -p lrs-editor`: all pass.
- [ ] Commit `feat(editor): collapse themes and repositories`.

### Task 4: Search themes

**Files:** `src/ui/pages/themes.rs`, `src/ui/pages/gallery.rs`, `src/ui/window.rs` (`ThemesPage::new` gets `window`),
`locales/en.yml`

**Consumes:** `Search`, `arrow`.

**Produces:** in `gallery.rs`, `GalleryView::set_search(&mut self, search: Search, cx: &mut Context<Self>)` and
`GalleryView::found(&self) -> Found` with `pub enum Found { Themes, Loading, Nothing }`: `Themes` if a card matches,
or else `Loading` if a list or the content of a card is not here yet, or else `Nothing`.

**Texts:** `themes.search: "Search themes"`, `themes.nothing-found: "No such theme"`; `gallery.loading` is there already.

- The field is beside *New theme*, with `clean_on_escape()` and `cleanable(true)`, the id `search-themes`, and the width of
  `ADDRESS_WIDTH`. On `InputEvent::Change` the page passes a new `Search` to the gallery.
- A user's card is matched by name, folder, description and author, so `Content` keeps the `About`. A card of the
  gallery is also matched by `owner/name`. A card without content has only its folder and repository.
- During a search, a part with matches is open, whatever the settings say, and its number is that of the matches; its arrow
  is disabled. A part without matches is not drawn, heading included. `new-versions` still counts all of its cards.
- With no match in either view, one line stands where the user's cards would be: `still-looking` with
  `gallery.loading` while a user's card has no content or the gallery says `Loading`, else `nothing-found`.
- The page observes the gallery, or this line would stay when a theme arrives.

- [ ] Test `the_search_looks_everywhere` in `gallery.rs`. Our repository has `red` (`name = "Crimson"`,
  `description = "A rainy night"`, `author = "Ann"`) and `blue`; `a/b` has `green`; `a/b` and `mine` are
  collapsed. For each search, exactly these cards are seen:

| Search | Cards |
|---|---|
| `CRIM`, `night rainy`, `ann`, `red` | `gallery-{OURS}/red` |
| `a/b` | `gallery-a/b/green` |
| `test` (the name of the others in `theme_text`) | `theme-a`, `theme-b`, `blue`, `green` |
| `zzz` | none, and `nothing-found` |
| only spaces, or Escape after `zzz` | `red` and `blue`; `collapse-mine` and `collapse-a/b` are there, their cards are not |

  After loading, `github.asked()` is 0 for the whole test. Replace the name in the text of `theme_text`, so that the
  file has one `name`.

- [ ] Test `a_theme_that_is_still_loading_is_found_later` in `gallery.rs`: after loading, set the `content` of `red` to
  `None`, search `crim`: `still-looking` is seen. Put the content back and notify: the card is seen and the line is not.
- [ ] Test `a_theme_renamed_out_of_the_search_is_saved` in `themes.rs`: search `test`, rename `b` to `Yours`: the
  file has the new name, `theme-b` is not seen, `theme-a` is.
- [ ] Run `cargo test -p lrs-editor ui::pages`: they fail. Implement, run again: they pass.
- [ ] Commit `feat(editor): search themes`.

### Task 5: Check the whole

- [ ] Run `just check`: no warnings, all tests pass.
- [ ] Run `just editor --data target/data --fake` and compare the page with the sketch in the spec, also with a narrow window. Do not
  press *Use on display* or *Start*: they open the port.
- [ ] Go through *Done when* in issue #40. The pull request says `Closes #40`, and is opened only when the owner asks.
