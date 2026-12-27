use rusqlite::named_params;
use serde::Deserialize;
use serde_json::Value;
use time::OffsetDateTime;

use super::{Records, Stretch, T3Error, parse_time};
use crate::text::{Redactor, clip};

/// What a reader gets in one go, in characters.
pub const SEGMENT_SIZE: usize = 40_000;
const MOST_OF_AN_ENTRY: usize = 6_000;
const MOST_OF_A_COMMAND: usize = 1_500;

/// Agents could log their own decisions through this tool. The reviewer has to judge the work.
const SELF_REPORT_TOOL: &str = "record_decision";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EntryKind {
    Reasoning,
    Command,
    FileChange,
    AssistantMessage,
    ToolCall,
}

impl EntryKind {
    pub fn named(name: &str) -> Option<Self> {
        match name {
            "reasoning" => Some(Self::Reasoning),
            "command_execution" => Some(Self::Command),
            "file_change" => Some(Self::FileChange),
            "assistant_message" => Some(Self::AssistantMessage),
            "dynamic_tool" => Some(Self::ToolCall),
            _ => None,
        }
    }

    fn name(self) -> &'static str {
        match self {
            Self::Reasoning => "reasoning",
            Self::Command => "command_execution",
            Self::FileChange => "file_change",
            Self::AssistantMessage => "assistant_message",
            Self::ToolCall => "dynamic_tool",
        }
    }

    pub(super) fn most(self) -> usize {
        match self {
            Self::Command => MOST_OF_A_COMMAND,
            Self::Reasoning | Self::FileChange | Self::AssistantMessage | Self::ToolCall => {
                MOST_OF_AN_ENTRY
            }
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Entry {
    pub kind: EntryKind,
    pub turn: Option<String>,
    pub at: OffsetDateTime,
    pub text: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Segment {
    pub at: OffsetDateTime,
    pub text: String,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Payload {
    text: Option<String>,
    input: Option<Value>,
    file_name: Option<String>,
    diff_str: Option<String>,
    tool_name: Option<String>,
}

const ENTRIES: &str = "
    select type, updated_at, payload_json, run_id
    from orchestration_v2_projection_turn_items
    where thread_id = :thread and ordinal > :after and ordinal <= :through and updated_at > :since
    order by ordinal";

impl Records {
    pub fn entries(&self, stretch: &Stretch) -> Result<Vec<Entry>, T3Error> {
        let mut query = self.connection.prepare_cached(ENTRIES)?;
        let rows = query.query_map(
            named_params! {
                ":thread": stretch.thread,
                ":after": stretch.after.0,
                ":through": stretch.through.0,
                ":since": super::time_text(stretch.since)?,
            },
            |row| {
                Ok((
                    row.get::<_, String>(0)?,
                    row.get::<_, String>(1)?,
                    row.get::<_, String>(2)?,
                    row.get::<_, Option<String>>(3)?,
                ))
            },
        )?;
        let entries = rows.map(|row| {
            let (kind, at, payload, turn) = row?;
            let Some(kind) = EntryKind::named(&kind) else {
                return Ok(None);
            };
            let text = entry_text(kind, serde_json::from_str(&payload)?);
            let text = text.filter(|text| !text.trim().is_empty());
            let at = parse_time(&at)?;
            Ok(text.map(|text| Entry {
                kind,
                turn,
                at,
                text,
            }))
        });
        entries.filter_map(Result::transpose).collect()
    }
}

fn entry_text(kind: EntryKind, payload: Payload) -> Option<String> {
    match kind {
        EntryKind::Reasoning | EntryKind::AssistantMessage => payload.text,
        EntryKind::Command => payload.input.map(|input| match input {
            Value::String(command) => command,
            other @ (Value::Null
            | Value::Bool(_)
            | Value::Number(_)
            | Value::Array(_)
            | Value::Object(_)) => other.to_string(),
        }),
        EntryKind::FileChange => {
            let file = payload.file_name.unwrap_or_default();
            Some(format!("{file}\n{}", payload.diff_str.unwrap_or_default()))
        }
        EntryKind::ToolCall => {
            let tool = payload.tool_name.unwrap_or_default();
            let input = payload.input.unwrap_or_default();
            (!tool.contains(SELF_REPORT_TOOL)).then(|| format!("{tool} {input}"))
        }
    }
}

/// Packs the entries of each turn into as few segments as fit, in order. A reader that gets
/// several turns at once finds about half of their decisions.
pub fn segments(entries: &[Entry], redactor: &Redactor) -> Vec<Segment> {
    let turns = entries.chunk_by(|one, next| one.turn == next.turn);
    let redacted = turns.flat_map(pack).map(|(_, segment)| Segment {
        text: redactor.redact(&segment.text),
        ..segment
    });
    redacted.collect()
}

/// Each segment with its size in characters.
fn pack(entries: &[Entry]) -> Vec<(usize, Segment)> {
    let mut packed: Vec<(usize, Segment)> = Vec::new();
    for entry in entries {
        let text = clip(&entry.text, entry.kind.most());
        let text = format!("[{}] {text}\n", entry.kind.name());
        let size = text.chars().count();
        match packed.last_mut() {
            Some((used, segment)) if *used + size <= SEGMENT_SIZE => {
                *used += size;
                segment.text.push_str(&text);
            }
            Some(_) | None => packed.push((size, Segment { at: entry.at, text })),
        }
    }
    packed
}

#[cfg(test)]
mod tests {
    use super::*;

    fn entry(turn: &str, text: String) -> Entry {
        Entry {
            kind: EntryKind::Reasoning,
            turn: Some(turn.to_owned()),
            at: OffsetDateTime::UNIX_EPOCH,
            text,
        }
    }

    #[test]
    fn packs_a_turn_until_a_segment_is_full() {
        let redactor = Redactor::new().unwrap();
        let entries: Vec<_> = (0..14)
            .map(|_| entry("first", "x".repeat(5_900)))
            .chain([entry("second", "x".to_owned())])
            .collect();
        let sizes: Vec<_> = segments(&entries, &redactor)
            .iter()
            .map(|segment| segment.text.matches("[reasoning]").count())
            .collect();
        assert_eq!(sizes, [6, 6, 2, 1]);
    }

    #[test]
    fn leaves_out_what_agents_reported_themselves() {
        let payload = |tool: &str| Payload {
            text: None,
            input: Some(serde_json::json!({ "title": "Add a queue" })),
            file_name: None,
            diff_str: None,
            tool_name: Some(tool.to_owned()),
        };
        let text = |tool| entry_text(EntryKind::ToolCall, payload(tool));
        assert_eq!(text("mcp__decision-log__record_decision"), None);
        assert_eq!(
            text("create_issue").as_deref(),
            Some(r#"create_issue {"title":"Add a queue"}"#)
        );
    }
}
