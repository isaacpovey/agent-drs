use agent_drs::store::{Listed, Outcome, Show};
use gpui::{
    App, Context, Div, FontWeight, InteractiveElement, IntoElement, ParentElement, Pixels,
    StatefulInteractiveElement, Styled, accesskit::Role, div, px,
};
use time::OffsetDateTime;

use super::{page::Page, sidebar::drag_area, words};
use crate::ui::{ActiveTokens, on_press, title};

const WIDTH: Pixels = px(300.);

impl Page {
    fn heading(&self) -> &'static str {
        match self.show() {
            Show::Open => "Reviews",
            Show::Decided => "Decided",
            Show::Everything => "Everything",
        }
    }

    pub fn piece_list(&self, cx: &Context<Self>) -> impl IntoElement + use<> {
        let tokens = cx.tokens();
        let rows: Vec<_> = self
            .pieces
            .iter()
            .map(|it| self.piece_row(it, cx))
            .collect();
        let nothing = rows.is_empty().then(|| {
            let words = match self.show() {
                Show::Open => "Nothing to review",
                Show::Decided => "Nothing decided yet",
                Show::Everything => "Nothing reviewed yet",
            };
            div().px(px(20.)).text_color(tokens.muted).child(words)
        });
        div()
            .w(WIDTH)
            .h_full()
            .flex_none()
            .flex()
            .flex_col()
            .border_r_1()
            .border_color(tokens.line)
            .child(drag_area().child(title(self.heading()).px(px(20.)).pt(px(16.)).pb(px(12.))))
            .child(
                div()
                    .id("pieces")
                    .role(Role::ListBox)
                    .aria_label(self.heading())
                    .flex_1()
                    .min_h_0()
                    .overflow_y_scroll()
                    .children(rows)
                    .children(nothing),
            )
    }

    fn piece_row(&self, piece: &Listed, cx: &Context<Self>) -> impl IntoElement + use<> {
        let tokens = cx.tokens();
        let is_selected = self.piece.as_ref() == Some(&piece.root);
        let root = piece.root.clone();
        let place = piece.ticket.as_deref().unwrap_or(&piece.project);
        let count = match piece.outcome {
            Outcome::Refused => "Not reviewed".to_owned(),
            Outcome::Reviewed | Outcome::RefusalSeen => piece.decisions.to_string(),
        };
        let when = words::when(piece.at, (OffsetDateTime::now_utc(), self.offset));
        let row = div()
            .id(gpui::SharedString::from(piece.root.as_str().to_owned()))
            .role(Role::ListBoxOption)
            .aria_selected(is_selected)
            .aria_label(format!("{}. {place}. {count}", piece.title))
            .px(px(20.))
            .py(px(11.))
            .border_t_1()
            .border_color(tokens.line)
            .child(name_and_count((&piece.title, count), cx))
            .child(place_and_time(
                (format!("{place} · {}", piece.agent), when),
                cx,
            ));
        let row = match is_selected {
            true => row.bg(tokens.selected),
            false => row.hover(|style| style.bg(tokens.hover)),
        };
        on_press(
            row,
            cx.listener(move |page, _: &(), _, cx| page.choose_piece(root.clone(), cx)),
        )
    }
}

fn name_and_count((name, count): (&str, String), cx: &App) -> Div {
    div()
        .flex()
        .gap(px(10.))
        .child(
            div()
                .flex_1()
                .min_w_0()
                .line_clamp(2)
                .font_weight(FontWeight::MEDIUM)
                .child(name.to_owned()),
        )
        .child(div().flex_none().text_color(cx.tokens().dim).child(count))
}

fn place_and_time((place, when): (String, String), cx: &App) -> Div {
    div()
        .mt(px(3.))
        .flex()
        .gap(px(8.))
        .text_size(px(12.))
        .text_color(cx.tokens().dim)
        .child(div().flex_1().min_w_0().truncate().child(place))
        .child(div().flex_none().child(when))
}
