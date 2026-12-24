use std::sync::Arc;

use lrs_lcd::{Rect, Size};

use super::property::ROTATION;
use super::{Area, Control, Element, ElementKind, Property, Role, Selection, Values, relative};
use crate::assets::Assets;
use crate::frame::{Frame, Picture};
use crate::placement::Placement;
use crate::theme::ThemeError;

pub(super) const KIND: ElementKind = ElementKind {
    key: "image",
    name: "Image",
    properties: &[
        Property {
            key: "path",
            name: "File",
            control: Control::Image,
            role: Role::Plain,
            default: None,
            initial: None,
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
            key: "size",
            name: "Size",
            control: Control::ImageSize,
            role: Role::Resize,
            default: Some(r#""auto""#),
            initial: None,
        },
        ROTATION,
    ],
    build,
    check: None,
    group: None,
};

struct Image {
    picture: Arc<Picture>,
    placement: Placement,
}

fn build(
    values: &Values,
    assets: &mut Assets,
    _screen: Size,
) -> Result<Box<dyn Element>, ThemeError> {
    let picture = assets.picture(values.file("path"), values.image_size("size"))?;
    let (at, degrees) = (values.position("at"), values.number("rotation"));
    Ok(Box::new(Image {
        placement: Placement::new(at, picture.size(), degrees),
        picture,
    }))
}

impl Element for Image {
    fn bounds(&self) -> Option<Area> {
        Some(self.placement.bounds())
    }

    fn draw(&self, target: &mut Frame, area: Rect) {
        if self.placement.is_upright() {
            let [x, y] = relative(self.placement.bounds().at, area);
            target.draw(x, y, &self.picture);
            return;
        }
        self.placement.draw(target, area, |point| {
            let cover = (0.5 - self.placement.to_edge(point)).clamp(0.0, 1.0);
            if cover == 0.0 {
                return [0; 4];
            }
            let [r, g, b, alpha] = self.picture.sample(point);
            [r, g, b, (f32::from(alpha) * cover).round() as u8]
        });
    }

    fn selection(&self) -> Option<Selection> {
        Some(self.placement.selection())
    }
}

#[cfg(test)]
mod tests {
    use std::fs::File;

    use png::{BitDepth, ColorType, Encoder};

    use super::*;
    use crate::element::tests::{SCREEN, assert_parts_equal_the_whole, build_in, draw};
    use crate::scene::tests::Folder;

    const SCREEN_SIZE: Size = Size {
        width: SCREEN.width,
        height: SCREEN.height,
    };

    fn write(folder: &Folder, [width, height]: [u16; 2], pixels: &[[u8; 4]]) {
        let file = File::create(folder.0.join("a.png")).unwrap();
        let mut encoder = Encoder::new(file, width.into(), height.into());
        encoder.set_color(ColorType::Rgba);
        encoder.set_depth(BitDepth::Eight);
        let mut writer = encoder.write_header().unwrap();
        writer.write_image_data(pixels.as_flattened()).unwrap();
        writer.finish().unwrap();
    }

    /// The picture of the folder.
    fn image(folder: &Folder, [x, y]: [i32; 2], more: &str) -> Box<dyn Element> {
        let toml = format!("type = \"image\"\npath = \"a.png\"\nat = [{x}, {y}]\n{more}");
        build_in(&folder.0, &toml)
    }

    fn drawn_on(element: &dyn Element, color: [u8; 3]) -> Frame {
        let mut frame = Frame::new(SCREEN_SIZE, color);
        element.draw(&mut frame, SCREEN);
        frame
    }

    #[test]
    fn quarter_turns_move_pixels() {
        let folder = Folder::new("quarter-turns");
        // The last value is where the picture starts when it lies on its side.
        for ([width, height], alpha, side) in [
            ([3_u16, 2_u16], 255, [11, 10]),
            ([4, 2], 128, [11, 9]),
            ([3, 3], 255, [10, 10]),
        ] {
            let color = |x: u16, y: u16| [40 + 50 * x as u8, 40 + 70 * y as u8, 9, alpha];
            let pixels: Vec<_> = (0..height)
                .flat_map(|y| (0..width).map(move |x| color(x, y)))
                .collect();
            write(&folder, [width, height], &pixels);
            for degrees in [90, 180, 270] {
                let mut expected = Frame::new(SCREEN_SIZE, [0; 3]);
                for y in 0..height {
                    for x in 0..width {
                        let [left, top] = if degrees == 180 { [10, 10] } else { side };
                        let [column, row] = match degrees {
                            90 => [height - 1 - y, x],
                            180 => [width - 1 - x, height - 1 - y],
                            _ => [y, width - 1 - x],
                        }
                        .map(i32::from);
                        expected.blend(left + column, top + row, color(x, y));
                    }
                }
                let element = image(&folder, [10, 10], &format!("rotation = {degrees}"));
                let frame = draw(&*element, SCREEN);
                assert!(frame == expected, "{width}x{height} turned by {degrees}");
            }
        }
    }

    #[test]
    fn a_turned_image_keeps_its_color() {
        const COLOR: [u8; 3] = [200, 100, 50];
        let folder = Folder::new("keeps-color");
        let [r, g, b] = COLOR;
        let pixels: Vec<_> = (0..20 * 20)
            .map(|i| if i % 20 < 10 { [0; 4] } else { [r, g, b, 255] })
            .collect();
        write(&folder, [20, 20], &pixels);
        let element = image(&folder, [10, 10], "rotation = 30");
        let frame = drawn_on(&*element, COLOR);
        assert!(frame == Frame::new(frame.size(), COLOR));
        let frame = drawn_on(&*element, [0; 3]);
        assert!(frame != Frame::new(frame.size(), [0; 3]));
    }

    #[test]
    fn a_turned_image_has_smooth_edges() {
        let folder = Folder::new("smooth-edges");
        write(&folder, [20, 20], &[[255; 4]; 400]);
        let element = image(&folder, [50, 50], "rotation = 45");
        let frame = draw(&*element, SCREEN);
        let is_between = |(x, y)| (40..=215).contains(&frame.pixel(x, y)[0]);
        let mut places = (0..SCREEN.height).flat_map(|y| (0..SCREEN.width).map(move |x| (x, y)));
        assert!(places.any(is_between));
        assert_eq!(frame.pixel(60, 60), [255; 3]);
    }

    /// 40x30 pixels of many colors and opacities.
    fn write_pattern(folder: &Folder) {
        let pixels: Vec<_> = (0..40 * 30_u32)
            .map(|i| {
                [
                    (i % 251) as u8,
                    (i % 83) as u8 * 3,
                    200,
                    255 - (i % 101) as u8,
                ]
            })
            .collect();
        write(folder, [40, 30], &pixels);
    }

    #[test]
    fn full_turns_change_nothing() {
        let folder = Folder::new("full-turns");
        write_pattern(&folder);
        let upright = draw(&*image(&folder, [10, 20], ""), SCREEN);
        for degrees in [0, 360, -360] {
            let element = image(&folder, [10, 20], &format!("rotation = {degrees}"));
            assert!(draw(&*element, SCREEN) == upright, "{degrees}");
        }
    }

    #[test]
    fn parts_equal_the_whole() {
        let folder = Folder::new("image-parts");
        write_pattern(&folder);
        let element = image(&folder, [-10, 140], "rotation = 30");
        assert_parts_equal_the_whole(&*element, "a turned image");
    }

    #[test]
    fn turned_extremes_do_not_panic() {
        let folder = Folder::new("image-extremes");
        write_pattern(&folder);
        let part = Rect {
            x: 0,
            y: 0,
            width: 8,
            height: 8,
        };
        for at in [[i32::MIN, i32::MAX], [i32::MAX, i32::MIN]] {
            let element = image(&folder, at, "rotation = 45");
            assert!(element.bounds().is_some());
            draw(&*element, part);
        }
    }

    #[test]
    fn an_image_without_a_size_is_drawn_as_it_is() {
        let folder = Folder::new("own-size");
        write_pattern(&folder);
        let mut expected = Frame::new(SCREEN_SIZE, [0; 3]);
        expected.draw(10, 20, &Picture::load(&folder.0.join("a.png")).unwrap());
        for size in ["", "size = \"auto\"", "size = [40, 30]"] {
            let element = image(&folder, [10, 20], size);
            assert!(draw(&*element, SCREEN) == expected, "{size}");
        }
    }

    #[test]
    fn a_scaled_image_fills_its_size() {
        let folder = Folder::new("scaled");
        write(&folder, [2, 2], &[[200, 100, 50, 255]; 4]);
        let element = image(&folder, [10, 20], "size = [30, 20]");
        let area = Area {
            at: [10, 20],
            size: Size {
                width: 30,
                height: 20,
            },
        };
        assert_eq!(element.bounds(), Some(area));
        let mut expected = Frame::new(SCREEN_SIZE, [0; 3]);
        expected.fill(10, 20, area.size, [200, 100, 50, 255]);
        assert!(draw(&*element, SCREEN) == expected);
    }

    #[test]
    fn one_picture_can_have_many_sizes() {
        let folder = Folder::new("many-sizes");
        write_pattern(&folder);
        let mut assets = Assets::default();
        let path = folder.0.join("a.png");
        let size = |width, height| Size { width, height };
        let small = assets.picture(&path, Some(size(4, 3))).unwrap();
        let large = assets.picture(&path, Some(size(80, 60))).unwrap();
        let own = assets.picture(&path, None).unwrap();
        let sizes = [&small, &large, &own].map(|picture| picture.size());
        assert_eq!(sizes, [size(4, 3), size(80, 60), size(40, 30)]);
        let again = assets.picture(&path, Some(size(4, 3))).unwrap();
        assert!(Arc::ptr_eq(&small, &again));
    }
}
