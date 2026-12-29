use std::fmt::Write;

use serde::Deserialize;

use super::reader::ask;
use crate::{
    model::{AskError, Job, Model, Question},
    store::Finding,
    t3::Ticket,
};

const INSTRUCTIONS: &str = include_str!("prompts/judge.txt");
const SCHEMA: &str = include_str!("prompts/judge.json");

/// Decisions judged at once. With more, the judge starts to skip real ones.
const BATCH: usize = 220;

/// What the judge gets besides the decisions.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Material<'a> {
    pub tickets: &'a [Ticket],
    pub conversation: String,
    /// What the agent told its human.
    pub said: String,
}

#[derive(Deserialize)]
struct Judged {
    items: Vec<Finding>,
}

/// What is worth showing, most important first.
pub fn judge(
    (material, raw, shown): (&Material<'_>, &[String], &[Finding]),
    model: &dyn Model,
) -> Result<Vec<Finding>, AskError> {
    let mut shown = shown.to_vec();
    let before = shown.len();
    let mut batches: Vec<&[String]> = raw.chunks(BATCH).collect();
    if batches.is_empty() && !material.said.is_empty() {
        // The first reader can miss what the agent only says at the end.
        batches.push(&[]);
    }
    let mut batches = batches.into_iter().peekable();
    while let Some(batch) = batches.next() {
        // It may conclude something about any of the decisions, so it goes with the last ones.
        let said = batches.peek().is_none().then_some(material.said.as_str());
        let text = question((material, said), (&shown, batch));
        let answer = ask(
            model,
            &Question {
                job: Job::Judge,
                instructions: INSTRUCTIONS,
                schema: SCHEMA,
                material: &text,
            },
        )?;
        shown.extend(serde_json::from_str::<Judged>(&answer)?.items);
    }
    let mut findings = shown.split_off(before);
    findings.sort_by_key(|finding| std::cmp::Reverse(finding.score));
    Ok(findings)
}

fn question(
    (material, said): (&Material<'_>, Option<&str>),
    (shown, batch): (&[Finding], &[String]),
) -> String {
    let tickets: Vec<&str> = material.tickets.iter().map(|it| it.text.as_str()).collect();
    let ticket = match tickets.is_empty() {
        true => String::new(),
        false => format!(
            "# Ticket, as it stood when the agent first read it\n{}\n\n",
            tickets.join("\n\n")
        ),
    };
    let shown = match shown.is_empty() {
        true => "(nothing yet)".to_owned(),
        false => lines(shown.iter().map(|it| format!("- {}", it.line))),
    };
    let said = said
        .filter(|said| !said.is_empty())
        .map(|said| format!("\n\n# What the agent wrote to the human in this stretch\n{said}"));
    let numbered = batch.iter().enumerate();
    let numbered = match batch.is_empty() {
        true => "(none)".to_owned(),
        false => lines(numbered.map(|(at, it)| format!("{at}. {it}"))),
    };
    let mut text = ticket;
    // Writing to a string cannot fail.
    write!(
        text,
        "# Conversation\n{}\n\n# Already shown from this work\n{shown}{}\n\n\
         # Decisions found by the first reader\n{numbered}",
        material.conversation,
        said.unwrap_or_default(),
    )
    .unwrap_or(());
    text
}

fn lines(lines: impl Iterator<Item = String>) -> String {
    lines.collect::<Vec<_>>().join("\n")
}

#[cfg(test)]
mod tests {
    use std::sync::Mutex;

    use super::*;
    use crate::model::Room;

    /// Lists one decision for each question, and keeps what it was asked.
    #[derive(Default)]
    struct Fake(Mutex<Vec<String>>);

    impl Model for Fake {
        fn ask(&self, question: &Question<'_>) -> Result<String, AskError> {
            let mut asked = self.0.lock().unwrap();
            asked.push(question.material.to_owned());
            let number = asked.len();
            Ok(format!(
                r#"{{"items":[{{"ids":[0],"line":"Choice {number}","detail":"d","topic":"t",
                    "kind":"A","settled":"no","state":"done","score":{}}}]}}"#,
                70 + number
            ))
        }

        fn room(&self) -> Result<Room, AskError> {
            Ok(Room::Free)
        }
    }

    #[test]
    fn later_batches_know_what_was_listed() {
        let model = Fake::default();
        let raw: Vec<_> = (0..BATCH + 1).map(|it| format!("decision {it}")).collect();
        let material = Material {
            tickets: &[],
            conversation: "<HUMAN>\nBuild it".to_owned(),
            said: "It is built.".to_owned(),
        };
        let found = judge((&material, &raw, &[]), &model).unwrap();
        let listed: Vec<_> = found.iter().map(|it| it.line.as_str()).collect();
        assert_eq!(listed, ["Choice 2", "Choice 1"]);
        let asked = model.0.lock().unwrap();
        assert!(asked[0].contains("(nothing yet)") && !asked[0].contains("It is built."));
        assert!(asked[1].contains("- Choice 1") && asked[1].contains("It is built."));
        assert!(asked[1].ends_with("0. decision 220"));
    }

    #[test]
    fn asks_about_what_the_agent_said_when_the_reader_found_nothing() {
        for (said, asked) in [("", 0), ("The cause is a slow disk.", 1)] {
            let model = Fake::default();
            let material = Material {
                tickets: &[],
                conversation: String::new(),
                said: said.to_owned(),
            };
            judge((&material, &[], &[]), &model).unwrap();
            assert_eq!(model.0.lock().unwrap().len(), asked);
        }
    }
}
