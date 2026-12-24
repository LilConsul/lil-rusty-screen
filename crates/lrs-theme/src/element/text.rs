use super::{Control, ElementKind, Property, Role};

/// Bigger glyphs would take many megabytes to draw.
const MAX_FONT_SIZE: f64 = 1000.0;

pub(super) const KIND: ElementKind = ElementKind {
    key: "text",
    name: "Text",
    properties: &[
        Property {
            key: "text",
            name: "Text",
            control: Control::Template,
            role: Role::Plain,
            default: None,
            initial: Some(r#""Text""#),
        },
        Property {
            key: "at",
            name: "Position",
            control: Control::Position,
            role: Role::Move,
            default: None,
            initial: Some("[20, 40]"),
        },
        Property {
            key: "align",
            name: "Align",
            control: Control::Choice(&[("left", "Left"), ("center", "Center"), ("right", "Right")]),
            role: Role::Plain,
            default: Some(r#""left""#),
            initial: None,
        },
        Property {
            key: "font",
            name: "Font",
            control: Control::Font,
            role: Role::Plain,
            default: None,
            initial: Some(r#""segoeuib.ttf""#),
        },
        Property {
            key: "font_size",
            name: "Size",
            control: Control::Number {
                above: 0.0,
                at_most: MAX_FONT_SIZE,
            },
            role: Role::Resize,
            default: None,
            initial: Some("26"),
        },
        Property {
            key: "color",
            name: "Color",
            control: Control::Color,
            role: Role::Plain,
            default: None,
            initial: Some(r##""#ebeef5""##),
        },
    ],
};
