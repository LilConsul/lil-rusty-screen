//! Themes: what to draw, and how sensor values read.

mod diff;
mod element;
pub mod format;
mod frame;
mod scene;
mod template;
mod text;
mod theme;

pub use diff::changed_rects;
pub use element::{Control, ElementKind, Limit, Property, Role, Values, element_kinds};
pub use frame::{Frame, Picture};
pub use scene::{ANIMATION, Patch, Scene};
pub use template::{Template, find};
pub use theme::{Align, Background, Bar, Direction, Element, Image, Text, Theme, ThemeError};
