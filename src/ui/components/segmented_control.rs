use std::rc::Rc;

use gpui::{
    App, ElementId, InteractiveElement, IntoElement, ParentElement, RenderOnce, SharedString,
    StatefulInteractiveElement, Styled, Window,
    accesskit::{Role, Toggled},
    div,
    prelude::FluentBuilder,
    px,
};

use crate::ui::{focus::FocusRing, tokens::ActiveTokens};

type SelectHandler<T> = Rc<dyn Fn(&T, &mut Window, &mut App)>;

/// One choice out of a few, all visible at once.
#[derive(IntoElement)]
pub struct SegmentedControl<T: PartialEq + 'static> {
    id: ElementId,
    selected: T,
    segments: Vec<(T, SharedString)>,
    on_select: Option<SelectHandler<T>>,
}

impl<T: PartialEq + 'static> SegmentedControl<T> {
    pub fn new(id: impl Into<ElementId>, selected: T) -> Self {
        Self {
            id: id.into(),
            selected,
            segments: Vec::new(),
            on_select: None,
        }
    }

    pub fn segment(mut self, value: T, label: impl Into<SharedString>) -> Self {
        self.segments.push((value, label.into()));
        self
    }

    pub fn on_select(self, handler: impl Fn(&T, &mut Window, &mut App) + 'static) -> Self {
        Self {
            on_select: Some(Rc::new(handler)),
            ..self
        }
    }
}

impl<T: PartialEq + 'static> RenderOnce for SegmentedControl<T> {
    fn render(self, _: &mut Window, cx: &mut App) -> impl IntoElement {
        let tokens = cx.tokens();
        let (selected, on_select) = (self.selected, self.on_select);
        let segments = self.segments.into_iter().enumerate();
        let buttons = segments.map(|(index, (value, label))| {
            let is_selected = value == selected;
            div()
                .id(index)
                .role(Role::RadioButton)
                .aria_label(label.clone())
                .aria_toggled(Toggled::from(is_selected))
                .h(px(22.))
                .px(px(10.))
                .flex()
                .items_center()
                .rounded(px(5.))
                .border_1()
                .border_color(gpui::transparent_black())
                .when(is_selected, |button| {
                    button.bg(tokens.selected).text_color(tokens.text)
                })
                .focus_ring(tokens)
                .child(label)
                .when_some(on_select.clone(), |button, on_select| {
                    button.on_click(move |_, window, cx| on_select(&value, window, cx))
                })
        });
        div()
            .id(self.id)
            .role(Role::RadioGroup)
            .flex()
            .flex_none()
            .gap(px(1.))
            .p(px(2.))
            .border_1()
            .border_color(tokens.strong_line)
            .rounded(px(7.))
            .text_size(px(12.))
            .text_color(tokens.muted)
            .children(buttons)
    }
}
