use std::thread;

use serde::Deserialize;

use crate::{
    model::{AskError, Job, Model, Question},
    t3::Segment,
};

const INSTRUCTIONS: &str = include_str!("prompts/reader.txt");
const SCHEMA: &str = include_str!("prompts/reader.json");

/// Segments read at the same time.
const READERS: usize = 6;

#[derive(Deserialize)]
struct Found {
    decisions: Vec<String>,
}

/// Every decision in the segments, in order.
pub fn read(segments: &[Segment], model: &dyn Model) -> Result<Vec<String>, AskError> {
    let mut found = Vec::new();
    for batch in segments.chunks(READERS) {
        let answers = thread::scope(|scope| {
            let readers: Vec<_> = batch
                .iter()
                .map(|segment| scope.spawn(|| read_one(segment, model)))
                .collect();
            let answers = readers.into_iter().map(|reader| {
                let stopped = |_| Err(AskError::Failed("a reader stopped".to_owned()));
                reader.join().unwrap_or_else(stopped)
            });
            answers.collect::<Result<Vec<_>, _>>()
        })?;
        found.extend(answers.into_iter().flatten());
    }
    Ok(found)
}

fn read_one(segment: &Segment, model: &dyn Model) -> Result<Vec<String>, AskError> {
    let answer = ask(
        model,
        &Question {
            job: Job::Read,
            instructions: INSTRUCTIONS,
            schema: SCHEMA,
            material: &segment.text,
        },
    )?;
    Ok(serde_json::from_str::<Found>(&answer)?.decisions)
}

const ATTEMPTS: usize = 3;

/// Tries again when the connection drops. A block or a limit would only be hit again.
pub fn ask(model: &dyn Model, question: &Question<'_>) -> Result<String, AskError> {
    let mut answer = model.ask(question);
    for _ in 1..ATTEMPTS {
        match answer {
            Err(AskError::Failed(_) | AskError::Process(_)) => answer = model.ask(question),
            Ok(_) | Err(AskError::Blocked | AskError::LimitReached | AskError::Unreadable(_)) => {
                break;
            }
        }
    }
    answer
}
