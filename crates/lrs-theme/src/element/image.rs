use super::{Control, ElementKind, Property, Role};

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
};
