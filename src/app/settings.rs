use agent_drs::store::{USUAL_CODEX_CEILING, USUAL_CUT_OFF};
use gpui::{AnyElement, Context, Div, IntoElement, ParentElement, Styled, div, px};

use super::{
    desk::{Choices, Setting},
    page::Page,
    sidebar::drag_area,
};
use crate::ui::{ActiveTokens, Appearance, ErrorState, SegmentedControl, title};

/// Only what the judge would stop somebody for.
const FEWEST: u8 = 85;
const MOST: u8 = 50;

impl Page {
    fn choice<T: PartialEq + Copy + 'static>(
        &self,
        control: SegmentedControl<T>,
        setting: fn(T) -> Setting,
    ) -> SegmentedControl<T> {
        let desk = self.desk.clone();
        control.on_select(move |value, _, cx| {
            desk.update(cx, |desk, cx| desk.choose(setting(*value), cx));
        })
    }

    pub fn settings(&self, cx: &Context<Self>) -> Div {
        match self.desk.read(cx).choices() {
            Ok(choices) => div()
                .size_full()
                .child(drag_area().child(title("Settings").px(px(24.)).pt(px(16.)).pb(px(12.))))
                .children(self.setting_rows(choices, cx)),
            Err(error) => {
                let state = ErrorState::new("The settings could not be read", error.to_string());
                div().p(px(24.)).child(state)
            }
        }
    }

    fn setting_rows(&self, choices: Choices, cx: &Context<Self>) -> [Div; 4] {
        let is_reviewing = SegmentedControl::new("reviewing", choices.is_reviewing)
            .segment(true, "On")
            .segment(false, "Off");
        let cut_off = SegmentedControl::new("cut-off", choices.cut_off)
            .segment(FEWEST, "Fewest")
            .segment(USUAL_CUT_OFF, "Usual")
            .segment(MOST, "More");
        let ceiling = SegmentedControl::new("ceiling", choices.codex_ceiling)
            .segment(50, "50%")
            .segment(75, "75%")
            .segment(USUAL_CODEX_CEILING, "90%");
        let appearance = SegmentedControl::new("appearance", Appearance::current(cx))
            .segment(Appearance::System, "System")
            .segment(Appearance::Light, "Light")
            .segment(Appearance::Dark, "Dark");
        [
            (
                "Review new work",
                Some("Reads each thread in T3 Code once it goes quiet."),
                self.choice(is_reviewing, Setting::IsReviewing)
                    .into_any_element(),
            ),
            (
                "Decisions to list",
                Some("The rest stay one click away in each thread."),
                self.choice(cut_off, Setting::CutOff).into_any_element(),
            ),
            (
                "Wait when Codex is used up to",
                Some("Of your weekly limit. The rest is left for your agents."),
                self.choice(ceiling, Setting::CodexCeiling)
                    .into_any_element(),
            ),
            (
                "Appearance",
                None,
                self.choice(appearance, Setting::Appearance)
                    .into_any_element(),
            ),
        ]
        .map(|row| setting_row(row, cx))
    }
}

fn setting_row(
    (name, about, control): (&'static str, Option<&'static str>, AnyElement),
    cx: &Context<Page>,
) -> Div {
    let tokens = cx.tokens();
    div()
        .mx(px(24.))
        .py(px(14.))
        .max_w(px(640.))
        .flex()
        .items_center()
        .gap(px(24.))
        .border_t_1()
        .border_color(tokens.line)
        .child(
            div()
                .flex_1()
                .min_w_0()
                .child(name)
                .children(about.map(|about| div().text_color(tokens.muted).child(about))),
        )
        .child(control)
}
