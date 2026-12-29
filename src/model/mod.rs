//! The models that do the reviewing, through the command-line tools a person is signed in to.

mod claude;
mod codex;
mod process;

use std::fmt;

use thiserror::Error;
use time::OffsetDateTime;

pub use claude::Claude;
pub use codex::Codex;
pub use process::{ProcessError, Tools};

/// Part of a limit that is used, from 0 to 100.
#[derive(Debug, Clone, Copy, PartialEq, PartialOrd)]
pub struct Percent(pub f64);

impl fmt::Display for Percent {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{:.0}%", self.0)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Job {
    /// Lists every decision in one segment. Runs most, so it gets the cheapest model.
    Read,
    /// Picks what a person should see.
    Judge,
}

#[derive(Debug, Clone, Copy)]
pub struct Question<'a> {
    pub job: Job,
    pub instructions: &'a str,
    /// The JSON schema of the answer.
    pub schema: &'a str,
    pub material: &'a str,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Room {
    Free,
    /// So much is used that the rest is left for other work.
    Full {
        used: Percent,
        until: OffsetDateTime,
    },
}

#[derive(Debug, Error)]
pub enum AskError {
    #[error("the provider's safety filter refused this work")]
    Blocked,
    #[error("the subscription limit is reached")]
    LimitReached,
    #[error(transparent)]
    Process(#[from] ProcessError),
    #[error("{0}")]
    Failed(String),
    #[error("the answer could not be read")]
    Unreadable(#[from] serde_json::Error),
}

pub trait Model: Send + Sync {
    /// Answers with JSON that matches the schema.
    fn ask(&self, question: &Question<'_>) -> Result<String, AskError>;
    fn room(&self) -> Result<Room, AskError>;
}

/// The tools only say what went wrong in words.
fn failure(message: &str) -> AskError {
    let words = message.to_lowercase();
    let says = |parts: &[&str]| parts.iter().any(|part| words.contains(part));
    match () {
        () if says(&["flagged", "cybersecurity", "usage policy", "safety"]) => AskError::Blocked,
        () if says(&[
            "usage limit",
            "rate limit",
            "hit your limit",
            "limit reached",
        ]) =>
        {
            AskError::LimitReached
        }
        () => AskError::Failed(message.to_owned()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tells_a_block_from_a_limit() {
        for (message, is_block, is_limit) in [
            ("This content was flagged for possible risk", true, false),
            ("Invalid prompt: violating our usage policy", true, false),
            (
                "You've hit your usage limit. Try again at 9:00",
                false,
                true,
            ),
            ("stream disconnected", false, false),
        ] {
            let failure = failure(message);
            assert_eq!(matches!(failure, AskError::Blocked), is_block, "{message}");
            assert_eq!(
                matches!(failure, AskError::LimitReached),
                is_limit,
                "{message}"
            );
        }
    }
}
