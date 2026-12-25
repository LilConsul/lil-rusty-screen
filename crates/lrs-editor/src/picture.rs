//! From the picture of a scene to one for the PC's screen.

use gpui_kit::{Pixels, RenderImage, Size};
use lrs_lcd::Rect;
use lrs_theme::Frame;

/// `frame` with every pixel repeated `by` times both ways: GPUI would blur it.
pub fn enlarge(frame: &Frame, by: u16) -> RenderImage {
    let size = frame.size();
    let [width, height, times] = [size.width, size.height, by].map(usize::from);
    let rgb = frame.copy_rect(Rect {
        x: 0,
        y: 0,
        width: size.width,
        height: size.height,
    });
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

/// How many pixels of the PC's screen one of the display takes: as many as fit into `room`.
pub fn zoom(theme: lrs_lcd::Size, room: Size<Pixels>, scale_factor: f32) -> u16 {
    let fit = |room: Pixels, side: u16| f32::from(room) * scale_factor / f32::from(side);
    let fit = fit(room.width, theme.width).min(fit(room.height, theme.height));
    // Beyond 8, a pixel is only a tile.
    fit.floor().clamp(1.0, 8.0) as u16
}

#[cfg(test)]
mod tests {
    use std::time::Instant;

    use gpui_kit::{px, size};
    use lrs_theme::{ANIMATION, Scene, Theme, element_kinds, system_fonts};

    use super::*;
    use crate::editing::Editing;

    #[test]
    fn enlarging_repeats_pixels() {
        let small = lrs_lcd::Size {
            width: 3,
            height: 2,
        };
        let mut frame = Frame::new(small, [0; 3]);
        for y in 0..2 {
            for x in 0..3 {
                frame.blend(x, y, [x as u8, y as u8, 7, 255]);
            }
        }
        let image = enlarge(&frame, 3);
        let bytes = image.as_bytes(0).unwrap();
        assert_eq!(bytes.len(), 9 * 6 * 4);
        for (index, pixel) in bytes.as_chunks::<4>().0.iter().enumerate() {
            let (x, y) = (index % 9 / 3, index / 9 / 3);
            assert_eq!(*pixel, [7, y as u8, x as u8, 255], "{index}");
        }
    }

    #[test]
    fn the_zoom_is_whole() {
        let theme = lrs_lcd::Size {
            width: 320,
            height: 480,
        };
        let zoom = |width: f32, height: f32, scale| zoom(theme, size(px(width), px(height)), scale);
        assert_eq!(zoom(850.0, 960.0, 1.0), 2);
        assert_eq!(zoom(850.0, 959.0, 1.0), 1);
        assert_eq!(zoom(850.0, 768.0, 1.25), 2);
        assert_eq!(zoom(850.0, 960.0, 1.5), 3);
        assert_eq!(zoom(479.0, 960.0, 2.0), 2);
        assert_eq!(zoom(10.0, 0.0, 1.0), 1);
    }

    #[test]
    fn the_picture_is_that_of_the_console_tool() {
        let text = include_str!("../../../themes/default/theme.toml");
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
