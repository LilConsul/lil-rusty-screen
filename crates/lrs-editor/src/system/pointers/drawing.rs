//! The pictures of the pointers. Each is a function that says how far a place is from the shape, which
//! gives smooth edges and an outline of even width at every size and angle.

use crate::screen::pointer::Pointer;

type Place = [f32; 2];

/// Shapes are drawn in a square of this side, with `[0, 0]` in its middle.
const SQUARE: f32 = 32.0;
const WHITE_EDGE: f32 = 1.25;
const BLACK_EDGE: f32 = 1.1;

/// Rows from the top, as red, green, blue and an alpha that is not multiplied in.
pub fn draw(pointer: Pointer, side: u32) -> Vec<[u8; 4]> {
    let scale = side as f32 / SQUARE;
    let middle = |v: u32| (v as f32 + 0.5) / scale - SQUARE / 2.0;
    let places = (0..side).flat_map(|y| (0..side).map(move |x| [middle(x), middle(y)]));
    places
        .map(|place| {
            let (distance, inside, edge, width) = match pointer {
                Pointer::Resize(angle) => (line(turn(place, angle)), 0.0, 255.0, WHITE_EDGE),
                Pointer::Turn(angle) => (arc(turn(place, angle)), 0.0, 255.0, WHITE_EDGE),
                Pointer::OpenHand => (hand(place, &OPEN), 255.0, 0.0, BLACK_EDGE),
                Pointer::ClosedHand => (hand(place, &CLOSED), 255.0, 0.0, BLACK_EDGE),
            };
            let covered = |distance: f32| (0.5 - distance * scale).clamp(0.0, 1.0);
            let alpha = covered(distance - width);
            let fill = covered(distance);
            let shade = match alpha {
                0.0 => 0.0,
                alpha => (inside * fill + edge * (alpha - fill)) / alpha,
            };
            let shade = shade.round() as u8;
            [shade, shade, shade, (alpha * 255.0).round() as u8]
        })
        .collect()
}

/// Back by `degrees`, so that the shape seems to turn forward.
fn turn([x, y]: Place, degrees: u16) -> Place {
    let (sine, cosine) = f32::from(degrees).to_radians().sin_cos();
    [cosine * x + sine * y, cosine * y - sine * x]
}

/// An arrow with two heads.
fn line([x, y]: Place) -> f32 {
    // Both halves are the same.
    let place = [x.abs(), y];
    let shaft = capsule(place, [0.0, 0.0], [5.0, 0.0], 1.0);
    shaft.min(head(place, [4.5, 0.0], [1.0, 0.0]))
}

/// A quarter of a circle with two heads. Its bulge is on the right.
fn arc([x, y]: Place) -> f32 {
    const RADIUS: f32 = 8.0;
    /// Puts the whole picture in the middle.
    const CENTER: f32 = -5.5;
    let [x, y] = [x - CENTER, y.abs()];
    let half = std::f32::consts::FRAC_1_SQRT_2;
    let end = [RADIUS * half, RADIUS * half];
    let shaft = match y <= x {
        true => (x.hypot(y) - RADIUS).abs() - 1.0,
        false => (x - end[0]).hypot(y - end[1]) - 1.0,
    };
    shaft.min(head([x, y], end, [-half, half]))
}

/// The head of an arrow: its base is at `base`, and it points along the unit vector `way`.
fn head([x, y]: Place, base: Place, way: Place) -> f32 {
    const LENGTH: f32 = 4.5;
    const HALF_WIDTH: f32 = 4.0;
    let [dx, dy] = [x - base[0], y - base[1]];
    let along = dx * way[0] + dy * way[1];
    let aside = (dy * way[0] - dx * way[1]).abs();
    triangle([along, aside], LENGTH, HALF_WIDTH)
}

/// The upper half of a triangle from its base at 0 to its tip at `[length, 0]`.
fn triangle([x, y]: Place, length: f32, half_width: f32) -> f32 {
    let to_slope = segment([x, y], [0.0, half_width], [length, 0.0]);
    let to_base = segment([x, y], [0.0, 0.0], [0.0, half_width]);
    let is_inside = x >= 0.0 && y * length <= half_width * (length - x);
    let distance = to_slope.min(to_base);
    if is_inside { -distance } else { distance }
}

struct Hand {
    /// From where to where each finger goes; the last one is the thumb.
    fingers: [[Place; 2]; 5],
}

const OPEN: Hand = Hand {
    fingers: [
        [[-3.6, 1.0], [-4.2, -7.0]],
        [[0.0, 1.0], [-0.1, -8.8]],
        [[3.6, 1.0], [4.0, -7.4]],
        [[7.0, 3.0], [7.8, -4.0]],
        [[-4.0, 6.0], [-8.6, 0.6]],
    ],
};

const CLOSED: Hand = Hand {
    fingers: [
        [[-3.6, 1.0], [-3.7, -2.6]],
        [[0.0, 1.0], [0.0, -3.4]],
        [[3.6, 1.0], [3.7, -2.8]],
        [[7.0, 3.0], [7.2, -1.4]],
        [[-4.0, 5.0], [-6.6, 2.4]],
    ],
};

/// The gaps between the fingers are so narrow that the outline fills them.
fn hand(place: Place, hand: &Hand) -> f32 {
    const FINGER: f32 = 1.4;
    let fingers = hand.fingers.iter();
    let fingers = fingers.map(|&[from, to]| capsule(place, from, to, FINGER));
    let palm = rounded_box([place[0] - 1.7, place[1] - 6.0], [6.7, 5.0], 3.5);
    fingers.fold(palm, f32::min)
}

fn capsule(place: Place, from: Place, to: Place, radius: f32) -> f32 {
    segment(place, from, to) - radius
}

fn segment([x, y]: Place, [ax, ay]: Place, [bx, by]: Place) -> f32 {
    let [wx, wy] = [bx - ax, by - ay];
    let along = ((x - ax) * wx + (y - ay) * wy) / (wx * wx + wy * wy);
    let along = along.clamp(0.0, 1.0);
    (x - ax - wx * along).hypot(y - ay - wy * along)
}

fn rounded_box(place: Place, half: Place, radius: f32) -> f32 {
    let [x, y] = [0, 1].map(|i| place[i].abs() - half[i] + radius);
    x.max(0.0).hypot(y.max(0.0)) + x.max(y).min(0.0) - radius
}

#[cfg(test)]
pub(super) mod tests {
    use super::*;

    pub const ALL: [Pointer; 6] = [
        Pointer::Resize(0),
        Pointer::Resize(45),
        Pointer::Turn(0),
        Pointer::Turn(315),
        Pointer::OpenHand,
        Pointer::ClosedHand,
    ];

    #[test]
    fn pointers_show_on_any_background() {
        for side in [32, 48, 64] {
            for pointer in ALL {
                let picture = draw(pointer, side);
                let at = |x: u32, y: u32| picture[(y * side + x) as usize];
                let is_black = |[r, g, b, a]: [u8; 4]| a == 255 && r.max(g).max(b) < 40;
                let is_white = |[r, g, b, a]: [u8; 4]| a == 255 && r.min(g).min(b) > 215;
                assert!(picture.iter().any(|&p| is_black(p)), "{pointer:?} {side}");
                assert!(picture.iter().any(|&p| is_white(p)), "{pointer:?} {side}");
                for i in 0..side {
                    for edge in [at(i, 0), at(i, side - 1), at(0, i), at(side - 1, i)] {
                        assert_eq!(edge[3], 0, "{pointer:?} {side}");
                    }
                }
                if matches!(pointer, Pointer::OpenHand | Pointer::ClosedHand) {
                    continue;
                }
                // The white edge has no gaps.
                for (x, y) in (1..side - 1).flat_map(|x| (1..side - 1).map(move |y| (x, y))) {
                    let around = [at(x - 1, y), at(x + 1, y), at(x, y - 1), at(x, y + 1)];
                    let is_bare = is_black(at(x, y)) && around.iter().any(|p| p[3] == 0);
                    assert!(!is_bare, "{pointer:?} {side}: {x}, {y}");
                }
            }
        }
    }

    /// Writes them, eight times as large, for a look by eye.
    #[test]
    #[ignore = "makes a picture instead of checking anything"]
    fn show_the_pictures() {
        const ZOOM: u32 = 8;
        let (columns, cell) = (ALL.len() as u32, 64 * ZOOM / 2);
        let mut sheet = image::RgbaImage::new(columns * cell, 4 * cell);
        let pictures = [32, 64].map(|side| ALL.map(|pointer| draw(pointer, side)));
        for (x, y, pixel) in sheet.enumerate_pixels_mut() {
            // 32 pixels on dark and light, then 64 on both.
            let size = (y / cell / 2) as usize;
            let side = [32, 64][size];
            let zoom = cell / side;
            let picture = &pictures[size][(x / cell) as usize];
            let place = (y % cell / zoom * side + x % cell / zoom) as usize;
            let [shade, _, _, alpha] = picture[place].map(u32::from);
            let ground = if y / cell % 2 == 0 { 0x20 } else { 0xf0 };
            let mixed = ((shade * alpha + ground * (255 - alpha)) / 255) as u8;
            *pixel = image::Rgba([mixed, mixed, mixed, 255]);
        }
        let folder = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../target");
        sheet.save(folder.join("pointers.png")).unwrap();
    }

    #[test]
    fn arrows_are_even() {
        let side = 32;
        let at = |picture: &[[u8; 4]], x: usize, y: usize| picture[y * side + x];
        let [line, arc] = [Pointer::Resize(0), Pointer::Turn(0)].map(|p| draw(p, side as u32));
        for (x, y) in (0..side).flat_map(|x| (0..side).map(move |y| (x, y))) {
            assert_eq!(at(&line, x, y), at(&line, side - 1 - x, y));
            assert_eq!(at(&arc, x, y), at(&arc, x, side - 1 - y));
        }
    }

    #[test]
    fn every_pointer_has_its_own_picture() {
        let pictures = ALL.map(|pointer| draw(pointer, 32));
        for (i, picture) in pictures.iter().enumerate() {
            assert!(!pictures[..i].contains(picture), "{:?}", ALL[i]);
        }
    }
}
