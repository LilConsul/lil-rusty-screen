//! The icons in the program.

use std::borrow::Cow;

use gpui_kit::assets::{Assets, icon_assets};
use gpui_kit::{AssetSource, Result, SharedString};

icon_assets!(
    Own,
    [BringToFront, Gauge, Pencil, Scan, SendToBack, Trash, X]
);

/// Those that the controls of the kit need, and our own.
pub struct Icons;

impl AssetSource for Icons {
    fn load(&self, path: &str) -> Result<Option<Cow<'static, [u8]>>> {
        match Own.load(path)? {
            Some(icon) => Ok(Some(icon)),
            None => Assets.load(path),
        }
    }

    fn list(&self, path: &str) -> Result<Vec<SharedString>> {
        Ok([Own.list(path)?, Assets.list(path)?].concat())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_icon_is_in_the_program() {
        let sources = crate::i18n::tests::sources();
        let paths: Vec<_> = sources
            .iter()
            .flat_map(|source| source.split(concat!("\"icons", "/")).skip(1))
            .filter_map(|rest| rest.split_once(".svg\"").map(|(name, _)| name))
            .collect();
        assert!(paths.len() > 5);
        let is_missing = |name: &&str| {
            let icon = Icons.load(&["icons", "/", name, ".svg"].concat());
            !matches!(icon, Ok(Some(_)))
        };
        let missing: Vec<_> = paths.into_iter().filter(is_missing).collect();
        assert_eq!(missing, [""; 0]);
    }
}
