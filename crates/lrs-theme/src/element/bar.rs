use super::{Control, ElementKind, Property, Role};

pub(super) const KIND: ElementKind = ElementKind {
    key: "bar",
    name: "Bar",
    properties: &[
        Property {
            key: "sensor",
            name: "Sensor",
            control: Control::Sensor,
            role: Role::Plain,
            default: None,
            initial: Some(r#""cpu/load/total""#),
        },
        Property {
            key: "at",
            name: "Position",
            control: Control::Position,
            role: Role::Move,
            default: None,
            initial: Some("[20, 20]"),
        },
        Property {
            key: "size",
            name: "Size",
            control: Control::Size,
            role: Role::Resize,
            default: None,
            initial: Some("[200, 18]"),
        },
        Property {
            key: "range",
            name: "Range",
            control: Control::Range,
            role: Role::Plain,
            default: Some("[0, 100]"),
            initial: None,
        },
        Property {
            key: "color",
            name: "Color",
            control: Control::Color,
            role: Role::Plain,
            default: None,
            initial: Some(r##""#46a0ff""##),
        },
        Property {
            key: "track",
            name: "Track",
            control: Control::Color,
            role: Role::Plain,
            default: Some(r##""#00000000""##),
            initial: Some(r##""#222734""##),
        },
        Property {
            key: "direction",
            name: "Direction",
            control: Control::Choice(&[
                ("right", "Right"),
                ("left", "Left"),
                ("up", "Up"),
                ("down", "Down"),
            ]),
            role: Role::Plain,
            default: Some(r#""right""#),
            initial: None,
        },
    ],
};
