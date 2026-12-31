# lrs-theme

Draws themes: text files that say what a small display shows. A part of [lil-rusty-screen](https://github.com/LilConsul/lil-rusty-screen), a small
system monitor for USB smart screens.

```sh
cargo add lrs-theme
```

```rust
use std::{path::Path, time::Instant};

use lrs_sensors::{Group, GroupKind, Kind, Snapshot};
use lrs_theme::{ANIMATION, Scene, Theme, system_fonts};

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let text = r##"
        name = "Load"
        size = [320, 480]
        background = "#0c0e14"

        [[element]]
        type = "bar"
        sensor = "cpu/load/total"
        at = [20, 20]
        size = [280, 18]
        color = "#46a0ff"
        track = "#222734"
    "##;
    let theme = Theme::parse(text, Path::new("."), &system_fonts())?;
    let mut scene = Scene::new(theme, lrs_lcd::models()[0].info)?;

    let mut cpu = Group::new("cpu", GroupKind::Cpu, "Processor");
    cpu.number("load/total", "Load", Kind::Load, Some(50.0));
    let now = Instant::now();
    scene.set_values(&Snapshot { groups: vec![cpu], diagnostics: vec![] }, now);
    scene.render(now + ANIMATION);

    // The bar is blue up to its middle.
    assert_eq!(scene.frame().pixel(100, 29), [0x46, 0xa0, 0xff]);
    assert_eq!(scene.frame().pixel(220, 29), [0x22, 0x27, 0x34]);
    Ok(())
}
```

The example also needs `lrs-lcd` and `lrs-sensors`.

- `Theme::load` reads the folder of a theme with its pictures and fonts.
- `Scene::render` returns only the parts that changed, ready for the display.
- `Frame::write_png` saves the picture.

[What a theme can show](https://github.com/LilConsul/lil-rusty-screen/blob/main/docs/components/README.md) ·
[Finished themes](https://github.com/LilConsul/lil-rusty-screen/tree/main/themes)

The version is 0.1, so the interface may still change.

## License

[GPL-3.0-or-later](https://github.com/LilConsul/lil-rusty-screen/blob/main/LICENSE)
