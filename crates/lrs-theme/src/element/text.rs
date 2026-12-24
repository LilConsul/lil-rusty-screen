use std::time::Instant;

use ab_glyph::{Font, FontArc, OutlinedGlyph, ScaleFont, point};
use lrs_lcd::{Rect, Size};
use lrs_sensors::Snapshot;

use super::{
    Area, Control, Element, ElementKind, Lowest, Property, Role, Values, on_screen, relative,
};
use crate::assets::Assets;
use crate::diff::union;
use crate::frame::Frame;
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
    ],
    build,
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
    screen: Size,
    text: String,
    /// Positioned relative to `at`.
    glyphs: Vec<OutlinedGlyph>,
    /// The part of the screen that the glyphs cover.
    visible: Option<Rect>,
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
        screen,
        text: String::new(),
        glyphs: Vec::new(),
        visible: None,
        dirty: None,
    };
    text.update(&Snapshot::default());
    Ok(Box::new(text))
}

impl Text {
    fn update(&mut self, snapshot: &Snapshot) {
        let text = self.template.render(snapshot);
        if text == self.text {
            return;
        }
        self.text = text;
        self.glyphs = lay_out(&self.font, self.font_size, &self.text, self.align);
        let before = self.visible;
        self.visible = self
            .glyphs
            .iter()
            .filter_map(|glyph| {
                let (at, size) = glyph_box(glyph, self.at);
                on_screen(at, size, self.screen)
            })
            .reduce(union);
        self.dirty = [self.dirty, before, self.visible]
            .into_iter()
            .flatten()
            .reduce(union);
    }
}

impl Element for Text {
    fn set_values(&mut self, snapshot: &Snapshot, _now: Instant) {
        self.update(snapshot);
    }

    fn advance(&mut self, _now: Instant) -> Option<Rect> {
        self.dirty.take()
    }

    fn bounds(&self) -> Option<Area> {
        let boxes = self.glyphs.iter().map(|glyph| {
            let ([left, top], size) = glyph_box(glyph, self.at);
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

    fn draw(&self, target: &mut Frame, area: Rect) {
        let origin = relative(self.at, area);
        let [r, g, b, alpha] = self.color;
        for glyph in &self.glyphs {
            let ([left, top], size) = glyph_box(glyph, origin);
            if on_screen([left, top], size, target.size()).is_none() {
                continue;
            }
            glyph.draw(|x, y, coverage| {
                let alpha = (f32::from(alpha) * coverage.min(1.0)).round() as u8;
                target.blend(left + x as i32, top + y as i32, [r, g, b, alpha]);
            });
        }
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
mod tests {
    use super::*;
    use crate::element::tests::build;
    use crate::scene::tests::{fonts, text as label};

    fn set_units_per_em(font: &mut [u8], units: u16) {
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
}
