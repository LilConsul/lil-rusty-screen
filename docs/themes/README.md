# Themes

The themes in [themes](../../themes). The values in the screenshots are made up.

## Gallery

| [Default](../../themes/default/theme.toml) | [Crimson Hour](../../themes/crimson-hour/theme.toml) | [Makima](../../themes/makima/theme.toml) |
|---|---|---|
| ![Default](images/default.png) | ![Crimson Hour](images/crimson-hour.png) | ![Makima](images/makima.png) |

## Use a theme

Open the page *Themes* of the editor. *More themes* shows the themes that are here now; *Add* downloads one. When a theme
changes here, its card offers the new version. *Update* replaces a theme only if you have not changed it; otherwise the new
version is added beside yours.

This draws one into a file, without a display:

```powershell
cargo run -- --theme themes/default --preview target/preview.png
```

Disks and network adapters have ids of their own on every computer. A theme here has placeholders for them, which show
`--`: `net:adapter`, `disk:system` and `disk:data`. Replace them with your sensors, in the editor or in `theme.toml`.
`cargo run -- --list` prints the ids.

## Share a theme

**In a repository of your own.** Put the theme on GitHub as `themes/<name>/theme.toml`, with its pictures and fonts beside it.
Others add your repository on the page *Themes*, as `owner/name`. Nothing else is needed.

**Here.** Open a pull request with the folder in `themes`. Once it is merged, everybody sees the theme, without a new release.
Run `just docs` first: it adds the theme to the gallery above and takes all screenshots. If the theme uses a sensor that the
made-up computer does not have, add it to `sample` in `crates/lrs-theme/tests/theme_docs.rs`.

In both cases:

- Fill in `author`, `description`, `credits` and `version`. Credits name who made the pictures and fonts, and their licenses:
  share only what you may share.
- Names of folders and files have only English letters, digits, `.`, `_` and `-`. The editor takes `.toml`, `.png`, `.ttf`,
  `.otf`, `.md` and `.txt`, at most 64 files, 8 MB for a file and 32 MB for a theme.

What a theme can show is in [Components](../components/README.md).
