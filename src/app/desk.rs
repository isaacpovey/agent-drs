use std::sync::{Arc, mpsc::Sender};

use agent_drs::{
    model::Codex,
    reviewer::{Nudge, Status},
    store::{
        APPEARANCE, CODEX_CEILING, CUT_OFF, Decision, DecisionId, Filter, IS_REVIEWING, Listed,
        Store, StoreError, USUAL_CODEX_CEILING, USUAL_CUT_OFF, Verdict,
    },
    t3::{SendError, ThreadId, Threads},
};
use gpui::{App, Context};

use super::words::overturn_message;
use crate::ui::Appearance;

/// What the desk needs from outside.
pub struct Parts {
    pub store: Store,
    pub threads: Threads,
    pub codex: Arc<Codex>,
    pub nudges: Sender<Nudge>,
    pub statuses: async_channel::Receiver<Status>,
}

/// The reviews, and everything that can be done with them. Lives as long as the app, also while
/// no window is open.
pub struct Desk {
    store: Store,
    threads: Threads,
    codex: Arc<Codex>,
    nudges: Sender<Nudge>,
    pub status: Status,
    /// What went wrong with the last thing a person did.
    pub problem: Option<String>,
    /// Their messages are on the way to the agent.
    pub sending: Vec<DecisionId>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Choices {
    pub cut_off: u8,
    pub codex_ceiling: u8,
    pub is_reviewing: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Setting {
    CutOff(u8),
    CodexCeiling(u8),
    IsReviewing(bool),
    Appearance(Appearance),
}

impl Desk {
    pub fn new(parts: Parts, cx: &Context<Self>) -> Self {
        let statuses = parts.statuses;
        cx.spawn(async move |desk, cx| {
            while let Ok(status) = statuses.recv().await {
                let shown = desk.update(cx, |desk: &mut Self, cx| desk.say(status, cx));
                // An error means that the app is closing.
                shown.unwrap_or(());
            }
        })
        .detach();
        Self {
            store: parts.store,
            threads: parts.threads,
            codex: parts.codex,
            nudges: parts.nudges,
            status: Status::UpToDate,
            problem: None,
            sending: Vec::new(),
        }
    }

    fn say(&mut self, status: Status, cx: &mut Context<Self>) {
        self.status = status;
        cx.notify();
    }

    pub fn choices(&self) -> Result<Choices, StoreError> {
        let ceiling = self.store.setting(CODEX_CEILING)?;
        Ok(Choices {
            cut_off: self.store.setting(CUT_OFF)?.unwrap_or(USUAL_CUT_OFF),
            codex_ceiling: ceiling.unwrap_or(USUAL_CODEX_CEILING),
            is_reviewing: self.store.setting(IS_REVIEWING)?.unwrap_or(true),
        })
    }

    pub fn choose(&mut self, setting: Setting, cx: &mut Context<Self>) {
        let saved = match setting {
            Setting::CutOff(score) => self.store.set(CUT_OFF, score),
            Setting::IsReviewing(is_on) => self.store.set(IS_REVIEWING, is_on),
            Setting::CodexCeiling(percent) => {
                self.codex.set_ceiling(percent);
                self.store.set(CODEX_CEILING, percent)
            }
            Setting::Appearance(appearance) => {
                appearance.choose(cx);
                self.store.set(APPEARANCE, appearance)
            }
        };
        // An error means that the worker ended, which its last status says.
        self.nudges.send(Nudge::Settings).unwrap_or(());
        self.finish(saved, cx);
    }

    pub fn pieces(&self, filter: &Filter) -> Result<Vec<Listed>, StoreError> {
        self.store.pieces(filter)
    }

    pub fn decisions(
        &self,
        piece: &ThreadId,
        filter: &Filter,
    ) -> Result<Vec<Decision>, StoreError> {
        self.store.decisions(piece, filter)
    }

    pub fn projects(&self, cut_off: u8) -> Result<Vec<(String, usize)>, StoreError> {
        self.store.projects(cut_off)
    }

    pub fn decide(&mut self, (decision, verdict): (DecisionId, Verdict), cx: &mut Context<Self>) {
        let saved = self.store.decide(decision, (verdict, None));
        self.finish(saved, cx);
    }

    pub fn reopen(&mut self, decision: DecisionId, cx: &mut Context<Self>) {
        let saved = self.store.reopen(decision);
        self.finish(saved, cx);
    }

    pub fn uphold_all(&mut self, (piece, cut_off): (&ThreadId, u8), cx: &mut Context<Self>) {
        let saved = self.store.uphold_rest(piece, cut_off);
        self.finish(saved, cx);
    }

    pub fn see_refusal(&mut self, piece: &ThreadId, cx: &mut Context<Self>) {
        let saved = self.store.see_refusal(piece);
        self.finish(saved, cx);
    }

    fn finish(&mut self, saved: Result<(), StoreError>, cx: &mut Context<Self>) {
        self.problem = saved.err().map(|error| error.to_string());
        cx.notify();
    }

    /// Tells the agent first. The decision stays open if the message does not arrive.
    pub fn overturn(
        &mut self,
        (piece, decision, note): (&ThreadId, &Decision, &str),
        cx: &mut Context<Self>,
    ) {
        let id = decision.id;
        self.sending.push(id);
        let note = note.trim().to_owned();
        let message = overturn_message(&decision.finding, &note);
        let (threads, piece) = (self.threads.clone(), piece.clone());
        let sending = cx
            .background_executor()
            .spawn(async move { threads.send(&piece, &message) });
        cx.spawn(async move |desk, cx| {
            let sent = sending.await;
            let shown = desk.update(cx, |desk, cx| desk.sent((id, &note, sent), cx));
            // An error means that the app is closing.
            shown.unwrap_or(());
        })
        .detach();
        cx.notify();
    }

    fn sent(
        &mut self,
        (decision, note, sent): (DecisionId, &str, Result<(), SendError>),
        cx: &mut Context<Self>,
    ) {
        self.sending.retain(|it| *it != decision);
        if let Err(error) = sent {
            // The rest of the thread may have been upheld in the meantime.
            let reopened = self.store.reopen(decision).err();
            let problem = reopened.map_or(error.to_string(), |error| error.to_string());
            self.problem = Some(problem);
            return cx.notify();
        }
        let note = (!note.is_empty()).then_some(note);
        let saved = self.store.decide(decision, (Verdict::Overturned, note));
        if let Err(error) = saved {
            self.problem = Some(error.to_string());
        }
        // An earlier problem stays, as it can be about another message.
        cx.notify();
    }

    pub fn open_thread(&mut self, piece: &ThreadId, cx: &mut Context<Self>) {
        self.problem = self
            .threads
            .open(piece)
            .err()
            .map(|error| error.to_string());
        cx.notify();
    }

    pub fn dismiss_problem(&mut self, cx: &mut App) {
        self.problem = None;
        cx.refresh_windows();
    }
}
