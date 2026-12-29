use std::{
    sync::{Mutex, PoisonError},
    time::Duration,
};

use serde::Deserialize;
use serde_json::Value;
use time::OffsetDateTime;

use super::{
    AskError, Job, Model, Percent, Question, Room, failure,
    process::{self, Tools},
};

const TOOL: &str = "claude";
const TIME_LIMIT: Duration = Duration::from_secs(600);

/// Other agents run on the same limits, and stop when these run out.
const MOST_OF_FIVE_HOURS: Percent = Percent(70.);
const MOST_OF_THE_WEEK: Percent = Percent(85.);

/// Anthropic's models, through the Claude Code command.
pub struct Claude {
    tools: Tools,
    /// Only told along with an answer, so there is nothing to go by before the first question.
    limits: Mutex<Option<Limits>>,
}

#[derive(Debug, Clone, Copy, Deserialize)]
struct Limits {
    five_hour: Window,
    seven_day: Window,
}

#[derive(Debug, Clone, Copy, Deserialize)]
struct Window {
    /// From 0 to 1.
    utilization: f64,
    #[serde(rename = "resetsAt")]
    resets_at: i64,
}

#[derive(Deserialize)]
struct Event {
    #[serde(rename = "type")]
    kind: String,
    rate_limit_info: Option<RateLimitInfo>,
    structured_output: Option<Value>,
    result: Option<String>,
    stop_reason: Option<String>,
}

#[derive(Deserialize)]
struct RateLimitInfo {
    #[serde(rename = "unifiedWindows")]
    windows: Option<Limits>,
}

impl Window {
    fn full(self, (ceiling, now): (Percent, OffsetDateTime)) -> Option<Room> {
        let used = Percent(self.utilization * 100.);
        let until = OffsetDateTime::from_unix_timestamp(self.resets_at).ok()?;
        (used >= ceiling && until > now).then_some(Room::Full { used, until })
    }
}

impl Limits {
    fn room(self, now: OffsetDateTime) -> Room {
        let week = self.seven_day.full((MOST_OF_THE_WEEK, now));
        let full = week.or_else(|| self.five_hour.full((MOST_OF_FIVE_HOURS, now)));
        full.unwrap_or(Room::Free)
    }
}

impl Claude {
    pub fn new(tools: Tools) -> Self {
        Self {
            tools,
            limits: Mutex::new(None),
        }
    }

    fn remember(&self, limits: Limits) {
        let mut known = self.limits.lock().unwrap_or_else(PoisonError::into_inner);
        *known = Some(limits);
    }
}

fn events(output: &process::Output) -> impl Iterator<Item = Event> {
    let lines = output.stdout.lines();
    lines.filter_map(|line| serde_json::from_str(line).ok())
}

fn answer(output: &process::Output) -> Result<String, AskError> {
    let Some(end) = events(output).find(|event| event.kind == "result") else {
        return Err(failure(output.stderr.trim()));
    };
    match (end.structured_output, end.stop_reason.as_deref()) {
        (Some(answer), _) => Ok(answer.to_string()),
        (None, Some("refusal")) => Err(AskError::Blocked),
        (None, _) => Err(failure(&end.result.unwrap_or_default())),
    }
}

impl Model for Claude {
    fn ask(&self, question: &Question<'_>) -> Result<String, AskError> {
        let model = match question.job {
            Job::Read => "claude-haiku-5-5",
            Job::Judge => "claude-opus-5-6",
        };
        let mut command = self.tools.command(TOOL);
        command
            .args(["-p", "--model", model, "--system-prompt"])
            .arg(question.instructions)
            .args([
                "--tools",
                "",
                "--strict-mcp-config",
                "--setting-sources",
                "",
            ])
            .args(["--no-session-persistence", "--verbose"])
            .args(["--output-format", "stream-json", "--json-schema"])
            .arg(question.schema);
        let output = process::run(command, (question.material, TIME_LIMIT))?;
        let limits = events(&output).filter_map(|event| event.rate_limit_info?.windows);
        if let Some(limits) = limits.last() {
            self.remember(limits);
        }
        answer(&output)
    }

    fn room(&self) -> Result<Room, AskError> {
        let known = *self.limits.lock().unwrap_or_else(PoisonError::into_inner);
        let now = OffsetDateTime::now_utc();
        Ok(known.map_or(Room::Free, |limits| limits.room(now)))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn waits_for_the_limit_that_is_nearly_used() {
        let now = OffsetDateTime::from_unix_timestamp(1_000).unwrap();
        let limits = |five_hour, seven_day| Limits {
            five_hour: Window {
                utilization: five_hour,
                resets_at: 2_000,
            },
            seven_day: Window {
                utilization: seven_day,
                resets_at: 9_000,
            },
        };
        let until = |room| match room {
            Room::Free => None,
            Room::Full { until, .. } => Some(until.unix_timestamp()),
        };
        assert_eq!(until(limits(0.2, 0.5).room(now)), None);
        assert_eq!(until(limits(0.7, 0.5).room(now)), Some(2_000));
        assert_eq!(until(limits(0.9, 0.88).room(now)), Some(9_000));
        let later = OffsetDateTime::from_unix_timestamp(3_000).unwrap();
        assert_eq!(until(limits(0.9, 0.5).room(later)), None);
    }

    #[test]
    fn reads_the_answer_and_a_refusal() {
        let output = |line: &str| process::Output {
            stdout: line.to_owned(),
            stderr: String::new(),
        };
        let said = output(r#"{"type":"result","structured_output":{"decisions":["a"]}}"#);
        assert_eq!(answer(&said).unwrap(), r#"{"decisions":["a"]}"#);
        let refused = output(r#"{"type":"result","result":"","stop_reason":"refusal"}"#);
        assert!(matches!(answer(&refused), Err(AskError::Blocked)));
    }
}
