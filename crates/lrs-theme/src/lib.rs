//! Themes: what to draw, and how sensor values read.

mod assets;
mod diff;
mod element;
pub mod format;
mod frame;
mod placement;
mod scene;
mod shift;
mod smooth;
mod template;
mod theme;

pub use assets::Assets;
pub use diff::changed_rects;
pub use element::{
    Area, Build, Check, Control, Corner, Element, ElementKind, KindGroup, Limit, Lowest, Part,
    Property, Role, Selection, Values, element_kinds,
};
pub use frame::{Frame, Picture};
pub use scene::{ANIMATION, Patch, Scene};
pub use shift::{MAX_SHIFT, first_step};
pub use template::{Template, find};
pub use theme::{About, Background, ElementSpec, Theme, ThemeError, system_fonts};

#[cfg(doctest)]
#[doc = include_str!("../README.md")]
struct Readme;
