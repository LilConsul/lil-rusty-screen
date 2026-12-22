//! Serial protocol for Turing Smart Screen 3.5" (revision A) displays.
//!
//! Every command is 6 bytes: four 10-bit coordinates (x, y, end x, end y)
//! packed into 5 bytes, then the command code. Bitmaps follow a
//! `DisplayBitmap` command as raw RGB565 little-endian pixels.

/// Native resolution in portrait orientation.
pub const WIDTH: u16 = 320;
pub const HEIGHT: u16 = 480;

/// USB identity used to find the display among serial ports.
pub const USB_VID: u16 = 0x1A86;
pub const USB_PID: u16 = 0x5722;
pub const USB_SERIAL_NUMBER: &str = "USB35INCHIPSV2";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(u8)]
pub enum Command {
    Reset = 101,
    Clear = 102,
    ScreenOff = 108,
    ScreenOn = 109,
    SetBrightness = 110,
    SetOrientation = 121,
    DisplayBitmap = 197,
}

/// Packs a command and a rectangle `(x, y)..=(end_x, end_y)` into the 6-byte wire format.
pub fn encode_command(command: Command, x: u16, y: u16, end_x: u16, end_y: u16) -> [u8; 6] {
    [
        (x >> 2) as u8,
        (((x & 3) << 6) + (y >> 4)) as u8,
        (((y & 15) << 4) + (end_x >> 6)) as u8,
        (((end_x & 63) << 2) + (end_y >> 8)) as u8,
        (end_y & 255) as u8,
        command as u8,
    ]
}

/// Converts tightly packed RGB888 pixels to RGB565 little-endian, as the display expects.
pub fn rgb888_to_rgb565_le(rgb: &[u8]) -> Vec<u8> {
    let (pixels, _partial) = rgb.as_chunks::<3>();
    pixels
        .iter()
        .flat_map(|&[r, g, b]| {
            let (r, g, b) = (u16::from(r), u16::from(g), u16::from(b));
            (((r >> 3) << 11) | ((g >> 2) << 5) | (b >> 3)).to_le_bytes()
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn full_screen_bitmap_command() {
        let bytes = encode_command(Command::DisplayBitmap, 0, 0, WIDTH - 1, HEIGHT - 1);
        assert_eq!(bytes, [0, 0, 4, 253, 223, 197]);
    }

    #[test]
    fn arbitrary_rectangle_matches_reference_packing() {
        // Values computed with the original Python implementation.
        let bytes = encode_command(Command::DisplayBitmap, 10, 20, 100, 200);
        assert_eq!(bytes, [2, 129, 65, 144, 200, 197]);
    }

    #[test]
    fn primary_colors_convert_to_rgb565_le() {
        let rgb = [255, 255, 255, 255, 0, 0, 0, 255, 0, 0, 0, 255];
        assert_eq!(
            rgb888_to_rgb565_le(&rgb),
            [0xFF, 0xFF, 0x00, 0xF8, 0xE0, 0x07, 0x1F, 0x00]
        );
    }

    #[test]
    fn trailing_partial_pixel_is_ignored() {
        assert_eq!(rgb888_to_rgb565_le(&[0, 0, 0, 255, 255]), [0, 0]);
    }
}
