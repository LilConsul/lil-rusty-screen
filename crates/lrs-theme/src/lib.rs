//! Themes: what to draw, and how sensor values read.

mod diff;
pub mod format;
mod frame;
mod scene;
mod template;
mod text;
mod theme;

pub use diff::changed_rects;
pub use frame::{Frame, Picture};
pub use scene::{ANIMATION, Patch, Scene};
pub use template::{Template, find};
pub use theme::{
    Align, Background, Bar, Direction, Element, Image, Limit, Text, Theme, ThemeError,
};
