//! Cards that turn over, as in old station boards. Points are in pixels from the top left corner of a card.

use std::f64::consts::PI;
use std::time::Instant;

use ab_glyph::{Font, FontArc, OutlinedGlyph, PxScale, ScaleFont, point};

use crate::scene::ANIMATION;
use crate::smooth::{Edges, Paint};

/// The part of a card that the widest characters may take.
const MAX_WIDTH: f32 = 0.9;
/// How much darker the line across the middle is, and the shadow of the falling half.
const SHADE: f64 = 0.45;

pub(super) struct Cards {
    font: FontArc,
    scale: f32,
    baseline: f32,
    /// Whole pixels.
    size: [f64; 2],
    /// The character is painted as a border around the card that is left.
    paint: Paint,
    cards: Vec<Card>,
}

#[derive(Default)]
struct Card {
    /// What it shows, at the latest after the turn.
    face: Face,
    turn: Option<Turn>,
}

struct Turn {
    from: Face,
    started: Instant,
    /// As drawn, from 0 to 1.
    progress: f64,
    /// Another face came during the turn.
    is_replaced: bool,
}

/// A character as the opacity of every pixel of a card, which also a turned board can read.
#[derive(Default)]
struct Face {
    character: Option<char>,
    width: usize,
    /// Empty for a blank card.
    opacity: Vec<u8>,
}

impl Cards {
    pub fn new(font: FontArc, height: f64, cells: usize, paint: Paint) -> Self {
        let (scale, baseline) = fit(&font, height as f32);
        Self {
            font,
            scale,
            baseline,
            size: [Self::width(height), height],
            paint,
            cards: std::iter::repeat_with(Card::default).take(cells).collect(),
        }
    }

    pub fn width(height: f64) -> f64 {
        (height * 0.68).round()
    }

    /// Turns the card over, or without `now` shows the character at once.
    pub fn set(&mut self, cell: usize, character: char, now: Option<Instant>) {
        if self.cards[cell].face.character == Some(character) {
            return;
        }
        let face = self.face(character);
        let card = &mut self.cards[cell];
        let old = std::mem::replace(&mut card.face, face);
        match (&mut card.turn, now) {
            (Some(turn), _) => turn.is_replaced = true,
            (None, Some(started)) => {
                card.turn = Some(Turn {
                    from: old,
                    started,
                    progress: 0.0,
                    is_replaced: false,
                });
            }
            (None, None) => {}
        }
    }

    /// Moves a card to `now` and returns the first and the last row that may look different.
    pub fn advance(&mut self, cell: usize, now: Instant) -> Option<[f64; 2]> {
        let height = self.size[1];
        let shadow = self.line();
        let card = &mut self.cards[cell];
        let turn = card.turn.as_mut()?;
        let elapsed = now.saturating_duration_since(turn.started);
        let before = turn.progress;
        turn.progress = elapsed.div_duration_f64(ANIMATION).min(1.0);
        let rows = if std::mem::take(&mut turn.is_replaced) {
            Some([0.0, height])
        } else {
            // Above the middle the falling half only gets shorter, and below it only longer.
            let middle = height / 2.0;
            let reach = |part: f64| {
                if part > 0.0 {
                    part * middle + shadow
                } else {
                    0.0
                }
            };
            (before != turn.progress).then(|| {
                [
                    (middle - reach(falling(before)[0])).max(0.0),
                    (middle + reach(falling(turn.progress)[1])).min(height),
                ]
            })
        };
        if turn.progress == 1.0 {
            card.turn = None;
        }
        rows
    }

    pub fn moving_since(&self) -> Option<Instant> {
        let turns = self.cards.iter().filter_map(|card| card.turn.as_ref());
        turns.map(|turn| turn.started).min()
    }

    pub fn color(&self, cell: usize, [x, y]: [f64; 2]) -> [u8; 4] {
        let [width, height] = self.size;
        let middle = height / 2.0;
        let card = &self.cards[cell];
        let outer = to_rounded_box([x - width / 2.0, y - middle], self.size, height * 0.08);
        // The smooth edge reaches out of the card, but the falling half does not.
        let y = y.clamp(0.0, height);
        let line = self.line();
        let line_center = ((height - line) / 2.0).floor() + line / 2.0;
        let mut shade = (0.5 + line / 2.0 - (y - line_center).abs()).clamp(0.0, 1.0);

        let opacity = match &card.turn {
            None => card.face.at([x, y]),
            Some(turn) => {
                let from_middle = y - middle;
                let half = usize::from(from_middle >= 0.0);
                let part = falling(turn.progress)[half];
                let [still, moving] = if half == 0 {
                    [&card.face, &turn.from]
                } else {
                    [&turn.from, &card.face]
                };
                let beyond = from_middle.abs() - part * middle;
                if part > 0.0 && beyond <= 0.0 {
                    moving.at([x, middle + from_middle / part])
                } else {
                    if part > 0.0 && beyond <= line {
                        shade = 1.0;
                    }
                    still.at([x, y])
                }
            }
        };
        let [r, g, b, alpha] = self.paint.at(Edges {
            outer,
            inner: opacity - 0.5,
        });
        let shaded = |channel: u8| (f64::from(channel) * (1.0 - SHADE * shade)).round() as u8;
        [shaded(r), shaded(g), shaded(b), alpha]
    }

    /// Pixels across the line in the middle.
    fn line(&self) -> f64 {
        (self.size[1] / 50.0).round().max(1.0)
    }

    fn face(&self, character: char) -> Face {
        let [width, height] = self.size.map(|side| side as usize);
        let mut face = Face {
            character: Some(character),
            width,
            opacity: Vec::new(),
        };
        let id = self.font.glyph_id(character);
        // Glyph 0 stands for every character that a font does not have.
        if id.0 == 0 {
            return face;
        }
        let advance = self.font.as_scaled(self.scale).h_advance(id);
        let room = width as f32;
        let squeeze = (room * MAX_WIDTH / advance).min(1.0);
        let scale = PxScale {
            x: self.scale * squeeze,
            y: self.scale,
        };
        let position = point((room - advance * squeeze) / 2.0, self.baseline);
        let glyph = id.with_scale_and_position(scale, position);
        // A broken font can ask for a glyph that takes gigabytes to draw.
        let is_drawable = |glyph: &OutlinedGlyph| {
            let bounds = glyph.px_bounds();
            bounds.width().max(bounds.height()) <= 4.0 * height as f32
        };
        let Some(glyph) = self.font.outline_glyph(glyph).filter(is_drawable) else {
            return face;
        };
        let bounds = glyph.px_bounds();
        face.opacity = vec![0; width * height];
        let [left, top] = [bounds.min.x as i32, bounds.min.y as i32];
        glyph.draw(|column, row, opacity| {
            let [x, y] = [left + column as i32, top + row as i32].map(usize::try_from);
            if let (Ok(x), Ok(y)) = (x, y)
                && x < width
                && y < height
            {
                face.opacity[y * width + x] = (opacity.min(1.0) * 255.0).round() as u8;
            }
        });
        face
    }
}

/// The height of the falling half, above and below the middle, as a part of a half. It is only on the side
/// where this is positive.
fn falling(progress: f64) -> [f64; 2] {
    let above = (PI * progress).cos();
    [above, -above]
}

/// The scale and the baseline that give the digits of every font the same place on a card.
fn fit(font: &FontArc, height: f32) -> (f32, f32) {
    let digits = ('0'..='9').filter_map(|digit| {
        let id = Some(font.glyph_id(digit)).filter(|id| id.0 != 0)?;
        // `min` has the largest `y`, which grows upward in a font.
        let bounds = font.outline(id)?.bounds;
        Some([bounds.min.y, bounds.max.y])
    });
    let around = digits.reduce(|a, b| [a[0].max(b[0]), a[1].min(b[1])]);
    let wanted = (height * 0.66).round();
    let fitted = around.map(|[top, bottom]| {
        let per_unit = wanted / (top - bottom);
        let baseline = (height + wanted) / 2.0 + bottom * per_unit;
        (per_unit * font.height_unscaled(), baseline.round())
    });
    fitted
        .filter(|(scale, baseline)| *scale > 0.0 && scale.is_finite() && baseline.is_finite())
        .unwrap_or((height, (height * 0.75).round()))
}

/// The distance to the edge of a box around `[0, 0]`.
fn to_rounded_box(point: [f64; 2], size: [f64; 2], radius: f64) -> f32 {
    let [x, y] = [0, 1].map(|i| point[i].abs() - size[i] / 2.0 + radius);
    (x.max(0.0).hypot(y.max(0.0)) + x.max(y).min(0.0) - radius) as f32
}

impl Face {
    /// The opacity at a point, mixed from the four nearest pixels.
    fn at(&self, [x, y]: [f64; 2]) -> f32 {
        if self.opacity.is_empty() {
            return 0.0;
        }
        // Measured from the center of the first pixel.
        let from = [x - 0.5, y - 0.5];
        let first = from.map(f64::floor);
        let [right, down] = [0, 1].map(|i| from[i] - first[i]);
        let [column, row] = first.map(|value| value as i64);
        let pixel = |column: i64, row: i64| {
            let (Ok(column), Ok(row)) = (usize::try_from(column), usize::try_from(row)) else {
                return 0.0;
            };
            if column >= self.width {
                return 0.0;
            }
            let opacity = self.opacity.get(row * self.width + column);
            opacity.map_or(0.0, |&opacity| f64::from(opacity))
        };
        let across = |row| pixel(column, row) * (1.0 - right) + pixel(column + 1, row) * right;
        ((across(row) * (1.0 - down) + across(row + 1) * down) / 255.0) as f32
    }
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use super::*;
    use crate::scene::tests::fonts;

    fn cards(bytes: Vec<u8>, height: f64) -> Cards {
        let paint = Paint {
            color: [0, 0, 255, 255],
            border: [255, 0, 0, 255],
        };
        Cards::new(FontArc::try_from_vec(bytes).unwrap(), height, 1, paint)
    }

    fn font() -> Vec<u8> {
        std::fs::read(fonts().join("arial.ttf")).unwrap()
    }

    fn pixels(cards: &Cards) -> Vec<[u8; 4]> {
        let [width, height] = cards.size.map(|side| side as u16);
        (0..height)
            .flat_map(|y| (0..width).map(move |x| (x, y)))
            .map(|(x, y)| cards.color(0, [x, y].map(|v| f64::from(v) + 0.5)))
            .collect()
    }

    /// A card at rest with `character`.
    fn at_rest(character: char) -> Vec<[u8; 4]> {
        let mut cards = cards(font(), 60.0);
        cards.set(0, character, None);
        pixels(&cards)
    }

    #[test]
    fn a_card_turns_over() {
        let mut cards = cards(font(), 60.0);
        cards.set(0, '1', None);
        assert_eq!(cards.moving_since(), None);
        let now = Instant::now();
        cards.set(0, '8', Some(now));
        assert_eq!(cards.moving_since(), Some(now));
        assert_eq!(cards.advance(0, now), None);
        assert!(pixels(&cards) == at_rest('1'));

        // Halfway only the old lower half and the new upper half are left.
        assert!(cards.advance(0, now + ANIMATION / 2).is_some());
        let half = pixels(&cards);
        let middle = half.len() / 2;
        let line = 3 * 41;
        assert!(half[..middle - line] == at_rest('8')[..middle - line]);
        assert!(half[middle + line..] == at_rest('1')[middle + line..]);

        assert!(cards.advance(0, now + ANIMATION).is_some());
        assert!(pixels(&cards) == at_rest('8'));
        assert_eq!(cards.moving_since(), None);
        assert_eq!(cards.advance(0, now + 2 * ANIMATION), None);
    }

    #[test]
    fn a_change_during_a_turn_ends_right() {
        for (second, late) in [('3', 100), ('3', 300), ('1', 100), ('1', 399)] {
            let mut cards = cards(font(), 60.0);
            cards.set(0, '1', None);
            let now = Instant::now();
            cards.set(0, '8', Some(now));
            let late = now + Duration::from_millis(late);
            cards.advance(0, late);
            cards.set(0, second, Some(late));
            assert_eq!(cards.advance(0, late), Some([0.0, 60.0]));
            cards.advance(0, now + ANIMATION);
            assert_eq!(cards.moving_since(), None);
            assert!(pixels(&cards) == at_rest(second), "{second}");
        }
    }

    #[test]
    fn unchanged_cards_stay_still() {
        let mut cards = cards(font(), 60.0);
        cards.set(0, '1', None);
        let now = Instant::now();
        cards.set(0, '1', Some(now));
        assert_eq!(cards.moving_since(), None);
        assert_eq!(cards.advance(0, now), None);
    }

    #[test]
    fn digits_fill_the_same_part_of_a_card() {
        for name in ["arial.ttf", "segoeuib.ttf", "consola.ttf"] {
            let bytes = std::fs::read(fonts().join(name)).unwrap();
            let mut cards = cards(bytes, 100.0);
            cards.set(0, '8', None);
            let face = &cards.cards[0].face;
            let is_used = |row: &[u8]| row.iter().any(|&opacity| opacity > 60);
            let rows: Vec<_> = face.opacity.chunks(face.width).map(is_used).collect();
            let first = rows.iter().position(|&used| used).unwrap();
            let last = rows.iter().rposition(|&used| used).unwrap();
            assert!((16..=18).contains(&first), "{name}: {first}");
            assert!((81..=83).contains(&last), "{name}: {last}");
        }
    }

    #[test]
    fn missing_characters_are_blank() {
        assert!(at_rest(' ') == at_rest('\u{e123}'));
        assert!(at_rest(' ') != at_rest('%'));
    }

    // A tiny em makes huge glyphs, and a huge one leaves nothing of them.
    #[test]
    fn odd_fonts_do_not_panic() {
        for units in [16, 16_384] {
            let mut bytes = font();
            crate::element::text::tests::set_units_per_em(&mut bytes, units);
            for height in [8.0, 480.0] {
                let mut cards = cards(bytes.clone(), height);
                for character in ['0', 'W', '%', '\u{e123}'] {
                    cards.set(0, character, None);
                    cards.color(0, [2.0, 3.0]);
                }
            }
        }
    }
}
