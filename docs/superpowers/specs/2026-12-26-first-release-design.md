# First release: design

Date: 2026-12-26. Project: lil-rusty-screen (both programs, the installer, GitHub workflows, README).

Items marked **(call)** were decided by the author of this document, not by the owner, and are open
to correction.

## Why

The owner wants to release version 0.1.0: the monitor and the editor, which people can download and use without Cargo.
Everything is set up in the editor. The README is to be short, say how to install the program, and show every theme.

I think it is for owners of these displays who are not developers.

## Goals

- `lil-rusty-screen-0.1.0-setup.exe` and `lil-rusty-screen-0.1.0-portable.zip` on the GitHub page *Releases*.
- Both programs start on a clean Windows 11, without the Visual C++ runtime.
- Every theme of the repository can be added in the editor, and a new one needs no release.
- The editor finds a new version and installs it.
- Both programs, the installer and the shortcut have the icon that the owner chose: the crab.
- A short README with all themes, which `just docs` keeps up to date.

## Non-goals

- The console tool is not in the release. It stays for developers.
- A code signature, winget, ARM, and a program for all users of a PC.
- Updates without a click.
- Adding a theme from a file, private repositories, and other sites than GitHub.
- Updates of themes without a click, and merging a new version with the user's changes.

## Anti-goals

- An update or the uninstaller changes or deletes the user's themes or `config.toml`.
- The display keeps an old picture because its monitor was killed.
- The editor closes for an update and loses unsaved changes.

## Approaches

**Package.** The owner picked both of these. MSI was considered and left out:

1. An installer: a shortcut, a fixed folder, updates and removal. It needs a script for Inno Setup.
2. A zip: nearly free, but it has no shortcut, and *Start with Windows* breaks when the folder is moved.

**Updates.** The owner asked for updates from the editor, at its top or in *Settings*:

1. **The editor downloads and starts the installer.** One click for the user. The owner approved this one.
2. The editor opens the page of the release. Less code, but the user does the work.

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

The portable version: one folder with the two programs, `LICENSE` and `portable.txt`. While that file is there, settings
and themes are in `data` beside the programs, not in `%APPDATA%`. The editor tells the versions apart by this file
**(call)**, and the portable one opens the page of the release instead of updating itself.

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

**About a theme.** `theme.toml` may have `author`, `description`, `credits` and `version`, all texts and all optional. The
editor has fields for them when no element is selected, and shows them on the cards. They come before 0.1.0, because
the loader refuses fields it does not know.

**The gallery.**

- Only `default` is built into the programs, as today. Without a connection there is only this one.
- The page *Themes* gets the part *More themes* with the themes of this repository. The user can add other repositories
  on GitHub, as `owner/name` or as the address of the page. They are in `config.toml` as `editor.repositories`.
- A repository needs nothing but folders `themes/<theme>/theme.toml`. No list has to be written, so a merged pull request
  is enough to publish a theme. The first idea was a generated `themes/index.json`; every author would have needed our
  tools for it.
- The editor asks `api.github.com` once for the names, sizes and Git hashes of all files, and gets the files from
  `raw.githubusercontent.com`. It draws each theme itself, with the values of this PC. GitHub allows 60 such questions an
  hour, so it asks when the page is opened for the first time and after *Refresh*, not all the time.
- Downloaded themes stay in `%TEMP%`, and are downloaded again only when their hashes change.
- A theme for a newer program is shown with the reason why it does not load, and cannot be added.

**Staying in step with GitHub.**

- An added theme gets the file `origin.json`: the repository, the folder and the hashes of its files. A copy made with
  *Duplicate* does not get it: that is the user's own theme.
- When GitHub has other files than `origin.json` says, the card offers a new version, with its number if there is one.
  The hashes decide, so a forgotten `version` does no harm.
- *Update* replaces the files only if the user has not changed them. Otherwise the new version is added as a second
  theme, and the user's stays as it is. Most people change a theme, at least to pick their disks.

**Themes of strangers.** A theme is text, pictures and fonts; nothing in it runs. The loader already refuses files outside
the folder of the theme and very large pictures. The gallery takes only files with harmless names and kinds, at most 64
files, 8 MB for a file and 32 MB for a theme, and compares each with its Git hash.

- *Crimson Hour* shows `--` for disks and the network until the user picks their own; the README says so.
- The owner has added *Makima* to the repository, with a credit for the artist of the picture. Whether the artist allows
  it to be shared is not written there.

## Icon

- `crates/lrs-program/icon.ico` has 10 sizes from 16 to 256; `assets/icon.png` has 512 pixels, for the README.
- A build script puts the icon, the name and the version into both programs, with the crate `embed-resource`, which
  GPUI already brings.
- The icon next to the clock comes from the same file, in the size that Windows asks for. `tray.png` goes away.

## Building a release

- `just package` builds without the need for the Visual C++ runtime (`crt-static`). This is tried first: GPUI has parts
  in C++, and if they do not link this way, the installer has to bring the runtime.
- `just package` makes the installer and the zip in `target/installer`. It needs Inno Setup.
- `just bump <patch|minor|major|0.2.0>` makes the branch `release/0.2.0` from `main` and opens its pull request. Merging
  it starts `.github/workflows/release.yml`: `just check`, `just package`, the tag and the release, without another step.
- `just release` tags the version that `main` already has, which starts the same workflow. The first release needs it.
- The workflow fails if the tag or branch is not the version in `Cargo.toml`. Only the job that publishes may write to
  the repository. Actions are pinned by hash, as in the other workflows.

## crates.io

The owner wants the programs there too: `cargo install lil-rusty-screen lrs-editor`.

- All seven crates are published, because a crate there cannot need one that is not. They need each other in exactly the
  same version, so that nobody has to keep the libraries compatible.
- A package has only files from its own folder: the icon is in `lrs-program`, which the build scripts use, and
  `lrs-control` has a copy of the default theme, compared by a test.
- `release.yml` publishes them after the release on GitHub, the first version too. The token is the secret
  `CARGO_REGISTRY_TOKEN` of the environment `crates-io`. Signing in without a token would need every crate to be on
  crates.io already.
- crates.io takes five new crates at once and then one in ten minutes, so `tools/publish.ps1` waits and tries again. It
  skips what is already published, so a failed job can be started again.
- A published version cannot be deleted, only withdrawn.

## README and documentation

The README has, in this order:

1. The icon, the name and one sentence.
2. All themes with screenshots.
3. Install: download the installer, start it, pick a theme on the page *Themes*, press *Use on display*, turn on *Start
   with Windows* in *Settings*. A note says what to press if SmartScreen warns, because the files are not signed. One line is about the portable zip.
4. The editor: its screenshot and two sentences.
5. The supported display, and that only one program can use it.
6. Links: components, themes, settings, development. The license and the credit for the protocol.

- `just docs` writes the table of themes in the README too, and a test fails when a theme is missing, as in
  `docs/themes`.
- `config.toml` moves to `docs/settings.md`. Cargo commands and the console tool move to `CONTRIBUTING.md`.
- `AGENTS.md` gets the new folders and commands.

## How it is checked

- Tests without the network: versions, answers from GitHub, a wrong hash or size, a broken download, themes that are added and updated,
  `--stop` with and without a monitor.
- Debug builds take `--updates <address>`, so that the whole way from the button to the new version is tried with a local
  server before anything is public. The gallery is tried with the real repository, which already has themes.
- By hand, with `--data` and `--fake`: install, update over it with the monitor running, uninstall. The owner's settings
  and themes are compared before and after. The display's port needs the owner's word.
- A clean Windows: Windows Sandbox if the owner has it on; otherwise the list of DLLs that the programs need.

## Order

Five pull requests, each of use alone: (1) the gallery of themes, which the owner wants first; (2) the icon; (3) `--stop`,
the installer, the zip and the workflow; (4) updates; (5) README and documentation. The tag comes after all five.
