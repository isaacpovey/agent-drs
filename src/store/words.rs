//! What is saved as a word.

use rusqlite::{
    ToSql,
    types::{Assign, FromSql, FromSqlError, FromSqlResult, ValueRef},
};
use serde::Deserialize;

macro_rules! words {
    ($(#[$about:meta])* $name:ident { $($(#[$note:meta])* $variant:ident => $word:literal,)* }) => {
        $(#[$about])*
        #[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
        pub enum $name { $($(#[$note])* #[serde(rename = $word)] $variant,)* }

        impl ToSql for $name {
            fn to_sql(&self, assign: Assign<'_>) -> rusqlite::Result<()> {
                match self { $(Self::$variant => $word,)* }.to_sql(assign)
            }
        }

        impl FromSql for $name {
            fn column_result(value: ValueRef<'_>) -> FromSqlResult<Self> {
                match value.as_str()? {
                    $($word => Ok(Self::$variant),)*
                    _ => Err(FromSqlError::InvalidType),
                }
            }
        }
    };
}

words! {
    /// What a decision is about, in the letters the judge uses.
    Kind {
        Design => "A",
        Behaviour => "B",
        LeftOut => "C",
        Method => "D",
        Conclusion => "E",
        LiveAction => "F",
    }
}

words! {
    /// Whether the human chose it.
    Settled {
        Human => "human",
        Partly => "partly",
        No => "no",
    }
}

words! {
    State {
        Asked => "asked",
        Proposed => "proposed",
        Done => "done",
        /// A later decision undid it.
        Replaced => "replaced",
    }
}

words! {
    Verdict {
        Upheld => "upheld",
        Overturned => "overturned",
        /// It should not have been listed.
        UmpiresCall => "umpires_call",
    }
}

words! {
    Vendor {
        Codex => "codex",
        Claude => "claude",
    }
}

words! {
    Outcome {
        Reviewed => "reviewed",
        /// Every provider's safety filter refused the work.
        Refused => "refused",
        /// A person knows that it was refused.
        RefusalSeen => "refusal_seen",
    }
}
