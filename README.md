<p align="center">
  <img src="https://raw.githubusercontent.com/LilConsul/lil-rusty-screen/main/assets/icon.png" alt="" width="112">
</p>

<h1 align="center">lil-rusty-screen</h1>

<p align="center">
  <b>A tiny, fast system monitor for USB smart screens, written in Rust.</b><br>
  CPU, GPU, memory, disks and network on a small display beside your PC, in a theme that you draw yourself.
</p>

<p align="center">
  <a href="https://github.com/LilConsul/lil-rusty-screen/releases/latest"><img src="https://img.shields.io/badge/Download%20for%20Windows-2ea043?style=for-the-badge" alt="Download for Windows"></a>
</p>

<p align="center">
  <a href="https://github.com/LilConsul/lil-rusty-screen/releases/latest"><img src="https://img.shields.io/github/v/release/LilConsul/lil-rusty-screen?color=2ea043&label=release" alt="Latest release"></a>
  <a href="https://github.com/LilConsul/lil-rusty-screen/blob/main/LICENSE"><img src="https://img.shields.io/badge/license-GPL--3.0--or--later-blue" alt="License: GPL-3.0-or-later"></a>
  <img src="https://img.shields.io/badge/Windows-10%20%2F%2011-0078D4" alt="Windows 10 and 11">
</p>

<p align="center">
  <img src="https://raw.githubusercontent.com/LilConsul/lil-rusty-screen/main/docs/editor.png" alt="The theme editor with the theme Crimson Hour" width="900">
</p>

<p align="center">
  <a href="#why-lil-rusty-screen">Why</a> ·
  <a href="#themes">Themes</a> ·
  <a href="#supported-screens">Supported screens</a> ·
  <a href="#download">Download</a> ·
  <a href="#more">More</a>
</p>

---

## Why lil-rusty-screen

- **Light.** The monitor uses about 7 MB of private memory and less than 0.1% of the CPU, measured with the theme Makima on
  a Core i5-14400F. The editor need not stay open.
- **Draw it yourself, or ask an AI.** Drag elements, sensors and pictures onto the screen. *Show on display* tries a theme without
  saving it.
- **Themes work on every PC.** They ask for the system disk or the internet adapter, not for the model you happen to have.
- **Kind to the display.** It goes dark while Windows sleeps, is locked or turns its monitors off, and the picture moves a
  little to prevent burn-in.
- **Open and local.** Free, no account and no telemetry.

## Themes

| [Default](https://github.com/LilConsul/lil-rusty-screen/blob/main/themes/default/theme.toml) | [Crimson Hour](https://github.com/LilConsul/lil-rusty-screen/blob/main/themes/crimson-hour/theme.toml) | [Makima](https://github.com/LilConsul/lil-rusty-screen/blob/main/themes/makima/theme.toml) |
|---|---|---|
| ![Default](https://raw.githubusercontent.com/LilConsul/lil-rusty-screen/main/docs/themes/images/default.png) | ![Crimson Hour](https://raw.githubusercontent.com/LilConsul/lil-rusty-screen/main/docs/themes/images/crimson-hour.png) | ![Makima](https://raw.githubusercontent.com/LilConsul/lil-rusty-screen/main/docs/themes/images/makima.png) |

The editor downloads more of them, also from other people's repositories.
[Share yours](https://github.com/LilConsul/lil-rusty-screen/blob/main/docs/themes/README.md#share-a-theme).

### Ask an AI for a theme

A theme is a folder with a text file, and every component is [documented](https://github.com/LilConsul/lil-rusty-screen/blob/main/docs/components/README.md) with its
parameters and examples. So Claude or another assistant that can work with files on your PC can write one for you:

```text
Make a theme for lil-rusty-screen: a calm night forest with CPU, GPU, memory and network.

Components and their parameters: https://github.com/LilConsul/lil-rusty-screen/blob/main/docs/components/README.md
Sensors, colors and fonts: https://github.com/LilConsul/lil-rusty-screen/blob/main/docs/components/common.md
Finished themes, also for the ids of sensors: https://github.com/LilConsul/lil-rusty-screen/tree/main/themes

Save it as %APPDATA%\lil-rusty-screen\themes\night-forest\theme.toml, with its pictures beside it.
```

Then pick it on the page *Themes* and change what you like with the mouse.

## Supported screens

| Screen | Size | Status |
|---|---|---|
| Turing Smart Screen 3.5" (revision A) | 320 × 480 | Works |

Only this one for now. Only one program can use a screen at a time, so close any other monitor first.

## Download

1. Get `lil-rusty-screen-*-setup.exe` from the [latest release](https://github.com/LilConsul/lil-rusty-screen/releases/latest) and start it.
2. In the editor, open *Themes* and press *Use on display* on the one you like.
3. If you turned off *Start with Windows* in the installer, you can turn it on in *Settings*.

The program tells you about a new version and installs it when you agree. The check, once a day, can be turned off in *Settings*.

The files are not signed, so Windows may ask before the first start: press *More info*, then *Run anyway*. GitHub Actions
builds them from this repository.

To install nothing, take `lil-rusty-screen-*-portable.zip`: it keeps its settings and themes in its own folder. With Rust,
there is also `cargo install --locked lil-rusty-screen lrs-editor`.

## More

- [What a theme can show](https://github.com/LilConsul/lil-rusty-screen/blob/main/docs/components/README.md)
- [All about themes](https://github.com/LilConsul/lil-rusty-screen/blob/main/docs/themes/README.md)
- [Settings](https://github.com/LilConsul/lil-rusty-screen/blob/main/docs/settings.md)
- [Development](https://github.com/LilConsul/lil-rusty-screen/blob/main/CONTRIBUTING.md)

## License

[GPL-3.0-or-later](https://github.com/LilConsul/lil-rusty-screen/blob/main/LICENSE). The display protocol is based on
[turing-smart-screen-python](https://github.com/mathoudebine/turing-smart-screen-python) by Matthieu Houdebine.
