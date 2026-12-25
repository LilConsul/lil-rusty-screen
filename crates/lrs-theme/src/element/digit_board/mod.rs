//! A text on a board with a fixed number of places: seven segments, a dot matrix or flip cards.

mod cards;
mod lamps;
mod places;

use std::time::Instant;

use lrs_lcd::{Rect, Size};
use lrs_sensors::Snapshot;

use self::cards::Cards;
use self::lamps::{DOT_RADIUS, Lamps};
use self::places::{Mark, Place, places};
use super::property::ROTATION;
use super::{
    Area, Control, Element, ElementKind, Lowest, Property, Role, Selection, Values, on_screen,
};
use crate::assets::Assets;
use crate::frame::Frame;
use crate::placement::Placement;
use crate::smooth::{Edges, Paint};
use crate::template::Template;
use crate::theme::ThemeError;

const MAX_CELLS: u32 = 12;

pub(super) const KIND: ElementKind = ElementKind {
    key: "digit_board",
    name: "Digit board",
    properties: &[
        Property {
            key: "text",
            name: "Text",
            control: Control::Template,
            role: Role::Plain,
            default: None,
            initial: Some(r#""{cpu/load/total|0}""#),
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
            key: "style",
            name: "Style",
            control: Control::Choice(&[
                ("segments", "Seven segments"),
                ("dots", "Dot matrix"),
                ("flip", "Flip cards"),
            ]),
            role: Role::Plain,
            default: Some(r#""segments""#),
            initial: None,
        },
        Property {
            key: "cells",
            name: "Places",
            control: Control::Count { at_most: MAX_CELLS },
            role: Role::Plain,
            default: Some("3"),
            initial: None,
        },
        Property {
            key: "height",
            name: "Height",
            control: Control::Number {
                lowest: Lowest::AtLeast(8.0),
                at_most: 480.0,
            },
            role: Role::Resize,
            default: None,
            initial: Some("60"),
        },
        Property {
            key: "gap",
            name: "Gap",
            control: Control::Count { at_most: 100 },
            role: Role::Plain,
            default: Some("4"),
            initial: None,
        },
        Property {
            key: "tilt",
            name: "Tilt",
            control: Control::Number {
                lowest: Lowest::AtLeast(0.0),
                at_most: 15.0,
            },
            role: Role::Plain,
            default: Some("0"),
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
            key: "unlit",
            name: "Unlit parts",
            control: Control::Color,
            role: Role::Plain,
            default: Some(r##""#00000000""##),
            initial: Some(r##""#1b202c""##),
        },
        Property {
            key: "card",
            name: "Card",
            control: Control::Color,
            role: Role::Plain,
            default: Some(r##""#222734""##),
            initial: None,
        },
        Property {
            key: "font",
            name: "Font",
            control: Control::Font,
            role: Role::Plain,
            default: Some(r#""segoeuib.ttf""#),
            initial: None,
        },
        ROTATION,
    ],
    build,
    check: Some(check),
    group: None,
};

fn check(values: &Values) -> Result<(), String> {
    if values.count("cells") > 0 {
        Ok(())
    } else {
        Err("`cells` must be at least 1".into())
    }
}

enum Style {
    Lamps(Lamps),
    Cards(Cards),
}

/// The round dots of a dot or a colon, in the gap between two places.
struct Marks {
    radius: f64,
    dot: f64,
    colon: [f64; 2],
}

/// A box: two opposite corners in pixels of the board.
type Part = [[f64; 2]; 2];

struct Board {
    template: Template,
    text: String,
    places: Vec<Place>,
    style: Style,
    marks: Marks,
    /// The lit parts are painted as a border around the unlit ones.
    paint: Paint,
    /// Of one place.
    size: [f64; 2],
    gap: f64,
    /// How far the board leans to the right for each pixel upward.
    slope: f64,
    placement: Placement,
    /// How far smooth edges reach out of a place.
    blur: f64,
    screen: Size,
    /// Changes without an animation since the last `advance`.
    dirty: Option<Part>,
}

fn build(
    values: &Values,
    assets: &mut Assets,
    screen: Size,
) -> Result<Box<dyn Element>, ThemeError> {
    let template = values.template("text").clone();
    let cells = values.count("cells") as usize;
    let height = values.number("height").round();
    let color = values.color("color");
    let paint = |under| Paint {
        color: values.color(under),
        border: color,
    };
    let mut slope = 0.0;
    let (style, width, marks, mark_room) = match values.choice("style") {
        "segments" => {
            slope = values.number("tilt").to_radians().tan();
            let thickness = Lamps::thickness(height);
            let radius = thickness / 2.0;
            let marks = Marks {
                radius,
                dot: height - radius,
                colon: [0.3, 0.7].map(|part| (height * part - radius).round() + radius),
            };
            let room = thickness + 2.0 * radius.round().max(1.0);
            let lamps = Lamps::segments(height);
            (
                Style::Lamps(lamps),
                Lamps::segments_width(height),
                marks,
                room,
            )
        }
        "dots" => {
            let lamps = Lamps::dots(height);
            let pitch = Lamps::dots_pitch(height);
            let row = |row: f64| (row + 0.5) * pitch;
            let marks = Marks {
                radius: pitch * DOT_RADIUS,
                dot: row(6.0),
                colon: [row(2.0), row(4.0)],
            };
            let room = (2.0 * pitch).ceil();
            (Style::Lamps(lamps), Lamps::dots_width(height), marks, room)
        }
        "flip" => {
            let font = assets.font(values.file("font"))?;
            let cards = Cards::new(font, height, cells, paint("card"));
            let diameter = (height * 0.1).round().max(2.0);
            let radius = diameter / 2.0;
            let marks = Marks {
                radius,
                dot: (height * 0.83).round() - radius,
                colon: [0.35, 0.65].map(|part| (height * part - radius).round() + radius),
            };
            let room = diameter + 2.0 * (radius / 2.0).round().max(1.0);
            (Style::Cards(cards), Cards::width(height), marks, room)
        }
        other => unreachable!("{other} is not described"),
    };
    let mut gap = f64::from(values.count("gap"));
    if template.may_show(&Mark::CHARACTERS) {
        // A decimal point that nobody sees would make a wrong number.
        gap = gap.max(mark_room);
    }
    let length = cells as f64 * (width + gap) - gap + (height * slope).ceil();
    let rotation = values.number(ROTATION.key);
    let is_straight = slope == 0.0 && rotation % 90.0 == 0.0;
    let board = Size {
        width: length as u16,
        height: height as u16,
    };
    let mut board = Board {
        template,
        text: String::new(),
        places: places("", cells),
        style,
        marks,
        paint: paint("unlit"),
        size: [width, height],
        gap,
        slope,
        placement: Placement::new(values.position("at"), board, rotation),
        blur: if is_straight { 0.0 } else { 0.5 },
        screen,
        dirty: None,
    };
    board.update(&Snapshot::default(), None);
    Ok(Box::new(board))
}

impl Board {
    /// Without `now`, cards do not turn.
    fn update(&mut self, snapshot: &Snapshot, now: Option<Instant>) {
        let text = self.template.render(snapshot);
        if text == self.text {
            return;
        }
        let new = places(&text, self.places.len());
        let old = std::mem::replace(&mut self.places, new);
        self.text = text;
        for (cell, before) in old.into_iter().enumerate() {
            let place = self.places[cell];
            match &mut self.style {
                Style::Lamps(lamps) => {
                    if lamps.pattern(before.character) != lamps.pattern(place.character) {
                        self.touch(self.cell_box(cell));
                    }
                }
                Style::Cards(cards) => cards.set(cell, place.character, now),
            }
            if before.mark != place.mark {
                self.touch(self.gap_box(cell));
            }
        }
    }

    fn touch(&mut self, part: Part) {
        self.dirty = self.dirty.into_iter().chain([part]).reduce(around);
    }

    fn pitch(&self) -> f64 {
        self.size[0] + self.gap
    }

    fn cell_box(&self, cell: usize) -> Part {
        let [width, height] = self.size;
        let left = cell as f64 * self.pitch();
        [[left, 0.0], [left + width + height * self.slope, height]]
    }

    /// The gap after a place.
    fn gap_box(&self, cell: usize) -> Part {
        let [width, height] = self.size;
        let left = cell as f64 * self.pitch() + width;
        [[left, 0.0], [left + self.gap + height * self.slope, height]]
    }

    fn color(&self, [x, y]: [f64; 2]) -> [u8; 4] {
        let [width, height] = self.size;
        let x = x - (height - y) * self.slope;
        // The nearest place, as smooth edges reach into the gaps.
        let nearest = ((x + self.gap / 2.0) / self.pitch()).floor();
        let cell = (nearest.max(0.0) as usize).min(self.places.len() - 1);
        let from_cell = x - cell as f64 * self.pitch();

        let gap = if from_cell < 0.0 {
            cell.checked_sub(1).map(|cell| (cell, from_cell + self.gap))
        } else {
            Some((cell, from_cell - width))
        };
        if let Some((cell, x)) = gap
            && x >= 0.0
            && let Some(mark) = self.places[cell].mark
        {
            let color = self.mark_color(mark, [x, y]);
            if color[3] > 0 {
                return color;
            }
        }

        match &self.style {
            Style::Cards(cards) => cards.color(cell, [from_cell, y]),
            Style::Lamps(lamps) => {
                let (part, outer) = lamps.nearest([from_cell, y]);
                let is_lit = lamps.pattern(self.places[cell].character) >> part & 1 == 1;
                self.part_color(outer, is_lit)
            }
        }
    }

    fn mark_color(&self, mark: Mark, [x, y]: [f64; 2]) -> [u8; 4] {
        let Marks { radius, dot, colon } = self.marks;
        // Its box starts at a whole pixel.
        let x = x - ((self.gap / 2.0 - radius).floor() + radius);
        let to_dot = |center: f64| (x.hypot(y - center) - radius) as f32;
        let outer = match mark {
            Mark::Dot => to_dot(dot),
            Mark::Colon => to_dot(colon[0]).min(to_dot(colon[1])),
        };
        self.part_color(outer, true)
    }

    fn part_color(&self, outer: f32, is_lit: bool) -> [u8; 4] {
        let inner = if is_lit { 1.0 } else { -1.0 };
        self.paint.at(Edges { outer, inner })
    }
}

/// The smallest box around two.
fn around([from, to]: Part, [other_from, other_to]: Part) -> Part {
    [
        [0, 1].map(|i| from[i].min(other_from[i])),
        [0, 1].map(|i| to[i].max(other_to[i])),
    ]
}

impl Element for Board {
    fn set_values(&mut self, snapshot: &Snapshot, now: Instant) {
        self.update(snapshot, Some(now));
    }

    fn advance(&mut self, now: Instant) -> Option<Rect> {
        for cell in 0..self.places.len() {
            let Style::Cards(cards) = &mut self.style else {
                break;
            };
            if let Some([top, bottom]) = cards.advance(cell, now) {
                let [[left, _], [right, _]] = self.cell_box(cell);
                self.touch([[left, top], [right, bottom]]);
            }
        }
        let [from, to] = self.dirty.take()?;
        let from = from.map(|edge| edge - self.blur);
        let to = to.map(|edge| edge + self.blur);
        let Area { at, size } = self.placement.around(from, to);
        on_screen(at, size, self.screen)
    }

    fn moving_since(&self) -> Option<Instant> {
        match &self.style {
            Style::Lamps(_) => None,
            Style::Cards(cards) => cards.moving_since(),
        }
    }

    fn bounds(&self) -> Option<Area> {
        Some(self.placement.bounds())
    }

    fn draw(&self, target: &mut Frame, area: Rect) {
        self.placement.draw(target, area, |point| self.color(point));
    }

    fn selection(&self) -> Option<Selection> {
        Some(self.placement.selection())
    }
}

#[cfg(test)]
mod tests {
    use std::path::Path;
    use std::time::Duration;

    use lrs_sensors::{Group, GroupKind, Kind};

    use super::*;
    use crate::ANIMATION;
    use crate::element::tests::{
        SCREEN, assert_leaves_no_marks, assert_parts_equal_the_whole, build, draw, show,
    };
    use crate::scene::tests::fonts;
    use crate::theme::Theme;

    const STYLES: [&str; 3] = ["segments", "dots", "flip"];
    const RED: [u8; 3] = [255, 0, 0];

    const LOOKS: [&str; 6] = [
        "style = \"segments\"",
        "style = \"segments\"\ntilt = 15\ngap = 0",
        "style = \"segments\"\ntilt = 7\nrotation = 30",
        "style = \"dots\"\nrotation = -20",
        "style = \"flip\"",
        "style = \"flip\"\nrotation = 30\ngap = 1",
    ];

    /// Red on blue, 24 pixels high unless `more` says something else.
    fn board([x, y]: [i32; 2], text: &str, more: &str) -> Box<dyn Element> {
        let height = if more.contains("height") {
            ""
        } else {
            "height = 24\n"
        };
        build(&format!(
            "type = \"digit_board\"\ntext = \"{text}\"\nat = [{x}, {y}]\ncolor = \"#ff0000\"\n\
             unlit = \"#0000ff\"\ncard = \"#0000ff\"\n{height}{more}"
        ))
    }

    fn picture(text: &str, more: &str) -> Frame {
        draw(&*board([10, 20], text, more), SCREEN)
    }

    fn reading(value: f64) -> Snapshot {
        let mut group = Group::new("a", GroupKind::Cpu, "A");
        group.number("x", "x", Kind::Load, Some(value));
        Snapshot {
            groups: vec![group],
            diagnostics: vec![],
        }
    }

    fn pixels(area: Rect) -> impl Iterator<Item = (u16, u16)> {
        (0..area.height).flat_map(move |y| (0..area.width).map(move |x| (x, y)))
    }

    fn has(area: Rect, x: u16, y: u16) -> bool {
        (area.x..area.x + area.width).contains(&x) && (area.y..area.y + area.height).contains(&y)
    }

    #[test]
    fn digits_differ_in_every_style() {
        for style in STYLES {
            let more = format!("style = \"{style}\"\ncells = 1");
            let digits: Vec<_> = (0..10).map(|n| picture(&n.to_string(), &more)).collect();
            for (n, digit) in digits.iter().enumerate() {
                assert!(!digits[..n].contains(digit), "{style}: {n}");
            }
        }
    }

    #[test]
    fn unknown_characters_are_empty() {
        for (style, unknown) in [("segments", "%"), ("dots", "G"), ("flip", "\u{e123}")] {
            let more = format!("style = \"{style}\"");
            let empty = picture("5 ", &more);
            assert!(picture(&format!("5{unknown}"), &more) == empty, "{style}");
            assert!(picture("5-", &more) != empty, "{style}");
        }
    }

    #[test]
    fn a_board_without_a_value_shows_dashes() {
        for style in STYLES {
            let more = format!("style = \"{style}\"");
            let empty = picture("{a/x|0}", &more);
            assert!(empty == picture("--", &more), "{style}");
        }
    }

    #[test]
    fn straight_edges_lie_on_whole_pixels() {
        for height in [16, 17, 24, 31, 48] {
            for rotation in [0, 90] {
                // The middles of the segments, away from their pointed ends.
                let more = format!("cells = 1\nheight = {height}\nrotation = {rotation}");
                let frame = picture("8", &more);
                let bounds = board([10, 20], "8", &more).bounds().unwrap();
                let [left, top] = bounds.at.map(|edge| edge as u16);
                let Size { width, height } = bounds.size;
                // Along and across the digit.
                let points: [Vec<_>; 2] = if rotation == 0 {
                    [
                        (0..height).map(|y| (width / 2, y)).collect(),
                        (0..width).map(|x| (x, height / 4)).collect(),
                    ]
                } else {
                    [
                        (0..width).map(|x| (x, height / 2)).collect(),
                        (0..height).map(|y| (width / 4, y)).collect(),
                    ]
                };
                for line in points {
                    let line = line
                        .into_iter()
                        .map(|(x, y)| frame.pixel(left + x, top + y));
                    let line: Vec<_> = line.collect();
                    let sharp = line.iter().all(|&[red, ..]| red == 0 || red == 255);
                    assert!(sharp, "{more}: {line:?}");
                    assert!(line.contains(&RED), "{more}: {line:?}");
                }
            }
        }
    }

    #[test]
    fn a_dot_is_visible_without_a_gap() {
        for style in STYLES {
            for height in [8, 16, 60] {
                for (with, without) in [("1.5", "15"), ("1:5", "15")] {
                    let more = |gap| {
                        format!("style = \"{style}\"\ncells = 2\nheight = {height}\ngap = {gap}")
                    };
                    let marked = board([10, 20], with, &more(0));
                    let width = marked.bounds().unwrap().size.width;
                    let gap = width
                        - board([10, 20], without, &more(0))
                            .bounds()
                            .unwrap()
                            .size
                            .width;
                    let plain = picture(without, &more(gap));
                    let marked = draw(&*marked, SCREEN);
                    let bright = pixels(SCREEN)
                        .filter(|&(x, y)| marked.pixel(x, y) != plain.pixel(x, y))
                        .map(|(x, y)| marked.pixel(x, y)[0])
                        .max();
                    assert!(bright > Some(100), "{more}: {bright:?}", more = more(0));
                }
            }
        }
    }

    #[test]
    fn the_size_does_not_depend_on_the_value() {
        for look in LOOKS {
            for text in ["{a/x|0}", "{a/x|1}"] {
                let mut board = board([10, 50], text, look);
                let bounds = board.bounds();
                for value in [5.0, 42.5, 100.0, 12345.0] {
                    show(&mut *board, value);
                    assert_eq!(board.bounds(), bounds, "{look}: {value}");
                }
            }
        }
    }

    #[test]
    fn only_changed_places_are_reported() {
        for style in STYLES {
            let more = format!("style = \"{style}\"\ngap = 4");
            let mut board = board([10, 20], "{a/x|0}", &more);
            let width = (board.bounds().unwrap().size.width - 8) / 3;
            let last = Rect {
                x: 10 + 2 * (width + 4),
                y: 20,
                width,
                height: 24,
            };
            show(&mut *board, 121.0);
            assert_eq!(show(&mut *board, 122.0), Some(last), "{style}");
            assert_eq!(show(&mut *board, 122.0), None, "{style}");
        }
    }

    #[test]
    fn boards_report_every_pixel_they_change() {
        let around = Rect {
            x: 5,
            y: 25,
            width: 105,
            height: 95,
        };
        for look in LOOKS {
            let mut board = board([15, 60], "{a/x|1}", look);
            let mut before = draw(&*board, around);
            let mut now = Instant::now();
            let mut changes = 0;
            for value in [1.0, 10.9, 211.0, 7.0] {
                board.set_values(&reading(value), now);
                for step in 0..=12 {
                    // The value changes once more during a turn.
                    if step == 5 && value == 7.0 {
                        board.set_values(&reading(8.8), now);
                    }
                    let area = board.advance(now);
                    let after = draw(&*board, around);
                    for (x, y) in pixels(around) {
                        let [column, row] = [x + around.x, y + around.y];
                        if before.pixel(x, y) != after.pixel(x, y) {
                            changes += 1;
                            let is_reported = area.is_some_and(|area| has(area, column, row));
                            assert!(is_reported, "{look} at {value}, {step}: ({column}, {row})");
                        }
                    }
                    before = after;
                    now += ANIMATION / 12 + Duration::from_nanos(1);
                }
                assert_eq!(board.moving_since(), None, "{look}");
            }
            assert!(changes > 100, "{look}");
        }
    }

    #[test]
    fn boards_leave_no_marks() {
        for look in LOOKS {
            let elements = format!(
                "[[element]]\ntype = \"rectangle\"\nat = [5, 5]\nsize = [110, 140]\n\
                 radius = 20\ncolor = \"#336699\"\n\
                 [[element]]\ntype = \"digit_board\"\ntext = \"{{a/x|1}}\"\nat = [15, 60]\n\
                 height = 24\ncolor = \"#ff000080\"\ncard = \"#22273480\"\nunlit = \"#222734\"\n\
                 {look}"
            );
            assert_leaves_no_marks(&elements, &[1.5, 12.5, 100.0, 33.0]);
        }
    }

    #[test]
    fn parts_equal_the_whole() {
        for look in LOOKS {
            let mut board = board([-10, 70], "{a/x|1}", &format!("height = 40\n{look}"));
            assert_parts_equal_the_whole(&*board, look);
            let now = Instant::now();
            board.set_values(&reading(12.3), now);
            board.advance(now + ANIMATION / 3);
            assert_parts_equal_the_whole(&*board, look);
        }
    }

    #[test]
    fn limits_are_checked() {
        for (line, expected) in [
            ("cells = 0", "`cells` must be at least 1"),
            ("cells = 13", "`cells` must be at most 12"),
            ("height = 7", "`height` must be at least 8 and at most 480"),
            ("tilt = 16", "`tilt` must be at least 0 and at most 15"),
        ] {
            let height = if line.starts_with("height") {
                ""
            } else {
                "height = 20\n"
            };
            let toml = format!(
                "name = \"T\"\nsize = [120, 160]\nbackground = \"#000000\"\n[[element]]\n\
                 type = \"digit_board\"\ntext = \"1\"\nat = [0, 0]\ncolor = \"#ffffff\"\n\
                 {height}{line}"
            );
            let err = Theme::parse(&toml, Path::new(""), &fonts()).unwrap_err();
            let message = err.to_string();
            assert!(
                message.ends_with(&format!("theme.toml:4: {expected}")),
                "{message}"
            );
        }
    }

    #[test]
    fn extremes_do_not_panic() {
        let part = Rect {
            x: 0,
            y: 0,
            width: 8,
            height: 8,
        };
        for style in STYLES {
            for height in [8, 480] {
                for at in [[i32::MIN, i32::MAX], [i32::MAX, i32::MIN], [0, 0]] {
                    let more = format!(
                        "style = \"{style}\"\nheight = {height}\ncells = 12\ngap = 100\n\
                         tilt = 15\nrotation = 45"
                    );
                    let mut board = board(at, "{a/x|9}", &more);
                    assert!(board.bounds().is_some() && board.selection().is_some());
                    for value in [0.0, -1.5, f64::NAN, f64::INFINITY, 1e300] {
                        show(&mut *board, value);
                        assert_eq!(board.moving_since(), None);
                        draw(&*board, part);
                    }
                }
            }
        }
    }
}
