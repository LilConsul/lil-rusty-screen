//! What can be dragged onto the screen: kinds of elements, and the sensors of this PC.

use lrs_sensors::{Kind, Offer, Snapshot};
use lrs_theme::{Control, ElementKind, KindGroup, Property, format};
use toml_edit::Value;

use crate::i18n::name;
use crate::theme::document::{Document, for_sensor as property_for};

/// What is dragged.
#[derive(Debug, Clone)]
pub enum Item {
    Kind(&'static ElementKind),
    Sensor(String),
}

/// Kinds of one group share a button.
pub enum KindButton {
    One(&'static ElementKind),
    Group(&'static KindGroup, Vec<&'static ElementKind>),
}

/// A device with its sensors.
#[derive(Debug, Clone, PartialEq)]
pub struct Section {
    pub id: String,
    pub name: String,
    pub rows: Vec<Row>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Row {
    /// With the group, as themes name it.
    pub id: String,
    pub name: String,
    pub value: String,
    /// What reading it costs, if nothing reads it yet.
    pub megabytes: Option<u16>,
}

/// A group stands where its first kind is.
pub fn kinds(kinds: &'static [ElementKind]) -> Vec<KindButton> {
    let mut buttons = Vec::new();
    for kind in kinds {
        let Some(group) = kind.group else {
            buttons.push(KindButton::One(kind));
            continue;
        };
        let same = buttons.iter_mut().find_map(|button| match button {
            KindButton::Group(known, kinds) if known.key == group.key => Some(kinds),
            _ => None,
        });
        match same {
            Some(kinds) => kinds.push(kind),
            None => buttons.push(KindButton::Group(group, vec![kind])),
        }
    }
    buttons
}

/// The sensors with every word of `search` in the name or id, their own or that of the group.
pub fn sensors(snapshot: &Snapshot, offers: &[Offer], search: &str) -> Vec<Section> {
    let search = search.to_lowercase();
    let words: Vec<_> = search.split_whitespace().collect();
    let sections = snapshot.groups.iter().map(|group| {
        let read = group.sensors.iter().map(|sensor| Row {
            id: format!("{}/{}", group.id, sensor.id),
            name: name(&format!("sensor.{}", sensor.id), &sensor.name).into(),
            value: format::value(sensor.kind, sensor.value.as_ref()),
            megabytes: None,
        });
        let offers = offers.iter().filter(|offer| offer.group == group.id);
        let offered = offers.map(|offer| Row {
            id: format!("{}/{}", offer.group, offer.sensor),
            name: name(&format!("sensor.{}", offer.sensor), &offer.name).into(),
            value: String::new(),
            megabytes: Some(offer.megabytes),
        });
        let is_wanted = |row: &Row| {
            let text = format!("{} {} {}", group.name, row.name, row.id).to_lowercase();
            words.iter().all(|word| text.contains(word))
        };
        Section {
            id: group.id.clone(),
            name: group.name.clone(),
            rows: read.chain(offered).filter(is_wanted).collect(),
        }
    });
    sections
        .filter(|section| !section.rows.is_empty())
        .collect()
}

/// Whether `id` has a number, which kinds such as bars need.
pub fn is_number(snapshot: &Snapshot, offers: &[Offer], id: &str) -> bool {
    let is_offer = |offer: &&Offer| id == format!("{}/{}", offer.group, offer.sensor);
    let kind = lrs_theme::find(snapshot, id)
        .map(|sensor| sensor.kind)
        .or_else(|| Some(offers.iter().find(is_offer)?.kind));
    kind.is_some_and(|kind| !matches!(kind, Kind::Text | Kind::Spectrum))
}

/// The kind for a dropped sensor, the property that gets it, and its value: a text, if there is one.
pub fn for_sensor(
    kinds: &'static [ElementKind],
    id: &str,
) -> Option<(&'static ElementKind, &'static str, Value)> {
    let has_template = |kind: &&ElementKind| {
        let mut properties = kind.properties.iter();
        properties.any(|property| property.control == Control::Template)
    };
    let text = kinds.iter().find(has_template).into_iter();
    text.chain(kinds).find_map(|kind| {
        let (key, value) = property_for(kind, id)?;
        Some((kind, key, value))
    })
}

/// For *Turn into …*: the kind of `for_sensor`, and for a number every kind that needs a sensor;
/// without the current one. Empty for an element without exactly one sensor.
pub fn other_kinds(
    kinds: &'static [ElementKind],
    current: &ElementKind,
    sensor: Option<(&str, bool)>,
) -> Vec<&'static ElementKind> {
    let Some((id, is_number)) = sensor else {
        return Vec::new();
    };
    let first = for_sensor(kinds, id).map(|(kind, ..)| kind);
    let needs_sensor = |kind: &&ElementKind| {
        let mut properties = kind.properties.iter();
        properties.any(|property| property.control == Control::Sensor && property.default.is_none())
    };
    let is_first = |kind: &ElementKind| first.is_some_and(|first| first.key == kind.key);
    let others = kinds
        .iter()
        .filter(|kind| is_number && needs_sensor(kind) && !is_first(kind));
    first
        .into_iter()
        .chain(others)
        .filter(|kind| kind.key != current.key)
        .collect()
}

/// What tells an element apart from others of its kind: its text, sensor or picture. Empty without one.
pub fn detail(document: &Document, index: usize) -> String {
    let mut properties = document.kind(index).properties.iter();
    let property = properties.find(|property| {
        matches!(
            property.control,
            Control::Template | Control::Sensor | Control::Image
        )
    });
    let value = property.and_then(|property| document.get(index, property));
    let text = value.as_ref().and_then(Value::as_str).unwrap_or_default();
    text.replace(['\r', '\n'], " ")
}

/// The property with a picture that a new element cannot do without.
pub fn picture(kind: &'static ElementKind) -> Option<&'static Property> {
    let is_needed = |property: &&Property| {
        property.control == Control::Image
            && property.default.is_none()
            && property.initial.is_none()
    };
    kind.properties.iter().find(is_needed)
}

#[cfg(test)]
mod tests {
    use lrs_theme::element_kinds;

    use super::*;
    use crate::tests::{kind, theme_text};

    fn snapshot() -> Snapshot {
        let mut snapshot = crate::tests::snapshot("cpu/load/total", 12.0);
        let mut gpu = crate::tests::snapshot("gpu0/temp/core", 50.0).groups;
        snapshot.groups[0].name = "Intel Core".into();
        snapshot.groups[0].sensors[0].name = "Load".into();
        gpu[0].name = "GeForce".into();
        gpu[0].sensors[0].name = "Temperature".into();
        snapshot.groups.append(&mut gpu);
        snapshot
    }

    fn offer() -> Offer {
        Offer {
            group: "gpu0".into(),
            sensor: "power/draw".into(),
            name: "Power draw".into(),
            kind: Kind::Power,
            megabytes: 20,
        }
    }

    fn found(search: &str) -> Vec<String> {
        let sections = sensors(&snapshot(), &[offer()], search);
        let rows = sections.into_iter().flat_map(|section| section.rows);
        rows.map(|row| row.id).collect()
    }

    #[test]
    fn grouped_kinds_share_a_button() {
        let buttons = kinds(element_kinds());
        let mut keys = Vec::new();
        let mut shared = 0;
        for button in &buttons {
            match button {
                KindButton::One(kind) => {
                    assert!(kind.group.is_none());
                    keys.push(kind.key);
                }
                KindButton::Group(group, kinds) => {
                    assert!(
                        kinds
                            .iter()
                            .all(|kind| kind.group.unwrap().key == group.key)
                    );
                    shared += usize::from(kinds.len() > 1);
                    keys.extend(kinds.iter().map(|kind| kind.key));
                }
            }
        }
        assert!(shared >= 1);
        let mut all: Vec<_> = element_kinds().iter().map(|kind| kind.key).collect();
        assert_eq!(keys[0], all[0]);
        keys.sort_unstable();
        all.sort_unstable();
        assert_eq!(keys, all);
    }

    #[test]
    fn the_search_finds_names_and_ids() {
        let all = ["cpu/load/total", "gpu0/temp/core", "gpu0/power/draw"];
        assert_eq!(found(" "), all);
        assert_eq!(found("GEFORCE"), all[1..]);
        assert_eq!(found("temp ge"), all[1..2]);
        assert_eq!(found("load/to"), all[..1]);
        assert_eq!(found("draw"), all[2..]);
        assert!(found("load geforce").is_empty());
    }

    #[test]
    fn offers_show_their_cost() {
        let sections = sensors(&snapshot(), &[offer()], "");
        let costs: Vec<_> = sections[1].rows.iter().map(|row| row.megabytes).collect();
        assert_eq!(costs, [None, Some(20)]);
        assert_eq!(
            sections[0].rows[0].value,
            format::value(Kind::Load, Some(&lrs_sensors::Value::Number(12.0)))
        );
    }

    #[test]
    fn a_sensor_becomes_a_text() {
        let (kind, key, value) = for_sensor(element_kinds(), "cpu/load/total").unwrap();
        assert_eq!((kind.key, key), ("text", "text"));
        assert_eq!(value.as_str(), Some("{cpu/load/total}"));
        // Without a kind for texts, the first one that shows a sensor.
        let bars = element_kinds().iter().position(|kind| kind.key == "bar");
        let bars = &element_kinds()[bars.unwrap()..][..1];
        assert_eq!(for_sensor(bars, "a/b").unwrap().1, "sensor");
        assert!(for_sensor(&[], "a/b").is_none());
    }

    #[test]
    fn turning_needs_one_sensor() {
        let turn = |current: &str, sensor| -> Vec<_> {
            let kinds = other_kinds(element_kinds(), kind(element_kinds(), current), sensor);
            kinds.into_iter().map(|kind| kind.key).collect()
        };
        assert!(turn("text", None).is_empty());
        assert!(turn("text", Some(("cpu/name", false))).is_empty());
        let from_text = turn("text", Some(("cpu/load/total", true)));
        assert!(from_text.contains(&"bar") && !from_text.contains(&"text"));
        assert!(!from_text.contains(&"rectangle"));
        let from_bar = turn("bar", Some(("cpu/load/total", true)));
        assert_eq!(from_bar[0], "text");
        assert!(!from_bar.contains(&"bar"));
    }

    #[test]
    fn only_numbers_are_numbers() {
        let mut snapshot = snapshot();
        snapshot.groups[0].sensors[0].kind = Kind::Text;
        let is_number = |id| is_number(&snapshot, &[offer()], id);
        assert!(!is_number("cpu/load/total"));
        assert!(is_number("gpu0/temp/core") && is_number("gpu0/power/draw"));
        assert!(!is_number("gone/sensor"));
    }

    #[test]
    fn rows_tell_elements_apart() {
        let source = Property {
            key: "source",
            name: "Source",
            control: Control::Sensor,
            role: lrs_theme::Role::Plain,
            default: None,
            initial: None,
        };
        let known = element_kinds().iter().map(|kind| ElementKind {
            properties: kind.properties,
            ..*kind
        });
        let invented = ElementKind {
            key: "invented",
            properties: Vec::leak(vec![source]),
            ..*kind(element_kinds(), "rectangle")
        };
        let kinds = Vec::leak(known.chain([invented]).collect());
        let elements = [
            (
                "type = \"text\"\ntext = \"{cpu/load/total|0}%\"",
                "{cpu/load/total|0}%",
            ),
            ("type = \"text\"\ntext = \"a\\nb\"", "a b"),
            (
                "type = \"bar\"\nsensor = \"cpu/load/total\"",
                "cpu/load/total",
            ),
            ("type = \"image\"\npath = \"card.png\"", "card.png"),
            ("type = \"rectangle\"", ""),
            ("type = \"invented\"\nsource = \"a/b\"", "a/b"),
        ];
        let toml = elements.map(|(toml, _)| format!("[[element]]\n{toml}\n"));
        let document = Document::parse(&theme_text(&toml.concat()), kinds).unwrap();
        for (index, (_, expected)) in elements.into_iter().enumerate() {
            assert_eq!(detail(&document, index), expected);
        }
    }

    #[test]
    fn some_kinds_need_a_picture() {
        let needing = element_kinds()
            .iter()
            .filter(|kind| picture(kind).is_some());
        assert_eq!(needing.map(|kind| kind.key).collect::<Vec<_>>(), ["image"]);
    }
}
