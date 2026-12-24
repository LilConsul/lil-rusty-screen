//! Revision A protocol.
//!
//! Every command is 6 bytes: four 10-bit coordinates (x, y, end x, end y)
//! packed into 5 bytes, then the command code. Bitmaps follow a
//! `DisplayBitmap` command as raw RGB565 little-endian pixels.

use std::io::{self, Write};

#[cfg(windows)]
use crate::serial::UsbId;
use crate::{Display, Info, PixelFormat, Rect, Size, Update};

/// Native width in portrait orientation.
pub const WIDTH: u16 = 320;
/// Native height in portrait orientation.
pub const HEIGHT: u16 = 480;

/// USB vendor id used to find the display among serial ports.
pub const USB_VID: u16 = 0x1A86;
/// USB product id used to find the display among serial ports.
pub const USB_PID: u16 = 0x5722;
/// USB serial number used to find the display among serial ports.
pub const USB_SERIAL_NUMBER: &str = "USB35INCHIPSV2";

// The serial number is preferred over the vendor and product ids.
#[cfg(windows)]
pub(crate) fn pick(ports: &[(UsbId, String)]) -> Option<&str> {
    ports
        .iter()
        .find(|(id, _)| id.serial == USB_SERIAL_NUMBER)
        .or_else(|| {
            ports
                .iter()
                .find(|(id, _)| (id.vid, id.pid) == (USB_VID, USB_PID))
        })
        .map(|(_, name)| name.as_str())
}

/// Command codes, the last byte of every command.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(u8)]
pub enum Command {
    /// Restarts the display.
    Reset = 101,
    /// Blanks the screen.
    Clear = 102,
    /// Turns the screen off.
    ScreenOff = 108,
    /// Turns the screen on.
    ScreenOn = 109,
    /// Sets the backlight; 0 is brightest.
    SetBrightness = 110,
    /// Selects portrait or landscape.
    SetOrientation = 121,
    /// Announces the pixels of a rectangle.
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

/// A revision A display behind a serial port.
pub struct RevA<W: Write> {
    port: W,
    /// Size in the orientation that was sent, which bounds what can be drawn.
    screen: Size,
}

impl<W: Write> RevA<W> {
    /// What every revision A display can do.
    pub const INFO: Info = Info {
        size: Size {
            width: WIDTH,
            height: HEIGHT,
        },
        format: PixelFormat::Rgb565,
        update: Update::Rects {
            command_cost: 11,
            max_pixels: 6400,
        },
    };

    /// Takes over `port` and sends the orientation.
    ///
    /// `port` must not buffer: each write has to reach the display on its own.
    pub fn new(mut port: W, landscape: bool) -> io::Result<Self> {
        let (orientation, width, height) = if landscape {
            (102, HEIGHT, WIDTH)
        } else {
            (100, WIDTH, HEIGHT)
        };
        // The one command that is longer than 6 bytes.
        let mut message = [0; 16];
        message[..6].copy_from_slice(&encode_command(Command::SetOrientation, 0, 0, 0, 0));
        message[6] = orientation;
        message[7..9].copy_from_slice(&width.to_be_bytes());
        message[9..11].copy_from_slice(&height.to_be_bytes());
        port.write_all(&message)?;
        Ok(Self {
            port,
            screen: Size { width, height },
        })
    }

    fn send(&mut self, command: Command, x: u16) -> io::Result<()> {
        self.port.write_all(&encode_command(command, x, 0, 0, 0))
    }
}

impl<W: Write> Display for RevA<W> {
    fn info(&self) -> Info {
        Self::INFO
    }

    fn set_brightness(&mut self, percent: u8) -> io::Result<()> {
        // The display counts the other way around: 0 is brightest, 255 is dark.
        let level = 255 - u16::from(percent.min(100)) * 255 / 100;
        self.send(Command::SetBrightness, level)
    }

    fn set_screen(&mut self, on: bool) -> io::Result<()> {
        let command = if on {
            Command::ScreenOn
        } else {
            Command::ScreenOff
        };
        self.send(command, 0)
    }

    fn draw(&mut self, rect: Rect, rgb: &[u8]) -> io::Result<()> {
        let Rect {
            x,
            y,
            width,
            height,
        } = rect;
        // Widened so that a far off rectangle cannot overflow.
        let inside = u32::from(x) + u32::from(width) <= u32::from(self.screen.width)
            && u32::from(y) + u32::from(height) <= u32::from(self.screen.height);
        let bytes = usize::from(width) * usize::from(height) * 3;
        if width == 0 || height == 0 || !inside || rgb.len() != bytes {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                format!("cannot draw {} bytes at {rect:?}", rgb.len()),
            ));
        }
        let command = encode_command(Command::DisplayBitmap, x, y, x + width - 1, y + height - 1);
        // Two writes on purpose: a command joined with its pixels in one write
        // hung the display.
        self.port.write_all(&command)?;
        self.port.write_all(&rgb888_to_rgb565_le(rgb))
    }
}

#[cfg(test)]
mod tests {
    use std::cell::RefCell;
    use std::io::{self, Write};
    use std::rc::Rc;

    use super::*;
    #[cfg(windows)]
    use crate::serial::UsbId;
    use crate::{Display, PixelFormat, Rect};

    /// Keeps every `write` call apart, as the display is sensitive to their boundaries.
    #[derive(Clone, Default)]
    struct Recorder(Rc<RefCell<Vec<Vec<u8>>>>);

    impl Write for Recorder {
        fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
            self.0.borrow_mut().push(buf.to_vec());
            Ok(buf.len())
        }

        fn flush(&mut self) -> io::Result<()> {
            Ok(())
        }
    }

    fn display(landscape: bool) -> (RevA<Recorder>, Recorder) {
        let recorder = Recorder::default();
        let display = RevA::new(recorder.clone(), landscape).unwrap();
        (display, recorder)
    }

    /// The writes made after the orientation was sent.
    fn sent(recorder: &Recorder) -> Vec<Vec<u8>> {
        recorder.0.borrow()[1..].to_vec()
    }

    #[test]
    fn portrait_orientation() {
        let (_, recorder) = display(false);
        assert_eq!(
            *recorder.0.borrow(),
            [vec![0, 0, 0, 0, 0, 121, 100, 1, 64, 1, 224, 0, 0, 0, 0, 0]]
        );
    }

    #[test]
    fn landscape_orientation() {
        let (_, recorder) = display(true);
        assert_eq!(
            *recorder.0.borrow(),
            [vec![0, 0, 0, 0, 0, 121, 102, 1, 224, 1, 64, 0, 0, 0, 0, 0]]
        );
    }

    #[test]
    fn brightness_is_inverted() {
        let (mut display, recorder) = display(false);
        for percent in [20, 100, 0, 101] {
            display.set_brightness(percent).unwrap();
        }
        assert_eq!(
            sent(&recorder),
            [
                [51, 0, 0, 0, 0, 110],
                [0, 0, 0, 0, 0, 110],
                [63, 192, 0, 0, 0, 110],
                [0, 0, 0, 0, 0, 110],
            ]
        );
    }

    #[test]
    fn screen_on_off() {
        let (mut display, recorder) = display(false);
        display.set_screen(true).unwrap();
        display.set_screen(false).unwrap();
        assert_eq!(
            sent(&recorder),
            [[0, 0, 0, 0, 0, 109], [0, 0, 0, 0, 0, 108]]
        );
    }

    #[test]
    fn command_and_pixels_are_separate_writes() {
        let (mut display, recorder) = display(false);
        let rect = Rect {
            x: 10,
            y: 20,
            width: 2,
            height: 1,
        };
        display.draw(rect, &[255, 0, 0, 0, 0, 255]).unwrap();
        assert_eq!(
            sent(&recorder),
            [
                encode_command(Command::DisplayBitmap, 10, 20, 11, 20).to_vec(),
                vec![0x00, 0xF8, 0x1F, 0x00],
            ]
        );
    }

    #[test]
    fn draw_rejects_bad_input() {
        let rect = |x, y, width, height| Rect {
            x,
            y,
            width,
            height,
        };
        let cases = [
            (false, rect(319, 0, 2, 1), 6),
            (false, rect(0, 479, 1, 2), 6),
            (true, rect(479, 0, 2, 1), 6),
            (true, rect(0, 319, 1, 2), 6),
            (false, rect(u16::MAX, 0, 2, 1), 6),
            (false, rect(0, 0, 0, 1), 0),
            (false, rect(0, 0, 1, 0), 0),
            (false, rect(0, 0, 2, 1), 3),
            (false, rect(0, 0, 2, 1), 9),
        ];
        for (landscape, rect, bytes) in cases {
            let (mut display, recorder) = display(landscape);
            let error = display.draw(rect, &vec![0; bytes]).unwrap_err();
            assert_eq!(error.kind(), io::ErrorKind::InvalidInput, "{rect:?}");
            assert!(sent(&recorder).is_empty(), "{rect:?}");
        }
    }

    #[test]
    fn draw_accepts_the_far_corner_in_each_orientation() {
        for (landscape, x, y) in [(false, 319, 479), (true, 479, 319)] {
            let (mut display, _) = display(landscape);
            let rect = Rect {
                x,
                y,
                width: 1,
                height: 1,
            };
            display.draw(rect, &[0; 3]).unwrap();
        }
    }

    #[cfg(windows)]
    fn port(vid: u16, pid: u16, serial: &str, name: &str) -> (UsbId, String) {
        let serial = serial.to_owned();
        (UsbId { vid, pid, serial }, name.to_owned())
    }

    #[cfg(windows)]
    #[test]
    fn serial_number_wins() {
        let ports = [
            port(USB_VID, USB_PID, "1234", "COM3"),
            port(0, 0, USB_SERIAL_NUMBER, "COM4"),
        ];
        assert_eq!(pick(&ports), Some("COM4"));
    }

    #[cfg(windows)]
    #[test]
    fn vid_pid_is_the_fallback() {
        let ports = [
            port(0x0403, 0x6001, "A1", "COM3"),
            port(USB_VID, USB_PID, "1234", "COM5"),
        ];
        assert_eq!(pick(&ports), Some("COM5"));
    }

    #[cfg(windows)]
    #[test]
    fn other_devices_are_ignored() {
        let ports = [port(USB_VID, 0x7523, "A1", "COM3")];
        assert_eq!(pick(&ports), None);
        assert_eq!(pick(&[]), None);
    }

    #[test]
    fn quantize_drops_invisible_bits() {
        assert_eq!(PixelFormat::Rgb565.quantize([15, 7, 15]), [8, 4, 8]);
    }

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
