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
            answers.collect::<Vec<_>>()
        });
        for answer in blocked_first(answers) {
            found.extend(answer?);
        }
    }
    Ok(found)
}

type Answer = Result<Vec<String>, AskError>;

/// Other errors are tried again with the same provider, which must not happen after a block.
fn blocked_first(answers: Vec<Answer>) -> Vec<Answer> {
    let is_blocked = |answer: &Answer| matches!(answer, Err(AskError::Blocked));
    match answers.iter().any(is_blocked) {
        true => vec![Err(AskError::Blocked)],
        false => answers,
    }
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

#[cfg(test)]
mod tests {
    use time::OffsetDateTime;

    use super::*;
    use crate::model::Room;

    struct Fake;

    impl Model for Fake {
        fn ask(&self, question: &Question<'_>) -> Result<String, AskError> {
            match question.material {
                "refused" => Err(AskError::Blocked),
                "offline" => Err(AskError::Failed("no connection".to_owned())),
                text => Ok(format!(r#"{{"decisions":["{text}"]}}"#)),
            }
        }

        fn room(&self) -> Result<Room, AskError> {
            Ok(Room::Free)
        }
    }

    fn read_all(texts: &[&str]) -> Result<Vec<String>, AskError> {
        let segments = texts.iter().map(|text| Segment {
            at: OffsetDateTime::UNIX_EPOCH,
            text: (*text).to_owned(),
        });
        read(&segments.collect::<Vec<_>>(), &Fake)
    }

    #[test]
    fn keeps_the_order() {
        let texts = ["1", "2", "3", "4", "5", "6", "7"];
        assert_eq!(read_all(&texts).unwrap(), texts);
    }

    #[test]
    fn a_block_counts_more_than_another_error() {
        let read = read_all(&["offline", "refused", "fine"]);
        assert!(matches!(read, Err(AskError::Blocked)));
    }
}
