use std::collections::{HashMap, HashSet};
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Weak};
use std::time::SystemTime;

use ab_glyph::{FontArc, FontVec};
use lrs_lcd::Size;

use crate::frame::Picture;
use crate::theme::ThemeError;

/// A file and the wanted size.
type PictureKey = (PathBuf, Option<Size>);

/// The fonts and pictures of a scene, each read once.
#[derive(Default)]
pub struct Assets {
    fonts: HashMap<PathBuf, FontArc>,
    /// Weak, so that a picture is freed once it is part of the base.
    pictures: HashMap<PictureKey, Weak<Picture>>,
    kept: Option<Kept>,
}

/// What the last scene used, for the next one.
#[derive(Default)]
struct Kept {
    /// Taken before reading, so that a change while reading is noticed later.
    stamps: HashMap<PathBuf, Option<Stamp>>,
    fonts: HashSet<PathBuf>,
    pictures: HashMap<PictureKey, Arc<Picture>>,
}

/// The length and the time of the last change.
type Stamp = (u64, SystemTime);

fn stamp(path: &Path) -> Option<Stamp> {
    let metadata = fs::metadata(path).ok()?;
    Some((metadata.len(), metadata.modified().ok()?))
}

impl Assets {
    /// For a program that loads almost the same theme again and again: what a scene uses stays for the
    /// next one, unless its file has changed.
    pub fn keeping() -> Self {
        Self {
            kept: Some(Kept::default()),
            ..Self::default()
        }
    }

    /// Runs `load` for one scene. Afterwards only what it used is kept. If it fails, what was kept
    /// before stays instead.
    pub(crate) fn for_scene<T>(
        &mut self,
        load: impl FnOnce(&mut Self) -> Result<T, ThemeError>,
    ) -> Result<T, ThemeError> {
        self.forget_changed();
        let Some(kept) = &mut self.kept else {
            return load(self);
        };
        // Still alive during the load, where `pictures` finds them.
        let fonts = std::mem::take(&mut kept.fonts);
        let pictures = std::mem::take(&mut kept.pictures);
        let result = load(self);
        if let Some(kept) = &mut self.kept {
            if result.is_err() {
                kept.fonts = fonts;
                kept.pictures = pictures;
            } else {
                drop(pictures);
            }
            self.fonts.retain(|path, _| kept.fonts.contains(path));
            let used: HashSet<_> = kept.pictures.keys().map(|(path, _)| path).collect();
            kept.stamps
                .retain(|path, _| used.contains(path) || kept.fonts.contains(path));
        }
        self.pictures
            .retain(|_, picture| picture.strong_count() > 0);
        result
    }

    fn forget_changed(&mut self) {
        let Some(kept) = &mut self.kept else { return };
        // A file that is gone or locked stays: the theme itself says when it is missing.
        let changed: HashSet<PathBuf> = kept
            .stamps
            .extract_if(|path, old| stamp(path).is_some_and(|new| Some(new) != *old))
            .map(|(path, _)| path)
            .collect();
        self.fonts.retain(|path, _| !changed.contains(path));
        self.pictures.retain(|(path, _), _| !changed.contains(path));
        kept.fonts.retain(|path| !changed.contains(path));
        kept.pictures.retain(|(path, _), _| !changed.contains(path));
    }

    pub(crate) fn font(&mut self, path: &Path) -> Result<FontArc, ThemeError> {
        if let Some(kept) = &mut self.kept {
            kept.fonts.insert(path.to_owned());
        }
        if let Some(font) = self.fonts.get(path) {
            return Ok(font.clone());
        }
        let data = self
            .reading(path, |path| fs::read(path))
            .map_err(|err| ThemeError::new(path, err))?;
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
        let picture = match (self.pictures.get(&key).and_then(Weak::upgrade), size) {
            (Some(picture), _) => picture,
            (None, None) => {
                let picture = self
                    .reading(path, Picture::load)
                    .map_err(|err| ThemeError::new(path, err))?;
                Arc::new(picture)
            }
            (None, Some(size)) => {
                let original = self.picture(path, None)?;
                if original.size() == size {
                    original
                } else {
                    Arc::new(original.scaled(size))
                }
            }
        };
        self.pictures.insert(key.clone(), Arc::downgrade(&picture));
        if let Some(kept) = &mut self.kept {
            kept.pictures.insert(key, Arc::clone(&picture));
            // The next size is made from the original.
            let original = (path.to_owned(), None);
            if let Some(picture) = self.pictures.get(&original).and_then(Weak::upgrade) {
                kept.pictures.insert(original, picture);
            }
        }
        Ok(picture)
    }

    fn reading<T>(&mut self, path: &Path, read: impl FnOnce(&Path) -> T) -> T {
        if let Some(kept) = &mut self.kept {
            kept.stamps.insert(path.to_owned(), stamp(path));
        }
        read(path)
    }

    #[cfg(test)]
    pub(crate) fn len(&self) -> usize {
        self.fonts.len() + self.pictures.len()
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
