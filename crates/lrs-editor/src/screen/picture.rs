//! From the picture of a scene to one for the PC's screen.

use gpui_kit::RenderImage;
use image::imageops::{self, FilterType};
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

/// The whole `frame`, smaller if it does not fit into `room`.
pub fn shrink(frame: &Frame, room: [u32; 2]) -> RenderImage {
    let size = frame.size();
    let whole = Rect {
        x: 0,
        y: 0,
        width: size.width,
        height: size.height,
    };
    let mut rgb = frame.copy_rect(whole);
    for pixel in rgb.as_chunks_mut::<3>().0 {
        // The order that GPUI wants.
        pixel.swap(0, 2);
    }
    let [width, height] = [size.width, size.height].map(u32::from);
    let image = image::RgbImage::from_raw(width, height, rgb).expect("the size fits");
    let by = f64::from(room[0]) / f64::from(width);
    let by = by.min(f64::from(room[1]) / f64::from(height)).min(1.0);
    let [width, height] = [width, height].map(|side| (f64::from(side) * by).round().max(1.0));
    let image = imageops::resize(&image, width as u32, height as u32, FilterType::Triangle);
    let image = image::DynamicImage::from(image).into_rgba8();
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

    #[test]
    fn a_small_picture_keeps_the_proportions_and_colors() {
        let size = lrs_lcd::Size {
            width: 320,
            height: 480,
        };
        let frame = Frame::new(size, [200, 100, 50]);
        for (room, expected) in [
            ([240, 240], [160, 240]),
            ([32, 400], [32, 48]),
            ([999, 999], [320, 480]),
        ] {
            let image = shrink(&frame, room);
            let size = image.size(0);
            assert_eq!([size.width.0, size.height.0], expected);
            assert_eq!(image.as_bytes(0).unwrap()[..4], [50, 100, 200, 255]);
        }
    }
}
