//! Edits of the selected element that keys and buttons make.

use lrs_theme::{ElementKind, ThemeError};
use toml_edit::Value;

use crate::screen::gesture::place;
use crate::theme::document::{pair, pair_value};
use crate::theme::editing::{Editing, Run};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Restack {
    Forward,
    Back,
    ToFront,
    ToBack,
}

impl Editing {
    /// The next element, or the one before; also one that is covered or off the screen.
    pub fn select_next(&mut self, is_backwards: bool) {
        let count = self.document().len();
        let next = match (self.selected(), is_backwards) {
            (None, false) => 0,
            (None, true) => count.saturating_sub(1),
            (Some(index), false) => (index + 1) % count,
            (Some(index), true) => (index + count - 1) % count,
        };
        self.select(Some(next));
    }

    /// Moves the selected element by pixels.
    pub fn nudge(&mut self, by: [i64; 2]) {
        let moved = self.selected().and_then(|index| {
            let property = place(self, index)?;
            let [x, y] = pair(&self.document().get(index, property)?)?;
            let limit = |v: i64| v.clamp(i32::MIN.into(), i32::MAX.into());
            let at = pair_value([limit(x + by[0]), limit(y + by[1])]);
            Some((index, property.key, at))
        });
        if let Some((index, key, at)) = moved {
            let run = Some(Run::Property { index, key });
            let _ = self.change(run, |document| document.set(index, key, at));
        }
    }

    pub fn remove_selected(&mut self) {
        if let Some(index) = self.selected() {
            let _ = self.change(None, |document| document.remove(index));
            self.select(None);
        }
    }

    pub fn duplicate_selected(&mut self) {
        if let Some(index) = self.selected()
            && let Ok(copy) = self.change(None, |document| document.duplicate(index))
        {
            self.select(Some(copy));
        }
    }

    pub fn restack_selected(&mut self, by: Restack) {
        if let Some(from) = self.selected() {
            let front = self.document().len() - 1;
            let to = match by {
                Restack::Forward => (from + 1).min(front),
                Restack::Back => from.saturating_sub(1),
                Restack::ToFront => front,
                Restack::ToBack => 0,
            };
            self.restack(from, to);
        }
    }

    /// Moves an element to the place `to` of the theme and selects it. The same place changes
    /// nothing, not even the selection.
    pub fn restack(&mut self, from: usize, to: usize) {
        if from != to
            && self
                .change(None, |document| document.move_to(from, to))
                .is_ok()
        {
            self.select(Some(to));
        }
    }

    pub fn turn_selected_into(&mut self, kind: &'static ElementKind) -> Result<(), ThemeError> {
        let Some(index) = self.selected() else {
            return Ok(());
        };
        self.change(None, |document| document.turn_into(index, kind))
    }

    /// Adds an element with its center at `center`, as far as it has one, and selects it.
    pub fn add_at(
        &mut self,
        kind: &'static ElementKind,
        given: Vec<(&'static str, Value)>,
        center: [f64; 2],
    ) -> Result<(), ThemeError> {
        self.end_run();
        let index = self.change(Some(Run::Drag), |document| document.add(kind, given))?;
        self.select(Some(index));
        let bounds = self.scene().elements()[index].bounds();
        let at = place(self, index)
            .and_then(|property| Some((property, pair(&self.document().get(index, property)?)?)));
        if let (Some(bounds), Some((property, at))) = (bounds, at) {
            let sides = [bounds.size.width, bounds.size.height].map(f64::from);
            let at = [0, 1].map(|i| {
                let middle = f64::from(bounds.at[i]) + sides[i] / 2.0;
                at[i] + (center[i] - middle).round() as i64
            });
            self.continue_run(Run::Drag);
            let _ = self.change(Some(Run::Drag), |document| {
                document.set(index, property.key, pair_value(at));
            });
        }
        self.end_run();
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use lrs_theme::element_kinds;

    use super::*;
    use crate::tests::{kind, theme_text};

    fn open() -> Editing {
        let element = |x| {
            format!(
                "[[element]]\ntype = \"rectangle\"\nat = [{x}, 0]\nsize = [20, 10]\ncolor = \"#ffffff\"\n"
            )
        };
        let empty = "[[element]]\ntype = \"text\"\ntext = \"\"\nat = [5, 5]\n\
                     font = \"segoeui.ttf\"\nfont_size = 20\ncolor = \"#ffffff\"\n";
        let text = theme_text(&[element(0), element(-500), empty.into()].concat());
        Editing::open(".".into(), &text, element_kinds()).unwrap()
    }

    fn at(editing: &Editing, index: usize) -> [i64; 2] {
        let property = place(editing, index).unwrap();
        pair(&editing.document().get(index, property).unwrap()).unwrap()
    }

    #[test]
    fn every_element_can_be_reached_and_moved() {
        let mut editing = open();
        let mut seen = Vec::new();
        for _ in 0..4 {
            editing.select_next(false);
            seen.push(editing.selected().unwrap());
        }
        assert_eq!(seen, [0, 1, 2, 0]);
        editing.select_next(true);
        assert_eq!(editing.selected(), Some(2));
        editing.nudge([1, -10]);
        assert_eq!(at(&editing, 2), [6, -5]);
        editing.select(Some(1));
        editing.nudge([10, 0]);
        editing.nudge([10, 0]);
        assert_eq!(at(&editing, 1), [-480, 0]);
        // Several arrows in a row are one step.
        editing.undo();
        assert_eq!(at(&editing, 1), [-500, 0]);
        editing.select(Some(2));
        editing.remove_selected();
        assert_eq!((editing.document().len(), editing.selected()), (2, None));

        let mut empty = Editing::open(".".into(), &theme_text(""), element_kinds()).unwrap();
        empty.select_next(false);
        empty.select_next(true);
        assert_eq!(empty.selected(), None);
    }

    #[test]
    fn a_copy_is_selected_and_restacked() {
        let mut editing = open();
        editing.select(Some(0));
        editing.duplicate_selected();
        assert_eq!((editing.selected(), at(&editing, 1)), (Some(1), [10, 10]));
        editing.restack_selected(Restack::Forward);
        editing.restack_selected(Restack::Forward);
        assert_eq!((editing.selected(), at(&editing, 3)), (Some(3), [10, 10]));
        let text = editing.document().text();
        editing.restack_selected(Restack::Forward);
        assert_eq!(editing.document().text(), text);
        for _ in 0..5 {
            editing.restack_selected(Restack::Back);
        }
        assert_eq!((editing.selected(), at(&editing, 0)), (Some(0), [10, 10]));
    }

    #[test]
    fn an_element_goes_all_the_way() {
        for from in 0..3_usize {
            for (by, to) in [
                (Restack::ToFront, 2),
                (Restack::ToBack, 0),
                (Restack::Forward, (from + 1).min(2)),
                (Restack::Back, from.saturating_sub(1)),
            ] {
                let mut editing = open();
                editing.select(Some(from));
                let (start, place) = (editing.document().text(), at(&editing, from));
                editing.restack_selected(by);
                assert_eq!(editing.selected(), Some(to), "{from} {by:?}");
                assert_eq!(at(&editing, to), place);
                // No step at the front or the back.
                assert_eq!(editing.can_undo(), from != to);
                editing.undo();
                assert_eq!(editing.document().text(), start);
            }
        }
    }

    #[test]
    fn a_new_element_is_centered_in_one_step() {
        let mut editing = open();
        let start = editing.document().text();
        for key in ["text", "ellipse"] {
            let kind = kind(element_kinds(), key);
            editing.add_at(kind, Vec::new(), [160.0, 240.0]).unwrap();
            assert_eq!(editing.selected(), Some(3));
            let bounds = editing.scene().elements()[3].bounds().unwrap();
            let sides = [bounds.size.width, bounds.size.height];
            for i in [0, 1] {
                let middle = f64::from(bounds.at[i]) + f64::from(sides[i]) / 2.0;
                assert!(
                    (middle - [160.0, 240.0][i]).abs() <= 1.0,
                    "{key}: {bounds:?}"
                );
            }
            assert!(editing.undo());
            assert_eq!(editing.document().text(), start);
        }
        // Without its file, an image is not added.
        let image = kind(element_kinds(), "image");
        assert!(editing.add_at(image, Vec::new(), [0.0; 2]).is_err());
        assert_eq!(editing.document().text(), start);
    }
}
