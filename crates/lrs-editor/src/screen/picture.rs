//! From the picture of a scene to one for the PC's screen.

use gpui_kit::RenderImage;
use lrs_lcd::Rect;
use lrs_theme::Frame;

/// A part of `frame` with every pixel repeated `by` times both ways: GPUI would blur it.
pub fn enlarge(frame: &Frame, part: Rect, by: u16) -> RenderImage {
    let [width, height, times] = [part.width, part.height, by].map(usize::from);
    let rgb = frame.copy_rect(part);
    let mut pixels = Vec::with_capacity(width * height * times * times * 4);
    for row in rgb.chunks_exact(width * 3) {
        let start = pixels.len();
        for &[red, green, blue] in row.as_chunks().0 {
            for _ in 0..times {
                // The order that GPUI wants.
                pixels.extend_from_slice(&[blue, green, red, 255]);
            }
        }
        let end = pixels.len();
        for _ in 1..times {
            pixels.extend_from_within(start..end);
        }
    }
    let [width, height] = [width, height].map(|side| (side * times) as u32);
    let image = image::RgbaImage::from_raw(width, height, pixels).expect("the size fits");
    RenderImage::new(vec![image::Frame::new(image)])
}

#[cfg(test)]
mod tests {
    use std::time::Instant;

    use lrs_theme::{ANIMATION, Scene, Theme, element_kinds, system_fonts};

    use super::*;
    use crate::theme::editing::Editing;

    #[test]
    fn enlarging_repeats_pixels() {
        let small = lrs_lcd::Size {
            width: 5,
            height: 4,
        };
        let mut frame = Frame::new(small, [0; 3]);
        for y in 0..4 {
            for x in 0..5 {
                frame.blend(x, y, [x as u8, y as u8, 7, 255]);
            }
        }
        let image = enlarge(
            &frame,
            Rect {
                x: 1,
                y: 2,
                width: 3,
                height: 2,
            },
            3,
        );
        let bytes = image.as_bytes(0).unwrap();
        assert_eq!(bytes.len(), 9 * 6 * 4);
        for (index, pixel) in bytes.as_chunks::<4>().0.iter().enumerate() {
            let (x, y) = (1 + index % 9 / 3, 2 + index / 9 / 3);
            assert_eq!(*pixel, [7, y as u8, x as u8, 255], "{index}");
        }
    }

    #[test]
    fn the_picture_is_that_of_the_console_tool() {
        let text = include_str!("../../../../themes/default/theme.toml");
        let snapshot = crate::tests::snapshot("cpu/load/total", 42.0);
        let now = Instant::now();
        let mut editing = Editing::open(".".into(), text, element_kinds()).unwrap();
        editing.set_values(snapshot.clone(), now);
        editing.render(now + ANIMATION);

        let theme = Theme::parse(text, ".".as_ref(), &system_fonts()).unwrap();
        let mut scene = Scene::new(theme, lrs_lcd::models()[0].info).unwrap();
        scene.set_values(&snapshot, now);
        scene.render(now + ANIMATION);
        assert!(editing.scene().frame() == scene.frame());
    }
}
