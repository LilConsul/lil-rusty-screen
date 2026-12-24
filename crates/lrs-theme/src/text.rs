use ab_glyph::{Font, FontArc, OutlinedGlyph, ScaleFont, point};
use lrs_lcd::{Rect, Size};
use lrs_sensors::Snapshot;

use crate::diff::union;
use crate::frame::Frame;
use crate::scene::{on_screen, relative};
use crate::theme::{self, Align};

pub(crate) struct Text {
    spec: theme::Text,
    font: FontArc,
    text: String,
    /// Positioned relative to `spec.at`.
    glyphs: Vec<OutlinedGlyph>,
    bounds: Option<Rect>,
    dirty: Option<Rect>,
}

impl Text {
    pub(crate) fn new(spec: theme::Text, font: FontArc, screen: Size) -> Self {
        let mut text = Self {
            spec,
            font,
            text: String::new(),
            glyphs: Vec::new(),
            bounds: None,
            dirty: None,
        };
        text.set_values(&Snapshot::default(), screen);
        text
    }

    pub(crate) fn set_values(&mut self, snapshot: &Snapshot, screen: Size) {
        let text = self.spec.template.render(snapshot);
        if text == self.text {
            return;
        }
        self.text = text;
        self.glyphs = lay_out(&self.font, self.spec.font_size, &self.text, self.spec.align);
        let before = self.bounds;
        self.bounds = self
            .glyphs
            .iter()
            .filter_map(|glyph| {
                let (at, size) = glyph_box(glyph, self.spec.at);
                on_screen(at, size, screen)
            })
            .reduce(union);
        self.dirty = [self.dirty, before, self.bounds]
            .into_iter()
            .flatten()
            .reduce(union);
    }

    /// Covers the old and new pixels of every change since the last call.
    pub(crate) fn take_dirty(&mut self) -> Option<Rect> {
        self.dirty.take()
    }

    pub(crate) fn draw(&self, target: &mut Frame, area: Rect) {
        let origin = relative(self.spec.at, area);
        let [r, g, b, alpha] = self.spec.color;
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
