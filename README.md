# lil-rusty-screen

A tiny, fast system monitor for Turing Smart Screen 3.5" and other USB mini displays, written in
Rust for Windows.

> Work in progress: sensors print to the console, themes draw on the display, and an editor changes
> them with the mouse.

```powershell
# Sensors in the console
cargo run
# A theme on the display
cargo run --release -- --theme themes/default
# A preview of a theme, no display needed
cargo run --release -- --theme themes/default --preview target/preview.png
# Cycle colors for 30 minutes to fade traces of an old picture
cargo run --release -- --refresh 30
```

A theme is a folder with a `theme.toml`; editing it needs no rebuild. [Components](docs/components/README.md) shows
everything that a theme can have, with screenshots and parameters, and [Themes](docs/themes/README.md) the
finished ones. The display goes dark while Windows sleeps, is locked or turns its monitors off;
`--keep-on` leaves it on. Every 3 minutes the picture moves by one pixel, so that it leaves fewer
traces on the display; `--no-shift` keeps it still.

## In the background

`lil-rusty-screen-monitor` shows a theme without a console window. Its icon next to the clock tells
what is wrong, if anything, and has a menu to turn the display off or exit.

```powershell
cargo build --release
target\release\lil-rusty-screen-monitor.exe
```

Its files are in `%APPDATA%\lil-rusty-screen`: `config.toml`, `monitor.log` and a folder for each
theme in `themes`. Saved changes apply at once. Only programs of the same Windows user on this PC can
send it commands. Every setting is optional; these are the defaults:

```toml
theme = "default"            # a folder in themes

[display]
model = "auto"               # or a model's name
port = "auto"                # or "COM3"
brightness = 20
pixel_shift = true           # moves the picture a little against image retention

[display.off_when]
sleep = true
locked = true
monitors_off = true

[sensors]
# ping = "1.1.1.1"           # measures latency to this host
```

`lil-rusty-screen --theme` uses the same settings, except for `theme`; its flags win over them.

## Theme editor

![The theme editor](docs/editor.png)

```powershell
cargo build --release --workspace
target\release\lil-rusty-screen-editor.exe
```

It opens the theme that `config.toml` names. Drag elements, sensors and pictures onto the screen, and
change them there or in the fields on the right. The mouse wheel makes the screen larger or smaller, and
with the wheel pressed it moves. The tab *Layers* lists the elements from front to back; drag them there,
or press `Ctrl+]` and `Ctrl+[`, and `]` and `[` for all the way. *Show on display* sends the theme to
`lil-rusty-screen-monitor` without saving it, and starts that if needed; *Reset* draws the whole
display again. Saving keeps the comments in `theme.toml`.

*Themes* makes, copies, renames and deletes themes, and picks the one for the display. *Settings*
changes `config.toml` and applies it at once; there you also start or stop the monitor, and let it start
with Windows.

## Display

The supported display is the Turing Smart Screen 3.5" revision A. Only one program can use it at
a time, so close any other monitor first.

See [CONTRIBUTING.md](CONTRIBUTING.md) for development.

## License

[GPL-3.0-or-later](LICENSE). The display protocol is based on
[turing-smart-screen-python](https://github.com/mathoudebine/turing-smart-screen-python) by
Matthieu Houdebine.
