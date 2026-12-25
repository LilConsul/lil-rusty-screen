//! Fonts with their full names. Themes name them by their file.

use std::collections::HashSet;
use std::fs;
use std::path::Path;

use ttf_parser::{Face, name_id};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Font {
    pub file: String,
    pub name: String,
}

/// The fonts of `folders`, each sorted by name. Of files with the same name, the first folder's
/// counts, as when a theme loads. Reads every file, which takes a while.
pub fn list(folders: &[&Path]) -> Vec<Font> {
    let mut known = HashSet::new();
    let mut fonts = Vec::new();
    for folder in folders {
        let Ok(files) = fs::read_dir(folder) else {
            continue;
        };
        let mut found: Vec<_> = files
            .flatten()
            .filter_map(|file| {
                let path = file.path();
                let extension = path.extension()?.to_str()?.to_lowercase();
                matches!(&*extension, "ttf" | "otf").then_some(())?;
                let font = Font {
                    file: file.file_name().into_string().ok()?,
                    name: full_name(&fs::read(path).ok()?)?,
                };
                known.insert(font.file.to_lowercase()).then_some(font)
            })
            .collect();
        found.sort_by_key(|font| (font.name.to_lowercase(), font.file.clone()));
        fonts.append(&mut found);
    }
    fonts
}

fn full_name(data: &[u8]) -> Option<String> {
    let face = Face::parse(data, 0).ok()?;
    let names = face.names().into_iter();
    let mut names = names.filter(|name| name.name_id == name_id::FULL_NAME && name.is_unicode());
    let first = names.clone().next();
    // Windows' number for English of the USA; others may be in any language.
    names
        .find(|name| name.language_id == 0x409)
        .or(first)?
        .to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn system() -> std::path::PathBuf {
        lrs_theme::system_fonts()
    }

    #[test]
    fn fonts_have_their_full_names() {
        let fonts = list(&[&system()]);
        let name = |file: &str| {
            let font = fonts
                .iter()
                .find(|font| font.file.eq_ignore_ascii_case(file));
            font.unwrap().name.clone()
        };
        assert_eq!(name("segoeui.ttf"), "Segoe UI");
        assert_eq!(name("segoeuib.ttf"), "Segoe UI Bold");
        assert!(fonts.is_sorted_by_key(|font| font.name.to_lowercase()));
    }

    #[test]
    fn a_broken_font_is_left_out() {
        let folder = crate::tests::Folder::new("broken-font");
        fs::write(folder.path().join("broken.ttf"), b"not a font").unwrap();
        fs::write(folder.path().join("empty.otf"), b"").unwrap();
        assert_eq!(list(&[folder.path(), Path::new("no such folder")]), []);
    }

    #[test]
    fn a_font_of_the_theme_comes_first() {
        let folder = crate::tests::Folder::new("own-font");
        let copy = |from: &str, to: &str| {
            fs::copy(system().join(from), folder.path().join(to)).unwrap();
        };
        copy("segoeuib.ttf", "own.ttf");
        copy("arial.ttf", "SEGOEUI.TTF");
        let fonts = list(&[folder.path(), &system()]);
        assert_eq!(fonts[0].name, "Arial");
        assert_eq!(fonts[1].name, "Segoe UI Bold");
        let mut same = fonts.iter();
        let is_same = |font: &&Font| font.file.eq_ignore_ascii_case("segoeui.ttf");
        assert_eq!(same.by_ref().filter(is_same).count(), 1);
    }
}
