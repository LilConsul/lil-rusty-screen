use std::time::Instant;

use ab_glyph::{Font, FontArc, OutlineCurve, OutlinedGlyph, Point, ScaleFont, point};
use lrs_lcd::{Rect, Size};
use lrs_sensors::Snapshot;

use super::property::ROTATION;
use super::{
    Area, Control, Element, ElementKind, Lowest, Property, Role, Selection, Values, on_screen,
    relative,
};
use crate::assets::Assets;
use crate::diff::union;
use crate::frame::{Frame, clip};
use crate::placement::{Placement, Turn};
use crate::template::Template;
use crate::theme::ThemeError;

/// Bigger glyphs would take many megabytes to draw.
const MAX_FONT_SIZE: f64 = 1000.0;
// A broken font can ask for a glyph that takes gigabytes to draw.
const MAX_GLYPH_SIDE: f32 = 4096.0;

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
                lowest: Lowest::Above(0.0),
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
        ROTATION,
    ],
    build,
    check: None,
    group: None,
};

struct Text {
    template: Template,
    /// The baseline, and the edge or center given by `align`.
    at: [i32; 2],
    align: Align,
    font: FontArc,
    /// Pixels per em.
    font_size: f32,
    color: [u8; 4],
    /// Around `at`.
    turn: Turn,
    screen: Size,
    text: String,
    /// Whether `text` is newer than what follows. It is laid out when it is wanted on the screen: a page of a
    /// carousel gets many values while it is hidden.
    is_stale: bool,
    /// The box around the letters.
    bounds: Option<Area>,
    /// The same before turning.
    upright: Option<Area>,
    /// The part of the screen that the letters cover.
    visible: Option<Rect>,
    /// The parts of the letters on the screen, which may overlap.
    letters: Vec<Rect>,
    /// How opaque each pixel of the letters is, row by row and letter after letter.
    alphas: Vec<u8>,
    /// Covers the old and new pixels of every change since the last `advance`.
    dirty: Option<Rect>,
}

#[derive(Clone, Copy)]
enum Align {
    Left,
    Center,
    Right,
}

fn build(
    values: &Values,
    assets: &mut Assets,
    screen: Size,
) -> Result<Box<dyn Element>, ThemeError> {
    let mut text = Text {
        template: values.template("text").clone(),
        at: values.position("at"),
        align: match values.choice("align") {
            "left" => Align::Left,
            "center" => Align::Center,
            "right" => Align::Right,
            other => unreachable!("{other} is not described"),
        },
        font: assets.font(values.file("font"))?,
        font_size: values.number("font_size") as f32,
        color: values.color("color"),
        turn: Turn::new(values.number("rotation")),
        screen,
        text: String::new(),
        is_stale: false,
        bounds: None,
        upright: None,
        visible: None,
        letters: Vec::new(),
        alphas: Vec::new(),
        dirty: None,
    };
    text.set_values(&Snapshot::default(), Instant::now());
    text.lay_out();
    Ok(Box::new(text))
}

impl Text {
    fn lay_out(&mut self) {
        self.is_stale = false;
        let upright = lay_out(&self.font, self.font_size, &self.text, self.align);
        self.upright = around(&upright, self.at);
        let glyphs: Vec<_> = if self.turn.is_upright() {
            upright
        } else {
            upright
                .iter()
                .filter_map(|glyph| turned(&self.font, glyph, &self.turn))
                .collect()
        };
        self.bounds = around(&glyphs, self.at);
        self.letters.clear();
        self.alphas.clear();
        for glyph in &glyphs {
            self.rasterize(glyph);
        }
        let before = self.visible;
        self.visible = self.letters.iter().copied().reduce(union);
        self.dirty = [self.dirty, before, self.visible]
            .into_iter()
            .flatten()
            .reduce(union);
    }

    fn rasterize(&mut self, glyph: &OutlinedGlyph) {
        let (at, size) = glyph_box(glyph, self.at);
        let Some(letter) = on_screen(at, size, self.screen) else {
            return;
        };
        let first = self.alphas.len();
        let width = usize::from(letter.width);
        let pixels = width * usize::from(letter.height);
        self.alphas.resize(first + pixels, 0);
        let alphas = &mut self.alphas[first..];
        let [left, top] = [i32::from(letter.x) - at[0], i32::from(letter.y) - at[1]];
        let opacity = f32::from(self.color[3]);
        glyph.draw(|x, y, coverage| {
            let (Ok(x), Ok(y)) = (
                usize::try_from(x as i32 - left),
                usize::try_from(y as i32 - top),
            ) else {
                return;
            };
            if x < width && y < usize::from(letter.height) {
                alphas[y * width + x] = (opacity * coverage.min(1.0)).round() as u8;
            }
        });
        self.letters.push(letter);
    }
}

impl Element for Text {
    fn set_values(&mut self, snapshot: &Snapshot, _now: Instant) {
        let text = self.template.render(snapshot);
        if text != self.text {
            self.text = text;
            self.is_stale = true;
        }
    }

    fn advance(&mut self, _now: Instant) -> Option<Rect> {
        if self.is_stale {
            self.lay_out();
        }
        self.dirty.take()
    }

    fn bounds(&self) -> Option<Area> {
        self.bounds
    }

    fn draw(&self, target: &mut Frame, area: Rect) {
        let [r, g, b, _] = self.color;
        let mut rest = &self.alphas[..];
        for letter in &self.letters {
            let width = usize::from(letter.width);
            let (alphas, others) = rest.split_at(width * usize::from(letter.height));
            rest = others;
            let [x, y] = relative([letter.x.into(), letter.y.into()], area);
            let columns = clip(x, letter.width, area.width);
            if columns.is_empty() {
                continue;
            }
            let first = (columns.start as i32 - x) as usize;
            for row in clip(y, letter.height, area.height) {
                let alphas = &alphas[(row as i32 - y) as usize * width..][..width];
                let alphas = &alphas[first..][..columns.len()];
                target.blend_mask(columns.start, row, [r, g, b], alphas);
            }
        }
    }

    fn selection(&self) -> Option<Selection> {
        let Area { at, size } = self.upright?;
        let pivot = self.at.map(f64::from);
        let corners = Placement::new(at, size, 0.0).selection().corners;
        Some(Selection {
            corners: corners.map(|corner| {
                let turned = self.turn.apply([0, 1].map(|i| corner[i] - pivot[i]));
                [0, 1].map(|i| pivot[i] + turned[i])
            }),
            pivot,
        })
    }
}

/// Glyphs of one line with the baseline at y = 0 and the aligned edge or center at x = 0.
fn lay_out(font: &FontArc, font_size: f32, text: &str, align: Align) -> Vec<OutlinedGlyph> {
    // `ab_glyph` measures sizes from ascent to descent, not per em.
    let per_em = font.height_unscaled() / font.units_per_em().unwrap_or(1.0);
    let font = font.as_scaled(font_size * per_em);
    let advance = |c| font.h_advance(font.glyph_id(c));
    let width: f32 = text.chars().map(advance).sum();
    let mut x = match align {
        Align::Left => 0.0,
        Align::Center => -width / 2.0,
        Align::Right => -width,
    };
    text.chars()
        .filter_map(|c| {
            let position = point(x, 0.0);
            x += advance(c);
            let glyph = font.glyph_id(c);
            font.outline_glyph(glyph.with_scale_and_position(font.scale(), position))
        })
        .filter(|glyph| {
            let bounds = glyph.px_bounds();
            bounds.width().max(bounds.height()) <= MAX_GLYPH_SIDE
        })
        .collect()
}

/// The glyph with its curves and position turned around `[0, 0]`.
fn turned(font: &FontArc, glyph: &OutlinedGlyph, turn: &Turn) -> Option<OutlinedGlyph> {
    let mut glyph = glyph.glyph().clone();
    let mut outline = font.outline(glyph.id)?;
    let apply = |from: Point| {
        let [x, y] = turn.apply([from.x.into(), from.y.into()]);
        point(x as f32, y as f32)
    };
    let mut min = point(f32::INFINITY, f32::INFINITY);
    let mut max = point(f32::NEG_INFINITY, f32::NEG_INFINITY);
    // `y` grows upward in a font, so it is flipped for the turn and back.
    let mut turn_point = |p: &mut Point| {
        let flipped = apply(point(p.x, -p.y));
        *p = point(flipped.x, -flipped.y);
        min = point(min.x.min(p.x), min.y.min(p.y));
        max = point(max.x.max(p.x), max.y.max(p.y));
    };
    for curve in &mut outline.curves {
        match curve {
            OutlineCurve::Line(a, b) => [a, b].into_iter().for_each(&mut turn_point),
            OutlineCurve::Quad(a, b, c) => [a, b, c].into_iter().for_each(&mut turn_point),
            OutlineCurve::Cubic(a, b, c, d) => [a, b, c, d].into_iter().for_each(&mut turn_point),
        }
    }
    if outline.curves.is_empty() {
        return None;
    }
    // `ab_glyph` wants the largest `y` in `min` and the smallest in `max`.
    outline.bounds.min = point(min.x, max.y);
    outline.bounds.max = point(max.x, min.y);
    glyph.position = apply(glyph.position);
    let scale_factor = font.as_scaled(glyph.scale).scale_factor();
    Some(OutlinedGlyph::new(glyph, outline, scale_factor))
}

/// The smallest box around glyphs that are positioned relative to `origin`.
fn around(glyphs: &[OutlinedGlyph], origin: [i32; 2]) -> Option<Area> {
    let boxes = glyphs.iter().map(|glyph| {
        let ([left, top], size) = glyph_box(glyph, origin);
        let right = left.saturating_add(size.width.into());
        [left, top, right, top.saturating_add(size.height.into())]
    });
    let [left, top, right, bottom] = boxes.reduce(|a, b| {
        [
            a[0].min(b[0]),
            a[1].min(b[1]),
            a[2].max(b[2]),
            a[3].max(b[3]),
        ]
    })?;
    let length = |from: i32, to: i32| u16::try_from(to.abs_diff(from)).unwrap_or(u16::MAX);
    Some(Area {
        at: [left, top],
        size: Size {
            width: length(left, right),
            height: length(top, bottom),
        },
    })
}

fn glyph_box(glyph: &OutlinedGlyph, [x, y]: [i32; 2]) -> ([i32; 2], Size) {
    let bounds = glyph.px_bounds();
    let at = [
        x.saturating_add(bounds.min.x as i32),
        y.saturating_add(bounds.min.y as i32),
    ];
    let size = Size {
        width: bounds.width() as u16,
        height: bounds.height() as u16,
    };
    (at, size)
}

#[cfg(test)]
pub(super) mod tests {
    use super::*;
    use crate::element::tests::{
        SCREEN, assert_leaves_no_marks, assert_parts_equal_the_whole, build, build_in, draw,
    };
    use crate::scene::tests::{Folder, fonts, text as label};

    fn turned_label(text: &str, at: [i32; 2], align: &str, degrees: i32) -> Box<dyn Element> {
        let toml = label(text, at, align, "#ffffff");
        build(&format!("{toml}rotation = {degrees}\n"))
    }

    /// Left, top, right and bottom.
    fn edges(element: &dyn Element) -> [i32; 4] {
        let Area { at, size } = element.bounds().unwrap();
        [
            at[0],
            at[1],
            at[0] + i32::from(size.width),
            at[1] + i32::from(size.height),
        ]
    }

    pub(in crate::element) fn set_units_per_em(font: &mut [u8], units: u16) {
        let tables = usize::from(u16::from_be_bytes([font[4], font[5]]));
        let record = font[12..][..tables * 16]
            .chunks(16)
            .find(|record| record.starts_with(b"head"))
            .unwrap();
        let head = u32::from_be_bytes(record[8..12].try_into().unwrap()) as usize;
        font[head + 18..head + 20].copy_from_slice(&units.to_be_bytes());
    }

    // Never draw these glyphs: each would take gigabytes.
    #[test]
    fn huge_glyphs_are_skipped() {
        let mut bytes = std::fs::read(fonts().join("arial.ttf")).unwrap();
        let glyphs = |bytes: &[u8]| {
            let font = FontArc::try_from_vec(bytes.to_vec()).unwrap();
            lay_out(&font, 100.0, "W", Align::Left).len()
        };
        assert_eq!(glyphs(&bytes), 1);
        set_units_per_em(&mut bytes, 16);
        assert_eq!(glyphs(&bytes), 0);

        let folder = Folder::new("huge-glyphs");
        std::fs::write(folder.0.join("broken.ttf"), bytes).unwrap();
        let toml = label("W", [10, 50], "left", "#ffffff")
            .replace("arial.ttf", "broken.ttf")
            .replace("font_size = 30", "font_size = 100");
        let turned = build_in(&folder.0, &format!("{toml}rotation = 30\n"));
        assert_eq!(turned.bounds(), None);
    }

    #[test]
    fn blank_text_has_no_bounds() {
        let blank = build(&label("   ", [10, 50], "left", "#ffffff"));
        assert_eq!(blank.bounds(), None);
    }

    #[test]
    fn align_picks_the_side_of_the_text() {
        let [left, center, right] = ["left", "center", "right"].map(|align| {
            let text = build(&label("HHHH", [60, 50], align, "#ffffff"));
            let Area { at, size } = text.bounds().unwrap();
            [at[0] - 60, at[0] + i32::from(size.width) - 60]
        });
        assert!(left[0] >= 0 && left[1] > 40, "{left:?}");
        assert!((center[0] + center[1]).abs() <= 2, "{center:?}");
        assert!(right[0] < -40 && right[1] <= 0, "{right:?}");
    }

    #[test]
    fn text_bounds_move_with_the_text() {
        let [near, far] = [[10, 50], [-300, 9000]].map(|at| {
            let text = build(&label("Hg", at, "left", "#ffffff"));
            text.bounds().unwrap()
        });
        assert_eq!(near.size, far.size);
        let near = [near.at[0] - 10, near.at[1] - 50];
        assert_eq!(near, [far.at[0] + 300, far.at[1] - 9000]);
    }

    #[test]
    fn a_quarter_turn_moves_pixels() {
        let upright = draw(&*turned_label("g8%", [60, 80], "left", 0), SCREEN);
        let pixel = |frame: &Frame, x: i32, y: i32| frame.pixel(x as u16, y as u16);
        for degrees in [90, 180, 270] {
            let frame = draw(&*turned_label("g8%", [60, 80], "left", degrees), SCREEN);
            let mut lit = 0;
            for (x, y) in (-59..59).flat_map(|y| (-59..59).map(move |x| (x, y))) {
                let (column, row) = match degrees {
                    90 => (59 - y, 80 + x),
                    180 => (59 - x, 79 - y),
                    _ => (60 + y, 79 - x),
                };
                let before = pixel(&upright, 60 + x, 80 + y);
                let after = pixel(&frame, column, row);
                let is_same = (0..3).all(|i| before[i].abs_diff(after[i]) <= 2);
                assert!(is_same, "{degrees} at ({x}, {y}): {before:?} {after:?}");
                lit += usize::from(before != [0; 3]);
            }
            assert!(lit > 100, "{lit}");
        }
    }

    #[test]
    fn turned_text_keeps_its_anchor() {
        for align in ["left", "center", "right"] {
            let [short, long] = ["HH", "HHHH"].map(|text| {
                let [_, top, _, bottom] = edges(&*turned_label(text, [60, 80], align, 90));
                [top, bottom]
            });
            assert!(long[1] - long[0] > short[1] - short[0] + 20, "{align}");
            let (moved, at_most) = match align {
                "left" => (long[0] - short[0], 1),
                "right" => (long[1] - short[1], 1),
                _ => (long[0] + long[1] - short[0] - short[1], 2),
            };
            assert!(moved.abs() <= at_most, "{align}: {short:?} {long:?}");
        }
    }

    #[test]
    fn a_selection_turns_around_the_anchor() {
        let [left, top, right, bottom] = edges(&*turned_label("Hg", [60, 80], "left", 0));
        let selection = turned_label("Hg", [60, 80], "left", 90)
            .selection()
            .unwrap();
        let turned = |x: i32, y: i32| [f64::from(60 - (y - 80)), f64::from(80 + (x - 60))];
        let corners = [(left, top), (right, top), (right, bottom), (left, bottom)];
        assert_eq!(selection.corners, corners.map(|(x, y)| turned(x, y)));
        assert_eq!(selection.pivot, [60.0, 80.0]);
        assert_eq!(turned_label("   ", [60, 80], "left", 90).selection(), None);
    }

    #[test]
    fn turned_text_leaves_no_marks() {
        for degrees in [30, -90] {
            for align in ["left", "center", "right"] {
                let toml = label("{a/x|0}%", [60, 80], align, "#ffffff80");
                let elements = format!("{toml}rotation = {degrees}");
                assert_leaves_no_marks(&elements, &[100.0, 5.0, 42.0]);
            }
        }
    }

    #[test]
    fn full_turns_change_nothing() {
        let upright = draw(&*turned_label("g8%", [60, 80], "center", 0), SCREEN);
        for degrees in [360, -360] {
            let turned = turned_label("g8%", [60, 80], "center", degrees);
            assert!(draw(&*turned, SCREEN) == upright, "{degrees}");
        }
        let plain = build(&label("g8%", [60, 80], "center", "#ffffff"));
        assert!(draw(&*plain, SCREEN) == upright);
    }

    #[test]
    fn parts_equal_the_whole() {
        let toml = label("Hg8%Hg8%", [50, 110], "left", "#ffffff80");
        let turned = build(&format!("{toml}rotation = 30\n"));
        assert!(edges(&*turned)[2] > i32::from(SCREEN.width));
        assert_parts_equal_the_whole(&*turned, "a turned text");
    }

    #[test]
    fn turned_extremes_do_not_panic() {
        let part = Rect {
            x: 0,
            y: 0,
            width: 8,
            height: 8,
        };
        for at in [[i32::MIN, i32::MAX], [i32::MAX, i32::MIN]] {
            let turned = turned_label("Hg", at, "center", 45);
            assert!(turned.bounds().is_some());
            assert!(turned.selection().is_some());
            draw(&*turned, part);
        }
    }
}
