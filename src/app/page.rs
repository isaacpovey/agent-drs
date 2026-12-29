use agent_drs::{
    store::{Decision, DecisionId, Filter, Listed, Show, StoreError, Verdict},
    t3::ThreadId,
};
use gpui::{
    App, AppContext, Context, Entity, FocusHandle, InteractiveElement, IntoElement, ParentElement,
    Render, ScrollHandle, StatefulInteractiveElement, Styled, Subscription, Window, div, px,
};
use gpui_component::input::{InputEvent, InputState};
use time::UtcOffset;

use super::{
    actions::{
        CONTEXT, CloseWindow, OpenThread, Overturn, SelectNext, SelectPrevious, UmpiresCall,
        Uphold, UpholdAll,
    },
    desk::Desk,
};
use crate::ui::{ActiveTokens, ErrorState, window_surface};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum View {
    Reviews(Show),
    Settings,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Lower {
    Hidden,
    Shown,
}

/// What fills the window.
pub struct Page {
    pub desk: Entity<Desk>,
    pub offset: UtcOffset,
    pub view: View,
    pub project: Option<String>,
    pub lower: Lower,
    pub cut_off: u8,
    pub projects: Vec<(String, usize)>,
    pub pieces: Vec<Listed>,
    pub piece: Option<ThreadId>,
    /// Of the selected piece, also those below the cut-off.
    pub decisions: Vec<Decision>,
    pub decision: Option<DecisionId>,
    pub note: Entity<InputState>,
    /// The decision that the note is about.
    noted: Option<DecisionId>,
    pub scroll: ScrollHandle,
    pub focus: FocusHandle,
    failure: Option<String>,
    _subscriptions: [Subscription; 2],
}

impl Page {
    pub fn new(
        (desk, offset): (Entity<Desk>, UtcOffset),
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let hint = "Tell the agent what to do instead";
        let note = cx.new(|cx| InputState::new(window, cx).placeholder(hint));
        let subscriptions = [
            cx.observe(&desk, |page, _, cx| page.load(cx)),
            cx.subscribe_in(&note, window, |page, _, event, window, cx| {
                let is_written = !page.note.read(cx).value().trim().is_empty();
                match event {
                    // The field takes this key before the page can.
                    InputEvent::PressEnter {
                        secondary: true, ..
                    } => page.answer(Verdict::Upheld, cx),
                    InputEvent::PressEnter { .. } if is_written => page.overturn(window, cx),
                    InputEvent::PressEnter { .. }
                    | InputEvent::Change
                    | InputEvent::Focus
                    | InputEvent::Blur => {}
                }
            }),
        ];
        let focus = cx.focus_handle();
        focus.focus(window, cx);
        let mut page = Self {
            desk,
            offset,
            view: View::Reviews(Show::Open),
            project: None,
            lower: Lower::Hidden,
            cut_off: 0,
            projects: Vec::new(),
            pieces: Vec::new(),
            piece: None,
            decisions: Vec::new(),
            decision: None,
            note,
            noted: None,
            scroll: ScrollHandle::new(),
            focus,
            failure: None,
            _subscriptions: subscriptions,
        };
        page.load(cx);
        page
    }

    pub fn show(&self) -> Show {
        match self.view {
            View::Reviews(show) => show,
            View::Settings => Show::Open,
        }
    }

    pub fn load(&mut self, cx: &mut Context<Self>) {
        self.failure = self.try_load(cx).err().map(|error| error.to_string());
        if let (Some(_), Some(at)) = (&self.desk.read(cx).problem, self.position()) {
            // The problem takes room from the list.
            self.scroll.scroll_to_item(at);
        }
        cx.notify();
    }

    fn try_load(&mut self, cx: &Context<Self>) -> Result<(), StoreError> {
        let desk = self.desk.read(cx);
        self.cut_off = desk.choices()?.cut_off;
        self.projects = desk.projects(self.cut_off)?;
        let filter = Filter {
            show: self.show(),
            cut_off: self.cut_off,
            project: self.project.clone(),
        };
        let at = self
            .pieces
            .iter()
            .position(|it| Some(&it.root) == self.piece.as_ref());
        self.pieces = match self.view {
            View::Reviews(_) => desk.pieces(&filter)?,
            // The keys must not answer a decision that is not on screen.
            View::Settings => Vec::new(),
        };
        let is_there = self
            .pieces
            .iter()
            .any(|it| Some(&it.root) == self.piece.as_ref());
        if !is_there {
            let next = at.unwrap_or(0).min(self.pieces.len().saturating_sub(1));
            self.piece = self.pieces.get(next).map(|it| it.root.clone());
            self.lower = Lower::Hidden;
        }
        let all = Filter {
            cut_off: 0,
            ..filter
        };
        let before = self.position();
        self.decisions = match &self.piece {
            Some(piece) => by_topic(desk.decisions(piece, &all)?),
            None => Vec::new(),
        };
        if self.position().is_none() {
            let shown = self.shown();
            let next = before.unwrap_or(0).min(shown.len().saturating_sub(1));
            self.decision = shown.get(next).map(|it| it.id);
        }
        Ok(())
    }

    /// The decisions on screen, in order.
    pub fn shown(&self) -> Vec<&Decision> {
        let is_shown = |it: &&Decision| match (self.show(), self.lower) {
            (Show::Open, Lower::Hidden) => it.finding.score >= self.cut_off,
            (Show::Open, Lower::Shown) | (Show::Decided | Show::Everything, _) => true,
        };
        self.decisions.iter().filter(is_shown).collect()
    }

    fn position(&self) -> Option<usize> {
        let mut shown = self.shown().into_iter();
        shown.position(|it| Some(it.id) == self.decision)
    }

    pub fn selected(&self) -> Option<&Decision> {
        let mut shown = self.shown().into_iter();
        shown.find(|it| Some(it.id) == self.decision)
    }

    pub fn go_to(&mut self, view: View, cx: &mut Context<Self>) {
        self.view = view;
        self.start_over(cx);
    }

    pub fn choose_project(&mut self, project: Option<String>, cx: &mut Context<Self>) {
        self.project = project;
        if self.view == View::Settings {
            self.view = View::Reviews(Show::Open);
        }
        self.start_over(cx);
    }

    fn start_over(&mut self, cx: &mut Context<Self>) {
        self.pieces.clear();
        self.piece = None;
        self.select(None, cx);
        self.load(cx);
    }

    pub fn choose_piece(&mut self, piece: ThreadId, cx: &mut Context<Self>) {
        self.piece = Some(piece);
        self.lower = Lower::Hidden;
        self.select(None, cx);
        self.scroll.set_offset(gpui::point(px(0.), px(0.)));
        self.load(cx);
    }

    pub fn select(&mut self, decision: Option<DecisionId>, cx: &mut Context<Self>) {
        self.decision = decision;
        cx.notify();
    }

    fn step(&mut self, by: isize, cx: &mut Context<Self>) {
        let shown = self.shown();
        let next = self.position().unwrap_or(0).saturating_add_signed(by);
        let next = next.min(shown.len().saturating_sub(1));
        let decision = shown.get(next).map(|it| it.id);
        self.scroll.scroll_to_item(next);
        self.select(decision, cx);
    }

    pub fn answer(&mut self, verdict: Verdict, cx: &mut Context<Self>) {
        if let Some(id) = self.waiting(cx).map(|it| it.id) {
            self.desk
                .update(cx, |desk, cx| desk.decide((id, verdict), cx));
        }
    }

    /// The selected decision, if it still needs an answer.
    fn waiting(&self, cx: &App) -> Option<&Decision> {
        let sending = &self.desk.read(cx).sending;
        self.selected()
            .filter(|it| it.verdict.is_none() && !sending.contains(&it.id))
    }

    pub fn overturn(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let (Some(piece), Some(decision)) = (self.piece.clone(), self.waiting(cx).cloned()) else {
            return;
        };
        let note = self.note.read(cx).value();
        self.desk
            .update(cx, |desk, cx| desk.overturn((&piece, &decision, &note), cx));
        self.note
            .update(cx, |note, cx| note.set_value("", window, cx));
        self.focus.focus(window, cx);
    }

    pub fn uphold_all(&mut self, cx: &mut Context<Self>) {
        let (Some(piece), Show::Open) = (self.piece.clone(), self.show()) else {
            return;
        };
        let cut_off = match self.lower {
            Lower::Hidden => self.cut_off,
            Lower::Shown => 0,
        };
        self.desk
            .update(cx, |desk, cx| desk.uphold_all((&piece, cut_off), cx));
    }

    pub fn open_thread(&mut self, cx: &mut Context<Self>) {
        if let Some(piece) = self.piece.clone() {
            self.desk
                .update(cx, |desk, cx| desk.open_thread(&piece, cx));
        }
    }

    /// A note meant for one decision must never be sent about another.
    fn clear_old_note(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.noted != self.decision {
            self.noted = self.decision;
            self.note
                .update(cx, |note, cx| note.set_value("", window, cx));
        }
    }

    fn problem(&self, cx: &Context<Self>) -> Option<impl IntoElement + use<>> {
        let problem = self
            .failure
            .clone()
            .or_else(|| self.desk.read(cx).problem.clone());
        problem.map(|problem| {
            let desk = self.desk.clone();
            div()
                .id("problem")
                .p(px(12.))
                .border_b_1()
                .border_color(cx.tokens().line)
                .on_click(move |_, _, cx| desk.update(cx, |desk, cx| desk.dismiss_problem(cx)))
                .child(ErrorState::new("That did not work", problem))
        })
    }
}

/// Keeps the decisions of one topic together. The topic with the most important one is first.
fn by_topic(decisions: Vec<Decision>) -> Vec<Decision> {
    let mut topics: Vec<String> = Vec::new();
    for decision in &decisions {
        if !topics.contains(&decision.finding.topic) {
            topics.push(decision.finding.topic.clone());
        }
    }
    let mut sorted = decisions;
    sorted.sort_by_key(|it| topics.iter().position(|topic| *topic == it.finding.topic));
    sorted
}

impl Render for Page {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.clear_old_note(window, cx);
        let body = match self.view {
            View::Settings => div().flex_1().min_w_0().child(self.settings(cx)),
            View::Reviews(_) => div()
                .flex_1()
                .min_w_0()
                .h_full()
                .flex()
                .child(self.piece_list(cx))
                .child(self.detail(cx)),
        };
        let main = div()
            .flex_1()
            .min_w_0()
            .h_full()
            .flex()
            .flex_col()
            .children(self.problem(cx))
            .child(body.min_h_0());
        window_surface(cx)
            .track_focus(&self.focus)
            .key_context(CONTEXT)
            .on_action(|_: &CloseWindow, window, _| window.remove_window())
            .on_action(cx.listener(|page, _: &SelectNext, _, cx| page.step(1, cx)))
            .on_action(cx.listener(|page, _: &SelectPrevious, _, cx| page.step(-1, cx)))
            .on_action(cx.listener(|page, _: &Uphold, _, cx| page.answer(Verdict::Upheld, cx)))
            .on_action(cx.listener(|page, _: &UmpiresCall, _, cx| {
                page.answer(Verdict::UmpiresCall, cx);
            }))
            .on_action(cx.listener(|page, _: &UpholdAll, _, cx| page.uphold_all(cx)))
            .on_action(cx.listener(|page, _: &Overturn, window, cx| page.overturn(window, cx)))
            .on_action(cx.listener(|page, _: &OpenThread, _, cx| page.open_thread(cx)))
            .flex()
            .child(self.sidebar(cx))
            .child(main)
    }
}
