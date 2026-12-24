//! Element kinds. To add one, write its file here and list it in [`element_kinds()`].

mod bar;
mod image;
pub(crate) mod property;
mod text;

pub use property::{Control, Limit, Property, Role, Values};

/// What an element kind is: read by the theme loader, and by an editor to offer it.
#[derive(Debug)]
pub struct ElementKind {
    /// The `type` in `theme.toml`.
    pub key: &'static str,
    pub name: &'static str,
    pub properties: &'static [Property],
}

pub fn element_kinds() -> &'static [ElementKind] {
    &[text::KIND, bar::KIND, image::KIND]
}
