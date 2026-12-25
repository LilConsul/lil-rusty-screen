//! A drag on the canvas, from press to release. What it changes is found by the roles of the
//! element's properties, so every kind works without its name here.

use lrs_theme::{Area, Control, Corner, Lowest, Property, Role, Selection, ThemeError};
use toml_edit::Value;

use crate::screen::geometry::{
    self, Grip, Guide, Handles, Lines, Point, Resize, Resizing, add, at_radius, distance, grip,
    hit, keep_reachable, resized, resized_to_lines, rounded, scaled, snap, sub, turned,
};
use crate::theme::document::{Document, number, number_value, pair, pair_value};
use crate::theme::editing::{Editing, Run};

/// In pixels of the PC's screen. Less is a click.
const CLICK: f64 = 3.0;
/// Farther than any screen; keeps the sums below in range.
const FARTHEST: f64 = 20_000.0;

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Keys {
    pub alt: bool,
    pub shift: bool,
}

/// Always computed from the state at the press, so that rounding does not add up.
pub struct Gesture {
    index: usize,
    start: Point,
    zoom: f64,
    has_moved: bool,
    /// What a click selects: the selected element can be dragged from under another one.
    under_pointer: Option<usize>,
    drag: Drag,
}

enum Drag {
    Nothing,
    Move {
        property: &'static Property,
        at: [i32; 2],
        bounds: Area,
        others: Vec<Area>,
    },
    Resize {
        property: &'static Property,
        /// From the center to what is dragged, before turning.
        way: Point,
        old: Selection,
        degrees: f64,
        others: Vec<Area>,
    },
    Scale {
        property: &'static Property,
        number: f64,
        corner: Point,
        pivot: Point,
    },
    Round {
        property: &'static Property,
        index: usize,
        corner: Corner,
        radii: [f64; 4],
        /// The largest radius that fits: of all corners, and of this one alone.
        most: [Option<f64>; 2],
    },
    Turn(Turning),
}

/// What the element at `index` can do.
pub fn handles(editing: &Editing, index: usize) -> Handles {
    let resize = with_role(editing, index, Role::Resize).map(|property| property.control);
    let round = with_role(editing, index, Role::Round).map(|property| property.control);
    let can_round = matches!(
        round,
        Some(Control::Corners { .. } | Control::Number { .. })
    );
    let turn = with_role(editing, index, Role::Rotate);
    Handles {
        resize: match resize {
            Some(Control::Size | Control::ImageSize) => Resize::Box,
            Some(Control::Number { .. }) => Resize::Number,
            _ => Resize::Never,
        },
        round: if can_round {
            editing.scene().elements()[index].corners()
        } else {
            Vec::new()
        },
        turns: turn.is_some_and(|property| matches!(property.control, Control::Number { .. })),
    }
}

/// What a press at `point` would grab, and of which element.
pub fn target(editing: &Editing, point: Point, zoom: f64) -> Option<(usize, Grip)> {
    let elements = editing.scene().elements();
    let of_selected = editing.selected().and_then(|index| {
        let selection = elements[index].selection()?;
        let grip = grip(&selection, &handles(editing, index), point, zoom)?;
        Some((index, grip))
    });
    of_selected.or_else(|| Some((topmost(editing, point, zoom)?, Grip::Body)))
}

/// The element that a click at `point` would select, if it is not selected yet. `None` over what
/// changes the selected element.
pub fn hinted(editing: &Editing, point: Point, zoom: f64) -> Option<usize> {
    let (_, grip) = target(editing, point, zoom)?;
    let clicked = topmost(editing, point, zoom).filter(|_| grip == Grip::Body);
    clicked.filter(|&index| editing.selected() != Some(index))
}

fn topmost(editing: &Editing, point: Point, zoom: f64) -> Option<usize> {
    let elements = editing.scene().elements().iter();
    let selections: Vec<_> = elements.map(|element| element.selection()).collect();
    hit(&selections, point, zoom)
}

impl Gesture {
    /// `None` on empty ground, which also clears the selection.
    pub fn press(editing: &mut Editing, point: Point, zoom: f64) -> Option<Self> {
        editing.end_run();
        let Some((index, grip)) = target(editing, point, zoom) else {
            editing.select(None);
            return None;
        };
        let under_pointer = match grip {
            Grip::Body | Grip::Turn(_) | Grip::Side(_) => {
                topmost(editing, point, zoom).or(Some(index))
            }
            _ => Some(index),
        };
        editing.select(Some(index));
        Some(Self {
            index,
            start: point,
            zoom,
            has_moved: false,
            under_pointer,
            drag: Drag::new(editing, index, grip).unwrap_or(Drag::Nothing),
        })
    }

    /// The pointer is at `point` now. Returns the lines that a moved element snapped to.
    pub fn drag(&mut self, editing: &mut Editing, point: Point, keys: Keys) -> Vec<Guide> {
        self.has_moved |= distance(point, self.start) * self.zoom >= CLICK;
        if !self.has_moved {
            return Vec::new();
        }
        let way = sub(point, self.start).map(|v| v.clamp(-FARTHEST, FARTHEST));
        let index = self.index;
        match &mut self.drag {
            Drag::Nothing => {}
            Drag::Move {
                property,
                at,
                bounds,
                others,
            } => {
                let is_across = way[0].abs() >= way[1].abs();
                let is_free = [!keys.shift || is_across, !keys.shift || !is_across];
                let mut offset = [0, 1].map(|i| if is_free[i] { way[i].round() as i32 } else { 0 });
                let moved = |offset: [i32; 2]| Area {
                    at: [0, 1].map(|i| bounds.at[i].saturating_add(offset[i])),
                    size: bounds.size,
                };
                let screen = editing.scene().frame().size();
                let mut guides = Vec::new();
                if !keys.alt {
                    let (snapped, found) = snap(moved(offset), others, screen, self.zoom);
                    for axis in [0, 1].into_iter().filter(|&axis| is_free[axis]) {
                        offset[axis] += snapped[axis];
                    }
                    guides = found;
                    guides.retain(|guide| match guide {
                        Guide::X(_) => is_free[0],
                        Guide::Y(_) => is_free[1],
                    });
                }
                let back = keep_reachable(moved(offset), screen);
                let at = [0, 1].map(|i| {
                    let sum = i64::from(at[i]) + i64::from(offset[i]) + i64::from(back[i]);
                    sum.clamp(i32::MIN.into(), i32::MAX.into())
                });
                set(editing, index, &[(property, pair_value(at))]);
                return guides;
            }
            Drag::Resize {
                property,
                way: dragged,
                old,
                degrees,
                others,
            } => {
                let (old, degrees, dragged) = (&*old, *degrees, *dragged);
                let (at, size, guides) = if keys.alt {
                    let resizing = Resizing {
                        keeps_ratio: keys.shift,
                        from_center: true,
                    };
                    let (at, size) = resized(old, degrees, dragged, way, resizing);
                    (at, size, Vec::new())
                } else {
                    let lines = Lines {
                        others,
                        screen: editing.scene().frame().size(),
                        zoom: self.zoom,
                    };
                    resized_to_lines(old, degrees, dragged, way, keys.shift, lines)
                };
                let size = [size.width, size.height].map(i64::from);
                let mut changes = vec![(*property, pair_value(size))];
                if let Some(place) = place(editing, index) {
                    changes.push((place, pair_value(at.map(i64::from))));
                }
                set(editing, index, &changes);
                return guides;
            }
            Drag::Scale {
                property,
                number,
                corner,
                pivot,
            } => {
                let new = scaled(*number, *pivot, *corner, add(*corner, way));
                let new = within(property.control, new.round().max(1.0));
                set(editing, index, &[(property, number_value(new))]);
                keep_pivot(editing, index, *pivot);
            }
            Drag::Round {
                property,
                index: at,
                corner,
                radii,
                most,
            } => {
                let is_alone = keys.alt && matches!(property.control, Control::Corners { .. });
                let value = |radius: f64| {
                    let mut new = [radius; 4];
                    if is_alone {
                        new = *radii;
                        new[*at] = radius;
                    }
                    radii_value(new)
                };
                let most = most[usize::from(is_alone)]
                    .get_or_insert_with(|| largest_radius(editing, index, *at, property, &value));
                let to = add(at_radius(corner, corner.radius), way);
                let radius = rounded(corner, to).round().min(*most);
                set(editing, index, &[(property, value(radius))]);
            }
            Drag::Turn(turning) => {
                let to = add(self.start, way);
                let (degrees, center) = (turning.degrees, turning.center);
                let new = turned(degrees, center, self.start, to, keys.shift);
                set(editing, index, &turning.to(new, number_value(new)));
            }
        }
        Vec::new()
    }

    /// The changed value, to show beside the pointer.
    pub fn value(&self, editing: &Editing) -> Option<String> {
        let property = match &self.drag {
            _ if !self.has_moved => return None,
            Drag::Nothing => return None,
            Drag::Move { property, .. }
            | Drag::Resize { property, .. }
            | Drag::Scale { property, .. }
            | Drag::Round { property, .. }
            | Drag::Turn(Turning { property, .. }) => property,
        };
        let value = editing.document().get(self.index, property)?;
        Some(match (&self.drag, pair(&value)) {
            (Drag::Resize { .. }, Some([width, height])) => format!("{width} × {height}"),
            (_, Some([x, y])) => format!("{x}, {y}"),
            (Drag::Round { index, .. }, _) => number_value(radii(&value)?[*index]).to_string(),
            (Drag::Turn(_), _) => format!("{}°", value.to_string().trim()),
            _ => value.to_string().trim().to_owned(),
        })
    }

    pub fn release(self, editing: &mut Editing) {
        editing.end_run();
        if !self.has_moved {
            editing.select(self.under_pointer);
        }
    }

    /// Puts everything back as it was at the press.
    pub fn cancel(self, editing: &mut Editing) {
        editing.cancel(Run::Drag);
    }
}

impl Drag {
    fn new(editing: &Editing, index: usize, grip: Grip) -> Option<Self> {
        let element = &editing.scene().elements()[index];
        let old = element.selection()?;
        let value = |property| editing.document().get(index, property);
        let rotation = with_role(editing, index, Role::Rotate);
        let degrees = rotation.and_then(|property| number(&value(property)?));
        Some(match grip {
            Grip::Body => {
                let property = place(editing, index)?;
                Self::Move {
                    property,
                    at: pair(&value(property)?)?.map(|v| v as i32),
                    bounds: element.bounds()?,
                    others: others(editing, index),
                }
            }
            Grip::Corner(_) | Grip::Side(_) => {
                let property = with_role(editing, index, Role::Resize)?;
                match (number(&value(property)?), grip) {
                    (Some(number), Grip::Corner(corner)) => Self::Scale {
                        property,
                        number,
                        corner: old.corners[corner],
                        pivot: old.pivot,
                    },
                    (Some(_), _) => return None,
                    (None, _) => Self::Resize {
                        property,
                        way: geometry::way(grip)?,
                        old,
                        degrees: degrees.unwrap_or(0.0),
                        others: others(editing, index),
                    },
                }
            }
            Grip::Round(corner) => {
                let property = with_role(editing, index, Role::Round)?;
                Self::Round {
                    property,
                    index: corner,
                    corner: *element.corners().get(corner)?,
                    radii: radii(&value(property)?)?,
                    most: [None; 2],
                }
            }
            Grip::Turn(_) => Self::Turn(Turning::new(editing, index)?),
        })
    }
}

/// Where the other elements are.
fn others(editing: &Editing, index: usize) -> Vec<Area> {
    let elements = editing.scene().elements().iter().enumerate();
    let others = elements.filter(|(other, _)| *other != index);
    others.filter_map(|(_, other)| other.bounds()).collect()
}

/// The first property of the element with this role.
fn with_role(editing: &Editing, index: usize, role: Role) -> Option<&'static Property> {
    let properties = editing.document().kind(index).properties;
    properties.iter().find(|property| property.role == role)
}

/// The property that moves the element.
pub fn place(editing: &Editing, index: usize) -> Option<&'static Property> {
    with_role(editing, index, Role::Move)
        .filter(|property| matches!(property.control, Control::Position))
}

/// A value that does not load is left out until the pointer moves on.
fn set(editing: &mut Editing, index: usize, changes: &[(&'static Property, Value)]) {
    let _ = editing.change(Some(Run::Drag), |document: &mut Document| {
        for (property, value) in changes {
            document.set(index, property.key, value.clone());
        }
    });
}

/// How an element turns around its center, also if its own point to turn around is elsewhere.
struct Turning {
    property: &'static Property,
    degrees: f64,
    center: Point,
    /// What moves the element, where it is, and from its center to the point it turns around. `None`
    /// if that is the center.
    aside: Option<(&'static Property, [i64; 2], Point)>,
}

impl Turning {
    fn new(editing: &Editing, index: usize) -> Option<Self> {
        let property = with_role(editing, index, Role::Rotate)?;
        let value = |property| editing.document().get(index, property);
        let Selection { corners, pivot } = editing.scene().elements()[index].selection()?;
        let center = [0, 1].map(|i| (corners[0][i] + corners[2][i]) / 2.0);
        let way = sub(pivot, center);
        let place = place(editing, index).filter(|_| way[0].hypot(way[1]) > 1e-6);
        Some(Self {
            property,
            degrees: number(&value(property)?)?,
            center,
            aside: place.and_then(|place| Some((place, pair(&value(place)?)?, way))),
        })
    }

    fn to(&self, degrees: f64, value: Value) -> Vec<(&'static Property, Value)> {
        let mut changes = vec![(self.property, value)];
        if let Some((place, at, [x, y])) = self.aside {
            let (sine, cosine) = (degrees - self.degrees).to_radians().sin_cos();
            let new = [cosine * x - sine * y, sine * x + cosine * y];
            let at = [0, 1].map(|i| at[i] + (new[i] - [x, y][i]).round() as i64);
            changes.push((place, pair_value(at)));
        }
        changes
    }
}

/// Turns an element to what was typed.
pub fn turn_to(
    editing: &mut Editing,
    index: usize,
    key: &str,
    value: Value,
    run: Run,
) -> Result<(), ThemeError> {
    let turning = number(&value).zip(Turning::new(editing, index));
    let changes = turning.map(|(degrees, turning)| turning.to(degrees, value.clone()));
    editing.change(Some(run), |document| match changes {
        Some(changes) => {
            for (property, value) in changes {
                document.set(index, property.key, value);
            }
        }
        // Nothing of it is on the screen.
        None => document.set(index, key, value),
    })
}

/// Moves an element back that grew from its edge instead of its pivot.
fn keep_pivot(editing: &mut Editing, index: usize, pivot: Point) {
    let Some(new) = editing.scene().elements()[index].selection() else {
        return;
    };
    let way = sub(pivot, new.pivot).map(|v| v.round() as i64);
    let place = place(editing, index).filter(|_| way != [0, 0]);
    let moved = place.and_then(|place| {
        let [x, y] = pair(&editing.document().get(index, place)?)?;
        Some((place, pair_value([x + way[0], y + way[1]])))
    });
    if let Some(change) = moved {
        set(editing, index, &[change]);
    }
}

/// The largest whole radius of the corner `at` that is drawn as it is written.
fn largest_radius(
    editing: &mut Editing,
    index: usize,
    at: usize,
    property: &'static Property,
    value: &impl Fn(f64) -> Value,
) -> f64 {
    let mut fits = 0.0;
    let mut too_much = within(property.control, f64::from(u16::MAX)) + 1.0;
    while too_much - fits > 1.0 {
        let radius = f64::floor((fits + too_much) / 2.0);
        set(editing, index, &[(property, value(radius))]);
        let drawn = editing.scene().elements()[index].corners();
        if drawn
            .get(at)
            .is_some_and(|corner| corner.radius >= radius - 1e-6)
        {
            fits = radius;
        } else {
            too_much = radius;
        }
    }
    fits
}

fn within(control: Control, number: f64) -> f64 {
    match control {
        Control::Number { lowest, at_most } => {
            let (Lowest::Above(least) | Lowest::AtLeast(least)) = lowest;
            number.max(least).min(at_most)
        }
        Control::Corners { at_most } => number.clamp(0.0, at_most),
        _ => number,
    }
}

/// One radius for all corners, or four.
pub fn radii(value: &Value) -> Option<[f64; 4]> {
    if let Some(radius) = number(value) {
        return Some([radius; 4]);
    }
    let numbers: Option<Vec<f64>> = value.as_array()?.iter().map(number).collect();
    numbers?.try_into().ok()
}

/// Four equal radii are written as one.
pub fn radii_value(radii: [f64; 4]) -> Value {
    if radii.iter().all(|&radius| radius == radii[0]) {
        number_value(radii[0])
    } else {
        Value::Array(radii.into_iter().map(number_value).collect())
    }
}

/// The frame of the selected element with its handles, to draw.
pub struct Outline {
    pub frame: [Point; 4],
    pub corners: Vec<Point>,
    pub rounds: Vec<Point>,
}

pub fn outline(editing: &Editing, zoom: f64) -> Option<Outline> {
    let index = editing.selected()?;
    let selection = editing.scene().elements()[index].selection()?;
    let handles = handles(editing, index);
    let frame = geometry::frame(&selection, zoom);
    let corners = geometry::resize_corners(&selection, handles.resize);
    Some(Outline {
        frame,
        corners: corners.into_iter().map(|corner| frame[corner]).collect(),
        rounds: geometry::round_handles(&selection, &handles.round, zoom),
    })
}

#[cfg(test)]
mod tests {
    use lrs_theme::{ElementKind, element_kinds};

    use super::*;
    use crate::tests::{kind, theme_text};

    const NONE: Keys = Keys {
        alt: false,
        shift: false,
    };
    const ALT: Keys = Keys { alt: true, ..NONE };
    const SHIFT: Keys = Keys {
        shift: true,
        ..NONE
    };

    fn open(elements: &str) -> Editing {
        Editing::open(".".into(), &theme_text(elements), element_kinds()).unwrap()
    }

    fn element(kind: &str, rest: &str) -> String {
        format!("[[element]]\ntype = \"{kind}\"\n{rest}\n")
    }

    /// A white box with its center at `[150, 140]`.
    fn a_box(more: &str) -> Editing {
        let mut editing = open(&element(
            "rectangle",
            &format!("at = [100, 100]\nsize = [100, 80]\ncolor = \"#ffffff\"\n{more}"),
        ));
        editing.select(Some(0));
        editing
    }

    fn drag(editing: &mut Editing, from: Point, to: Point, keys: Keys) -> Vec<Guide> {
        let mut gesture = Gesture::press(editing, from, 1.0).unwrap();
        // As a real pointer: over several places.
        let middle = [0, 1].map(|i| (from[i] + to[i]) / 2.0);
        gesture.drag(editing, middle, keys);
        let guides = gesture.drag(editing, to, keys);
        gesture.release(editing);
        guides
    }

    fn get(editing: &Editing, index: usize, key: &str) -> String {
        let properties = editing.document().kind(index).properties;
        let property = properties.iter().find(|p| p.key == key).unwrap();
        let value = editing.document().get(index, property).unwrap();
        value.to_string().trim().to_owned()
    }

    #[test]
    fn a_drag_is_one_step() {
        let mut editing = a_box("");
        let start = editing.document().text();
        drag(&mut editing, [150.0, 140.0], [177.0, 190.0], ALT);
        assert_eq!(get(&editing, 0, "at"), "[127, 150]");
        drag(&mut editing, [170.0, 170.0], [171.0, 175.0], ALT);
        assert_eq!(get(&editing, 0, "at"), "[128, 155]");
        assert!(editing.undo());
        assert_eq!(get(&editing, 0, "at"), "[127, 150]");
        assert!(editing.undo());
        assert_eq!(editing.document().text(), start);
        assert!(!editing.undo());

        // Back to where it began: nothing to undo.
        let mut gesture = Gesture::press(&mut editing, [150.0, 140.0], 1.0).unwrap();
        gesture.drag(&mut editing, [170.0, 150.0], ALT);
        gesture.drag(&mut editing, [150.0, 140.0], ALT);
        gesture.release(&mut editing);
        assert!(!editing.can_undo());
    }

    #[test]
    fn escape_restores_the_start() {
        let mut editing = a_box("");
        let start = editing.document().text();
        for from in [
            [150.0, 140.0],
            [200.0, 180.0],
            [114.0, 114.0],
            [212.0, 190.0],
        ] {
            let mut gesture = Gesture::press(&mut editing, from, 1.0).unwrap();
            gesture.drag(&mut editing, add(from, [15.0, 30.0]), NONE);
            assert_ne!(editing.document().text(), start, "{from:?}");
            gesture.cancel(&mut editing);
            assert_eq!(editing.document().text(), start);
            assert_eq!(editing.selected(), Some(0));
            assert!(!editing.can_undo() && !editing.can_redo());
        }
    }

    #[test]
    fn a_click_changes_nothing() {
        let mut editing = a_box("");
        let start = editing.document().text();
        editing.select(None);
        drag(&mut editing, [150.0, 140.0], [152.0, 141.0], NONE);
        assert_eq!(editing.selected(), Some(0));
        assert_eq!(editing.document().text(), start);
        assert!(!editing.can_undo());
        assert!(Gesture::press(&mut editing, [10.0, 10.0], 1.0).is_none());
        assert_eq!(editing.selected(), None);
        // On a larger picture the same way on the PC's screen is less on the display.
        let mut gesture = Gesture::press(&mut editing, [150.0, 140.0], 4.0).unwrap();
        gesture.drag(&mut editing, [151.0, 140.0], ALT);
        assert_ne!(editing.document().text(), start);
    }

    #[test]
    fn a_click_beside_a_corner_selects_what_is_there() {
        let near = "at = [205, 185]\nsize = [40, 40]\ncolor = \"#ffffff\"";
        let mut editing = a_box(&element("rectangle", near));
        let [corner, empty] = [[210.0, 190.0], [210.0, 90.0]];
        drag(&mut editing, empty, empty, NONE);
        assert_eq!(editing.selected(), Some(0));
        drag(&mut editing, corner, corner, NONE);
        assert_eq!(editing.selected(), Some(1));
        editing.select(Some(0));
        drag(&mut editing, corner, [150.0, 230.0], NONE);
        assert_ne!(get(&editing, 0, "rotation"), "0");
        assert_eq!(editing.selected(), Some(0));
    }

    #[test]
    fn the_neighbor_of_a_thin_element_can_be_selected() {
        let bar = |x: u32| {
            let more = format!("at = [{x}, 100]\nsize = [10, 80]\ncolor = \"#ffffff\"");
            element("rectangle", &more)
        };
        let mut editing = open(&(bar(100) + &bar(114)));
        editing.select(Some(0));
        // The frame of the first bar is wider than the bar, so its side is over the second one.
        let place = [118.0, 140.0];
        let (index, grip) = target(&editing, place, 1.0).unwrap();
        assert!(index == 0 && matches!(grip, Grip::Side(_)), "{grip:?}");
        drag(&mut editing, place, place, NONE);
        assert_eq!(editing.selected(), Some(1));
        // A click on its own side keeps it.
        editing.select(Some(0));
        drag(&mut editing, [93.0, 140.0], [93.0, 140.0], NONE);
        assert_eq!(editing.selected(), Some(0));
    }

    #[test]
    fn a_hint_shows_what_a_click_selects() {
        let small = "at = [150, 120]\nsize = [20, 20]\ncolor = \"#ffffff\"";
        let mut editing = a_box(&element("rectangle", small));
        for (selected, cases) in [
            (
                None,
                &[
                    ([110.0, 110.0], Some(0)),
                    ([160.0, 130.0], Some(1)),
                    ([10.0, 10.0], None),
                ][..],
            ),
            (
                Some(0),
                &[
                    ([110.0, 170.0], None),
                    ([160.0, 130.0], Some(1)),
                    // The corner, the side, and the place for turning.
                    ([200.0, 100.0], None),
                    ([200.0, 140.0], None),
                    ([210.0, 90.0], None),
                ],
            ),
        ] {
            for &(point, expected) in cases {
                editing.select(selected);
                assert_eq!(hinted(&editing, point, 1.0), expected, "{point:?}");
                if expected.is_some() {
                    drag(&mut editing, point, point, NONE);
                    assert_eq!(editing.selected(), expected);
                }
            }
        }
    }

    #[test]
    fn a_covered_element_can_be_dragged_once_selected() {
        let rest = "at = [100, 100]\nsize = [100, 80]\ncolor = \"#ffffff\"";
        let mut editing = open(&[element("rectangle", rest), element("ellipse", rest)].concat());
        editing.select(Some(0));
        drag(&mut editing, [150.0, 140.0], [160.0, 140.0], ALT);
        assert_eq!(get(&editing, 0, "at"), "[110, 100]");
        assert_eq!(get(&editing, 1, "at"), "[100, 100]");
        // A click still takes the topmost one.
        drag(&mut editing, [150.0, 140.0], [150.0, 140.0], NONE);
        assert_eq!(editing.selected(), Some(1));
    }

    #[test]
    fn alt_turns_snapping_off() {
        let mut editing = a_box("");
        let guides = drag(&mut editing, [150.0, 140.0], [157.0, 220.0], NONE);
        assert_eq!(guides, [Guide::X(160)]);
        assert_eq!(get(&editing, 0, "at"), "[110, 180]");
        editing.undo();
        let guides = drag(&mut editing, [150.0, 140.0], [157.0, 220.0], ALT);
        assert_eq!(guides, []);
        assert_eq!(get(&editing, 0, "at"), "[107, 180]");
    }

    #[test]
    fn shift_keeps_the_direction_or_the_ratio() {
        let mut editing = a_box("");
        drag(&mut editing, [150.0, 140.0], [250.0, 170.0], SHIFT);
        assert_eq!(get(&editing, 0, "at"), "[200, 100]");
        editing.undo();
        drag(&mut editing, [200.0, 180.0], [250.0, 180.0], SHIFT);
        assert_eq!(get(&editing, 0, "size"), "[150, 120]");
        editing.undo();
        drag(&mut editing, [100.0, 100.0], [90.0, 95.0], NONE);
        assert_eq!(get(&editing, 0, "size"), "[110, 85]");
        assert_eq!(get(&editing, 0, "at"), "[90, 95]");
        editing.undo();
        // From the top right to the bottom right, seen from the center.
        drag(&mut editing, [212.0, 90.0], [200.0, 202.0], SHIFT);
        let degrees: i64 = get(&editing, 0, "rotation").parse().unwrap();
        assert!(degrees > 0 && degrees % 15 == 0, "{degrees}");
    }

    #[test]
    fn sides_and_alt_resize() {
        let mut editing = a_box("");
        let [from, to] = [[200.0, 140.0], [215.0, 170.0]];
        drag(&mut editing, from, to, NONE);
        assert_eq!(get(&editing, 0, "size"), "[115, 80]");
        assert_eq!(get(&editing, 0, "at"), "[100, 100]");
        editing.undo();
        drag(&mut editing, from, to, ALT);
        assert_eq!(get(&editing, 0, "size"), "[130, 80]");
        assert_eq!(get(&editing, 0, "at"), "[85, 100]");
    }

    #[test]
    fn edges_snap_while_resizing() {
        type Case = (
            i32,
            [i32; 2],
            [Point; 2],
            Keys,
            [&'static str; 2],
            &'static [Guide],
        );
        let cases: [Case; 5] = [
            (
                0,
                [230, 300],
                [[200.0, 140.0], [227.0, 140.0]],
                NONE,
                ["[100, 100]", "[130, 80]"],
                &[Guide::X(230)],
            ),
            (
                0,
                [230, 300],
                [[200.0, 140.0], [227.0, 140.0]],
                SHIFT,
                ["[100, 88]", "[130, 104]"],
                &[Guide::X(230)],
            ),
            (
                0,
                [230, 300],
                [[200.0, 140.0], [227.0, 140.0]],
                ALT,
                ["[73, 100]", "[154, 80]"],
                &[],
            ),
            // Only the line across is near, and the proportions follow it.
            (
                0,
                [230, 300],
                [[200.0, 180.0], [227.0, 180.0]],
                SHIFT,
                ["[100, 100]", "[130, 104]"],
                &[Guide::X(230)],
            ),
            // On its side, the box covers 110..190 across and 90..190 down.
            (
                90,
                [230, 200],
                [[150.0, 190.0], [150.0, 197.0]],
                NONE,
                ["[95, 105]", "[110, 80]"],
                &[Guide::Y(200)],
            ),
        ];
        for (degrees, other, [from, to], keys, [at, size], expected) in cases {
            let other = format!("at = {other:?}\nsize = [40, 40]\ncolor = \"#ffffff\"");
            let more = format!("rotation = {degrees}\n{}", element("rectangle", &other));
            let mut editing = a_box(&more);
            let guides = drag(&mut editing, from, to, keys);
            let found = [get(&editing, 0, "at"), get(&editing, 0, "size")];
            assert_eq!(found, [at, size], "{degrees} {keys:?}");
            assert_eq!(guides, expected, "{degrees} {keys:?}");
        }
    }

    #[test]
    fn the_edges_of_slanted_elements_do_not_snap() {
        let mut editing = a_box("rotation = 30");
        let outline = outline(&editing, 1.0).unwrap();
        for i in 0..4 {
            let [a, b] = [i, (i + 1) % 4].map(|corner| outline.frame[corner]);
            let middle = [0, 1].map(|i| (a[i] + b[i]) / 2.0);
            for from in [a, middle] {
                for step in (0..60).step_by(4) {
                    let to = add(from, [f64::from(step), f64::from(step)]);
                    let mut gesture = Gesture::press(&mut editing, from, 1.0).unwrap();
                    assert_eq!(gesture.drag(&mut editing, to, NONE), []);
                    gesture.cancel(&mut editing);
                }
            }
        }
    }

    #[test]
    fn an_element_stays_within_reach() {
        let mut editing = a_box("");
        drag(&mut editing, [150.0, 140.0], [-3000.0, 5000.0], NONE);
        assert_eq!(get(&editing, 0, "at"), "[-90, 470]");
    }

    #[test]
    fn rounding_changes_all_corners_or_one() {
        let mut editing = a_box("");
        // The handle of a sharp corner is 14 pixels inside.
        drag(&mut editing, [114.0, 114.0], [124.0, 124.0], NONE);
        assert_eq!(get(&editing, 0, "radius"), "10");
        drag(&mut editing, [186.0, 114.0], [181.0, 119.0], ALT);
        assert_eq!(get(&editing, 0, "radius"), "[10, 15, 10, 10]");
        // Four equal ones are one again.
        drag(&mut editing, [185.0, 115.0], [190.0, 110.0], ALT);
        assert_eq!(get(&editing, 0, "radius"), "10");

        let triangle = "at = [100, 100]\nsize = [100, 100]\ncolor = \"#ffffff\"";
        let mut editing = open(&element("triangle", triangle));
        editing.select(Some(0));
        let corner = editing.scene().elements()[0].corners()[0];
        let [from, to] = [14.0, 24.0].map(|radius| at_radius(&corner, radius));
        drag(&mut editing, from, to, ALT);
        assert_eq!(get(&editing, 0, "radius"), "10");
    }

    #[test]
    fn the_radius_stops_where_it_no_longer_fits() {
        let mut editing = a_box("");
        drag(&mut editing, [114.0, 114.0], [190.0, 190.0], NONE);
        assert_eq!(get(&editing, 0, "radius"), "40");
        let mut editing = a_box("radius = [0, 0, 0, 30]");
        drag(&mut editing, [114.0, 114.0], [190.0, 190.0], ALT);
        assert_eq!(get(&editing, 0, "radius"), "[50, 0, 0, 30]");
        assert!(editing.undo() && !editing.can_undo());
    }

    fn center(editing: &Editing) -> Point {
        let corners = editing.scene().elements()[0].selection().unwrap().corners;
        [0, 1].map(|i| (corners[0][i] + corners[2][i]) / 2.0)
    }

    #[test]
    fn text_turns_around_its_center() {
        for align in ["left", "center", "right"] {
            let toml = format!(
                "text = \"Hello\"\nat = [160, 200]\nalign = \"{align}\"\nfont = \"segoeui.ttf\"\n\
                 font_size = 40\ncolor = \"#ffffff\""
            );
            let mut editing = open(&element("text", &toml));
            editing.select(Some(0));
            let text = editing.document().text();
            let middle = center(&editing);
            let from = outline(&editing, 1.0).unwrap().frame[1];
            let from = [from[0] + 8.0, from[1] - 8.0];
            let mut gesture = Gesture::press(&mut editing, from, 1.0).unwrap();
            for degrees in [10.0_f64, 45.0, 90.0, 170.0, -60.0, 90.0] {
                let (sine, cosine) = degrees.to_radians().sin_cos();
                let [x, y] = sub(from, middle);
                let to = add(middle, [cosine * x - sine * y, sine * x + cosine * y]);
                gesture.drag(&mut editing, to, NONE);
                assert_eq!(get(&editing, 0, "rotation").parse(), Ok(degrees));
                // `at` has whole pixels.
                let off = distance(center(&editing), middle);
                assert!(off < 0.75, "{align}, {degrees}: {off}");
            }
            gesture.release(&mut editing);
            editing.undo();
            assert_eq!(editing.document().text(), text);
        }
    }

    #[test]
    fn a_box_stays_where_it_is_when_it_turns() {
        let mut editing = a_box("");
        assert!(turn_to(&mut editing, 0, "rotation", number_value(33.0), Run::Drag).is_ok());
        assert_eq!(get(&editing, 0, "rotation"), "33");
        assert_eq!(get(&editing, 0, "at"), "[100, 100]");
    }

    #[test]
    fn text_grows_from_its_own_point() {
        let font = "at = [100, 200]\nfont = \"segoeui.ttf\"\nfont_size = 40\ncolor = \"#ffffff\"";
        let mut editing = open(&element("text", &format!("text = \"Hello\"\n{font}")));
        editing.select(Some(0));
        let outline = outline(&editing, 1.0).unwrap();
        assert_eq!(outline.corners.len(), 1);
        let from = outline.corners[0];
        let to = [0, 1].map(|i| from[i] * 2.0 - [100.0, 200.0][i]);
        // The keys mean nothing here: it always grows around its point.
        for keys in [ALT, SHIFT, NONE] {
            drag(&mut editing, from, to, keys);
            assert_eq!(get(&editing, 0, "font_size"), "80");
            assert_eq!(get(&editing, 0, "at"), "[100, 200]");
            editing.undo();
        }
    }

    #[test]
    fn a_number_scales_around_the_center() {
        let ring = "sensor = \"cpu/load/total\"\nat = [100, 100]\ndiameter = 80\nthickness = 9\ncolor = \"#ffffff\"";
        let mut editing = open(&element("ring", ring));
        editing.select(Some(0));
        drag(&mut editing, [180.0, 180.0], [200.0, 200.0], NONE);
        assert_eq!(get(&editing, 0, "diameter"), "120");
        assert_eq!(get(&editing, 0, "at"), "[80, 80]");
        // The pointer on the center does not make it vanish.
        drag(&mut editing, [200.0, 200.0], [140.0, 140.0], NONE);
        assert!(get(&editing, 0, "diameter").parse::<f64>().unwrap() >= 1.0);
        assert!(editing.scene().elements()[0].bounds().is_some());
    }

    #[test]
    fn a_kind_of_the_test_moves_and_resizes_by_its_roles() {
        const fn property(key: &'static str, control: Control, role: Role) -> Property {
            Property {
                key,
                name: "",
                control,
                role,
                default: Some("[60, 40]"),
                initial: None,
            }
        }
        static KINDS: std::sync::LazyLock<Vec<ElementKind>> = std::sync::LazyLock::new(|| {
            let ellipse = kind(element_kinds(), "ellipse");
            let build: lrs_theme::Build = |values, assets, screen| {
                let text = theme_text(&format!(
                    "[[element]]\ntype = \"ellipse\"\nat = {:?}\nsize = [{}, {}]\ncolor = \"#ffffff\"",
                    values.position("where"),
                    values.size("extent").width,
                    values.size("extent").height,
                ));
                let theme = lrs_theme::Theme::parse(&text, ".".as_ref(), ".".as_ref())?;
                let spec = &theme.elements[0];
                (spec.kind.build)(&spec.values, assets, screen)
            };
            vec![ElementKind {
                key: "blob",
                name: "Blob",
                properties: const {
                    &[
                        property("where", Control::Position, Role::Move),
                        property("extent", Control::Size, Role::Resize),
                    ]
                },
                build,
                check: None,
                group: ellipse.group,
            }]
        });
        let text = theme_text("[[element]]\ntype = \"blob\"\n");
        let mut editing = Editing::open(".".into(), &text, &KINDS).unwrap();
        editing.select(Some(0));
        let handles = handles(&editing, 0);
        assert_eq!((handles.resize, handles.turns), (Resize::Box, false));
        drag(&mut editing, [90.0, 60.0], [100.0, 90.0], ALT);
        assert_eq!(get(&editing, 0, "where"), "[70, 70]");
        drag(&mut editing, [130.0, 110.0], [140.0, 130.0], NONE);
        assert_eq!(get(&editing, 0, "extent"), "[70, 60]");
    }

    #[test]
    fn an_element_without_a_role_has_no_handle_for_it() {
        let mut editing = open(&element(
            "ellipse",
            "at = [100, 100]\nsize = [100, 80]\ncolor = \"#ffffff\"",
        ));
        editing.select(Some(0));
        let found = handles(&editing, 0);
        assert_eq!((found.resize, found.round.len()), (Resize::Box, 0));
        // Where a rectangle would have its round handle, the ellipse itself is grabbed.
        assert_eq!(target(&editing, [120.0, 120.0], 1.0), Some((0, Grip::Body)));
    }

    #[test]
    fn the_changed_value_is_shown() {
        let mut editing = a_box("");
        for (from, way, expected) in [
            ([150.0, 140.0], [20.0, 9.0], "120, 109"),
            // With Alt, both sides move.
            ([200.0, 180.0], [20.0, 9.0], "140 × 98"),
            ([114.0, 114.0], [9.0, 9.0], "9"),
        ] {
            let mut gesture = Gesture::press(&mut editing, from, 1.0).unwrap();
            assert_eq!(gesture.value(&editing), None);
            gesture.drag(&mut editing, add(from, way), ALT);
            assert_eq!(gesture.value(&editing).unwrap(), expected);
            gesture.cancel(&mut editing);
        }
    }
}
