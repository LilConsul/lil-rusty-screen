//! Pictures that come into the theme's folder.

use std::fs;
use std::io::{self, Cursor, Write};
use std::path::{Path, PathBuf};

use image::imageops::FilterType;
use image::metadata::Orientation;
use image::{DynamicImage, ImageDecoder, ImageFormat, ImageReader};
use lrs_lcd::Size;
use lrs_theme::Control;
use rust_i18n::t;

use crate::theme::document::Document;

/// Decoding more would take a GB of memory.
const MOST_PIXELS: u64 = 100_000_000;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Fit {
    /// Made smaller if it is larger.
    Inside(Size),
    /// Cropped evenly.
    Fill(Size),
}

/// A file in the theme's folder.
#[derive(Debug, PartialEq, Eq)]
pub struct Picture {
    pub name: String,
    /// `false` if it was there before.
    pub is_copy: bool,
}

/// Converts to PNG in the theme's `folder`, unless it is there and fits as it is.
pub fn import(source: &Path, folder: &Path, fit: Fit) -> Result<Picture, String> {
    let picture = read(source).map_err(|error| format!("{}: {error}", source.display()))?;
    let (Fit::Inside(size) | Fit::Fill(size)) = fit;
    let [width, height] = [size.width, size.height].map(u32::from);
    let fits = match fit {
        Fit::Inside(_) => picture.width() <= width && picture.height() <= height,
        Fit::Fill(_) => (picture.width(), picture.height()) == (width, height),
    };
    if let Some(name) = name_of_png(source, folder).filter(|_| fits) {
        return Ok(Picture {
            name,
            is_copy: false,
        });
    }
    let picture = match fit {
        _ if fits => picture,
        Fit::Inside(_) => picture.resize(width, height, FilterType::Lanczos3),
        Fit::Fill(_) => picture.resize_to_fill(width, height, FilterType::Lanczos3),
    };
    let mut png = Vec::new();
    picture
        .into_rgba8()
        .write_to(&mut Cursor::new(&mut png), ImageFormat::Png)
        .map_err(|error| error.to_string())?;
    let stem = source.file_stem().unwrap_or_default().to_string_lossy();
    let name = create(folder, &stem, &png);
    let name = name.map_err(|error| format!("{}: {error}", folder.display()))?;
    Ok(Picture {
        name,
        is_copy: true,
    })
}

/// The name of a PNG file that is in the theme's folder already.
fn name_of_png(source: &Path, folder: &Path) -> Option<String> {
    let name = source.file_name()?.to_str()?;
    let is_here = source.parent()?.canonicalize().ok()? == folder.canonicalize().ok()?;
    let format = ImageReader::open(source)
        .ok()?
        .with_guessed_format()
        .ok()?
        .format();
    let is_png = format == Some(ImageFormat::Png);
    (is_here && is_png && !name.starts_with('#')).then(|| name.to_owned())
}

fn read(source: &Path) -> Result<DynamicImage, String> {
    let reader = ImageReader::open(source).and_then(ImageReader::with_guessed_format);
    let reader = reader.map_err(|error| error.to_string())?;
    let mut decoder = reader.into_decoder().map_err(|error| error.to_string())?;
    let (width, height) = decoder.dimensions();
    if u64::from(width) * u64::from(height) > MOST_PIXELS {
        return Err(t!("image.too-large", width = width, height = height).into_owned());
    }
    let orientation = decoder.orientation().unwrap_or(Orientation::NoTransforms);
    let mut picture = DynamicImage::from_decoder(decoder).map_err(|error| error.to_string())?;
    picture.apply_orientation(orientation);
    Ok(picture)
}

/// Writes a new file, with a number if the name is taken.
fn create(folder: &Path, stem: &str, content: &[u8]) -> io::Result<String> {
    // `#` at the start would be a color as a background.
    let stem = stem.trim_start_matches('#').trim();
    let stem = if stem.is_empty() { "image" } else { stem };
    for number in 1.. {
        let name = match number {
            1 => format!("{stem}.png"),
            _ => format!("{stem}-{number}.png"),
        };
        let path = folder.join(&name);
        match fs::File::create_new(&path) {
            Ok(mut file) => {
                return file.write_all(content).map(|()| name).inspect_err(|_| {
                    let _ = fs::remove_file(&path);
                });
            }
            Err(error) if error.kind() == io::ErrorKind::AlreadyExists => {}
            Err(error) => return Err(error),
        }
    }
    unreachable!("some number is free")
}

/// Files copied while a theme is open. They stay until it is closed, since undo may need them.
#[derive(Default)]
pub struct Imported(Vec<PathBuf>);

impl Imported {
    pub fn add(&mut self, file: PathBuf) {
        self.0.push(file);
    }

    /// Removes those that the `saved` theme in `folder` does not use.
    pub fn keep_used(&mut self, saved: &Document, folder: &Path) {
        let used: Vec<_> = used(saved).iter().map(|name| folder.join(name)).collect();
        for file in self.0.drain(..) {
            if !used.contains(&file) {
                let _ = fs::remove_file(file);
            }
        }
    }
}

/// The files that the background and the elements name.
fn used(document: &Document) -> Vec<String> {
    let text = |value: toml_edit::Value| value.as_str().map(str::to_owned);
    let elements = (0..document.len()).flat_map(|index| {
        let properties = document.kind(index).properties.iter();
        let images = properties.filter(|property| property.control == Control::Image);
        images.filter_map(move |property| text(document.get(index, property)?))
    });
    let background = document.head("background").and_then(text);
    background.into_iter().chain(elements).collect()
}

#[cfg(test)]
mod tests {
    use image::{Rgb, RgbImage};
    use lrs_theme::element_kinds;

    use super::*;
    use crate::tests::{Folder, kind, theme_text};

    const SCREEN: Size = Size {
        width: 32,
        height: 48,
    };

    /// Red on the left half, blue on the right.
    fn halves(width: u32, height: u32) -> RgbImage {
        RgbImage::from_fn(width, height, |x, _| match x < width / 2 {
            true => Rgb([255, 0, 0]),
            false => Rgb([0, 0, 255]),
        })
    }

    fn open(folder: &Folder, name: &str) -> RgbImage {
        image::open(folder.path().join(name)).unwrap().into_rgb8()
    }

    fn is_red(pixel: &Rgb<u8>) -> bool {
        pixel[0] > 200 && pixel[2] < 60
    }

    #[test]
    fn png_jpeg_and_webp_become_png() {
        let folder = Folder::new("formats");
        for name in ["a.png", "b.jpg", "c.webp"] {
            let source = folder.path().join("from").join(name);
            fs::create_dir_all(source.parent().unwrap()).unwrap();
            halves(20, 10).save(&source).unwrap();
            let made = import(&source, folder.path(), Fit::Inside(SCREEN)).unwrap();
            assert!(made.is_copy);
            let made = made.name;
            assert_eq!(made, name.split('.').next().unwrap().to_owned() + ".png");
            let content = fs::read(folder.path().join(&made)).unwrap();
            assert!(content.starts_with(b"\x89PNG"), "{name}");
            let picture = open(&folder, &made);
            assert_eq!(picture.dimensions(), (20, 10));
            assert!(is_red(picture.get_pixel(2, 5)) && !is_red(picture.get_pixel(17, 5)));
        }
    }

    #[test]
    fn a_background_fills_the_screen() {
        let folder = Folder::new("fill");
        let source = folder.path().join("wide.png");
        halves(400, 48).save(&source).unwrap();
        let made = import(&source, folder.path(), Fit::Fill(SCREEN))
            .unwrap()
            .name;
        let picture = open(&folder, &made);
        assert_eq!(picture.dimensions(), (32, 48));
        // Cropped evenly, the middle stays in the middle.
        assert!(is_red(picture.get_pixel(2, 20)) && !is_red(picture.get_pixel(29, 20)));
    }

    #[test]
    fn a_small_picture_keeps_its_size() {
        let folder = Folder::new("small");
        for (size, expected) in [((8, 6), (8, 6)), ((64, 48), (32, 24)), ((10, 96), (5, 48))] {
            let source = folder.path().join("source.png");
            halves(size.0, size.1).save(&source).unwrap();
            let made = import(&source, folder.path(), Fit::Inside(SCREEN)).unwrap();
            assert_eq!(open(&folder, &made.name).dimensions(), expected);
            assert_eq!(made.is_copy, size != expected);
        }
    }

    #[test]
    fn the_orientation_of_photos_is_applied() {
        let folder = Folder::new("photo");
        let source = folder.path().join("photo.jpg");
        halves(20, 10).save(&source).unwrap();
        let jpeg = fs::read(&source).unwrap();
        // An EXIF block with one entry: orientation 6, a quarter turn clockwise.
        let exif = b"Exif\0\0MM\0\x2a\0\0\0\x08\0\x01\x01\x12\0\x03\0\0\0\x01\0\x06\0\0\0\0\0\0";
        let length = (exif.len() as u16 + 2).to_be_bytes();
        let turned = [&jpeg[..2], b"\xff\xe1", &length, exif, &jpeg[2..]].concat();
        fs::write(&source, turned).unwrap();
        let made = import(&source, folder.path(), Fit::Inside(SCREEN))
            .unwrap()
            .name;
        let picture = open(&folder, &made);
        assert_eq!(picture.dimensions(), (10, 20));
        assert!(is_red(picture.get_pixel(5, 2)) && !is_red(picture.get_pixel(5, 17)));
    }

    #[test]
    fn a_taken_name_gets_a_number() {
        let folder = Folder::new("taken");
        let source = folder.path().join("#cat.png");
        halves(4, 4).save(&source).unwrap();
        let import = || {
            import(&source, folder.path(), Fit::Inside(SCREEN))
                .unwrap()
                .name
        };
        assert_eq!(
            [import(), import(), import()],
            ["cat.png", "cat-2.png", "cat-3.png"]
        );
    }

    #[test]
    fn a_broken_or_huge_file_gives_a_message() {
        let folder = Folder::new("broken");
        let file = |name: &str, content: &[u8]| {
            let path = folder.path().join(name);
            fs::write(&path, content).unwrap();
            import(&path, folder.path(), Fit::Inside(SCREEN)).unwrap_err()
        };
        assert!(file("text.png", b"hello").contains("text.png"));
        let mut png = Vec::new();
        halves(2, 2)
            .write_to(&mut Cursor::new(&mut png), ImageFormat::Png)
            .unwrap();
        assert!(file("half.png", &png[..png.len() / 2]).contains("half.png"));
        // Only the header says that it is huge; nothing is decoded.
        png[16..24].copy_from_slice(&[0, 0, 0x40, 0, 0, 0, 0x40, 0]);
        let mut crc = !0u32;
        for byte in &png[12..29] {
            crc ^= u32::from(*byte);
            for _ in 0..8 {
                crc = crc >> 1 ^ (0xedb8_8320 & (crc & 1).wrapping_neg());
            }
        }
        png[29..33].copy_from_slice(&(!crc).to_be_bytes());
        let error = file("huge.png", &png);
        assert!(error.contains("16384"), "{error}");
        let missing = folder.path().join("missing.png");
        assert!(import(&missing, folder.path(), Fit::Inside(SCREEN)).is_err());
        let left = fs::read_dir(folder.path()).unwrap().count();
        assert_eq!(left, 3, "only the sources");
    }

    #[test]
    fn only_copied_files_are_removed() {
        let folder = Folder::new("imported");
        let file = |name: &str| {
            let path = folder.path().join(name);
            fs::write(&path, "").unwrap();
            path
        };
        let own = file("own.png");
        let mut imported = Imported::default();
        imported.add(file("a.png"));
        let empty = Document::parse("", element_kinds()).unwrap();
        imported.keep_used(&empty, folder.path());
        assert!(own.exists() && !folder.path().join("a.png").exists());

        for name in ["used.png", "back.png", "unused.png"] {
            imported.add(file(name));
        }
        let image = "[[element]]\ntype = \"image\"\nfile = \"used.png\"\nat = [0, 0]\n";
        let key = kind(element_kinds(), "image").properties.iter();
        let key = key
            .clone()
            .find(|p| p.control == Control::Image)
            .unwrap()
            .key;
        let text = theme_text(&image.replace("file", key)).replace("#000000", "back.png");
        let document = Document::parse(&text, element_kinds()).unwrap();
        imported.keep_used(&document, folder.path());
        let left = |name: &str| folder.path().join(name).exists();
        assert!(own.exists() && left("used.png") && left("back.png") && !left("unused.png"));
    }
}
