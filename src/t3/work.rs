use std::collections::{HashMap, HashSet};

use rusqlite::{Row, named_params};
use time::OffsetDateTime;

use super::{EntryKind, Ordinal, Records, T3Error, ThreadId, parse_time, time_text};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Thread {
    pub id: ThreadId,
    pub title: String,
    pub project: String,
    /// The tool that did the work, such as "Codex".
    pub agent: String,
    /// Set when another thread started this one as a helper.
    pub parent: Option<ThreadId>,
    pub updated_at: OffsetDateTime,
}

/// A thread somebody started, with every helper that worked for it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Piece {
    pub root: Thread,
    pub helpers: Vec<Thread>,
}

impl Piece {
    pub fn threads(&self) -> impl Iterator<Item = &Thread> {
        [&self.root].into_iter().chain(&self.helpers)
    }
}

/// Part of a thread: after one place, up to and including another.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Stretch {
    pub thread: ThreadId,
    pub after: Ordinal,
    pub through: Ordinal,
    pub since: OffsetDateTime,
}

/// Something in a thread that has not been reviewed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Written {
    pub ordinal: Ordinal,
    pub at: OffsetDateTime,
    pub is_finished: bool,
    /// How much of it a reader would get, in bytes.
    pub size: usize,
}

const THREADS: &str = "
    select t.thread_id, t.title, coalesce(p.title, '') as project,
           coalesce(t.payload_json ->> '$.providerInstanceId', '') as provider,
           case t.payload_json ->> '$.lineage.relationshipToParent'
             when 'subagent' then t.payload_json ->> '$.lineage.parentThreadId' end as parent,
           t.updated_at
    from orchestration_v2_projection_threads t
    left join projection_projects p on p.project_id = t.project_id
    where t.deleted_at is null";

/// `octet_length` reads the size from the row's header. `length` would load every row.
const WRITTEN: &str = "
    select ordinal, updated_at, type, octet_length(payload_json) as size,
           status in ('completed', 'failed', 'cancelled', 'interrupted') as is_finished
    from orchestration_v2_projection_turn_items
    where thread_id = :thread and ordinal > :after and updated_at > :since
    order by ordinal";

const RUNNING: &str = "
    select exists (select 1 from orchestration_v2_projection_runs
                   where thread_id = ?1 and status = 'running')";

impl Records {
    pub fn threads(&self) -> Result<Vec<Thread>, T3Error> {
        let mut query = self.connection.prepare_cached(THREADS)?;
        let rows = query.query_map([], |row| {
            Ok((thread(row)?, row.get::<_, String>("updated_at")?))
        })?;
        rows.map(|row| {
            let (thread, updated_at) = row?;
            Ok(Thread {
                updated_at: parse_time(&updated_at)?,
                ..thread
            })
        })
        .collect()
    }

    /// What a reader would get from the thread, and has not had yet.
    pub fn written(
        &self,
        thread: &ThreadId,
        (after, since): (Ordinal, OffsetDateTime),
    ) -> Result<Vec<Written>, T3Error> {
        let mut query = self.connection.prepare_cached(WRITTEN)?;
        let since = time_text(since)?;
        let rows = query.query_map(
            named_params! { ":thread": thread, ":after": after.0, ":since": since },
            |row| {
                Ok((
                    row.get::<_, String>("type")?,
                    row.get::<_, i64>("ordinal")?,
                    row.get::<_, String>("updated_at")?,
                    row.get::<_, bool>("is_finished")?,
                    row.get::<_, usize>("size")?,
                ))
            },
        )?;
        let written = rows.map(|row| {
            let (kind, ordinal, at, is_finished, size) = row?;
            let Some(kind) = EntryKind::named(&kind) else {
                return Ok(None);
            };
            Ok(Some(Written {
                ordinal: Ordinal(ordinal),
                at: parse_time(&at)?,
                is_finished,
                size: size.min(kind.most()),
            }))
        });
        written.filter_map(Result::transpose).collect()
    }

    pub fn is_running(&self, thread: &ThreadId) -> Result<bool, T3Error> {
        let mut query = self.connection.prepare_cached(RUNNING)?;
        Ok(query.query_row([thread], |row| row.get(0))?)
    }
}

/// Without the time, which is parsed outside rusqlite so that its errors stay ours.
fn thread(row: &Row<'_>) -> rusqlite::Result<Thread> {
    let provider: String = row.get("provider")?;
    Ok(Thread {
        id: row.get("thread_id")?,
        title: row.get("title")?,
        project: row.get("project")?,
        agent: agent_name(&provider),
        parent: row.get("parent")?,
        updated_at: OffsetDateTime::UNIX_EPOCH,
    })
}

/// People name their own accounts, such as "work_claude".
fn agent_name(provider: &str) -> String {
    let name = provider.to_lowercase();
    match () {
        () if name.contains("claude") => "Claude Code".to_owned(),
        () if name.contains("codex") => "Codex".to_owned(),
        () => provider.to_owned(),
    }
}

/// Puts every helper with the thread it worked for in the end.
pub fn pieces(threads: Vec<Thread>) -> Vec<Piece> {
    let parents: HashMap<ThreadId, ThreadId> = threads
        .iter()
        .filter_map(|thread| Some((thread.id.clone(), thread.parent.clone()?)))
        .collect();
    let known: HashSet<ThreadId> = threads.iter().map(|thread| thread.id.clone()).collect();
    let root_of = |id: &ThreadId| {
        let mut seen = HashSet::new();
        let mut at = id;
        while let Some(parent) = parents.get(at).filter(|parent| known.contains(*parent)) {
            if !seen.insert(at) {
                break;
            }
            at = parent;
        }
        at.clone()
    };
    let (roots, helpers): (Vec<_>, Vec<_>) = threads
        .into_iter()
        .map(|thread| (root_of(&thread.id), thread))
        .partition(|(root, thread)| *root == thread.id);
    let mut helpers_of: HashMap<ThreadId, Vec<Thread>> = HashMap::new();
    for (root, helper) in helpers {
        helpers_of.entry(root).or_default().push(helper);
    }
    let pieces = roots.into_iter().map(|(id, root)| Piece {
        root,
        helpers: helpers_of.remove(&id).unwrap_or_default(),
    });
    pieces.collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn thread(id: &str, parent: Option<&str>) -> Thread {
        Thread {
            id: ThreadId::new(id),
            title: id.to_owned(),
            project: "shop".to_owned(),
            agent: "Codex".to_owned(),
            parent: parent.map(ThreadId::new),
            updated_at: OffsetDateTime::UNIX_EPOCH,
        }
    }

    #[test]
    fn helpers_of_helpers_belong_to_the_first_thread() {
        let found = pieces(vec![
            thread("root", None),
            thread("helper", Some("root")),
            thread("deeper", Some("helper")),
            thread("orphan", Some("deleted")),
        ]);
        let shape: Vec<_> = found
            .iter()
            .map(|piece| (piece.root.title.as_str(), piece.helpers.len()))
            .collect();
        assert_eq!(shape, [("root", 2), ("orphan", 0)]);
    }
}
