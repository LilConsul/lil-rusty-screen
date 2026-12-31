# Editor Header Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** The editor's header has a row for the program and a row for the open theme, whose name opens a list of the user's themes.

**Architecture:** `EditorWindow` keeps its logic; what draws the header moves to `ui/window/header.rs`, a child module that may
use the private fields of the window. The list is a `Popover` with a view of its own, which tells the window what was picked.

**Tech Stack:** Rust, GPUI through `gpui-kit`, `toml_edit`.

**Spec:** `docs/superpowers/specs/2026-12-31-updates-design.md`, the part *The header*. Updates are the next plan.

## Global Constraints

- Only `crates/lrs-editor`, `docs/editor.png` and, if needed, one line in `AGENTS.md` change. No new crates.
- Texts go through `t!` with a key in `locales/en.yml`; distances and corners come from `ui/style.rs`.
- The smallest window stays 900 x 620, and nothing overlaps there.
- Buttons in the title bar stay cut out of the caption (`occlude`), or Windows takes their clicks.
- Few comments, and only for what is hard or important.
- Builds and tests run on 4 cores with low priority: the owner works on this PC. In PowerShell, first
  `$env:CARGO_BUILD_JOBS=4; $env:RUST_TEST_THREADS=4; (Get-Process -Id $PID).PriorityClass='BelowNormal'`.
- Before the start: `git fetch`, and rebase on `origin/main`. If `crates/lrs-editor/src/search.rs` is there, the list gets a search
  (Task 2); if not, leave out what is marked *search*, and say so in the pull request.

## Review Focus

- A theme with a name of 60 letters at 900 px: the name shortens, and all buttons stay in the window. Task 1.
- The open theme did not load: the button says *Open a theme*, and the list still opens another one. Task 2.
- A theme in the list has a broken `theme.toml`: it is there with the name of its folder. Task 2.
- The user picks a theme with unsaved changes and answers *Cancel*: the old theme and its changes stay. Task 2.
- The user picks the theme that is already open: nothing is asked or lost, and the list closes. Task 2.

### Task 1: Two rows

**Files:** create `src/ui/window/header.rs`; modify `src/ui/window.rs`, `locales/en.yml`

**Produces:** in `header.rs`, `impl EditorWindow { pub(super) fn title(&self, cx: &mut Context<Self>) -> impl IntoElement + use<>;
pub(super) fn tools(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> }`. `status`, `tabs` and `bar` move there; `bar` is
split into the two. `title` has the tabs, room, and the status; `tools` has undo, redo, a line, the name, room, *Reset*, *Save*,
*Show on display*. The ids `undo`, `redo`, `reset`, `save`, `show`, `status` and `page-*` stay; the row is `tools`, and the
name is `theme-name`.

**Text:** `bar.no-theme: "Open a theme"`.

`tools` is 36 px high, has the colour of the title bar and its border below, and is a child of the window under `TitleBar` only on
`Page::Editor`. The name comes from `document().head("name")`, with `text_ellipsis`; a dot in `warning` follows it while
`State::is_saved` is false.

- [ ] Write the tests in `window.rs`, beside the others:

```rust
#[gpui_kit::test]
async fn the_tools_are_only_on_the_editor_page(cx: &mut TestAppContext) {
    let rig = Rig::open(BOX, cx).await;
    for (page, has_tools) in [("page-themes", false), ("page-settings", false), ("page-editor", true)] {
        rig.act(cx, |_, window, cx| window.click(page, cx));
        rig.act(cx, |_, window, _| {
            for id in ["tools", "undo", "save", "show"] {
                assert_eq!(window.try_find(id).is_some(), has_tools, "{page}: {id}");
            }
            assert!(window.try_find("status").is_some());
        });
    }
}

#[gpui_kit::test]
async fn a_long_name_leaves_room_for_the_buttons(cx: &mut TestAppContext) {
    let rig = Rig::open(BOX, cx).await;
    cx.simulate_window_resize(rig.window, SMALLEST);
    rig.edit(cx, |editing| {
        let name = "Wide ".repeat(12);
        editing.change(None, |document| document.set_head("name", name.into())).unwrap();
    });
    rig.act(cx, |_, window, _| {
        let [name, reset, show] = ["theme-name", "reset", "show"].map(|id| window.find(id).bounds());
        assert!(name.right() <= reset.left() && show.right() <= SMALLEST.width);
        assert!(name.size.width > px(100.0));
    });
}
```

- [ ] Change `the_buttons_in_the_title_bar_do_not_move_the_window`: its ids are now `page-editor`, `page-themes`, because `save` has
  left the caption.
- [ ] Run `cargo test -p lrs-editor window`: the new tests fail. Implement, run again: all pass.
- [ ] Commit `feat(editor): give the open theme its own row in the header`.

### Task 2: The list of themes

**Files:** create `src/ui/window/theme_list.rs`; modify `src/ui/window.rs`, `src/ui/window/header.rs`, `src/storage/themes.rs`,
`locales/en.yml`

**Produces:**
- in `themes.rs`: `pub fn names(paths: &Paths) -> Vec<(String, String)>`, the folder and the name of each theme, sorted by the
  name without regard to case. It reads only `name` with `toml_edit`, and does not load the theme.
- in `theme_list.rs`: `pub struct ThemeList`, a view with `ThemeList::new(themes: Vec<(String, String)>, open: Option<String>,
  window: &mut Window, cx: &mut Context<Self>) -> Self`, which emits `pub struct Chosen(pub String)` with a folder.

**Texts:** `bar.themes-tooltip: "Open another theme"`, *search:* `bar.search-themes: "Search themes"`, `bar.nothing: "Nothing found"`.

The name of Task 1 becomes a small button `theme-name` with a caret, in a `Popover` (`.open`, `.on_open_change`). The window reads
`themes::names` and makes a new `ThemeList` each time it opens, and drops it when it closes. Rows have the ids `open-{folder}`,
the open theme has the icon of a check, and the list scrolls above 320 px. *search:* from 10 themes on, a field `search-list` above the rows uses
`Search::finds(&[name, folder])` and has the focus. `Chosen` closes the list and calls the existing `open_theme`. Without
`State::paths` (only in tests) the list is empty.

- [ ] Test `names_come_from_the_themes` in `themes.rs`: the folders `z` with `name = "Alpha"`, `a` with `name = "beta"`, `m` with the
  text `name = `, and `empty` without a file give `[("z", "Alpha"), ("a", "beta"), ("m", "m")]`.
- [ ] Tests in `theme_list.rs`, with `Desk` (its themes `a` and `b` are both named *Test*):

```rust
#[gpui_kit::test]
async fn a_theme_opens_from_the_list(cx: &mut TestAppContext) {
    let desk = Desk::open("list-opens", cx).await;
    desk.click("theme-name", cx);
    desk.click("open-b", cx);
    assert_eq!(desk.state(cx, |state, _| state.open_folder().map(str::to_owned)).unwrap(), "b");
    assert!(desk.rig.act(cx, |_, window, _| window.try_find("open-b").is_none()));
    // The display still shows the other one.
    assert_eq!(load_config(&desk.paths).unwrap().theme, "a");
}

#[gpui_kit::test]
async fn unsaved_changes_are_asked_about(cx: &mut TestAppContext) {
    let desk = Desk::open("list-asks", cx).await;
    desk.rename("New", cx);
    // The open one: nothing to ask.
    desk.click("theme-name", cx);
    desk.click("open-a", cx);
    assert!(!cx.has_pending_prompt());
    desk.click("theme-name", cx);
    desk.click("open-b", cx);
    cx.simulate_prompt_answer("Cancel");
    cx.run_until_parked();
    assert_eq!(desk.state(cx, |state, _| state.open_folder().map(str::to_owned)).unwrap(), "a");
    assert!(!desk.state(cx, |state, _| state.is_saved()));
}
```

- [ ] Test `another_theme_opens_when_one_is_broken`: overwrite `a/theme.toml` with `name = `, open the window with that error, see
  *Open a theme* (`t!("bar.no-theme")`), pick `open-b`, and `State::editing` is there. `Desk::with` is private to `state.rs`:
  make it `pub(crate)`.
- [ ] *search:* test `a_long_list_can_be_searched`: 10 themes show `search-list`, and the text `7` leaves only `open-t7` of
  `t0` to `t9`; with 9 themes there is no field.
- [ ] Run `cargo test -p lrs-editor list`: they fail. Implement, run again: they pass.
- [ ] Commit `feat(editor): open another theme from the header`.

### Task 3: Finish

- [ ] `just check` passes.
- [ ] Run `just editor --data target/data --fake` for the owner to look at, at 900 px and at the usual size: a long name, the list, all
  three pages. It opens no port unless *Show on display* or *Start* is pressed, so do not press them. End only this process.
- [ ] Take `docs/editor.png` again, with the theme *Crimson Hour* and the same window size as now.
- [ ] Commit `docs: show the new header`. Ask the owner before pushing and opening the pull request.
