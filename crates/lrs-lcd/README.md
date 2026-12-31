# lrs-lcd

Draws on USB smart screens. A part of [lil-rusty-screen](https://github.com/LilConsul/lil-rusty-screen), a small
system monitor for USB smart screens.

```sh
cargo add lrs-lcd
```

```rust,no_run
use lrs_lcd::{Rect, models};

fn main() -> std::io::Result<()> {
    for model in models() {
        let Some(port) = model.find()? else { continue };
        let mut display = model.open(&port, false)?;
        display.set_brightness(50)?;
        display.set_screen(true)?;
        let rect = Rect { x: 20, y: 20, width: 100, height: 50 };
        display.draw(rect, &[0xff, 0x8a, 0x4c].repeat(100 * 50))?;
    }
    Ok(())
}
```

| Screen | Size | Status |
|---|---|---|
| Turing Smart Screen 3.5" (revision A) | 320 × 480 | Works |

- Finding and opening a display needs Windows.
- Only one program can use a display at a time.

If you write to the port yourself:

- Send a command and its pixels as separate writes. Joined ones hang the display.
- Never send command 101, the reset.

The version is 0.1, so the interface may still change.

## License

[GPL-3.0-or-later](https://github.com/LilConsul/lil-rusty-screen/blob/main/LICENSE)
