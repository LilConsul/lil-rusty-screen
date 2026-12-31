//! Drivers for Turing Smart Screen 3.5" and similar USB displays.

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

#[cfg(doctest)]
#[doc = include_str!("../README.md")]
struct Readme;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct Size {
    pub width: u16,
    pub height: u16,
}

/// `(x, y)` is the top left corner.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Rect {
    pub x: u16,
    pub y: u16,
    pub width: u16,
    pub height: u16,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub enum PixelFormat {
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

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Update {
    Rects {
        /// In pixels of transfer time.
        command_cost: u32,
        max_pixels: u32,
        /// Whether a pixel gets a wrong color if its rectangle has no pixel of the same color next to it in
        /// the row.
        needs_neighbors: bool,
    },
    FullFrame,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Info {
    /// In portrait orientation.
    pub size: Size,
    pub format: PixelFormat,
    pub update: Update,
}

impl Info {
    /// Whether a theme of this size fills the display, upright or on its side.
    pub fn fits(&self, theme: Size) -> bool {
        let Size { width, height } = self.size;
        [(width, height), (height, width)].contains(&(theme.width, theme.height))
    }
}

pub trait Display {
    fn info(&self) -> Info;

    /// Values above 100 mean 100.
    fn set_brightness(&mut self, percent: u8) -> io::Result<()>;

    fn set_screen(&mut self, on: bool) -> io::Result<()>;

    /// `rgb` is RGB888, row by row. An empty or off-screen `rect`, or a wrong
    /// length, is [`io::ErrorKind::InvalidInput`] with nothing sent.
    fn draw(&mut self, rect: Rect, rgb: &[u8]) -> io::Result<()>;
}
