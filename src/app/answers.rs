use agent_drs::store::Verdict;
use gpui::{Context, Div, ParentElement, Styled, div, px};
use gpui_component::input::Input;

use super::page::Page;
use crate::ui::{ActiveTokens, Button, ButtonKind, CONTROL_HEIGHT, CONTROL_RADIUS};

impl Page {
    /// What can be done with the selected decision.
    pub fn answers(&self, cx: &Context<Self>) -> Option<Div> {
        let decision = self.selected()?;
        let id = decision.id;
        let tokens = cx.tokens();
        let bar = div()
            .flex_none()
            .px(px(24.))
            .py(px(12.))
            .flex()
            .flex_wrap()
            .items_center()
            .gap(px(8.))
            .border_t_1()
            .border_color(tokens.line);
        if self.desk.read(cx).sending.contains(&id) {
            return Some(bar.child(div().text_color(tokens.muted).child("Telling the agent…")));
        }
        if decision.verdict.is_some() {
            let desk = self.desk.clone();
            let reopen = Button::new("Reopen")
                .on_click(move |_, _, cx| desk.update(cx, |desk, cx| desk.reopen(id, cx)));
            return Some(bar.child(reopen));
        }
        let note = Input::new(&self.note)
            .aria_label("Tell the agent what to do instead")
            .h(CONTROL_HEIGHT)
            .px(px(10.))
            .rounded(CONTROL_RADIUS)
            .bg(tokens.background);
        Some(
            bar.child(
                Button::new("Overturn")
                    .kind(ButtonKind::Danger)
                    .shortcut("⌘⌫")
                    .on_click(cx.listener(|page, _, window, cx| page.overturn(window, cx))),
            )
            .child(div().flex_1().min_w(px(180.)).child(note))
            .child(
                Button::new("Umpire’s call")
                    .shortcut("⌘U")
                    .on_click(cx.listener(|page, _, _, cx| page.answer(Verdict::UmpiresCall, cx))),
            )
            .child(
                Button::new("Uphold")
                    .kind(ButtonKind::Primary)
                    .shortcut("⌘↵")
                    .on_click(cx.listener(|page, _, _, cx| page.answer(Verdict::Upheld, cx))),
            ),
        )
    }
}
