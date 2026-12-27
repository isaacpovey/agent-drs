//! Reads what agents did, and judges which of their decisions a person should see.

mod due;
mod judge;
mod reader;
mod worker;

use std::sync::Arc;

use thiserror::Error;
use time::OffsetDateTime;

pub use due::{Due, MOST_WAITING, QUIET, due, reviews_between};
pub use judge::Material;
pub use worker::{Books, Nudge, Status, Worker, WorkerError, watch};

use crate::{
    model::{AskError, Model, Room},
    store::{Finding, Vendor},
    t3::{self, EntryKind, Piece, Records, Stretch, T3Error},
    text::{Redactor, clip, last_chars},
};

/// Of what the agent wrote to its human. Short messages only say what it is doing.
const SHORT_MESSAGE: usize = 200;
const MOST_OF_A_MESSAGE: usize = 5_000;
const MOST_SAID: usize = 60_000;

#[derive(Debug, Error)]
pub enum ReviewError {
    #[error(transparent)]
    T3(#[from] T3Error),
    #[error(transparent)]
    Ask(#[from] AskError),
}

/// The part of a piece of work to review now.
#[derive(Debug, Clone)]
pub struct Assignment {
    pub piece: Piece,
    pub stretches: Vec<Stretch>,
    pub until: OffsetDateTime,
    /// What was listed from this piece before.
    pub shown: Vec<Finding>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Review {
    pub ticket: Option<String>,
    /// Every decision the reader found, oldest first.
    pub raw: Vec<String>,
    pub findings: Vec<Finding>,
}

pub struct Reviewer {
    pub codex: Arc<dyn Model>,
    pub claude: Arc<dyn Model>,
    pub redactor: Redactor,
}

impl Reviewer {
    pub fn room(&self, vendor: Vendor) -> Result<Room, AskError> {
        self.model(vendor).room()
    }

    fn model(&self, vendor: Vendor) -> &dyn Model {
        match vendor {
            Vendor::Codex => self.codex.as_ref(),
            Vendor::Claude => self.claude.as_ref(),
        }
    }

    pub fn review(
        &self,
        (records, assignment): (&Records, &Assignment),
        vendor: Vendor,
    ) -> Result<Review, ReviewError> {
        let redactor = &self.redactor;
        let Assignment {
            piece,
            stretches,
            until,
            shown,
        } = assignment;
        let mut segments = Vec::new();
        let mut said = Vec::new();
        for stretch in stretches {
            let entries = records.entries(stretch)?;
            segments.extend(t3::segments(&entries, redactor));
            if stretch.thread == piece.root.id {
                let messages = entries.into_iter();
                let messages = messages.filter(|entry| entry.kind == EntryKind::AssistantMessage);
                said.extend(messages.map(|entry| entry.text));
            }
        }
        segments.sort_by_key(|segment| segment.at);
        let messages = records.messages(&piece.root.id, *until)?;
        let tickets = records.tickets(&piece.root, (&messages, *until, redactor))?;
        let model = self.model(vendor);
        let raw = reader::read(&segments, model)?;
        let material = Material {
            tickets: &tickets,
            conversation: t3::conversation(&messages, redactor),
            said: redactor.redact(&said_to_the_human(&said)),
        };
        let findings = judge::judge((&material, &raw, shown), model)?;
        Ok(Review {
            ticket: t3::main_ticket(&piece.root.title, &tickets),
            raw,
            findings,
        })
    }
}

fn said_to_the_human(messages: &[String]) -> String {
    let long = messages
        .iter()
        .filter(|it| it.chars().count() > SHORT_MESSAGE);
    let clipped: Vec<_> = long.map(|it| clip(it, MOST_OF_A_MESSAGE)).collect();
    last_chars(&clipped.join("\n---\n"), MOST_SAID).to_owned()
}
