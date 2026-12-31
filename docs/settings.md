# Settings

The page *Settings* of the editor changes everything here. This is for those who prefer files.

The files are in `%APPDATA%\lil-rusty-screen`, or in `data` beside the programs of the portable version: `config.toml`,
`monitor.log` and a folder for each theme in `themes`. Saved changes apply at once. Every setting is optional; these are the
defaults:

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

[updates]
check = true                 # asks GitHub once a day for a new version
```

The question for a new version says nothing about you or your PC, though GitHub sees the IP address, as with any web page.

`pixel_shift` moves the picture by one pixel every 3 minutes, so that it leaves fewer traces on the display.

The monitor's icon next to the clock tells what is wrong, if anything, and has a menu to turn the display off or exit. Only
programs of the same Windows user on this PC can send the monitor commands.
