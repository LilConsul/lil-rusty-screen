# The look of the installer: design

Date: 2026-12-31. Project: lil-rusty-screen (`installer/`, `xtask`, one change in the monitor). Issue: #77, a part of #75.

Items marked **(call)** were decided by the author of this document, not by the owner, and are open to correction.

## Why

The installer is the first thing that people see of the program, and it looks like any other. Its icon is the one of the
editor. The owner wants a design of our own, with a choice of the folder and settings, before 0.2.0 is released.

## Goals

- One screen, one click: the picture, the folder, two settings and *Install*.
- Everything is drawn in our colors, also the progress and the uninstaller.
- An update from the program stays as quick as now and asks nothing.

## Non-goals

- A translation of the editor (#60), a signature, choosing a theme in the installer.
- The portable version: it has no installer.

## Approaches

1. **Inno Setup, with everything drawn by our own code. Chosen by the owner after a draft.** No new program is needed, and
   updates, uninstalling and the `AppId` stay as they are.
2. **A style of Inno Setup with our colors.** Less code, but no large picture with progress on it. Its styles also paint over
   the folder window of Windows and leave white areas there.
3. **An installer of our own.** Free in everything, but uninstalling, updating and repairing would have to be written again.

Of the looks shown to the owner (a city, a display, a large crab), they chose the display, seen from close by and tilted.

## The pages

The window has 640 x 390 points. The left column is 280 wide and starts at 32. The display is on the right, tilted, and goes
over the right and lower edge.

| Page | Left | On the display |
| --- | --- | --- |
| Start | Title, folder with *Change*, two check boxes, *Install* | The crab |
| Progress | Title, one line | The percentage and a bar of 20 parts, both completely visible |
| Problem | What `PrepareToInstall` says, *Back* | The crab |
| End | Title, one line, *Open the editor*, a small *Close* **(call)** | The theme Crimson Hour |

- Distances are 8 between things, 16 to 24 between groups. Corners are 4, as in the editor.
- The title of the start page has two lines: "Small screen," and "big crab".
- **Folder.** A long path is shortened in the middle; the whole one is in the tooltip. *Change* opens the folder window of
  Windows. `\lil-rusty-screen` is added if the chosen folder has another name.
- **Settings.** *Start with Windows* is on for a first installation, *Shortcut on the desktop* is off.
- **An installation over an older one** keeps the folder and has no *Change*. The check boxes show what is set now, and the
  button says *Update* **(call)**. If Task Manager turned the start off, that box is off and cannot be changed, because only
  Task Manager can turn it on again **(call)**.
- A folder with a portable copy is refused. For any other existing folder, a full disk or a long path, the messages of Inno Setup appear.
- **Progress** takes about 2.5 seconds at least, but only when the user started the installer.
- **An update from the program** (`/SILENT`) shows only the progress page, without this delay, and changes no setting.
- Nothing flickers while the numbers change.

## Around it

- **Icon.** The crab with an arrow down. At 16 and 32 pixels it is a simpler drawing. The programs keep their icon. The
  owner sees it before it is final.
- **Languages.** English, Ukrainian, Russian and Polish, by the language of Windows, and English for all others.
- **Uninstaller.** The dark red background and light text, without a picture, because that would need another file in the
  folder of the program **(call)**.
- **High contrast.** The standard pages of Inno Setup, with all the same choices.
- **Scale.** Sharp pictures for 100, 150 and 200 %. Others use the next larger one.
- **Keyboard and screen readers.** Tab reaches every control, Space and Enter use it, and the check boxes say their state.
- **An update that failed** is told by the monitor right after it starts again. Until now it took 2 minutes.

## Constraints

- Inno Setup 6.7.1 or newer. GitHub's `windows-latest` has 6.7.1.
- `AppId`, `/SILENT`, `/EDITOR=`, `AppMutex` and stopping the monitor with `--stop` do not change: version 0.2.0 and later
  update themselves this way.
- The installer grows by at most 2 MB **(call)**.
