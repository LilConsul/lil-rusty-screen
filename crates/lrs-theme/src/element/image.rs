use std::sync::Arc;

use lrs_lcd::{Rect, Size};

use super::{Area, Control, Element, ElementKind, Property, Role, Values, relative};
use crate::assets::Assets;
use crate::frame::{Frame, Picture};
use crate::theme::ThemeError;

pub(super) const KIND: ElementKind = ElementKind {
    key: "image",
    name: "Image",
    properties: &[
        Property {
            key: "path",
            name: "File",
            control: Control::Image,
            role: Role::Plain,
            default: None,
            initial: None,
        },
        Property {
            key: "at",
            name: "Position",
            control: Control::Position,
            role: Role::Move,
            default: None,
            initial: Some("[20, 20]"),
        },
    ],
    build,
    group: None,
};

struct Image {
    picture: Arc<Picture>,
    at: [i32; 2],
}

fn build(
    values: &Values,
    assets: &mut Assets,
    _screen: Size,
) -> Result<Box<dyn Element>, ThemeError> {
    Ok(Box::new(Image {
        picture: assets.picture(values.file("path"))?,
        at: values.position("at"),
    }))
}

impl Element for Image {
    fn bounds(&self) -> Option<Area> {
        Some(Area {
            at: self.at,
            size: self.picture.size(),
        })
    }

    fn draw(&self, target: &mut Frame, area: Rect) {
        let [x, y] = relative(self.at, area);
        target.draw(x, y, &self.picture);
    }
}
