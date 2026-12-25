//! The only distances and corners of the interface.

use gpui_kit::{Pixels, px};

/// Between and inside things: `.gap(space::S)`.
pub mod space {
    use super::*;

    /// Between the parts of one control.
    pub const XS: Pixels = px(4.0);
    /// Between controls and between rows.
    pub const S: Pixels = px(8.0);
    /// Around the content of a panel.
    pub const M: Pixels = px(12.0);
    pub const L: Pixels = px(16.0);
    pub const XL: Pixels = px(24.0);
}

/// Corners: `.rounded(round::S)`. The controls of the kit get the same ones.
pub mod round {
    use super::*;

    /// Controls, rows and labels.
    pub const S: Pixels = px(4.0);
    /// What holds controls.
    pub const L: Pixels = px(8.0);
}

/// The height of a field, and of everything in one row with it.
pub const ROW: Pixels = px(24.0);

#[cfg(test)]
mod tests {
    use crate::i18n::tests::sources;

    #[test]
    fn distances_and_corners_come_from_here() {
        let sides = "p px py pt pb pl pr m mx my mt mb ml mr gap gap_x gap_y top left right bottom";
        let mut found = Vec::new();
        for source in sources() {
            for name in sides.split(' ').chain(["inset", "rounded"]) {
                for (at, call) in source.match_indices(&format!(".{name}")) {
                    let rest = &source[at + call.len()..];
                    let is_number = rest.starts_with(concat!("(", "px("));
                    let step = rest.strip_prefix('_').unwrap_or_default();
                    let is_step = step.starts_with(|c: char| ('1'..='9').contains(&c))
                        || step.starts_with("0p")
                        || (name == "rounded" && !step.is_empty() && !step.starts_with("full("));
                    if is_number || is_step {
                        found.push(source[at..].lines().next().unwrap().to_owned());
                    }
                }
            }
        }
        assert!(found.is_empty(), "{found:#?}");
    }
}
