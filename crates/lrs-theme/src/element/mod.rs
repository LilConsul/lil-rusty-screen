//! Element kinds. To add one, write its file here and list it in [`element_kinds()`].

mod bar;
mod image;
pub(crate) mod property;
mod text;

use std::time::Instant;

use lrs_lcd::{Rect, Size};
use lrs_sensors::Snapshot;

pub use property::{Control, Limit, Property, Role, Values};

use crate::assets::Assets;
use crate::frame::{Frame, clip};
use crate::theme::ThemeError;

/// Makes an element for a screen of the given size.
pub type Build = fn(&Values, &mut Assets, Size) -> Result<Box<dyn Element>, ThemeError>;

/// What an element kind is: read by the theme loader, and by an editor to offer it.
#[derive(Debug)]
pub struct ElementKind {
    /// The `type` in `theme.toml`.
    pub key: &'static str,
    pub name: &'static str,
    pub properties: &'static [Property],
    pub build: Build,
}

pub fn element_kinds() -> &'static [ElementKind] {
    &[text::KIND, bar::KIND, image::KIND]
}

/// One element on the screen. If its values name no sensor, it is drawn once and never changes.
pub trait Element: Send {
    fn set_values(&mut self, _snapshot: &Snapshot, _now: Instant) {}

    /// Moves to `now` and returns the area that may look different since the last call.
    fn advance(&mut self, _now: Instant) -> Option<Rect> {
        None
    }

    /// When the running animation started, `None` at rest.
    fn moving_since(&self) -> Option<Instant> {
        None
    }

    /// Everything it covers now, also off the screen; `None` if it shows nothing.
    fn bounds(&self) -> Option<Area>;

    /// Draws the part inside `area` into `target`, a frame of just that area.
    fn draw(&self, target: &mut Frame, area: Rect);
}

/// Unlike a [`Rect`], it may reach outside the screen.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Area {
    pub at: [i32; 2],
    pub size: Size,
}

pub(crate) fn relative([x, y]: [i32; 2], area: Rect) -> [i32; 2] {
    [
        x.saturating_sub(area.x.into()),
        y.saturating_sub(area.y.into()),
    ]
}

pub(crate) fn on_screen([x, y]: [i32; 2], size: Size, screen: Size) -> Option<Rect> {
    let columns = clip(x, size.width, screen.width);
    let rows = clip(y, size.height, screen.height);
    (!columns.is_empty() && !rows.is_empty()).then(|| Rect {
        x: columns.start as u16,
        y: rows.start as u16,
        width: columns.len() as u16,
        height: rows.len() as u16,
    })
}

#[cfg(test)]
pub(crate) mod tests {
    use std::path::Path;

    use super::*;
    use crate::scene::tests::fonts;
    use crate::theme::{ElementSpec, Theme};

    /// Builds the one element that `toml` describes, for a screen of 120x160.
    pub(crate) fn build(toml: &str) -> Box<dyn Element> {
        let head = "name = \"T\"\nsize = [120, 160]\nbackground = \"#000000\"\n[[element]]\n";
        let toml = head.to_owned() + toml.trim_start_matches("[[element]]\n");
        let theme = Theme::parse(&toml, Path::new(""), &fonts()).unwrap();
        let ElementSpec { kind, values } = &theme.elements[0];
        (kind.build)(values, &mut Assets::default(), theme.size).unwrap()
    }
}
