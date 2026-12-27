use std::{
    fs,
    hash::{DefaultHasher, Hash, Hasher},
    io::{BufRead, BufReader, Write},
    path::PathBuf,
    process::Stdio,
    sync::{
        atomic::{AtomicU8, Ordering},
        mpsc,
    },
    thread,
    time::Duration,
};

use serde::Deserialize;
use serde_json::{Value, json};
use time::OffsetDateTime;

use super::{
    AskError, Job, Model, Percent, ProcessError, Question, Room, failure,
    process::{self, Tools},
};

const TOOL: &str = "codex";
const TIME_LIMIT: Duration = Duration::from_secs(400);
const LIMITS_TIME_LIMIT: Duration = Duration::from_secs(20);

/// The reviewer only reads what it is given. Each of these costs tokens on every call.
const SWITCHED_OFF: [&str; 12] = [
    "apps",
    "browser_use",
    "computer_use",
    "hooks",
    "image_generation",
    "memories",
    "multi_agent",
    "plugins",
    "shell_tool",
    "skill_mcp_dependency_install",
    "tool_suggest",
    "unified_exec",
];

/// OpenAI's models, through the Codex command.
pub struct Codex {
    tools: Tools,
    /// How much of the week may be used before reviews wait.
    ceiling: AtomicU8,
}

#[derive(Deserialize)]
struct Event {
    #[serde(rename = "type")]
    kind: String,
    item: Option<Item>,
    error: Option<EventError>,
    message: Option<String>,
}

#[derive(Deserialize)]
struct Item {
    #[serde(rename = "type")]
    kind: String,
    text: Option<String>,
}

#[derive(Deserialize)]
struct EventError {
    message: String,
}

#[derive(Deserialize)]
struct Limits {
    #[serde(rename = "rateLimits")]
    rate_limits: RateLimits,
}

#[derive(Deserialize)]
struct RateLimits {
    primary: Window,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Window {
    used_percent: f64,
    resets_at: i64,
}

impl Codex {
    pub fn new(tools: Tools, ceiling: u8) -> Self {
        Self {
            tools,
            ceiling: AtomicU8::new(ceiling),
        }
    }

    pub fn set_ceiling(&self, percent: u8) {
        self.ceiling.store(percent, Ordering::Relaxed);
    }

    /// Codex takes instructions and schemas from files.
    fn file(&self, (text, extension): (&str, &str)) -> Result<PathBuf, AskError> {
        let mut hasher = DefaultHasher::new();
        text.hash(&mut hasher);
        let name = format!("{:x}.{extension}", hasher.finish());
        let file = self.tools.folder.with_file_name(name);
        let is_there = fs::read_to_string(&file).is_ok_and(|there| there == text);
        if !is_there {
            let written = fs::write(&file, text);
            written.map_err(|error| ProcessError::Broken(TOOL.to_owned(), error))?;
        }
        Ok(file)
    }

    fn limits(&self) -> Result<Window, AskError> {
        let mut command = self.tools.command(TOOL);
        let broken = |error| ProcessError::Broken(TOOL.to_owned(), error);
        let mut server = command
            .arg("app-server")
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .map_err(|error| ProcessError::NotStarted(TOOL.to_owned(), error))?;
        let requests = [
            json!({ "id": 1, "method": "initialize",
                    "params": { "clientInfo": { "name": "agent-drs", "version": env!("CARGO_PKG_VERSION") } } }),
            json!({ "method": "initialized" }),
            json!({ "id": 2, "method": "account/rateLimits/read" }),
        ];
        // The server ends when its input does, so it has to stay open until the answer is here.
        let mut input = server.stdin.take();
        if let Some(input) = &mut input {
            for request in requests {
                writeln!(input, "{request}").map_err(broken)?;
            }
        }
        let (send, answers) = mpsc::channel();
        let output = server.stdout.take();
        thread::spawn(move || {
            let lines = output
                .into_iter()
                .flat_map(|output| BufReader::new(output).lines());
            let answers = lines.map_while(Result::ok).filter_map(|line| {
                let answer: Value = serde_json::from_str(&line).ok()?;
                (answer.get("id") == Some(&json!(2))).then_some(answer)
            });
            // Nobody waits for it once the time is up.
            answers
                .take(1)
                .try_for_each(|answer| send.send(answer))
                .ok()
        });
        let answer = answers.recv_timeout(LIMITS_TIME_LIMIT);
        server.kill().map_err(broken)?;
        server.wait().map_err(broken)?;
        let Ok(mut answer) = answer else {
            return Err(ProcessError::TookTooLong(TOOL.to_owned()).into());
        };
        let limits: Limits = serde_json::from_value(answer["result"].take())?;
        Ok(limits.rate_limits.primary)
    }
}

fn answer(output: &process::Output) -> Result<String, AskError> {
    let events = output.stdout.lines();
    let events: Vec<Event> = events
        .filter_map(|line| serde_json::from_str(line).ok())
        .collect();
    let error = events
        .iter()
        .rev()
        .find_map(|event| match event.kind.as_str() {
            "turn.failed" => event.error.as_ref().map(|error| error.message.clone()),
            "error" => event.message.clone(),
            _ => None,
        });
    let has_failed = events.iter().any(|event| event.kind == "turn.failed");
    let items = events.into_iter().rev().filter_map(|event| event.item);
    let mut said = items.filter(|item| item.kind == "agent_message");
    match said.next().and_then(|item| item.text) {
        Some(text) if !text.is_empty() && !has_failed => Ok(text),
        Some(_) | None => Err(failure(error.as_deref().unwrap_or(output.stderr.trim()))),
    }
}

impl Model for Codex {
    fn ask(&self, question: &Question<'_>) -> Result<String, AskError> {
        let (model, effort) = match question.job {
            Job::Read => ("gpt-6-luna", "low"),
            Job::Judge => ("gpt-6.2-sol", "medium"),
        };
        let instructions = self.file((question.instructions, "md"))?;
        let mut command = self.tools.command(TOOL);
        command
            .args([
                "exec",
                "--ignore-user-config",
                "--ignore-rules",
                "--ephemeral",
            ])
            .args(["--skip-git-repo-check", "--json", "-s", "read-only"])
            .args(["-m", model, "--effort", effort, "--web-search", "disabled"])
            .args(["-c", "project_doc_max_bytes=0", "-c"])
            .arg(format!("model_instructions_file={instructions:?}"))
            .arg("--output-schema")
            .arg(self.file((question.schema, "json"))?);
        for feature in SWITCHED_OFF {
            command.args(["--disable", feature]);
        }
        command.arg("-");
        answer(&process::run(command, (question.material, TIME_LIMIT))?)
    }

    fn room(&self) -> Result<Room, AskError> {
        let week = self.limits()?;
        let until = OffsetDateTime::from_unix_timestamp(week.resets_at);
        let is_full = week.used_percent >= f64::from(self.ceiling.load(Ordering::Relaxed));
        Ok(match until {
            Ok(until) if is_full => Room::Full {
                used: Percent(week.used_percent),
                until,
            },
            Ok(_) | Err(_) => Room::Free,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn output(stdout: &str) -> process::Output {
        process::Output {
            stdout: stdout.to_owned(),
            stderr: String::new(),
        }
    }

    #[test]
    fn takes_the_last_message_as_the_answer() {
        let said = output(
            r#"{"type":"thread.started","thread_id":"1"}
{"type":"item.completed","item":{"id":"0","type":"agent_message","text":"{\"decisions\":[]}"}}
{"type":"turn.completed","usage":{"input_tokens":7694}}"#,
        );
        assert_eq!(answer(&said).unwrap(), r#"{"decisions":[]}"#);
    }

    #[test]
    fn a_flagged_turn_is_a_block() {
        let said = output(
            r#"{"type":"turn.failed","error":{"message":"This content was flagged for possible risk."}}"#,
        );
        assert!(matches!(answer(&said), Err(AskError::Blocked)));
    }

    #[test]
    fn a_turn_that_failed_after_a_message_has_no_answer() {
        let said = output(
            r#"{"type":"item.completed","item":{"id":"0","type":"agent_message","text":"{\"decisions\":[]}"}}
{"type":"turn.failed","error":{"message":"This content was flagged for possible risk."}}"#,
        );
        assert!(matches!(answer(&said), Err(AskError::Blocked)));
    }
}
