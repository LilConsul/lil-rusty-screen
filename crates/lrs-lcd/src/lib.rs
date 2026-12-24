//! Drivers for Turing Smart Screen 3.5" and similar USB displays.
//!
//! [`Display`] is what a renderer draws on; [`RevA`] implements it for revision A.

use std::io;

mod model;
mod rev_a;
#[cfg(windows)]
mod serial;

pub use model::{Model, models};
pub use rev_a::{
    Command, HEIGHT, RevA, USB_PID, USB_SERIAL_NUMBER, USB_VID, WIDTH, encode_command,
    rgb888_to_rgb565_le,
};
#[cfg(windows)]
pub use serial::SerialPort;

/// Dimensions in pixels.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Size {
    /// Pixels per row.
    pub width: u16,
    /// Number of rows.
    pub height: u16,
}

/// A rectangle of pixels; `(x, y)` is its top left corner.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Rect {
    /// Left edge.
    pub x: u16,
    /// Top edge.
    pub y: u16,
    /// Pixels per row.
    pub width: u16,
    /// Number of rows.
    pub height: u16,
}

/// How a display stores a pixel.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub enum PixelFormat {
    /// 5 bits of red, 6 of green and 5 of blue.
    Rgb565,
}

impl PixelFormat {
    /// Drops the bits the display ignores, so that colors it shows alike compare equal.
    pub fn quantize(self, rgb: [u8; 3]) -> [u8; 3] {
        let [r, g, b] = rgb;
        match self {
            Self::Rgb565 => [r & 0xF8, g & 0xFC, b & 0xF8],
        }
    }
}

/// How a display takes new pixels.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Update {
    /// Any rectangle can be redrawn on its own.
    Rects {
        /// What one more rectangle costs, in pixels of transfer time.
        command_cost: u32,
        /// The most pixels to send in one rectangle.
        max_pixels: u32,
    },
    /// Only the whole screen can be redrawn.
    FullFrame,
}

/// What a renderer needs to know about a display.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Info {
    /// Resolution in portrait orientation.
    pub size: Size,
    /// How the display stores a pixel.
    pub format: PixelFormat,
    /// How the display takes new pixels.
    pub update: Update,
}

/// A screen that pixels can be drawn on.
pub trait Display {
    /// Resolution, pixel format and update method.
    fn info(&self) -> Info;

    /// Sets the backlight; values above 100 mean 100.
    fn set_brightness(&mut self, percent: u8) -> io::Result<()>;

    /// Turns the screen on or off.
    fn set_screen(&mut self, on: bool) -> io::Result<()>;

    /// Draws `rgb`, which is `rect.width * rect.height * 3` bytes, row by row.
    ///
    /// # Errors
    ///
    /// [`io::ErrorKind::InvalidInput`], with nothing sent, if `rect` is empty or
    /// leaves the screen, or `rgb` has another length. Otherwise the error of the
    /// connection.
    fn draw(&mut self, rect: Rect, rgb: &[u8]) -> io::Result<()>;
}
