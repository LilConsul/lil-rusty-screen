//! Themes: what to draw, and how sensor values read.

mod assets;
mod diff;
mod element;
pub mod format;
mod frame;
mod scene;
mod template;
mod theme;

pub use assets::Assets;
pub use diff::changed_rects;
pub use element::{
    Area, Build, Control, Element, ElementKind, Limit, Property, Role, Values, element_kinds,
};
pub use frame::{Frame, Picture};
pub use scene::{ANIMATION, Patch, Scene};
pub use template::{Template, find};
pub use theme::{Background, ElementSpec, Theme, ThemeError};
