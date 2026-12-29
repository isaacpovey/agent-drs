use rusqlite::params;
use time::OffsetDateTime;

use super::{Records, T3Error, ThreadId, time_text};
use crate::text::{Redactor, clip, last_chars};

/// Messages kept from the start, where the work is described, and from the end.
const FIRST_MESSAGES: usize = 3;
const LAST_MESSAGES: usize = 16;
const MOST_OF_A_MESSAGE: usize = 2_500;
/// A shorter reply, such as "yes", means nothing without what it answers.
const SHORT_REPLY: usize = 600;
const MOST_OF_WHAT_IT_ANSWERS: usize = 900;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Author {
    Human,
    /// Another agent wrote it into the thread. It approves nothing.
    OtherAgent,
    Agent,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Message {
    pub author: Author,
    pub text: String,
}

const MESSAGES: &str = "
    select role, coalesce(payload_json ->> '$.createdBy', 'user'),
           coalesce(payload_json ->> '$.text', '')
    from orchestration_v2_projection_messages
    where thread_id = ?1 and created_at < ?2
    order by created_at";

impl Records {
    /// Without secrets. They have to go before anything is shortened, while they are whole.
    pub fn messages(
        &self,
        thread: &ThreadId,
        (until, redactor): (OffsetDateTime, &Redactor),
    ) -> Result<Vec<Message>, T3Error> {
        let mut query = self.connection.prepare_cached(MESSAGES)?;
        let rows = query.query_map(params![thread, time_text(until)?], |row| {
            let (role, created_by): (String, String) = (row.get(0)?, row.get(1)?);
            Ok(Message {
                author: match (role.as_str(), created_by.as_str()) {
                    ("user", "user") => Author::Human,
                    ("user", _) => Author::OtherAgent,
                    _ => Author::Agent,
                },
                text: redactor.redact(row.get_ref(2)?.as_str()?),
            })
        })?;
        Ok(rows.collect::<Result<_, _>>()?)
    }
}

/// What people asked for in the thread, as the judge gets it.
pub fn conversation(messages: &[Message]) -> String {
    let mut parts: Vec<String> = Vec::new();
    let mut before: Option<&str> = None;
    for message in messages.iter().filter(|message| !message.text.is_empty()) {
        let author = match message.author {
            Author::Agent => {
                before = Some(&message.text);
                continue;
            }
            Author::Human => "HUMAN",
            Author::OtherAgent => "ANOTHER AGENT, not the human",
        };
        if let Some(before) = before.filter(|_| message.text.chars().count() < SHORT_REPLY) {
            let end = last_chars(before, MOST_OF_WHAT_IT_ANSWERS);
            parts.push(format!("<AGENT before this>\n…{end}"));
        }
        let text = clip(&message.text, MOST_OF_A_MESSAGE);
        parts.push(format!("<{author}>\n{text}"));
    }
    let later = parts
        .len()
        .saturating_sub(LAST_MESSAGES)
        .max(FIRST_MESSAGES);
    let (first, last) = (parts.iter().take(FIRST_MESSAGES), parts.iter().skip(later));
    let kept: Vec<&str> = first.chain(last).map(String::as_str).collect();
    kept.join("\n\n")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn message(author: Author, text: &str) -> Message {
        Message {
            author,
            text: text.to_owned(),
        }
    }

    #[test]
    fn a_short_reply_comes_with_what_it_answers() {
        let shown = conversation(&[
            message(Author::Human, "Build the export"),
            message(Author::Agent, "Shall I use a queue?"),
            message(Author::Human, "yes"),
            message(Author::OtherAgent, "Carry on"),
        ]);
        assert_eq!(
            shown,
            "<HUMAN>\nBuild the export\n\n\
             <AGENT before this>\n…Shall I use a queue?\n\n<HUMAN>\nyes\n\n\
             <AGENT before this>\n…Shall I use a queue?\n\n\
             <ANOTHER AGENT, not the human>\nCarry on"
        );
    }

    #[test]
    fn keeps_the_start_and_the_end_of_a_long_conversation() {
        let messages: Vec<_> = (0..40)
            .map(|number| message(Author::Human, &format!("message {number}.")))
            .collect();
        let shown = conversation(&messages);
        assert_eq!(
            shown.matches("<HUMAN>").count(),
            FIRST_MESSAGES + LAST_MESSAGES
        );
        assert!(shown.contains("message 2.") && shown.contains("message 24."));
        assert!(!shown.contains("message 3.") && !shown.contains("message 23."));
    }
}
