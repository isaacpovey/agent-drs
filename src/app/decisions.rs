use agent_drs::store::{Decision, Listed, Outcome, Show};
use gpui::{
    AnyElement, Context, Div, FontWeight, InteractiveElement, IntoElement, ParentElement,
    StatefulInteractiveElement, Styled, accesskit::Role, div, prelude::FluentBuilder, px,
};

use super::{
    page::{Lower, Page},
    sidebar::drag_area,
    words,
};
use crate::ui::{ActiveTokens, Button, ButtonKind, EmptyState, Pill, Tone, on_press, title};

/// From here the judge means "stop them now".
const URGENT: u8 = 85;

impl Page {
    pub fn detail(&self, cx: &Context<Self>) -> AnyElement {
        let piece = self.piece.as_ref();
        let piece = self.pieces.iter().find(|it| Some(&it.root) == piece);
        let Some(piece) = piece else {
            let empty = match self.show() {
                Show::Open => EmptyState::new(
                    "Nothing to review",
                    "Decisions agents make without asking you show up here once their work goes quiet.",
                ),
                Show::Decided | Show::Everything => EmptyState::title_only("Nothing here yet"),
            };
            return div().flex_1().child(empty).into_any_element();
        };
        let refusal = (piece.outcome == Outcome::Refused).then(|| self.refusal(piece, cx));
        div()
            .flex_1()
            .min_w_0()
            .h_full()
            .flex()
            .flex_col()
            .child(self.header(piece, cx))
            .children(refusal)
            .child(self.decision_list(cx))
            .children(self.answers(cx))
            .into_any_element()
    }

    fn header(&self, piece: &Listed, cx: &Context<Self>) -> Div {
        let tokens = cx.tokens();
        let open = self.shown().len();
        let uphold_all = (self.show() == Show::Open && open > 1).then(|| {
            Button::new(format!("Uphold all {open}"))
                .shortcut("⇧⌘↵")
                .on_click(cx.listener(|page, _, _, cx| page.uphold_all(cx)))
        });
        let place = [
            piece.ticket.as_deref(),
            Some(&piece.project),
            Some(&piece.agent),
        ];
        let place: Vec<_> = place
            .into_iter()
            .flatten()
            .filter(|it| !it.is_empty())
            .collect();
        div()
            .flex_none()
            .px(px(24.))
            .pt(px(16.))
            .pb(px(14.))
            .flex()
            .items_start()
            .gap(px(8.))
            .border_b_1()
            .border_color(tokens.line)
            .child(
                drag_area()
                    .flex_1()
                    .min_w_0()
                    .child(title(piece.title.clone()).line_clamp(2))
                    .child(div().text_color(tokens.muted).child(place.join(" · "))),
            )
            .child(
                Button::new("Open thread")
                    .kind(ButtonKind::Quiet)
                    .shortcut("⌘O")
                    .on_click(cx.listener(|page, _, _, cx| page.open_thread(cx))),
            )
            .children(uphold_all)
    }

    fn refusal(&self, piece: &Listed, cx: &Context<Self>) -> Div {
        let tokens = cx.tokens();
        let root = piece.root.clone();
        let desk = self.desk.clone();
        div()
            .flex_none()
            .px(px(24.))
            .py(px(12.))
            .flex()
            .items_center()
            .gap(px(12.))
            .bg(tokens.amber_background)
            .child(div().flex_1().min_w_0().child(
                "Codex and Claude both refused to read some of the work here. Look through the thread yourself.",
            ))
            .child(Button::new("Got it").on_click(move |_, _, cx| {
                desk.update(cx, |desk, cx| desk.see_refusal(&root, cx));
            }))
    }

    fn decision_list(&self, cx: &Context<Self>) -> impl IntoElement + use<> {
        let shown = self.shown();
        let topics = shown.iter().map(|it| Some(it.finding.topic.as_str()));
        let before = [None].into_iter().chain(topics);
        let rows = shown.iter().zip(before).map(|(decision, before)| {
            let topic = decision.finding.topic.as_str();
            let heading = (before != Some(topic)).then(|| {
                div()
                    .px(px(24.))
                    .pt(px(18.))
                    .pb(px(4.))
                    .text_size(px(12.))
                    .text_color(cx.tokens().dim)
                    .child(topic.to_owned())
            });
            div()
                .children(heading)
                .child(self.decision_row(decision, cx))
        });
        let rows: Vec<_> = rows.collect();
        div()
            .id("decisions")
            .role(Role::ListBox)
            .aria_label("Decisions")
            .flex_1()
            .min_h_0()
            .pb(px(12.))
            .overflow_y_scroll()
            .track_scroll(&self.scroll)
            .children(rows)
            .children(self.lower_link(cx))
    }

    fn decision_row(&self, decision: &Decision, cx: &Context<Self>) -> impl IntoElement + use<> {
        let tokens = cx.tokens();
        let finding = &decision.finding;
        let is_selected = self.decision == Some(decision.id);
        let id = decision.id;
        let mark = match finding.score >= URGENT && decision.verdict.is_none() {
            true => tokens.red,
            false => tokens.strong_line,
        };
        let row = div()
            .id(("decision", id.number()))
            .role(Role::ListBoxOption)
            .aria_selected(is_selected)
            .aria_label(format!("{}. {}", finding.line, finding.detail))
            .mx(px(12.))
            .px(px(12.))
            .py(px(7.))
            .flex()
            .gap(px(10.))
            .rounded(px(7.))
            .child(
                div()
                    .mt(px(7.))
                    .size(px(6.))
                    .flex_none()
                    .rounded_full()
                    .bg(mark),
            )
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .child(
                        div()
                            .font_weight(FontWeight::MEDIUM)
                            .child(finding.line.clone()),
                    )
                    .when(is_selected, |text| text.child(more(decision, cx))),
            );
        let row = match is_selected {
            true => row.bg(tokens.selected),
            false => row.hover(|style| style.bg(tokens.hover)),
        };
        on_press(
            row,
            cx.listener(move |page, _: &(), _, cx| page.select(Some(id), cx)),
        )
    }

    fn lower_link(&self, cx: &Context<Self>) -> Option<Div> {
        if self.show() != Show::Open {
            return None;
        }
        let scores = self.decisions.iter().map(|it| it.finding.score);
        let lower = scores.filter(|score| *score < self.cut_off).count();
        let (label, next) = match self.lower {
            _ if lower == 0 => return None,
            Lower::Hidden => {
                let words = ("smaller decision", "smaller decisions");
                (
                    format!("Show {}", words::counted(lower, words)),
                    Lower::Shown,
                )
            }
            Lower::Shown => ("Hide smaller decisions".to_owned(), Lower::Hidden),
        };
        let link = Button::new(label)
            .kind(ButtonKind::Quiet)
            .on_click(cx.listener(move |page, _, _, cx| {
                page.lower = next;
                page.load(cx);
            }));
        Some(div().px(px(14.)).pt(px(12.)).flex().child(link))
    }
}

/// What only the selected decision says.
fn more(decision: &Decision, cx: &Context<Page>) -> Div {
    let finding = &decision.finding;
    let kind = words::kind(finding.kind);
    let kind = Pill::new(kind).tone(match finding.kind {
        agent_drs::store::Kind::LiveAction => Tone::Warning,
        agent_drs::store::Kind::Design
        | agent_drs::store::Kind::Behaviour
        | agent_drs::store::Kind::LeftOut
        | agent_drs::store::Kind::Method
        | agent_drs::store::Kind::Conclusion => Tone::Neutral,
    });
    let standing = words::standing(finding).map(Pill::new);
    let verdict = decision.verdict.map(|verdict| {
        let (words, tone) = words::verdict(verdict);
        Pill::new(words).tone(tone)
    });
    let note = decision.note.clone().map(|note| {
        div()
            .text_color(cx.tokens().muted)
            .child(format!("You said: {note}"))
    });
    div()
        .mt(px(4.))
        .flex()
        .flex_col()
        .gap(px(8.))
        .child(
            div()
                .text_color(cx.tokens().muted)
                .child(finding.detail.clone()),
        )
        .children(note)
        .child(
            div()
                .flex()
                .flex_wrap()
                .gap(px(6.))
                .children(verdict)
                .child(kind)
                .children(standing),
        )
}
