# lil-rusty-screen

A tiny, fast system monitor for Turing Smart Screen 3.5" and other USB mini displays, written in
Rust for Windows.

> Work in progress: sensors print to the console, and themes draw on the display.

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

A theme is a folder with a `theme.toml`; editing it needs no rebuild. The display goes dark while
Windows sleeps, is locked or turns its monitors off; `--keep-on` leaves it on. Every 3 minutes the
picture moves by one pixel, so that it leaves fewer traces on the display; `--no-shift` keeps it still.

The supported display is the Turing Smart Screen 3.5" revision A. Only one program can use it at
a time, so close any other monitor first.

See [CONTRIBUTING.md](CONTRIBUTING.md) for development.

## License

[GPL-3.0-or-later](LICENSE). The display protocol is based on
[turing-smart-screen-python](https://github.com/mathoudebine/turing-smart-screen-python) by
Matthieu Houdebine.
