//! Reviews and what the person said about them, in one SQLite file.

mod list;
#[cfg(test)]
mod tests;
mod words;

use std::{path::Path, time::Duration};

use rusqlite::{Connection, OptionalExtension, ToSql, named_params, params, types::FromSql};
use serde::Deserialize;
use thiserror::Error;
use time::OffsetDateTime;

pub use list::{Decision, DecisionId, Filter, Listed, Show};
pub use words::{Kind, Outcome, Settled, State, Vendor, Verdict};

use crate::{
    reviewer::Review,
    t3::{Ordinal, Piece, Stretch, ThreadId},
};

#[derive(Debug, Error)]
pub enum StoreError {
    #[error("the reviews could not be read or saved")]
    Database(#[from] rusqlite::Error),
    #[error("the folder for the reviews could not be made")]
    Folder(#[from] std::io::Error),
}

/// A decision the judge listed.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct Finding {
    pub line: String,
    pub detail: String,
    pub topic: String,
    pub kind: Kind,
    pub settled: Settled,
    pub state: State,
    pub score: u8,
}

/// How a review of some stretches ended.
pub struct Ended<'a> {
    pub piece: &'a Piece,
    pub stretches: &'a [Stretch],
    pub at: OffsetDateTime,
    pub vendor: Vendor,
    /// Nothing when no provider would read the work.
    pub review: Option<&'a Review>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SettingKey(&'static str);

/// Decisions with a lower score are one click away.
pub const CUT_OFF: SettingKey = SettingKey("cut_off");
/// Percent of the weekly Codex limit at which reviews wait.
pub const CODEX_CEILING: SettingKey = SettingKey("codex_ceiling");
pub const IS_REVIEWING: SettingKey = SettingKey("is_reviewing");
pub const APPEARANCE: SettingKey = SettingKey("appearance");
/// Unix time. Work from before it is never reviewed.
const REVIEW_FROM: SettingKey = SettingKey("review_from");

pub const USUAL_CUT_OFF: u8 = 70;
pub const USUAL_CODEX_CEILING: u8 = 90;

pub struct Store {
    connection: Connection,
}

const SCHEMA: &str = include_str!("schema.sql");

impl Store {
    pub fn open(file: &Path) -> Result<Self, StoreError> {
        if let Some(folder) = file.parent() {
            std::fs::create_dir_all(folder)?;
        }
        let connection = Connection::open(file)?;
        connection.busy_timeout(Duration::from_secs(5))?;
        connection.pragma_update(None, "journal_mode", "wal")?;
        connection.pragma_update(None, "foreign_keys", true)?;
        connection.execute_batch(SCHEMA)?;
        Ok(Self { connection })
    }

    pub fn setting<T: FromSql>(&self, key: SettingKey) -> Result<Option<T>, StoreError> {
        let query = "select value from settings where key = ?1";
        let found = self.connection.query_row(query, [key.0], |row| row.get(0));
        Ok(found.optional()?)
    }

    pub fn set<T: ToSql>(&self, key: SettingKey, value: T) -> Result<(), StoreError> {
        self.connection.execute(
            "insert into settings (key, value) values (?1, ?2)
             on conflict (key) do update set value = excluded.value",
            params![key.0, value],
        )?;
        Ok(())
    }

    /// When reviewing started. The first call decides it.
    pub fn review_from(&self, first: OffsetDateTime) -> Result<OffsetDateTime, StoreError> {
        let known: Option<i64> = self.setting(REVIEW_FROM)?;
        let known = known.and_then(|at| OffsetDateTime::from_unix_timestamp(at).ok());
        match known {
            Some(from) => Ok(from),
            None => {
                self.set(REVIEW_FROM, first.unix_timestamp())?;
                Ok(first)
            }
        }
    }

    /// How far the thread was reviewed.
    pub fn reviewed(&self, thread: &ThreadId) -> Result<Ordinal, StoreError> {
        let query = "select through from progress where thread = ?1";
        let mut query = self.connection.prepare_cached(query)?;
        let found = query.query_row([thread], |row| row.get(0)).optional()?;
        Ok(Ordinal(found.unwrap_or(-1)))
    }

    /// Who reviews the piece of work.
    pub fn vendor(&self, piece: &ThreadId) -> Result<Vendor, StoreError> {
        let query = "select vendor from pieces where root = ?1";
        let found = self.connection.query_row(query, [piece], |row| row.get(0));
        Ok(found.optional()?.unwrap_or(Vendor::Codex))
    }

    /// Codex would refuse the same work again.
    pub fn send_to(&self, vendor: Vendor, piece: &Piece) -> Result<(), StoreError> {
        save_piece(&self.connection, piece)?;
        let query = "update pieces set vendor = ?2 where root = ?1";
        self.connection
            .execute(query, params![piece.root.id, vendor])?;
        Ok(())
    }

    /// Everything listed from the piece of work before.
    pub fn findings(&self, piece: &ThreadId) -> Result<Vec<Finding>, StoreError> {
        let mut query = self.connection.prepare_cached(
            "select line, detail, topic, kind, settled, state, score
             from decisions where piece = ?1 order by id",
        )?;
        let rows = query.query_map([piece], |row| {
            Ok(Finding {
                line: row.get(0)?,
                detail: row.get(1)?,
                topic: row.get(2)?,
                kind: row.get(3)?,
                settled: row.get(4)?,
                state: row.get(5)?,
                score: row.get(6)?,
            })
        })?;
        Ok(rows.collect::<Result<_, _>>()?)
    }

    /// Saves the findings and how far the threads are reviewed together, so that nothing is
    /// listed twice or skipped.
    pub fn finish(&mut self, ended: &Ended<'_>) -> Result<(), StoreError> {
        let Ended {
            piece,
            stretches,
            at,
            vendor,
            review,
        } = ended;
        let outcome = match review {
            Some(_) => Outcome::Reviewed,
            None => Outcome::Refused,
        };
        let at = at.unix_timestamp();
        let work = self.connection.transaction()?;
        save_piece(&work, piece)?;
        work.execute(
            "insert into reviews (piece, at, vendor, outcome) values (?1, ?2, ?3, ?4)",
            params![piece.root.id, at, vendor, outcome],
        )?;
        let id = work.last_insert_rowid();
        if let Some(review) = review {
            let ticket = "update pieces set ticket = coalesce(?2, ticket) where root = ?1";
            work.execute(ticket, params![piece.root.id, review.ticket])?;
            save_findings(&work, (piece, id, at), review)?;
        }
        for stretch in *stretches {
            work.execute(
                "insert into progress (thread, through) values (?1, ?2)
                 on conflict (thread) do update set through = max(through, excluded.through)",
                params![stretch.thread, stretch.through.0],
            )?;
        }
        Ok(work.commit()?)
    }
}

/// Titles change while the work goes on.
fn save_piece(connection: &Connection, piece: &Piece) -> Result<(), StoreError> {
    connection.execute(
        "insert into pieces (root, title, project, agent) values (?1, ?2, ?3, ?4)
         on conflict (root) do update
         set title = excluded.title, project = excluded.project, agent = excluded.agent",
        params![
            piece.root.id,
            piece.root.title,
            piece.root.project,
            piece.root.agent
        ],
    )?;
    Ok(())
}

fn save_findings(
    connection: &Connection,
    (piece, review_id, at): (&Piece, i64, i64),
    review: &Review,
) -> Result<(), StoreError> {
    let raw = "insert into raw_decisions (review, text) values (?1, ?2)";
    let mut raw = connection.prepare_cached(raw)?;
    for text in &review.raw {
        raw.execute(params![review_id, text])?;
    }
    let mut decision = connection.prepare_cached(
        "insert into decisions
           (review, piece, at, line, detail, topic, kind, settled, state, score)
         values (:review, :piece, :at, :line, :detail, :topic, :kind, :settled, :state, :score)",
    )?;
    for finding in &review.findings {
        decision.execute(named_params! {
            ":review": review_id,
            ":piece": piece.root.id,
            ":at": at,
            ":line": finding.line,
            ":detail": finding.detail,
            ":topic": finding.topic,
            ":kind": finding.kind,
            ":settled": finding.settled,
            ":state": finding.state,
            ":score": finding.score,
        })?;
    }
    Ok(())
}
