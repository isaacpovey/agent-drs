use agent_drs::store::Show;
use gpui::{
    Context, Div, FontWeight, InteractiveElement, IntoElement, MouseButton, ParentElement, Pixels,
    SharedString, Stateful, StatefulInteractiveElement, Styled, accesskit::Role, div,
    prelude::FluentBuilder, px,
};

use super::{
    page::{Page, View},
    words,
};
use crate::ui::{ActiveTokens, CONTROL_HEIGHT, CONTROL_RADIUS, FocusRing, Icon, IconName};

const WIDTH: Pixels = px(208.);
/// Room for the close, minimise and zoom buttons.
const TITLE_BAR_HEIGHT: Pixels = px(44.);

/// Moves the window, as the title bar it replaces would.
pub fn drag_area() -> Div {
    div().on_mouse_down(MouseButton::Left, |event, window, _| {
        match event.click_count {
            2 => window.titlebar_double_click(),
            _ => window.start_window_move(),
        }
    })
}

struct Entry {
    icon: IconName,
    label: SharedString,
    count: usize,
    is_selected: bool,
}

impl Page {
    fn entry(&self, entry: Entry, cx: &Context<Self>) -> Stateful<Div> {
        let tokens = cx.tokens();
        let row = div()
            .id(entry.label.clone())
            .role(Role::Button)
            .aria_label(entry.label.clone())
            .h(CONTROL_HEIGHT)
            .px(px(8.))
            .flex()
            .flex_none()
            .items_center()
            .gap(px(8.))
            .rounded(CONTROL_RADIUS)
            .border_1()
            .border_color(gpui::transparent_black())
            .focus_ring(tokens)
            .child(Icon::from(entry.icon).size(px(14.)))
            .child(div().flex_1().min_w_0().truncate().child(entry.label))
            .when(entry.count > 0, |row| {
                row.child(
                    div()
                        .text_size(px(11.5))
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(tokens.dim)
                        .child(entry.count.to_string()),
                )
            });
        match entry.is_selected {
            true => row.bg(tokens.selected).text_color(tokens.text),
            false => row
                .text_color(tokens.muted)
                .hover(|style| style.bg(tokens.hover)),
        }
    }

    fn view_entry(
        &self,
        (view, icon, label): (View, IconName, &'static str),
        cx: &Context<Self>,
    ) -> Stateful<Div> {
        let count = match view {
            View::Reviews(Show::Open) => self.projects.iter().map(|(_, open)| open).sum(),
            View::Reviews(Show::Decided | Show::Everything) | View::Settings => 0,
        };
        let entry = Entry {
            icon,
            label: label.into(),
            count,
            is_selected: self.view == view,
        };
        self.entry(entry, cx)
            .on_click(cx.listener(move |page, _, _, cx| page.go_to(view, cx)))
    }

    fn project_entry(
        &self,
        (project, open): &(String, usize),
        cx: &Context<Self>,
    ) -> Stateful<Div> {
        let is_selected = self.project.as_ref() == Some(project);
        let entry = Entry {
            icon: IconName::Folder,
            label: project.clone().into(),
            count: *open,
            is_selected,
        };
        // Choosing it again shows every project.
        let next = (!is_selected).then(|| project.clone());
        self.entry(entry, cx)
            .on_click(cx.listener(move |page, _, _, cx| page.choose_project(next.clone(), cx)))
    }

    fn project_list(&self, cx: &Context<Self>) -> Stateful<Div> {
        let heading = div()
            .px(px(8.))
            .pt(px(18.))
            .pb(px(6.))
            .text_size(px(12.))
            .text_color(cx.tokens().dim)
            .child("Projects");
        let projects = self.projects.iter().map(|it| self.project_entry(it, cx));
        div()
            .id("projects")
            .flex_1()
            .min_h_0()
            .overflow_y_scroll()
            .child(heading)
            .children(projects)
    }

    pub fn sidebar(&self, cx: &Context<Self>) -> impl IntoElement + use<> {
        let tokens = cx.tokens();
        let views = [
            (View::Reviews(Show::Open), IconName::Inbox, "Reviews"),
            (View::Reviews(Show::Decided), IconName::Check, "Decided"),
            (View::Reviews(Show::Everything), IconName::Eye, "Everything"),
        ];
        let status = words::status(&self.desk.read(cx).status, self.offset);
        div()
            .w(WIDTH)
            .h_full()
            .flex_none()
            .flex()
            .flex_col()
            .bg(tokens.sidebar)
            .border_r_1()
            .border_color(tokens.line)
            .child(drag_area().h(TITLE_BAR_HEIGHT).flex_none())
            .child(
                div()
                    .flex_1()
                    .min_h_0()
                    .px(px(8.))
                    .flex()
                    .flex_col()
                    .gap(px(1.))
                    .children(views.map(|view| self.view_entry(view, cx)))
                    .children((self.projects.len() > 1).then(|| self.project_list(cx))),
            )
            .child(
                div()
                    .px(px(16.))
                    .pb(px(8.))
                    .text_size(px(12.))
                    .line_height(px(17.))
                    .text_color(tokens.dim)
                    .child(status),
            )
            .child(
                div()
                    .px(px(8.))
                    .pb(px(10.))
                    .child(self.view_entry((View::Settings, IconName::Settings, "Settings"), cx)),
            )
    }
}
