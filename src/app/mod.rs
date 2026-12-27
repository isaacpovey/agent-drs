//! The window.

mod actions;
mod answers;
mod decisions;
mod desk;
mod page;
mod pieces;
mod settings;
mod sidebar;
#[cfg(test)]
mod tests;
mod window;
mod words;

pub use desk::{Desk, Parts};
pub use window::{open, open_problem};

use gpui::App;

use crate::ui::{Appearance, UiError};

/// Call once, before the first window.
pub fn init(appearance: Appearance, cx: &mut App) -> Result<(), UiError> {
    crate::ui::init(cx)?;
    appearance.choose(cx);
    actions::init(cx);
    Ok(())
}
