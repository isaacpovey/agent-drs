use gpui::{
    App, Hsla, IntoElement, ParentElement, RenderOnce, SharedString, Styled, Window, div, px,
};

use crate::ui::tokens::{ActiveTokens, Tokens};

/// What a colour means. Never used for decoration.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Tone {
    Neutral,
    Danger,
    Warning,
    Success,
}

impl Tone {
    /// Text colour and the fill behind it.
    pub fn colors(self, tokens: &Tokens) -> (Hsla, Hsla) {
        match self {
            Self::Neutral => (tokens.muted, tokens.raised),
            Self::Danger => (tokens.red, tokens.red_background),
            Self::Warning => (tokens.amber, tokens.amber_background),
            Self::Success => (tokens.green, tokens.green_background),
        }
    }
}

/// A short fact, such as "Access".
#[derive(IntoElement)]
pub struct Pill {
    label: SharedString,
    tone: Tone,
}

impl Pill {
    pub fn new(label: impl Into<SharedString>) -> Self {
        Self {
            label: label.into(),
            tone: Tone::Neutral,
        }
    }

    pub fn tone(self, tone: Tone) -> Self {
        Self { tone, ..self }
    }
}

impl RenderOnce for Pill {
    fn render(self, _: &mut Window, cx: &mut App) -> impl IntoElement {
        let (color, fill) = self.tone.colors(cx.tokens());
        div()
            .h(px(22.))
            .px(px(8.))
            .flex()
            .flex_none()
            .items_center()
            .rounded(px(5.))
            .bg(fill)
            .text_color(color)
            .text_size(px(12.))
            .child(self.label)
    }
}
