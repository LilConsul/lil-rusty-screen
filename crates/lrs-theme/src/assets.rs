use std::collections::HashMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Weak};

use ab_glyph::{FontArc, FontVec};

use crate::frame::Picture;
use crate::theme::ThemeError;

/// The fonts and pictures of a scene, each read once.
#[derive(Default)]
pub struct Assets {
    fonts: HashMap<PathBuf, FontArc>,
    /// Weak, so that a picture is freed once it is part of the base.
    pictures: HashMap<PathBuf, Weak<Picture>>,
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

    pub(crate) fn picture(&mut self, path: &Path) -> Result<Arc<Picture>, ThemeError> {
        if let Some(picture) = self.pictures.get(path).and_then(Weak::upgrade) {
            return Ok(picture);
        }
        let picture = Picture::load(path).map_err(|err| ThemeError::new(path, err))?;
        let picture = Arc::new(picture);
        self.pictures
            .insert(path.to_owned(), Arc::downgrade(&picture));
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
