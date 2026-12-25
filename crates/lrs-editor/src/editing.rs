//! The open theme: its document, the picture of it, what is selected, and undo.

use std::path::{Path, PathBuf};
use std::time::Instant;

use lrs_sensors::Snapshot;
use lrs_theme::{ANIMATION, Assets, ElementKind, Scene, Theme, ThemeError, system_fonts};

use crate::document::Document;

/// Steps that can be undone. Each keeps the whole text, a few KB.
const STEPS: usize = 200;

pub struct Editing {
    folder: PathBuf,
    kinds: &'static [ElementKind],
    document: Document,
    /// Of `document`, which therefore always loads.
    scene: Scene,
    assets: Assets,
    snapshot: Snapshot,
    selected: Option<usize>,
    /// The theme's file, and what the document writes for it.
    on_disk: String,
    saved: String,
    undo: Vec<Step>,
    redo: Vec<Step>,
    run: Option<Run>,
}

#[derive(Clone)]
struct Step {
    document: Document,
    selected: Option<usize>,
}

/// Changes that belong together, and are undone together.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Run {
    Property { index: usize, key: &'static str },
    Head(&'static str),
    Drag,
}

impl Editing {
    pub fn open(
        folder: PathBuf,
        text: &str,
        kinds: &'static [ElementKind],
    ) -> Result<Self, ThemeError> {
        let mut assets = Assets::keeping();
        let scene = load(&folder, text, kinds, &mut assets, &Snapshot::default())?;
        let document = Document::parse(text, kinds).expect("the theme loads");
        Ok(Self {
            folder,
            kinds,
            on_disk: text.to_owned(),
            saved: document.text(),
            document,
            scene,
            assets,
            snapshot: Snapshot::default(),
            selected: None,
            undo: Vec::new(),
            redo: Vec::new(),
            run: None,
        })
    }

    pub fn folder(&self) -> &Path {
        &self.folder
    }

    pub fn kinds(&self) -> &'static [ElementKind] {
        self.kinds
    }

    pub fn document(&self) -> &Document {
        &self.document
    }

    /// The drawn picture of the document.
    pub fn scene(&self) -> &Scene {
        &self.scene
    }

    pub fn selected(&self) -> Option<usize> {
        self.selected
    }

    pub fn select(&mut self, index: Option<usize>) {
        let index = index.filter(|&index| index < self.document.len());
        if index != self.selected {
            self.selected = index;
            self.run = None;
        }
    }

    /// Changes with the same `run` as the one before make one step. An edit that does not load
    /// changes nothing.
    pub fn change<T>(
        &mut self,
        run: Option<Run>,
        edit: impl FnOnce(&mut Document) -> T,
    ) -> Result<T, ThemeError> {
        let mut document = self.document.clone();
        let result = edit(&mut document);
        if document.text() == self.document.text() {
            return Ok(result);
        }
        self.show(&document.text())?;
        let before = std::mem::replace(&mut self.document, document);
        if run.is_none() || run != self.run {
            if self.undo.len() == STEPS {
                self.undo.remove(0);
            }
            self.undo.push(Step {
                document: before,
                selected: self.selected,
            });
        }
        self.redo.clear();
        self.run = run;
        self.selected = self.selected.filter(|&index| index < self.document.len());
        Ok(result)
    }

    /// The next change belongs to `run`, although the selection changed since the last one.
    pub fn continue_run(&mut self, run: Run) {
        self.run = Some(run);
    }

    /// The next change begins a new step, even with the same `Run`.
    pub fn end_run(&mut self) {
        let is_run = self.run.take().is_some();
        // A drag that came back to its start is no step.
        let text = |document: &Document| document.text();
        if is_run
            && let Some(step) = self.undo.last()
            && text(&step.document) == text(&self.document)
        {
            self.undo.pop();
        }
    }

    /// Takes back the changes of `run`, if it is still going on, as if they never happened.
    pub fn cancel(&mut self, run: Run) {
        if self.run == Some(run) && self.undo() {
            self.redo.pop();
        }
    }

    pub fn can_undo(&self) -> bool {
        !self.undo.is_empty()
    }

    pub fn can_redo(&self) -> bool {
        !self.redo.is_empty()
    }

    /// `false` if there is nothing to undo, or if a file of the older theme is gone.
    pub fn undo(&mut self) -> bool {
        let Some(step) = self.undo.pop() else {
            return false;
        };
        self.run = None;
        let replaced = self.restore(&step);
        let is_done = replaced.is_some();
        match replaced {
            Some(newer) => self.redo.push(newer),
            None => self.undo.push(step),
        }
        is_done
    }

    pub fn redo(&mut self) -> bool {
        let Some(step) = self.redo.pop() else {
            return false;
        };
        self.run = None;
        let replaced = self.restore(&step);
        let is_done = replaced.is_some();
        match replaced {
            Some(older) => self.undo.push(older),
            None => self.redo.push(step),
        }
        is_done
    }

    /// Returns the state it replaced; `None` if `step` does not load any more.
    fn restore(&mut self, step: &Step) -> Option<Step> {
        self.show(&step.document.text()).ok()?;
        Some(Step {
            document: std::mem::replace(&mut self.document, step.document.clone()),
            selected: std::mem::replace(&mut self.selected, step.selected),
        })
    }

    pub fn is_saved(&self) -> bool {
        self.document.text() == self.saved
    }

    /// What the theme's file has; empty if it is gone.
    pub fn on_disk(&self) -> &str {
        &self.on_disk
    }

    pub fn set_saved(&mut self, text: String) {
        self.run = None;
        let document = Document::parse(&text, self.kinds);
        self.saved = document.map_or_else(|_| text.clone(), |document| document.text());
        self.on_disk = text;
    }

    /// Takes what another program wrote into the theme's file, as a step that can be undone.
    pub fn reload(&mut self, text: String) -> Result<(), ThemeError> {
        // A picture that was changed too must not come from memory.
        self.assets = Assets::keeping();
        self.show(&text)?;
        let document = Document::parse(&text, self.kinds).expect("the theme loads");
        self.change(None, |current| *current = document)?;
        self.set_saved(text);
        Ok(())
    }

    pub fn set_values(&mut self, snapshot: Snapshot, now: Instant) {
        self.scene.set_values(&snapshot, now);
        self.snapshot = snapshot;
    }

    /// Draws the animation at `now`.
    pub fn render(&mut self, now: Instant) {
        self.scene.render(now);
    }

    fn show(&mut self, text: &str) -> Result<(), ThemeError> {
        self.scene = load(
            &self.folder,
            text,
            self.kinds,
            &mut self.assets,
            &self.snapshot,
        )?;
        Ok(())
    }
}

fn load(
    folder: &Path,
    text: &str,
    kinds: &'static [ElementKind],
    assets: &mut Assets,
    snapshot: &Snapshot,
) -> Result<Scene, ThemeError> {
    let theme = Theme::parse_with(kinds, text, folder, &system_fonts())?;
    let models = lrs_lcd::models();
    // Without a fitting model, the first one gives the message.
    let model = models.iter().find(|model| model.info.fits(theme.size));
    let mut scene = Scene::for_editing(theme, model.unwrap_or(&models[0]).info, assets)?;
    let now = Instant::now();
    scene.set_values(snapshot, now);
    // At rest: bars would grow from zero after every edit.
    scene.render(now + ANIMATION);
    Ok(scene)
}

#[cfg(test)]
mod tests {
    use lrs_lcd::Size;
    use lrs_theme::element_kinds;

    use super::*;
    use crate::document::{number_value, pair_value};
    use crate::tests::{kind, theme_text};

    const BOX: &str =
        "[[element]]\ntype = \"rectangle\"\nat = [10, 10]\nsize = [20, 20]\ncolor = \"#ffffff\"\n";

    fn open(elements: &str) -> Editing {
        Editing::open(".".into(), &theme_text(elements), element_kinds()).unwrap()
    }

    fn set_at(editing: &mut Editing, run: Option<Run>, x: i64) {
        let edit = |document: &mut Document| document.set(0, "at", pair_value([x, 10]));
        editing.change(run, edit).unwrap();
    }

    fn at(editing: &Editing) -> i32 {
        editing.scene().elements()[0].bounds().unwrap().at[0]
    }

    #[test]
    fn a_change_that_does_not_load_changes_nothing() {
        let mut editing = open(BOX);
        editing.select(Some(0));
        set_at(&mut editing, None, 30);
        let text = editing.document().text();
        let picture = editing.scene().frame().clone();
        for (key, value, reason) in [
            ("size", pair_value([0, 5]), "must not be zero"),
            ("color", "red".into(), "bad color"),
        ] {
            let error = editing.change(None, |document| document.set(0, key, value));
            assert!(error.unwrap_err().reason().contains(reason));
        }
        assert_eq!(editing.document().text(), text);
        assert!(*editing.scene().frame() == picture);
        assert_eq!(editing.selected(), Some(0));
        assert!(editing.undo() && !editing.undo());
        assert_eq!(at(&editing), 10);
    }

    #[test]
    fn undo_and_redo_restore_text_and_selection() {
        let mut editing = open(BOX);
        let texts = |editing: &Editing| (editing.document().text(), editing.selected());
        let start = texts(&editing);
        let ellipse = kind(element_kinds(), "ellipse");
        let index = editing.change(None, |document| document.add(ellipse, Vec::new()));
        editing.select(Some(index.unwrap()));
        let added = texts(&editing);
        editing.change(None, |document| document.remove(1)).unwrap();
        assert_eq!(editing.selected(), None);
        let removed = texts(&editing);

        assert!(editing.undo());
        assert_eq!(texts(&editing), added);
        assert!(editing.undo());
        assert_eq!(texts(&editing), start);
        assert!(!editing.undo() && !editing.can_undo());
        assert!(editing.redo() && editing.redo());
        assert_eq!(texts(&editing), removed);
        assert!(!editing.redo() && !editing.can_redo());
        assert_eq!(editing.scene().elements().len(), 1);
    }

    #[test]
    fn a_run_is_one_step() {
        let property = |key| Some(Run::Property { index: 0, key });
        let mut editing = open(BOX);
        for x in 11..20 {
            set_at(&mut editing, property("at"), x);
        }
        editing
            .change(property("color"), |d| d.set(0, "color", "#000000".into()))
            .unwrap();
        set_at(&mut editing, property("at"), 30);
        editing.end_run();
        set_at(&mut editing, property("at"), 40);
        for expected in [30, 19, 19, 10] {
            assert!(editing.undo());
            assert_eq!(at(&editing), expected);
        }
        assert!(!editing.undo());
    }

    #[test]
    fn a_canceled_run_leaves_nothing() {
        let mut editing = open(BOX);
        set_at(&mut editing, None, 11);
        set_at(&mut editing, Some(Run::Drag), 12);
        set_at(&mut editing, Some(Run::Drag), 13);
        editing.cancel(Run::Drag);
        assert_eq!(at(&editing), 11);
        assert!(!editing.can_redo());
        // Nothing goes on, so nothing is taken back.
        editing.cancel(Run::Drag);
        assert_eq!(at(&editing), 11);
    }

    #[test]
    fn a_new_change_drops_the_redo_steps() {
        let mut editing = open(BOX);
        set_at(&mut editing, None, 11);
        editing.undo();
        set_at(&mut editing, None, 12);
        assert!(!editing.redo());
        assert_eq!(at(&editing), 12);
        // A change that changes nothing is no step.
        set_at(&mut editing, None, 12);
        editing.undo();
        assert_eq!(at(&editing), 10);
        assert!(editing.can_redo());
    }

    #[test]
    fn old_steps_are_forgotten() {
        let mut editing = open(BOX);
        for x in 0..STEPS as i64 + 50 {
            set_at(&mut editing, None, 100 + x);
        }
        let undone = std::iter::repeat_with(|| editing.undo())
            .take_while(|&undone| undone)
            .count();
        assert_eq!(undone, STEPS);
    }

    #[test]
    fn saved_is_about_the_text() {
        let mut editing = open(BOX);
        assert!(editing.is_saved());
        set_at(&mut editing, None, 11);
        assert!(!editing.is_saved());
        editing.undo();
        assert!(editing.is_saved());
    }

    #[test]
    fn a_theme_for_no_display_does_not_open() {
        let text = theme_text("").replace("320, 480", "100, 50");
        let error = Editing::open(".".into(), &text, element_kinds())
            .err()
            .unwrap();
        assert!(error.reason().contains("100x50"), "{error}");
    }

    #[test]
    fn bars_do_not_grow_from_zero_after_an_edit() {
        let bar = "[[element]]\ntype = \"bar\"\nsensor = \"cpu/load/total\"\nat = [0, 0]\nsize = [100, 10]\ncolor = \"#ffffff\"\n";
        let mut editing = open(bar);
        let snapshot = crate::tests::snapshot("cpu/load/total", 100.0);
        let now = Instant::now();
        editing.set_values(snapshot, now);
        editing.render(now + ANIMATION);
        let full = editing.scene().frame().clone();
        assert_eq!(
            full.size(),
            Size {
                width: 320,
                height: 480
            }
        );
        editing
            .change(None, |d| d.set(0, "rotation", number_value(360.0)))
            .unwrap();
        assert!(*editing.scene().frame() == full);
        assert_eq!(editing.scene().next_frame(), None);
    }

    #[test]
    fn a_reload_can_be_undone() {
        let mut editing = open(BOX);
        editing.select(Some(0));
        set_at(&mut editing, None, 30);
        let mine = editing.document().text();
        assert!(editing.reload("name = 1".into()).is_err());
        assert_eq!(editing.document().text(), mine);
        assert!(!editing.is_saved());
        let other = theme_text("");
        editing.reload(other.clone()).unwrap();
        assert!(editing.is_saved());
        assert_eq!((editing.on_disk(), editing.selected()), (&*other, None));
        assert!(editing.undo() && !editing.is_saved());
        assert_eq!(editing.document().text(), mine);
        assert_eq!(at(&editing), 30);
    }
}
