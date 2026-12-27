mod button;
mod empty_state;
mod error_state;
mod pill;
mod segmented_control;

use gpui::{App, ClickEvent, Window};

pub use button::{Button, ButtonKind};
pub use empty_state::EmptyState;
pub use error_state::ErrorState;
pub use pill::{Pill, Tone};
pub use segmented_control::SegmentedControl;

type ClickHandler = Box<dyn Fn(&ClickEvent, &mut Window, &mut App)>;
