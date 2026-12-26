# First release: design

Date: 2026-12-26. Project: lil-rusty-screen (both programs, the installer, GitHub workflows, README).

Items marked **(call)** were decided by the author of this document, not by the owner, and are open
to correction.

## Why

The owner wants to release version 0.1.0: the monitor and the editor, which people can download and use without Cargo.
Everything is set up in the editor. The README is to be short, say how to install the program, and show every theme.

I think it is for owners of these displays who are not developers.

## Goals

- `lil-rusty-screen-0.1.0-setup.exe` and `lil-rusty-screen-0.1.0.zip` on the GitHub page *Releases*.
- Both programs start on a clean Windows 11, without the Visual C++ runtime.
- Every theme of the repository can be added in the editor, and a new one needs no release.
- The editor finds a new version and installs it.
- Both programs, the installer and the shortcut have the icon that the owner chose: the crab.
- A short README with all themes, which `just docs` keeps up to date.

## Non-goals

- The console tool is not in the release. It stays for developers.
- A code signature, winget, ARM, and a program for all users of a PC.
- Updates without a click.
- Updates of themes that the user has added. A second copy can be added beside the first.
- Adding a theme from a file or from another repository.

## Anti-goals

- An update or the uninstaller changes or deletes the user's themes or `config.toml`.
- The display keeps an old picture because its monitor was killed.
- The editor closes for an update and loses unsaved changes.

## Approaches

**Package.** The owner picked both of these:

1. An installer: a shortcut, a fixed folder, updates and removal. It needs a script for Inno Setup.
2. A zip: nearly free, but it has no shortcut, and *Start with Windows* breaks when the folder is moved.

**Updates.** The owner asked for updates from the editor, at its top or in *Settings*:

1. **The editor downloads and starts the installer.** One click for the user. The owner approved this one.
2. The editor opens the page of the release. Less code, but the user does the work. The zip version does this.

**Themes.** The owner wants themes to come from GitHub, without a release and without all of them in the programs:

1. **A gallery in the editor: the user adds what they like.** The owner picked this one.
2. The editor downloads all themes by itself. Folders appear that nobody asked for, and deleted ones come back.
3. Importing a file. It needs no network, but the user has to find themes elsewhere.

## The installer

- Inno Setup, script `installer/setup.iss`. For the current user, without administrator rights, in
  `%LOCALAPPDATA%\Programs\lil-rusty-screen`.
- It installs the two programs and `LICENSE`, and makes a shortcut to the editor in the Start menu. A shortcut on
  the desktop is offered, and is off **(call)**. At the end it offers to open the editor.
- Before it replaces or removes files, it stops the monitor and waits until the display is off. For this the monitor
  gets the argument `--stop`: it sends `Stop` through the channel and waits for the end. Its exit code says whether a
  monitor ran, did not run, or did not stop. In the last case the installer asks the user to choose *Exit* in the
  monitor's menu next to the clock, and to try again. It never kills the monitor.
- An open editor is closed by the user. An update closes it itself.
- If a monitor ran before, it runs again after an update.
- The uninstaller removes the *Start with Windows* entry, only if it points into its own folder. It leaves
  `%APPDATA%\lil-rusty-screen` alone.

## The zip

One folder with the two programs and `LICENSE`. The editor tells the versions apart by the uninstaller beside it **(call)**.

## Updates

- The editor asks `https://api.github.com/repos/LilConsul/lil-rusty-screen/releases/latest`. That address leaves out
  drafts and prereleases. The request says nothing about the user or the PC, though GitHub sees the IP address, as with
  any web page.
- **(call)** It asks at the start and then every 24 hours while it is open. No time is stored. The owner was told "once
  a day"; this is simpler, and the editor is not opened often.
- No connection or a strange answer is not shown, except after *Check now*.
- With a newer version, a small button appears at the top of the editor: *Update to 0.2.0*.
- *Settings* gets the group *Updates*: the version, *Check now*, and the switch *Check for updates*. The switch is
  `editor.check_updates` in `config.toml`, on by default.
- After a click on the button:
  1. The editor asks about unsaved changes, with the question it has for closing. *Cancel* stops the update.
  2. It downloads the installer into a new folder in `%TEMP%` and shows the progress.
  3. It compares the size and SHA-256 with those from GitHub. A wrong file is deleted and never started.
  4. It asks again if there are new unsaved changes, starts the installer in silent mode and closes.
  5. The installer replaces the programs, and opens the editor, and the monitor if it ran.
- If something fails, the editor stays open, says why, and offers the page of the release.
- The hash finds damaged downloads. It does not help if somebody takes over the GitHub account; only a signature would.
- **(call)** HTTPS and SHA-256 come from Windows (WinHTTP and CNG, through the `windows` crate), as `AGENTS.md` prefers
  Windows to a new dependency. Work with the network is on a thread of its own.
- The code is in `crates/lrs-editor/src/update/`: reading the answer and comparing versions work without the network.
  The version, not the protocol of the channel, decides what is newer.

## Themes

- Only `default` is built into the programs, as today. Without a connection there is only this one.
- The page *Themes* gets the part *More themes*: a card for each theme of the repository, with its screenshot, name and
  size, and the button *Add*. A theme whose folder is already there says *Added*, and the button *Add again* makes a copy
  with a number. The user's files are never replaced.
- `themes/index.json` lists the themes: folder, name, size, and the path, length and SHA-256 of each file. `just docs`
  writes it, and a test fails when it is out of date. The screenshots are those in `docs/themes/images`.
- The editor reads both from the branch `main` through `raw.githubusercontent.com`. So a merged pull request is enough to
  publish a theme. GitHub keeps files for about five minutes, and until then a changed theme may not match the list; the
  editor then asks to try again later.
- It asks GitHub when the page *Themes* is opened for the first time, not at the start of the program. Without a
  connection it says so and offers *Try again*.
- **(call)** The list has no lowest version of the program. The editor loads a downloaded theme before it adds it, and
  the loader refuses elements and fields it does not know. So nobody has to keep a version up to date by hand.
- What comes from the network is checked: names of files that stay inside the folder, only pictures, fonts and text, at
  most 64 files, 8 MB for a file and 32 MB for a theme.
- *Crimson Hour* shows `--` for disks and the network until the user picks their own; the README says so.
- **(call)** *Makima* is not included. Its `CREDITS.md` says that the picture comes from a wallpaper site and that the
  artist is not known, so there is no permission to distribute it.

## Icon

- `assets/icon/icon.ico` has 10 sizes from 16 to 256; `icon.png` has 512 pixels, for the README.
- A build script puts the icon, the name and the version into both programs, with the crate `embed-resource`, which
  GPUI already brings.
- The icon next to the clock comes from the same file, in the size that Windows asks for. `tray.png` goes away.

## Building a release

- `just release` builds without the need for the Visual C++ runtime (`crt-static`). This is tried first: GPUI has parts
  in C++, and if they do not link this way, the installer has to bring the runtime.
- `just package` makes the installer and the zip in `target/package`. It needs Inno Setup.
- The tag `v0.1.0` starts `.github/workflows/release.yml`. It fails if the tag is not the version in `Cargo.toml`. Then
  it runs `just check` and `just package`, and makes a draft release with both files. The owner reads and publishes it.
- Only the job that makes the draft may write to the repository. Actions are pinned by hash, as in the other workflows.

## README and documentation

The README has, in this order:

1. The icon, the name and one sentence.
2. All themes with screenshots.
3. Install: download the installer, start it, pick a theme on the page *Themes*, press *Use on display*, turn on *Start
   with Windows* in *Settings*. A note says what to press if SmartScreen warns, because the files are not signed. One
   line is about the zip.
4. The editor: its screenshot and two sentences.
5. The supported display, and that only one program can use it.
6. Links: components, themes, settings, development. The license and the credit for the protocol.

- `just docs` writes the table of themes in the README too, and a test fails when a theme is missing, as in
  `docs/themes`.
- `config.toml` moves to `docs/settings.md`. Cargo commands and the console tool move to `CONTRIBUTING.md`.
- `AGENTS.md` gets the new folders and commands.

## How it is checked

- Tests without the network: versions, answers from GitHub, a wrong hash or size, a broken download, the list of themes,
  `--stop` with and without a monitor.
- Debug builds take `--updates <address>` and `--themes <address>`, so that both downloads are tried with a local server before anything is public.
- By hand, with `--data` and `--fake`: install, update over it with the monitor running, uninstall. The owner's settings
  and themes are compared before and after. The display's port needs the owner's word.
- A clean Windows: Windows Sandbox if the owner has it on; otherwise the list of DLLs that the programs need.

## Order

Five pull requests, each of use alone: (1) the gallery of themes, which the owner wants first; (2) the icon; (3) `--stop`,
the installer, the zip and the workflow; (4) updates; (5) README and documentation. The tag comes after all five.
