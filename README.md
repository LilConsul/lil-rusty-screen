<img src="https://raw.githubusercontent.com/LilConsul/lil-rusty-screen/main/assets/icon.png" alt="" width="96">

# lil-rusty-screen

A tiny, fast system monitor for Turing Smart Screen 3.5" USB displays, with a theme editor. Written in Rust for Windows.

## Themes

| [Default](https://github.com/LilConsul/lil-rusty-screen/blob/main/themes/default/theme.toml) | [Crimson Hour](https://github.com/LilConsul/lil-rusty-screen/blob/main/themes/crimson-hour/theme.toml) | [Makima](https://github.com/LilConsul/lil-rusty-screen/blob/main/themes/makima/theme.toml) |
|---|---|---|
| ![Default](https://raw.githubusercontent.com/LilConsul/lil-rusty-screen/main/docs/themes/images/default.png) | ![Crimson Hour](https://raw.githubusercontent.com/LilConsul/lil-rusty-screen/main/docs/themes/images/crimson-hour.png) | ![Makima](https://raw.githubusercontent.com/LilConsul/lil-rusty-screen/main/docs/themes/images/makima.png) |

The editor downloads more of them, also from other people's repositories. [Share yours](https://github.com/LilConsul/lil-rusty-screen/blob/main/docs/themes/README.md#share-a-theme).

## Install

1. Download `setup.exe` from the [latest release](https://github.com/LilConsul/lil-rusty-screen/releases/latest) and start it. Windows may warn about an unknown
   publisher, because the file is not signed: press *More info*, then *Run anyway*.
2. In the editor, open *Themes* and press *Use on display* on the one you like.
3. In *Settings*, turn on *Start with Windows*.

To install nothing, take `portable.zip` instead: it keeps its settings and themes in its own folder. With Rust, there is also
`cargo install --locked lil-rusty-screen lrs-editor`.

## Theme editor

![The theme editor](https://raw.githubusercontent.com/LilConsul/lil-rusty-screen/main/docs/editor.png)

Drag elements, sensors and pictures onto the screen, and change them there or in the fields on the right. *Show on display*
tries the theme without saving it.

## Display

The supported display is the Turing Smart Screen 3.5" revision A. Only one program can use it at a time, so close any other
monitor first.

## More

- [What a theme can show](https://github.com/LilConsul/lil-rusty-screen/blob/main/docs/components/README.md)
- [All themes](https://github.com/LilConsul/lil-rusty-screen/blob/main/docs/themes/README.md)
- [Settings](https://github.com/LilConsul/lil-rusty-screen/blob/main/docs/settings.md)
- [Development](https://github.com/LilConsul/lil-rusty-screen/blob/main/CONTRIBUTING.md)

## License

[GPL-3.0-or-later](https://github.com/LilConsul/lil-rusty-screen/blob/main/LICENSE). The display protocol is based on
[turing-smart-screen-python](https://github.com/mathoudebine/turing-smart-screen-python) by Matthieu Houdebine.
