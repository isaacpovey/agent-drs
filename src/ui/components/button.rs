use gpui::{
    App, ClickEvent, Div, ElementId, FontWeight, InteractiveElement, IntoElement, ParentElement,
    RenderOnce, SharedString, StatefulInteractiveElement, Styled, Window, accesskit::Role, div,
    prelude::FluentBuilder, px, transparent_black,
};

use super::ClickHandler;
use crate::ui::{
    focus::FocusRing,
    tokens::{ActiveTokens, CONTROL_HEIGHT, CONTROL_RADIUS, Tokens},
};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ButtonKind {
    /// The one thing to do next. At most one in a view.
    Primary,
    Plain,
    Quiet,
    Danger,
}

#[derive(IntoElement)]
pub struct Button {
    id: ElementId,
    label: SharedString,
    kind: ButtonKind,
    shortcut: Option<SharedString>,
    on_click: Option<ClickHandler>,
}

impl Button {
    pub fn new(label: impl Into<SharedString>) -> Self {
        let label = label.into();
        Self {
            id: ElementId::Name(label.clone()),
            label,
            kind: ButtonKind::Plain,
            shortcut: None,
            on_click: None,
        }
    }

    pub fn kind(self, kind: ButtonKind) -> Self {
        Self { kind, ..self }
    }

    pub fn shortcut(self, shortcut: impl Into<SharedString>) -> Self {
        Self {
            shortcut: Some(shortcut.into()),
            ..self
        }
    }

    pub fn on_click(self, handler: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static) -> Self {
        Self {
            on_click: Some(Box::new(handler)),
            ..self
        }
    }
}

fn shortcut_hint(shortcut: SharedString, kind: ButtonKind, tokens: &Tokens) -> Div {
    let hint = div()
        .text_size(px(11.))
        .line_height(px(16.))
        .font_weight(FontWeight::MEDIUM)
        .child(shortcut);
    match kind {
        ButtonKind::Primary => hint.opacity(0.65),
        ButtonKind::Plain | ButtonKind::Quiet | ButtonKind::Danger => hint.text_color(tokens.dim),
    }
}

impl RenderOnce for Button {
    fn render(self, _: &mut Window, cx: &mut App) -> impl IntoElement {
        let tokens = cx.tokens();
        let kind = self.kind;
        let button = div()
            .id(self.id)
            .role(Role::Button)
            .aria_label(self.label.clone())
            .h(CONTROL_HEIGHT)
            .px(px(10.))
            .flex()
            .flex_none()
            .items_center()
            .justify_center()
            .gap(px(7.))
            .rounded(CONTROL_RADIUS)
            .border_1()
            .font_weight(FontWeight::MEDIUM);
        let button = match kind {
            ButtonKind::Primary => button
                .bg(tokens.text)
                .border_color(transparent_black())
                .text_color(tokens.background)
                .hover(|style| style.opacity(0.9)),
            ButtonKind::Plain => button
                .border_color(tokens.strong_line)
                .hover(|style| style.bg(tokens.hover)),
            ButtonKind::Quiet => button
                .border_color(transparent_black())
                .text_color(tokens.muted)
                .hover(|style| style.bg(tokens.hover)),
            ButtonKind::Danger => button
                .border_color(tokens.strong_line)
                .text_color(tokens.red)
                .hover(|style| style.bg(tokens.hover)),
        };
        button
            .focus_ring(tokens)
            .child(self.label)
            .when_some(self.shortcut, |button, shortcut| {
                button.child(shortcut_hint(shortcut, kind, tokens))
            })
            .when_some(self.on_click, StatefulInteractiveElement::on_click)
    }
}
