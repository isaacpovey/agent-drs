use gpui::{
    App, FontWeight, IntoElement, ParentElement, RenderOnce, SharedString, Styled, Window, div, px,
};

use super::Tone;
use crate::ui::{
    icon::{Icon, IconName},
    tokens::ActiveTokens,
};

/// Says what went wrong and what to do next.
#[derive(IntoElement)]
pub struct ErrorState {
    title: SharedString,
    message: SharedString,
}

impl ErrorState {
    pub fn new(title: impl Into<SharedString>, message: impl Into<SharedString>) -> Self {
        Self {
            title: title.into(),
            message: message.into(),
        }
    }
}

impl RenderOnce for ErrorState {
    fn render(self, _: &mut Window, cx: &mut App) -> impl IntoElement {
        let tokens = cx.tokens();
        let (color, fill) = Tone::Danger.colors(tokens);
        div()
            .p(px(14.))
            .flex()
            .items_center()
            .gap(px(12.))
            .rounded(px(9.))
            .bg(fill)
            .child(div().text_color(color).child(Icon::from(IconName::Close)))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .child(div().font_weight(FontWeight::MEDIUM).child(self.title))
                    .child(div().text_color(tokens.muted).child(self.message)),
            )
    }
}
