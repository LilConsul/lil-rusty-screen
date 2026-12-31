//! The pictures of the installer. Edge draws them from `installer/art`, one sheet for each scale, and `package` cuts the
//! sheets into what the installer needs.

use std::fs::File;
use std::io::Cursor;
use std::path::{Path, PathBuf};
use std::{env, fs};

use image::codecs::png::{CompressionType, FilterType, PngEncoder};
use image::{DynamicImage, ImageFormat};

use crate::Result;
use crate::process::{command, run};

/// In percent, as the user sets it in Windows.
const SCALES: [u32; 3] = [100, 150, 200];
/// In points: what `page.html` takes.
const SHEET: (u32, u32) = (1280, 780 + 11 * PART.1);
/// The part of a page that changes with the numbers.
const PART: (u32, u32) = (232, 136);
const PARTS: u32 = 51;
/// Name, left, top, width and height on the sheet, in points.
const PIECES: [(&str, u32, u32, u32, u32); 8] = [
    ("start", 0, 0, 640, 390),
    ("work", 640, 0, 640, 390),
    ("end", 0, 390, 640, 390),
    ("folder", 640 + 32, 390 + 190, 280, 32),
    ("change", 640 + 232, 390 + 158, 80, 24),
    ("go", 640 + 32, 390 + 318, 160, 40),
    ("on", 640 + 32, 390 + 242, 16, 16),
    ("off", 640 + 32, 390 + 274, 16, 16),
];
const ICON_SIZES: [u32; 7] = [16, 20, 24, 32, 48, 64, 256];

/// Draws the sheets and the icon again.
pub fn draw(root: &Path) -> Result {
    let art = root.join("installer/art");
    let edge = edge().ok_or("install Microsoft Edge")?;
    let folder = root.join("target/pictures");
    fs::create_dir_all(&folder)?;
    let shoot = |page: &str, scale: u32, (width, height): (u32, u32)| -> Result<DynamicImage> {
        let picture = folder.join(format!("{page}-{scale}.png"));
        let page = art.join(page).display().to_string().replace('\\', "/");
        let edge = edge.display().to_string();
        let mut shot = command(
            root,
            &edge,
            &[
                "--headless=new",
                "--disable-gpu",
                "--hide-scrollbars",
                "--allow-file-access-from-files",
                "--default-background-color=00000000",
            ],
        );
        // With a profile of its own, or a window that is open would take the command.
        shot.arg(format!("--user-data-dir={}", folder.join("edge").display()))
            .arg(format!(
                "--force-device-scale-factor={}",
                f64::from(scale) / 100.0
            ))
            .arg(format!("--window-size={width},{height}"))
            .arg(format!("--screenshot={}", picture.display()))
            .arg(format!("file:///{page}"));
        run(&mut shot)?;
        Ok(image::open(picture)?)
    };
    for scale in SCALES {
        let sheet = shoot("page.html", scale, SHEET)?;
        let file = File::create(art.join(sheet_name(scale)))?;
        // They are in the repository, so the size matters more than the time.
        let encoder =
            PngEncoder::new_with_quality(file, CompressionType::Best, FilterType::Adaptive);
        sheet.into_rgb8().write_with_encoder(encoder)?;
    }
    let height = ICON_SIZES.iter().sum();
    // Edge makes no window that is narrower than about 500 points.
    let sizes = shoot("icon.html", 100, (512, height))?;
    fs::write(root.join("installer/setup.ico"), icon(&sizes)?)?;
    Ok(())
}

/// Writes `100-start.bmp` and so on into `folder`. The installer packs them together, and files that are not compressed yet
/// become much smaller there.
pub fn cut(root: &Path, folder: &Path) -> Result {
    fs::create_dir_all(folder)?;
    for scale in SCALES {
        let sheet = image::open(root.join("installer/art").join(sheet_name(scale)))?;
        let points = |value: u32| value * scale / 100;
        let save = |name: &str, [left, top, width, height]: [u32; 4]| {
            sheet
                .crop_imm(points(left), points(top), points(width), points(height))
                .save(folder.join(format!("{scale}-{name}.bmp")))
        };
        for (name, left, top, width, height) in PIECES {
            save(name, [left, top, width, height])?;
        }
        let (width, height) = PART;
        for index in 0..PARTS {
            let (left, top) = (index % 5 * width, 780 + index / 5 * height);
            save(&format!("p{index:02}"), [left, top, width, height])?;
        }
    }
    Ok(())
}

fn sheet_name(scale: u32) -> String {
    format!("page-{scale}.png")
}

/// A file for Windows with all sizes, which are below each other in `sizes`.
fn icon(sizes: &DynamicImage) -> Result<Vec<u8>> {
    let mut pictures = Vec::new();
    let mut top = 0;
    for size in ICON_SIZES {
        let mut picture = Cursor::new(Vec::new());
        let part = sizes.crop_imm(0, top, size, size).into_rgba8();
        part.write_to(&mut picture, ImageFormat::Png)?;
        pictures.push((size, picture.into_inner()));
        top += size;
    }
    let mut file = vec![0, 0, 1, 0];
    file.extend((pictures.len() as u16).to_le_bytes());
    let mut at = 6 + 16 * pictures.len();
    for (size, picture) in &pictures {
        // Zero stands for 256.
        let side = (size % 256) as u8;
        file.extend([side, side, 0, 0, 1, 0, 32, 0]);
        file.extend((picture.len() as u32).to_le_bytes());
        file.extend((at as u32).to_le_bytes());
        at += picture.len();
    }
    file.extend(pictures.into_iter().flat_map(|(_, picture)| picture));
    Ok(file)
}

fn edge() -> Option<PathBuf> {
    ["ProgramFiles(x86)", "ProgramFiles"]
        .iter()
        .filter_map(env::var_os)
        .map(|folder| Path::new(&folder).join(r"Microsoft\Edge\Application\msedge.exe"))
        .find(|edge| edge.is_file())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::root;

    #[test]
    fn every_picture_is_there() {
        let folder = env::temp_dir().join(format!("lrs-pictures-{}", std::process::id()));
        cut(root(), &folder).unwrap();
        let size = |name: &str| image::image_dimensions(folder.join(name)).unwrap();
        assert_eq!(size("100-start.bmp"), (640, 390));
        assert_eq!(size("150-work.bmp"), (960, 585));
        assert_eq!(size("200-end.bmp"), (1280, 780));
        assert_eq!(size("150-change.bmp"), (120, 36));
        assert_eq!(size("200-go.bmp"), (320, 80));
        assert_eq!(size("150-on.bmp"), (24, 24));
        assert_eq!(size("150-p50.bmp"), (348, 204));
        // The bar grows: the last part of it is dark at 0 % and light at 100 %.
        let last = |name: &str| {
            let picture = image::open(folder.join(name)).unwrap().into_rgb8();
            picture.get_pixel(214, 101).0[0]
        };
        assert!(last("100-p00.bmp") < 100 && last("100-p50.bmp") > 200);
        assert_eq!(fs::read_dir(&folder).unwrap().count(), 3 * (8 + 51));
        fs::remove_dir_all(folder).unwrap();
    }

    #[test]
    fn the_icon_has_all_sizes() {
        let icon = fs::read(root().join("installer/setup.ico")).unwrap();
        let count = usize::from(icon[4]);
        let sizes: Vec<_> = (0..count).map(|index| icon[6 + 16 * index]).collect();
        assert_eq!(sizes, [16, 20, 24, 32, 48, 64, 0]);
        let largest = image::load_from_memory_with_format(&icon, ImageFormat::Ico).unwrap();
        assert_eq!((largest.width(), largest.height()), (256, 256));
    }
}
