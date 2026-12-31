# Updates and the editor's header: design

Date: 2026-12-31. Issue: #39, a part of #75. Project: lil-rusty-screen (both programs and the installer).

Items marked **(call)** were decided by the author of this document, not by the owner, and are open to correction. This
document replaces the part *Updates* of `2026-12-26-first-release-design.md` where the two differ.

## Why

The program cannot tell anybody about a new version. The owner wants this done properly, with a button in a better
structured header of the editor. The editor is not opened often, so the monitor has to offer updates too.

## Goals

- People who set up the display once and forgot about the program learn of a new version, and install it with a click.
- The monitor uses no more memory or processor time than today, except during one short request a day.
- The header says what belongs to the program and what belongs to the open theme.

## Non-goals

- Updates without a click, a code signature, other channels than the latest release.
- An update of the portable version, or of one from `cargo install`, in place.
- Moving the zoom or *Reset*. The owner saw both ideas and did not pick them.
- A smaller window and other uses of space (#42), translations of the tray menu (#60).

## Anti-goals

- The monitor becomes heavier, even a little, for the sake of updates.
- The display stays dark after an update that failed, or shows an old picture because the monitor was killed.
- Unsaved changes in the editor, themes or `config.toml` are lost.
- A notification comes back for a version that was already announced.

## Approaches

**What the monitor does.** The owner picked the third:

1. Only a button in the tray menu. No requests in the background, but only those who look find out.
2. A silent check once a day; the menu item changes. Seen only by those who open the menu.
3. **The same, and one Windows notification for each version.** It can be turned off in *Settings* and in the file.

**Where the check runs.** A test program with the code of `web.rs` was measured: one request took 0.3 s and left 1.3 MB of
private memory behind (6.4 MB of working set), still there after a minute. The monitor has about 13.6 MB private.

1. A thread in the monitor. The least code, but the memory stays until the monitor ends.
2. **A short process: the monitor starts its own program with another argument.** Nothing stays behind, for a little more
   code. The owner picked this one.
3. The task scheduler of Windows. It leaves something in the system, and breaks when a portable folder is moved.

**The header.** The owner saw mockups at 900 px, the smallest window:

1. One row with separators. No height is lost, but the status shrinks to a dot.
2. **Two rows: the program above, the theme below, over the whole width.** It costs 36 px on the page *Editor*. The owner
   picked this one, also over a second row above the screen alone.
3. One row with the tabs in the middle. The update is only an icon there, which is easily missed.

Of three additions, the owner picked the list of themes in the lower row.

## The header

```
[Editor] Themes  Settings                 ● The display is up to date  [Update to 0.2.0]  – □ ×
[undo][redo] | [Crimson Hour ● v]                        [Reset] [Save] [Show on display]
```

- The upper row is the title bar and the same on every page: tabs, status, update. The status shortens first when there is
  no room; the update button never does.
- The lower row is only on the page *Editor*. Ctrl+S works on every page, as today.
- The name of the theme is that in its text, with a dot while there are unsaved changes. A long name shortens. Without an
  open theme the button says *Open a theme*. **(call)**
- A click opens the list of the user's themes by name, with a mark at the open one. It scrolls when it is long. **(call)** It
  has a search field from 10 themes on, made with `src/search.rs` from `feat/search-themes`; if that is not merged yet, the
  list comes without it.
- A choice opens the theme in the editor through `EditorWindow::open_theme`, which already asks about unsaved changes. It
  does not change what the display shows; *Show on display* does.
- The list is read when it opens. A theme that does not load is there with the name of its folder, and opening it says
  why, as on the page *Themes*. **(call)**

## Checking for updates

- `GET https://api.github.com/repos/LilConsul/lil-rusty-screen/releases/latest`, which leaves out drafts and prereleases.
  It says nothing about the user or the PC, though GitHub sees the IP address.
- A release is newer if its three numbers are higher than those of the program. An answer with another kind of version is
  a failed check.
- `updates.check` in `config.toml` is the switch for both programs, on by default. **(call)** It is not
  `editor.check_updates`, as the first design had it, because the monitor reads it too. When it is off, nothing is asked
  without a click; the manual checks still work.
- `updates.json` beside `config.toml` keeps what both programs share: when GitHub last answered, the newest release (version,
  page, name, address, size and SHA-256 of the installer), the version that was announced, and an update that was started.
  It is written to a temporary file and renamed. A missing or broken file means that nothing is known. **(call)**

**In the monitor.**

- A timer of the tray's window fires 2 minutes after the start and then every hour. It compares the time with
  `updates.json`, and does nothing if the last answer is younger than 24 hours. This is the only thing that runs between checks.
  A clock that was set back does not stop the checks. **(call)**
- When a check is due, the monitor starts itself with `--check-updates` and its own `--data`, without a window. That process
  asks, writes `updates.json` and ends. The exit code says whether the check worked. A thread that lives as long as
  the process waits for it, and ends it after 60 seconds.
- Without a connection nothing is shown, and the next timer tries again.
- A new version is announced once: *lil-rusty-screen 0.2.0 is available*. `Shell_NotifyIconW` can do this without a new
  dependency. A click on it opens the editor and installs nothing. **(call)** Without an editor beside the monitor, it opens
  the page of the release.

**In the editor.** It uses the same file, so both together ask once a day. It looks at the start and then every hour while it is
open, and asks on a thread of its own when a check is due. This covers a monitor that does not run.

## The tray menu

```
Open editor
Turn display off
----------------
Check for updates      or  Update to 0.2.0  or  Downloading 0.2.0 (disabled)
----------------
Exit
```

- *Check for updates* always answers with a notification: a new version, *You have the latest version*, or what is wrong.
- *Update to 0.2.0* updates without the editor. If the editor is open, it comes to the front instead, and its button does
  the update, because it knows about unsaved changes. **(call)**
- Opening the menu only reads `updates.json`.

## The editor

| State | Button in the header |
|-------|----------------------|
| Nothing newer | none |
| A newer version | *Update to 0.2.0* |
| Downloading | *Downloading 42 %*, filled as far as it is |
| The installer starts | *Installing...* |
| Failed | *Update failed*; a click says why, and offers *Try again* and the page of the release |
| Cannot update in place | *Get 0.2.0*, which opens the page of the release |

*Settings* gets the group *Updates*: the version, *Check now* with its answer beside it, and the switch *Check for updates*.

## Installing

1. The editor asks about unsaved changes, with the question it has for closing. *Cancel* stops the update.
2. The installer is downloaded into a new folder in `%TEMP%`. From the tray, the process `--install-update` does this.
3. Its size and SHA-256 must be those from GitHub. Otherwise it is deleted and never started. A release without them is
   only offered as a page.
4. The editor asks again if there are new unsaved changes. The process of the tray looks again whether an editor was
   opened meanwhile, and if so, stops and brings it to the front.
5. The program writes the started update to `updates.json`, starts the installer in silent mode and ends. The editor gives
   up its mutex `editor-open` first, because the installer looks for it at once; if the installer does not start, the
   editor takes the mutex again and stays open.
6. The installer stops the monitor with `--stop`, replaces the files and starts the monitor if it ran. It opens the editor only if
   the update came from there, for which it gets a parameter of its own.

**If the installer fails** after the programs have closed, it starts what it stopped, in the old version. A program that finds a
started update in `updates.json` but is still older says that the update failed: the editor with its button, the monitor
with a notification. It then forgets the started update. A program that has reached the version only forgets it.

**Who can update in place.** Only an installed program: the uninstaller of Inno Setup (`unins*.exe`) is beside it, and there
is no `portable.txt`. The portable version, one from `cargo install` and a development build offer the page of the
release. So does a program with `--data`, because the installer would start it again without that. **(call)**

The hash finds damaged downloads. It does not help if somebody takes over the GitHub account; only a signature would.

Version 0.1.0 has none of this, so its users install the next version by hand once. Its release notes should say so.

## Code

- **(call)** A new crate `crates/lrs-update` holds what both programs need: `web.rs`, moved from the editor, with SHA-256 and
  progress; the answer of GitHub and versions; `updates.json`; whether a program can update in place; the download and
  the start of the installer. It does not know the display, a window or the tray. It is published on crates.io with
  the others.
- `lrs-control` gets `updates.check` in `Config` and the path of `updates.json` in `Paths`. The channel between the programs
  does not change, so `PROTOCOL` stays.
- The monitor loads WinHTTP only in the short processes (`/DELAYLOAD`). Otherwise Windows loads it at every start.
- The monitor gets a file for the timer, the two short processes and their results; `tray.rs` keeps the menu and gets the
  notifications.
- The editor's header moves from `ui/window.rs` to a file of its own. The logic of the update button is outside `ui/`.
- Texts of the editor go through `t!`. The tray stays in English, as it is.
- `AGENTS.md` gets the new crate, `docs/settings.md` the new key and what is asked of GitHub, and `docs/editor.png` is taken again.

## How it is checked

- Tests without the network, with a small local server or prepared answers: newer, equal, older and strange versions; a
  missing hash; a wrong size and hash; a broken download; a broken `updates.json`; when a check is due, also after the clock
  was changed; one notification for each version; the menu and the button in every state; the switch.
- Tests of the header: the lower row is only on *Editor*, nothing overlaps at 900 px with an update button, and the list of
  themes asks about unsaved changes.
- Debug builds take `--updates <address>`, for the whole way with a local server and an installer of a higher version.
- The memory of the monitor before and a minute after a check, which must not differ beyond noise.
- By hand, only with the owner's word, since it stops the monitor of this PC: an update from the editor and from the tray, one
  that fails while the files are replaced, and the owner's themes and settings compared before and after.

## Order

Two pull requests, each of use alone: (1) the header with the list of themes, (2) updates.

## Left to the builder

The names of files, types and arguments that are not given here, exact texts, colors from the theme of the editor, and
how the installer notices that it failed.
