use std::collections::HashMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Weak};

use ab_glyph::{FontArc, FontVec};
use lrs_lcd::Size;

use crate::frame::Picture;
use crate::theme::ThemeError;

/// The fonts and pictures of a scene, each read once.
#[derive(Default)]
pub struct Assets {
    fonts: HashMap<PathBuf, FontArc>,
    /// By file and wanted size. Weak, so that a picture is freed once it is part of the base.
    pictures: HashMap<(PathBuf, Option<Size>), Weak<Picture>>,
}

impl Assets {
    pub(crate) fn font(&mut self, path: &Path) -> Result<FontArc, ThemeError> {
        if let Some(font) = self.fonts.get(path) {
            return Ok(font.clone());
        }
        let data = fs::read(path).map_err(|err| ThemeError::new(path, err))?;
        let font = FontVec::try_from_vec(data)
            .map_err(|_| ThemeError::new(path, "broken or not a TrueType or OpenType font"))?;
        let font = FontArc::new(font);
        self.fonts.insert(path.to_owned(), font.clone());
        Ok(font)
    }

    /// In its own size without `size`.
    pub(crate) fn picture(
        &mut self,
        path: &Path,
        size: Option<Size>,
    ) -> Result<Arc<Picture>, ThemeError> {
        let key = (path.to_owned(), size);
        if let Some(picture) = self.pictures.get(&key).and_then(Weak::upgrade) {
            return Ok(picture);
        }
        let picture = match size {
            None => Arc::new(Picture::load(path).map_err(|err| ThemeError::new(path, err))?),
            Some(size) => {
                let original = self.picture(path, None)?;
                if original.size() == size {
                    original
                } else {
                    Arc::new(original.scaled(size))
                }
            }
        };
        self.pictures.insert(key, Arc::downgrade(&picture));
        Ok(picture)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::scene::tests::fonts;

    #[test]
    fn a_font_is_read_once() {
        let name = format!("lrs-assets-{}.ttf", std::process::id());
        let path = std::env::temp_dir().join(name);
        fs::copy(fonts().join("arial.ttf"), &path).unwrap();
        let mut assets = Assets::default();
        let first = assets.font(&path).is_ok();
        fs::remove_file(&path).unwrap();
        assert!(first && assets.font(&path).is_ok());
    }
}
