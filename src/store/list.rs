use rusqlite::{Row, named_params, params};
use time::OffsetDateTime;

use super::{Finding, Outcome, Store, StoreError, Verdict};
use crate::t3::ThreadId;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct DecisionId(u32);

impl DecisionId {
    pub fn number(self) -> u32 {
        self.0
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Show {
    /// Waits for an answer, and scores at least the cut-off.
    Open,
    Decided,
    Everything,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Filter {
    pub show: Show,
    pub cut_off: u8,
    pub project: Option<String>,
}

/// A piece of work in the list.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Listed {
    pub root: ThreadId,
    pub title: String,
    pub project: String,
    pub agent: String,
    pub ticket: Option<String>,
    pub at: OffsetDateTime,
    pub decisions: usize,
    /// A refusal counts more than later reviews, most of all while nobody has seen it.
    pub outcome: Outcome,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Decision {
    pub id: DecisionId,
    pub at: OffsetDateTime,
    pub finding: Finding,
    pub verdict: Option<Verdict>,
    pub note: Option<String>,
}

/// What a person asked for themselves, or what was undone, only shows under "Everything".
macro_rules! shown {
    () => {
        "case :show
           when 'open' then d.verdict is null and d.score >= :cut_off
             and d.settled <> 'human' and d.state <> 'replaced'
           when 'decided' then d.verdict is not null
           else true end"
    };
}

const PIECES: &str = concat!(
    "select p.root, p.title, p.project, p.agent, p.ticket, max(r.at) as at,
       (select count(*) from decisions d where d.piece = p.root and ",
    shown!(),
    ") as decisions,
       (select outcome from reviews where piece = p.root
        order by outcome = 'reviewed', outcome = 'refusal_seen' limit 1) as standing
     from pieces p join reviews r on r.piece = p.root
     where :project is null or p.project = :project
     group by p.root
     having decisions > 0 or (:show <> 'decided' and standing = 'refused')
       or (:show = 'everything' and standing = 'refusal_seen')
     order by at desc"
);

const DECISIONS: &str = concat!(
    "select d.* from decisions d where d.piece = :piece and ",
    shown!(),
    " order by d.score desc, d.id"
);

/// Open decisions of each project.
const PROJECTS: &str = "
    select p.project, count(d.id) from pieces p
    left join decisions d on d.piece = p.root and d.verdict is null and d.score >= ?1
      and d.settled <> 'human' and d.state <> 'replaced'
    group by p.project order by p.project";

impl Show {
    fn word(self) -> &'static str {
        match self {
            Self::Open => "open",
            Self::Decided => "decided",
            Self::Everything => "everything",
        }
    }
}

fn time(row: &Row<'_>) -> rusqlite::Result<OffsetDateTime> {
    let at: i64 = row.get("at")?;
    let out_of_range = |_| rusqlite::Error::IntegralValueOutOfRange(0, at);
    OffsetDateTime::from_unix_timestamp(at).map_err(out_of_range)
}

impl Store {
    pub fn pieces(&self, filter: &Filter) -> Result<Vec<Listed>, StoreError> {
        let mut query = self.connection.prepare_cached(PIECES)?;
        let rows = query.query_map(
            named_params! {
                ":show": filter.show.word(),
                ":cut_off": filter.cut_off,
                ":project": filter.project,
            },
            |row| {
                Ok(Listed {
                    root: row.get("root")?,
                    title: row.get("title")?,
                    project: row.get("project")?,
                    agent: row.get("agent")?,
                    ticket: row.get("ticket")?,
                    at: time(row)?,
                    decisions: row.get("decisions")?,
                    outcome: row.get("standing")?,
                })
            },
        )?;
        Ok(rows.collect::<Result<_, _>>()?)
    }

    pub fn decisions(
        &self,
        piece: &ThreadId,
        filter: &Filter,
    ) -> Result<Vec<Decision>, StoreError> {
        let mut query = self.connection.prepare_cached(DECISIONS)?;
        let rows = query.query_map(
            named_params! {
                ":piece": piece,
                ":show": filter.show.word(),
                ":cut_off": filter.cut_off,
            },
            |row| {
                Ok(Decision {
                    id: DecisionId(row.get("id")?),
                    at: time(row)?,
                    finding: Finding {
                        line: row.get("line")?,
                        detail: row.get("detail")?,
                        topic: row.get("topic")?,
                        kind: row.get("kind")?,
                        settled: row.get("settled")?,
                        state: row.get("state")?,
                        score: row.get("score")?,
                    },
                    verdict: row.get("verdict")?,
                    note: row.get("note")?,
                })
            },
        )?;
        Ok(rows.collect::<Result<_, _>>()?)
    }

    /// Every project with work that was reviewed, and how many decisions are open in it.
    pub fn projects(&self, cut_off: u8) -> Result<Vec<(String, usize)>, StoreError> {
        let mut query = self.connection.prepare_cached(PROJECTS)?;
        let rows = query.query_map([cut_off], |row| Ok((row.get(0)?, row.get(1)?)))?;
        Ok(rows.collect::<Result<_, _>>()?)
    }

    pub fn decide(
        &self,
        decision: DecisionId,
        (verdict, note): (Verdict, Option<&str>),
    ) -> Result<(), StoreError> {
        let now = OffsetDateTime::now_utc().unix_timestamp();
        self.connection.execute(
            "update decisions set verdict = ?2, note = ?3, decided_at = ?4 where id = ?1",
            params![decision.0, verdict, note, now],
        )?;
        Ok(())
    }

    pub fn reopen(&self, decision: DecisionId) -> Result<(), StoreError> {
        self.connection.execute(
            "update decisions set verdict = null, note = null, decided_at = null where id = ?1",
            [decision.0],
        )?;
        Ok(())
    }

    /// Takes work that nobody could review off the list.
    pub fn see_refusal(&self, piece: &ThreadId) -> Result<(), StoreError> {
        self.connection.execute(
            "update reviews set outcome = ?2 where piece = ?1 and outcome = ?3",
            params![piece, Outcome::RefusalSeen, Outcome::Refused],
        )?;
        Ok(())
    }

    /// Upholds what is still open in a piece of work, at or above the cut-off.
    pub fn uphold_rest(&self, piece: &ThreadId, cut_off: u8) -> Result<(), StoreError> {
        let now = OffsetDateTime::now_utc().unix_timestamp();
        self.connection.execute(
            "update decisions set verdict = ?3, decided_at = ?4
             where piece = ?1 and score >= ?2 and verdict is null
               and settled <> 'human' and state <> 'replaced'",
            params![piece, cut_off, Verdict::Upheld, now],
        )?;
        Ok(())
    }
}
