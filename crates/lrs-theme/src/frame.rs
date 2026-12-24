use std::fs::File;
use std::io::{self, BufReader, BufWriter};
use std::ops::Range;
use std::path::Path;

use lrs_lcd::{Rect, Size};
use png::{BitDepth, ColorType, Decoder, Encoder, Transformations};

const MAX_PICTURE_SIDE: u32 = 4096;

/// RGB pixels in rows.
#[derive(Clone, PartialEq)]
pub struct Frame {
    size: Size,
    rgb: Vec<u8>,
}

impl Frame {
    pub fn new(size: Size, color: [u8; 3]) -> Self {
        let pixels = usize::from(size.width) * usize::from(size.height);
        Self {
            size,
            rgb: color.repeat(pixels),
        }
    }

    pub fn size(&self) -> Size {
        self.size
    }

    pub fn pixel(&self, x: u16, y: u16) -> [u8; 3] {
        assert!(x < self.size.width && y < self.size.height);
        let start = self.offset(x.into(), y.into());
        [self.rgb[start], self.rgb[start + 1], self.rgb[start + 2]]
    }

    pub fn blend(&mut self, x: i32, y: i32, color: [u8; 4]) {
        let (Ok(x), Ok(y)) = (u16::try_from(x), u16::try_from(y)) else {
            return;
        };
        if x < self.size.width && y < self.size.height {
            self.blend_inside(x.into(), y.into(), color);
        }
    }

    pub fn fill(&mut self, x: i32, y: i32, size: Size, color: [u8; 4]) {
        for row in clip(y, size.height, self.size.height) {
            for column in clip(x, size.width, self.size.width) {
                self.blend_inside(column, row, color);
            }
        }
    }

    pub fn draw(&mut self, x: i32, y: i32, image: &Picture) {
        let columns = clip(x, image.size.width, self.size.width);
        for row in clip(y, image.size.height, self.size.height) {
            for column in columns.clone() {
                let source_x = (column as i64 - i64::from(x)) as usize;
                let source_y = (row as i64 - i64::from(y)) as usize;
                self.blend_inside(column, row, image.pixel(source_x, source_y));
            }
        }
    }

    /// The RGB rows of `rect`, which must lie inside the frame.
    pub fn copy_rect(&self, rect: Rect) -> Vec<u8> {
        let right = u32::from(rect.x) + u32::from(rect.width);
        let bottom = u32::from(rect.y) + u32::from(rect.height);
        assert!(right <= self.size.width.into() && bottom <= self.size.height.into());
        let width = usize::from(rect.width) * 3;
        let mut rows = Vec::with_capacity(width * usize::from(rect.height));
        for y in rect.y..rect.y + rect.height {
            let start = self.offset(rect.x.into(), y.into());
            rows.extend_from_slice(&self.rgb[start..start + width]);
        }
        rows
    }

    /// The pixel at `(x, y)` once the picture has moved by `shift`. The uncovered edge repeats the
    /// nearest pixels, which also continues background images.
    pub(crate) fn shifted_pixel(&self, x: u16, y: u16, [dx, dy]: [i32; 2]) -> [u8; 3] {
        let source = |at: u16, by: i32, limit: u16| {
            (i32::from(at) - by).clamp(0, i32::from(limit) - 1) as u16
        };
        self.pixel(
            source(x, dx, self.size.width),
            source(y, dy, self.size.height),
        )
    }

    /// The RGB rows of `rect` once the picture has moved by `shift`.
    pub(crate) fn copy_shifted(&self, rect: Rect, shift: [i32; 2]) -> Vec<u8> {
        let pixels = usize::from(rect.width) * usize::from(rect.height);
        let mut rows = Vec::with_capacity(pixels * 3);
        for y in rect.y..rect.y + rect.height {
            for x in rect.x..rect.x + rect.width {
                rows.extend_from_slice(&self.shifted_pixel(x, y, shift));
            }
        }
        rows
    }

    pub(crate) fn crop(&self, rect: Rect) -> Self {
        Self {
            size: Size {
                width: rect.width,
                height: rect.height,
            },
            rgb: self.copy_rect(rect),
        }
    }

    /// Replaces the pixels at `(x, y)` with `part`, which must fit inside the frame.
    pub(crate) fn paste(&mut self, x: u16, y: u16, part: &Self) {
        let width = usize::from(part.size.width) * 3;
        for (row, pixels) in part.rgb.chunks_exact(width).enumerate() {
            let start = self.offset(x.into(), usize::from(y) + row);
            self.rgb[start..start + width].copy_from_slice(pixels);
        }
    }

    pub fn write_png(&self, path: &Path) -> io::Result<()> {
        let file = BufWriter::new(File::create(path)?);
        let mut encoder = Encoder::new(file, self.size.width.into(), self.size.height.into());
        encoder.set_color(ColorType::Rgb);
        encoder.set_depth(BitDepth::Eight);
        let mut writer = encoder.write_header()?;
        writer.write_image_data(&self.rgb)?;
        Ok(writer.finish()?)
    }

    fn offset(&self, x: usize, y: usize) -> usize {
        (y * usize::from(self.size.width) + x) * 3
    }

    fn blend_inside(&mut self, x: usize, y: usize, [r, g, b, alpha]: [u8; 4]) {
        let start = self.offset(x, y);
        let alpha = u32::from(alpha);
        for (under, over) in self.rgb[start..start + 3].iter_mut().zip([r, g, b]) {
            let mixed = u32::from(over) * alpha + u32::from(*under) * (255 - alpha);
            *under = ((mixed + 127) / 255) as u8;
        }
    }
}

/// The part of `start..start + length` that lies in `0..limit`.
pub(crate) fn clip(start: i32, length: u16, limit: u16) -> Range<usize> {
    let end = i64::from(start) + i64::from(length);
    let clamp = |value: i64| value.clamp(0, limit.into()) as usize;
    clamp(start.into())..clamp(end)
}

/// RGBA pixels in rows.
pub struct Picture {
    size: Size,
    rgba: Vec<u8>,
}

impl Picture {
    pub fn load(path: &Path) -> io::Result<Self> {
        let mut decoder = Decoder::new(BufReader::new(File::open(path)?));
        decoder
            .set_transformations(Transformations::normalize_to_color8() | Transformations::ALPHA);

        let header = decoder.read_header_info().map_err(broken)?;
        let (width, height) = (header.width, header.height);
        if width > MAX_PICTURE_SIDE || height > MAX_PICTURE_SIDE {
            return Err(invalid(format!(
                "PNG image is {width}x{height}, the limit is {MAX_PICTURE_SIDE} pixels on a side"
            )));
        }
        let size = Size {
            width: width as u16,
            height: height as u16,
        };

        let mut reader = decoder.read_info().map_err(broken)?;
        let length = reader
            .output_buffer_size()
            .ok_or_else(|| invalid("PNG image is too large".into()))?;
        let mut pixels = vec![0; length];
        let output = reader.next_frame(&mut pixels).map_err(broken)?;
        pixels.truncate(output.buffer_size());
        let rgba = match output.color_type {
            ColorType::Rgba => pixels,
            ColorType::GrayscaleAlpha => pixels
                .as_chunks::<2>()
                .0
                .iter()
                .flat_map(|&[gray, alpha]| [gray, gray, gray, alpha])
                .collect(),
            other => {
                return Err(invalid(format!(
                    "PNG color type {other:?} is not supported"
                )));
            }
        };
        Ok(Self { size, rgba })
    }

    pub fn size(&self) -> Size {
        self.size
    }

    /// The color at a point in pixels from the top left, mixed from the four nearest pixels.
    /// Beyond the picture its edge pixels continue.
    pub(crate) fn sample(&self, point: [f64; 2]) -> [u8; 4] {
        let last = [self.size.width, self.size.height].map(|side| usize::from(side) - 1);
        // Measured from the center of the first pixel.
        let from = [0, 1].map(|i| (point[i] - 0.5).clamp(0.0, last[i] as f64));
        let first = from.map(|value| value as usize);
        let [right, down] = [0, 1].map(|i| from[i] - first[i] as f64);

        // Colors count as much as they are opaque, or those of transparent pixels would show.
        let mut color = [0.0; 3];
        let mut opacity = 0.0;
        for (row, row_share) in [(0, 1.0 - down), (1, down)] {
            for (column, column_share) in [(0, 1.0 - right), (1, right)] {
                let [r, g, b, alpha] = self.pixel(
                    (first[0] + column).min(last[0]),
                    (first[1] + row).min(last[1]),
                );
                let weight = f64::from(alpha) * row_share * column_share;
                for (sum, channel) in color.iter_mut().zip([r, g, b]) {
                    *sum += f64::from(channel) * weight;
                }
                opacity += weight;
            }
        }
        if opacity == 0.0 {
            return [0; 4];
        }
        let [r, g, b] = color.map(|sum| (sum / opacity).round() as u8);
        [r, g, b, opacity.round() as u8]
    }

    fn pixel(&self, x: usize, y: usize) -> [u8; 4] {
        let start = (y * usize::from(self.size.width) + x) * 4;
        let mut color = [0; 4];
        color.copy_from_slice(&self.rgba[start..start + 4]);
        color
    }
}

fn broken(error: png::DecodingError) -> io::Error {
    invalid(format!("broken or not a PNG image: {error}"))
}

fn invalid(message: String) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, message)
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    use png::{BitDepth, ColorType};

    use super::*;

    const BLACK: [u8; 3] = [0, 0, 0];

    fn size(width: u16, height: u16) -> Size {
        Size { width, height }
    }

    struct TempFile(PathBuf);

    impl TempFile {
        fn new(name: &str) -> Self {
            let name = format!("lrs-theme-{}-{name}.png", std::process::id());
            Self(std::env::temp_dir().join(name))
        }
    }

    impl Drop for TempFile {
        fn drop(&mut self) {
            let _ = std::fs::remove_file(&self.0);
        }
    }

    fn write(file: &TempFile, header: (u32, u32, ColorType, BitDepth), data: &[u8]) {
        let (width, height, color, depth) = header;
        let out = std::fs::File::create(&file.0).unwrap();
        let mut encoder = png::Encoder::new(out, width, height);
        encoder.set_color(color);
        encoder.set_depth(depth);
        if color == ColorType::Indexed {
            encoder.set_palette(vec![10, 20, 30, 40, 50, 60]);
            encoder.set_trns(vec![0]);
        }
        let mut writer = encoder.write_header().unwrap();
        writer.write_image_data(data).unwrap();
        writer.finish().unwrap();
    }

    #[test]
    fn blend_mixes_by_alpha() {
        let mut frame = Frame::new(size(3, 1), BLACK);
        frame.blend(0, 0, [255, 255, 255, 128]);
        frame.blend(1, 0, [255, 255, 255, 0]);
        frame.blend(2, 0, [1, 2, 3, 255]);
        assert_eq!(frame.pixel(0, 0), [128, 128, 128]);
        assert_eq!(frame.pixel(1, 0), BLACK);
        assert_eq!(frame.pixel(2, 0), [1, 2, 3]);
    }

    #[test]
    fn blend_ignores_pixels_outside() {
        let mut frame = Frame::new(size(2, 2), BLACK);
        for (x, y) in [(-1, 0), (0, -1), (2, 0), (0, 2), (i32::MIN, i32::MAX)] {
            frame.blend(x, y, [255; 4]);
        }
        assert!(frame == Frame::new(size(2, 2), BLACK));
    }

    #[test]
    fn fill_is_clipped() {
        let mut frame = Frame::new(size(10, 10), BLACK);
        frame.fill(-5, 8, size(7, u16::MAX), [255; 4]);
        for y in 0..10 {
            for x in 0..10 {
                let inside = x < 2 && y >= 8;
                assert_eq!(frame.pixel(x, y) != BLACK, inside, "({x}, {y})");
            }
        }
        let before = frame.clone();
        frame.fill(i32::MAX, i32::MAX, size(u16::MAX, u16::MAX), [255; 4]);
        frame.fill(i32::MIN, i32::MIN, size(u16::MAX, u16::MAX), [255; 4]);
        assert!(frame == before);
    }

    #[test]
    fn draw_is_clipped_and_blended() {
        let file = TempFile::new("draw");
        let data = [
            200, 0, 0, 255, 0, 200, 0, 255, 0, 0, 200, 255, 255, 255, 255, 0,
        ];
        write(&file, (2, 2, ColorType::Rgba, BitDepth::Eight), &data);
        let image = Picture::load(&file.0).unwrap();

        let mut frame = Frame::new(size(2, 2), BLACK);
        frame.draw(-1, 0, &image);
        assert_eq!(frame.pixel(0, 0), [0, 200, 0]);
        assert_eq!(frame.pixel(0, 1), BLACK);
        assert_eq!(frame.pixel(1, 0), BLACK);

        frame.draw(i32::MAX, i32::MAX, &image);
        frame.draw(i32::MIN, i32::MIN, &image);
        assert_eq!(frame.pixel(1, 1), BLACK);
    }

    #[test]
    fn sample_mixes_neighbors() {
        let file = TempFile::new("sample");
        let data = [200, 100, 50, 255, 0, 0, 0, 0];
        write(&file, (2, 1, ColorType::Rgba, BitDepth::Eight), &data);
        let image = Picture::load(&file.0).unwrap();

        assert_eq!(image.sample([0.5, 0.5]), [200, 100, 50, 255]);
        assert_eq!(image.sample([1.5, 0.5]), [0; 4]);
        assert_eq!(image.sample([1.0, 0.5]), [200, 100, 50, 128]);
        assert_eq!(image.sample([-9.0, 9.0]), [200, 100, 50, 255]);
    }

    #[test]
    fn copy_rect_returns_rgb_rows() {
        let mut frame = Frame::new(size(3, 3), BLACK);
        frame.blend(1, 1, [1, 2, 3, 255]);
        frame.blend(2, 2, [4, 5, 6, 255]);
        let rect = Rect {
            x: 1,
            y: 1,
            width: 2,
            height: 2,
        };
        assert_eq!(frame.copy_rect(rect), [1, 2, 3, 0, 0, 0, 0, 0, 0, 4, 5, 6]);
    }

    #[test]
    fn a_crop_pasted_elsewhere_moves_its_pixels() {
        let mut frame = Frame::new(size(4, 3), BLACK);
        frame.blend(1, 0, [1, 2, 3, 255]);
        frame.blend(2, 1, [4, 5, 6, 255]);
        let part = frame.crop(Rect {
            x: 1,
            y: 0,
            width: 2,
            height: 2,
        });
        let mut copy = Frame::new(size(4, 3), [9; 3]);
        copy.paste(2, 1, &part);
        assert_eq!(copy.pixel(2, 1), [1, 2, 3]);
        assert_eq!(copy.pixel(3, 1), BLACK);
        assert_eq!(copy.pixel(3, 2), [4, 5, 6]);
        assert_eq!(copy.pixel(1, 1), [9; 3]);
        assert_eq!(copy.pixel(2, 0), [9; 3]);
    }

    #[test]
    fn a_shifted_picture_repeats_its_edge() {
        let mut frame = Frame::new(size(4, 2), BLACK);
        for x in 0..4 {
            frame.blend(x, 0, [x as u8, 0, 0, 255]);
            frame.blend(x, 1, [x as u8, 1, 0, 255]);
        }
        for (shift, columns, rows) in [
            ([0, 0], [0, 1, 2, 3], [0, 1]),
            ([2, 0], [0, 0, 0, 1], [0, 1]),
            ([-1, 1], [1, 2, 3, 3], [0, 0]),
            ([9, -9], [0; 4], [1, 1]),
        ] {
            for (y, row) in (0..).zip(rows) {
                for (x, column) in (0..).zip(columns) {
                    let pixel = frame.shifted_pixel(x, y, shift);
                    assert_eq!(pixel, [column, row, 0], "{shift:?} ({x}, {y})");
                }
            }
        }
    }

    #[test]
    fn png_round_trip() {
        let file = TempFile::new("round-trip");
        let mut frame = Frame::new(size(3, 2), [9, 8, 7]);
        frame.blend(2, 1, [200, 100, 50, 255]);
        frame.write_png(&file.0).unwrap();

        let image = Picture::load(&file.0).unwrap();
        assert_eq!(image.size(), size(3, 2));
        let mut copy = Frame::new(size(3, 2), BLACK);
        copy.draw(0, 0, &image);
        assert!(copy == frame);
    }

    #[test]
    fn loads_common_png_types() {
        use BitDepth::{Eight, One, Sixteen};
        use ColorType::{Grayscale, GrayscaleAlpha, Indexed, Rgb, Rgba};

        let cases: [(ColorType, BitDepth, &[u8], [u8; 8]); 7] = [
            (Indexed, Eight, &[0, 1], [10, 20, 30, 0, 40, 50, 60, 255]),
            (
                Grayscale,
                One,
                &[0b0100_0000],
                [0, 0, 0, 255, 255, 255, 255, 255],
            ),
            (Grayscale, Eight, &[5, 6], [5, 5, 5, 255, 6, 6, 6, 255]),
            (
                GrayscaleAlpha,
                Eight,
                &[5, 1, 6, 2],
                [5, 5, 5, 1, 6, 6, 6, 2],
            ),
            (
                Rgb,
                Eight,
                &[1, 2, 3, 4, 5, 6],
                [1, 2, 3, 255, 4, 5, 6, 255],
            ),
            (
                Rgba,
                Eight,
                &[1, 2, 3, 4, 5, 6, 7, 8],
                [1, 2, 3, 4, 5, 6, 7, 8],
            ),
            (
                Rgb,
                Sixteen,
                &[1, 0, 2, 0, 3, 0, 4, 0, 5, 0, 6, 0],
                [1, 2, 3, 255, 4, 5, 6, 255],
            ),
        ];
        for (color, depth, data, expected) in cases {
            let file = TempFile::new("types");
            write(&file, (2, 1, color, depth), data);
            let image = Picture::load(&file.0).unwrap();
            assert_eq!(image.size(), size(2, 1), "{color:?} {depth:?}");
            assert_eq!(image.rgba, expected, "{color:?} {depth:?}");
        }
    }

    #[test]
    fn broken_files_are_errors() {
        let file = TempFile::new("broken");
        write(&file, (2, 1, ColorType::Rgb, BitDepth::Eight), &[0; 6]);
        let good = std::fs::read(&file.0).unwrap();
        for bytes in [b"not a png".as_slice(), &good[..good.len() / 2], &[]] {
            std::fs::write(&file.0, bytes).unwrap();
            let error = Picture::load(&file.0).err().unwrap();
            assert_eq!(error.kind(), io::ErrorKind::InvalidData);
            assert!(error.to_string().contains("PNG"), "{error}");
        }
    }

    #[test]
    fn oversized_images_are_rejected() {
        let file = TempFile::new("oversized");
        write(
            &file,
            (4097, 1, ColorType::Grayscale, BitDepth::Eight),
            &[0; 4097],
        );
        let error = Picture::load(&file.0).err().unwrap();
        assert!(error.to_string().contains("4096"), "{error}");
    }
}
