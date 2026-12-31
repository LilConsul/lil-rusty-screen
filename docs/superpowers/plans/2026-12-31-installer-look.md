# The look of the installer: implementation plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development or superpowers:executing-plans to
> implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** The installer has our own design, a choice of the folder and two settings, four languages and its own icon.

**Architecture:** Inno Setup stays. `setup.iss` keeps the sections and the logic of installing; what is drawn moves into files of
its own. The pictures are rendered from one HTML page by a command of `xtask`, and committed.

**Tech Stack:** Inno Setup 6.7 (Pascal Script), Rust (`xtask`, `lil-rusty-screen`), Edge without a window for the pictures

**Spec:** `docs/superpowers/specs/2026-12-31-installer-look-design.md`

## Global Constraints

- Inno Setup 6.7.1 or newer; no `WizardStyle` other than `modern light`, because styles break the folder window.
- `AppId`, `/SILENT`, `/EDITOR=`, `AppMutex` and `--stop` do not change.
- Window 640 x 390, column 32 to 312, corners 4. Colors: background `#12030a`, button `#ff3b57`, text on it `#1c0510`, text `#fff0ee`,
  labels `#ff9aaa`, lines `#8a1b36`.
- The installer grows by at most 2 MB.
- Builds and tests run on 4 cores with low priority. Nothing is installed over the owner's program and their monitor is not
  stopped without their word.

## Review Focus

- `PrepareToInstall` refuses, for example because the editor's file is in use: the user reads why and can go back. Task 3.
- The chosen folder is the root of a drive, or already ends with `lil-rusty-screen`: the name is added once. Task 3.
- An update with `/SILENT` on a PC where the start with Windows is off: it stays off. Task 4.
- A Ukrainian or Polish text is longer than its button: it still fits. Task 5.
- High contrast is on: every choice is there on standard pages. Task 5.

## Files

- `installer/setup.iss`: sections, stopping the monitor, settings. `installer/look.iss`: the drawn pages.
  `installer/folder.iss`: the folder window. `installer/texts.iss`: languages.
- `installer/art/`: `page.html`, `crab.png`, `icon.html`. `installer/pictures/`: the rendered files. `installer/setup.ico`.
- `xtask/src/pictures.rs`: renders them. `xtask/src/package.rs`: the compiler and a test.

### Task 1: Tell about a failed update at once

**Files:** modify `crates/lil-rusty-screen/src/{updates.rs,tray.rs}`

- [ ] Test `a_failed_update_is_told_at_the_start`: with `started` in the file and `check` turned off, `rig.updates.started()` tells
  `The update to 0.2.0 failed` once; a second call tells nothing. While the tray is hidden it stays for `look`.
- [ ] Run `cargo test -p lil-rusty-screen updates`: it fails.
- [ ] Implement `pub fn started(&self)`, which calls `tell_failed`. `tray.rs` calls it for `WM_ADD`, after `tray.add(window)` and without
  holding the lock of the tray, because `tell` takes it.
- [ ] The tests pass. Commit `fix(monitor): tell about a failed update at once`.

### Task 2: The pictures and the icon

**Files:** create `installer/art/*`, `installer/pictures/*`, `installer/setup.ico`, `xtask/src/pictures.rs`; modify `xtask/src/main.rs`,
`xtask/Cargo.toml`, `justfile`

**Produces:** `just installer-pictures`. For each scale `S` of 100, 150 and 200: `S-start.png`, `S-work.png`, `S-end.png`, `S-go.png` (160 x 40),
`S-change.png` (80 x 24), `S-on.png`, `S-off.png` (16 x 16), and `S-p00.png` to `S-p50.png`, only the part of the display with the numbers.

- [ ] Tests in `pictures.rs`: `every_picture_is_there` (each name above for each scale, with the size times the scale);
  `they_stay_small` (all together under 2 MB); `the_icon_has_all_sizes` (16, 20, 24, 32, 48, 64, 256 in `setup.ico`).
- [ ] They fail. Move the page of the draft to `installer/art/page.html`; the theme comes from `docs/themes/images/crimson-hour.png`.
- [ ] Implement `pub fn pictures(root: &Path) -> Result`: one tall screenshot by Edge per scale, then cut. The icon is a container around PNG files.
- [ ] The tests pass. **Show the icon at 16, 32 and 256 pixels to the owner, and go on with their word.**
- [ ] Commit `feat(installer): add pictures and an icon`.

### Task 3: The drawn pages

**Files:** create `installer/{look,folder,texts}.iss` (English only for now); modify `installer/setup.iss`, `xtask/src/package.rs`

**Produces:** `function PickFolder(var Path: String): Boolean`, `function WithName(const Path: String): String`,
`Settings: TInputOptionWizardPage` with `Values[0]` for the start with Windows and `Values[1]` for the shortcut. The drawn check boxes
only show and change these values, so that the standard page works too.

- [ ] Test `the_installer_compiles` in `package.rs`: ISCC compiles `setup.iss` with two small files as programs. Without Inno Setup it
  says so and passes; on GitHub (`CI` is set) it fails.
- [ ] Move the code of the draft into the files. `setup.iss` stops with a message if Inno Setup is older than 6.7.1.
- [ ] The page for problems shows the text of `PrepareToInstall` and *Back*, which calls `BackButton.OnClick`.
- [ ] A copy with another `AppId`, name and folder, made by the test script in the scratch folder, for trying: each page, `D:\` becomes
  `D:\lil-rusty-screen`, `D:\lil-rusty-screen` stays, a locked file leads to the problem page and back.
- [ ] Measure the flicker as in the draft: no white in three runs. Commit `feat(installer): draw the pages`.

### Task 4: The settings and updates

**Files:** modify `installer/setup.iss`, `installer/look.iss`

- [ ] At the start, `Values` are read: for a first installation on and off; else whether `Run` has the monitor in `{app}` and Task Manager
  did not turn it off (the first byte of `StartupApproved\Run` is odd), and whether the shortcut exists.
- [ ] After the installation and only if not silent, `Run` gets `"{app}\lil-rusty-screen-monitor.exe"`, as `autostart.rs` writes it, or loses it.
  The shortcut is made or deleted. The section `[Tasks]` goes away.
- [ ] The delay only if `not WizardSilent`. `CurInstallProgressChanged` moves the numbers in both cases.
- [ ] Try with the copy: first installation, over it with changed settings, `/SILENT` with the start turned off (it stays off, and the time is
  as before), uninstalling (`Run` and the shortcut are gone).
- [ ] Commit `feat(installer): choose the start with Windows and a shortcut`.

### Task 5: Languages, the uninstaller, high contrast and scale

**Files:** modify `installer/{texts,look,setup}.iss`

- [ ] `en`, `uk`, `ru` and `pl`, with `ShowLanguageDialog=no`. ISCC fails if a language lacks a text, so the test of task 3 covers this.
- [ ] In a debug build of the script (`/DMeasure`), each text on a button and each title is measured against its place, and the setup
  stops with the name of one that is too wide. Run it in the four languages.
- [ ] `InitializeUninstallProgressForm` sets the colors and the dark title bar.
- [ ] `IsPlain`: high contrast by `SystemParametersInfo`, or `/PLAIN` for trying. Then nothing is drawn and no page is skipped.
- [ ] Look at each page: four languages, 100 and 150 %, `/PLAIN`; then only with the keyboard: Tab, Space, Enter, Escape.
- [ ] Commit `feat(installer): add languages, colors for the uninstaller and high contrast`.

### Task 6: The whole installer

- [ ] `just check` passes. `just package`: note the size before and after.
- [ ] Update `AGENTS.md` (the files, `just installer-pictures`) and the README (*Start with Windows* is in the installer now).
- [ ] **With the owner:** the real installer over 0.1.0, then an update from the tray and one from the editor, with the local server as
  before. Themes and `config.toml` stay the same.
- [ ] Open the pull request with pictures of all pages. It closes #77. The owner merges it. Then `/release minor` goes on, with new notes.
