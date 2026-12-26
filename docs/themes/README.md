# Themes

The themes in [themes](../../themes). The values in the screenshots are made up.

## Gallery

| [Default](../../themes/default/theme.toml) | [Crimson Hour](../../themes/crimson-hour/theme.toml) |
|---|---|
| ![Default](images/default.png) | ![Crimson Hour](images/crimson-hour.png) |

## Use a theme

Copy its folder into `%APPDATA%\lil-rusty-screen\themes` and pick it on the page *Themes* of the editor. This draws one
into a file, without a display:

```powershell
cargo run -- --theme themes/default --preview target/preview.png
```

Disks and network adapters have ids of their own on every computer. A theme here has placeholders for them, which show
`--`: `net:adapter`, `disk:system` and `disk:data`. Replace them with your sensors, in the editor or in `theme.toml`.
`cargo run -- --list` prints the ids.

## Add a theme

Put its folder into `themes` and run `just docs`: it adds the theme to the gallery and takes all screenshots. If the theme
uses a sensor that the made-up computer does not have, add it to `sample` in `crates/lrs-theme/tests/theme_docs.rs`.

What a theme can show is in [Components](../components/README.md).
