use std::{collections::BTreeSet, sync::LazyLock};

use regex::Regex;
use rusqlite::params;
use serde_json::Value;
use time::OffsetDateTime;

use super::{Author, Message, Records, T3Error, Thread, time_text};
use crate::text::{Redactor, clip};

const MOST_OF_A_TICKET: usize = 7_000;
const MOST_TICKETS: usize = 2;
/// People name the ticket early or not at all.
const FIRST_MESSAGES: usize = 3;
/// An answer this short is an error or an empty result.
const LEAST_OF_A_TICKET: usize = 300;

/// A ticket as it stood when the agent first read it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Ticket {
    pub id: String,
    pub text: String,
}

const TICKET_READS: &str = "
    select payload_json ->> '$.toolName', payload_json -> '$.input',
           coalesce(payload_json ->> '$.output.content', payload_json ->> '$.output', '')
    from orchestration_v2_projection_turn_items
    where thread_id = ?1 and type = 'dynamic_tool' and updated_at < ?2
      and (payload_json ->> '$.toolName' like '%RetrieveEntities'
           or payload_json ->> '$.toolName' like '%get\\_issue' escape '\\')
    order by ordinal";

fn ids(text: &str) -> BTreeSet<String> {
    static ID: LazyLock<Option<Regex>> = LazyLock::new(|| Regex::new(r"\b[A-Z]{2,5}-\d+\b").ok());
    let found = ID.iter().flat_map(|id| id.find_iter(text));
    found.map(|id| id.as_str().to_owned()).collect()
}

/// The one the work is for. Messages often name others too.
pub fn main_ticket(title: &str, tickets: &[Ticket]) -> Option<String> {
    let named = ids(title);
    let main = tickets.iter().find(|ticket| match named.is_empty() {
        true => true,
        false => named.contains(&ticket.id),
    });
    main.map(|ticket| ticket.id.clone())
}

impl Records {
    /// The tickets that the thread's title or first messages name, if the agent read them.
    pub fn tickets(
        &self,
        thread: &Thread,
        (messages, until, redactor): (&[Message], OffsetDateTime, &Redactor),
    ) -> Result<Vec<Ticket>, T3Error> {
        let asked = messages.iter().filter(|it| it.author != Author::Agent);
        let asked = asked.take(FIRST_MESSAGES).flat_map(|it| ids(&it.text));
        let mut named: BTreeSet<String> = ids(&thread.title).into_iter().chain(asked).collect();
        let mut query = self.connection.prepare_cached(TICKET_READS)?;
        let mut rows = query.query(params![thread.id, time_text(until)?])?;
        let mut tickets = Vec::new();
        while let Some(row) = rows.next()? {
            let input: Option<String> = row.get(1)?;
            let output: String = row.get(2)?;
            if output.chars().count() <= LEAST_OF_A_TICKET || !output.contains("description") {
                continue;
            }
            let read = format!("{} {}", input.unwrap_or_default(), clip(&output, 400));
            let Some(id) = ids(&read).into_iter().find(|id| named.contains(id)) else {
                continue;
            };
            named.remove(&id);
            let text = redactor.redact(&readable(&output));
            let text = text.chars().take(MOST_OF_A_TICKET).collect();
            tickets.push(Ticket { id, text });
            if tickets.len() == MOST_TICKETS {
                break;
            }
        }
        Ok(tickets)
    }
}

/// Tools answer with JSON inside JSON, which costs a model tokens and hides the line breaks.
fn readable(output: &str) -> String {
    let inner = match serde_json::from_str::<Value>(output) {
        Ok(Value::Array(blocks)) => blocks
            .iter()
            .filter_map(|block| block.get("text")?.as_str())
            .collect::<Vec<_>>()
            .join("\n"),
        Ok(_) | Err(_) => output.to_owned(),
    };
    inner.replace("\\n", "\n").replace('\\', "")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finds_ticket_ids() {
        let found = ids("Pick up SHOP-12 and AB-3, not v1-2 or shop-9");
        assert_eq!(found.into_iter().collect::<Vec<_>>(), ["AB-3", "SHOP-12"]);
    }

    #[test]
    fn prefers_the_ticket_in_the_title() {
        let tickets = ["SHOP-1", "SHOP-2"].map(|id| Ticket {
            id: id.to_owned(),
            text: String::new(),
        });
        for (title, expected) in [
            ("SHOP-2 - Export orders", Some("SHOP-2")),
            ("Export orders", Some("SHOP-1")),
            ("SHOP-3 - Export orders", None),
        ] {
            assert_eq!(main_ticket(title, &tickets).as_deref(), expected);
        }
    }

    #[test]
    fn unwraps_what_the_tool_answered() {
        let output = r#"[{"type":"text","text":"{\"description\":\"One\\nTwo\"}"}]"#;
        assert_eq!(readable(output), "{\"description\":\"One\nTwo\"}");
    }
}
