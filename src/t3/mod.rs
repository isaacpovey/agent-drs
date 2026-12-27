//! What T3 Code keeps about threads. Only ever read: T3 owns the file.

mod conversation;
mod message;
mod ticket;
mod transcript;
mod work;

use std::{
    fmt,
    path::{Path, PathBuf},
    time::Duration,
};

use rusqlite::{
    Connection, OpenFlags, ToSql,
    types::{Assign, FromSql, FromSqlResult, ValueRef},
};
use thiserror::Error;
use time::{OffsetDateTime, format_description::well_known::Rfc3339};

pub use conversation::{Author, Message, conversation};
pub use message::{SendError, Threads};
pub use ticket::{Ticket, main_ticket};
pub use transcript::{Entry, EntryKind, SEGMENT_SIZE, Segment, segments};
pub use work::{Piece, Stretch, Thread, Written, pieces};

#[derive(Debug, Error)]
pub enum T3Error {
    #[error("T3 Code's records could not be read")]
    Records(#[from] rusqlite::Error),
    #[error("T3 Code wrote a record this version does not understand")]
    Payload(#[from] serde_json::Error),
    #[error("T3 Code wrote a time this version does not understand")]
    Time(#[from] time::error::Parse),
    #[error("a time could not be written")]
    Format(#[from] time::error::Format),
}

#[derive(Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct ThreadId(String);

impl ThreadId {
    pub fn new(id: impl Into<String>) -> Self {
        Self(id.into())
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl fmt::Display for ThreadId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl ToSql for ThreadId {
    fn to_sql(&self, assign: Assign<'_>) -> rusqlite::Result<()> {
        self.0.to_sql(assign)
    }
}

impl FromSql for ThreadId {
    fn column_result(value: ValueRef<'_>) -> FromSqlResult<Self> {
        String::column_result(value).map(Self)
    }
}

/// Where something is in its thread.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub struct Ordinal(pub i64);

/// The folder T3 Code keeps its data in.
#[derive(Debug, Clone)]
pub struct T3Folder(PathBuf);

impl T3Folder {
    pub fn in_home(home: &Path) -> Self {
        Self(home.join(".t3/userdata"))
    }

    pub fn path(&self) -> &Path {
        &self.0
    }

    pub fn environment_id(&self) -> PathBuf {
        self.0.join("environment-id")
    }

    pub fn records(&self) -> Result<Records, T3Error> {
        Records::open(&self.0.join("statev2.sqlite"))
    }
}

pub struct Records {
    connection: Connection,
}

impl Records {
    pub fn open(file: &Path) -> Result<Self, T3Error> {
        let connection = Connection::open_with_flags(file, OpenFlags::SQLITE_OPEN_READ_ONLY)?;
        connection.busy_timeout(Duration::from_secs(5))?;
        Ok(Self { connection })
    }
}

pub fn parse_time(text: &str) -> Result<OffsetDateTime, T3Error> {
    Ok(OffsetDateTime::parse(text, &Rfc3339)?)
}

/// The way T3 writes it, so that times compare as text.
pub fn time_text(time: OffsetDateTime) -> Result<String, T3Error> {
    let whole = time.to_offset(time::UtcOffset::UTC);
    let format = time::macros::format_description!(
        "[year]-[month]-[day]T[hour]:[minute]:[second].[subsecond digits:3]Z"
    );
    Ok(whole.format(&format)?)
}
