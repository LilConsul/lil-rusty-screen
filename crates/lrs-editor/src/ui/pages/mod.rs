//! What the window shows under its bar, besides the editor itself.

pub mod gallery;
pub mod settings;
pub mod themes;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Page {
    Editor,
    Themes,
    Settings,
}
