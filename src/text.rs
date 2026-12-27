//! What is done to text before a model gets it.

use std::borrow::Cow;

use regex::Regex;

/// Keeps the start and the end, which say more than the middle.
pub fn clip(text: &str, most: usize) -> Cow<'_, str> {
    let length = text.chars().count();
    if length <= most {
        return Cow::Borrowed(text);
    }
    let head = most * 7 / 10;
    let tail = most * 3 / 10;
    let head: String = text.chars().take(head).collect();
    Cow::Owned(format!("{head} […] {}", last_chars(text, tail)))
}

pub fn last_chars(text: &str, most: usize) -> &str {
    let start = text.char_indices().rev().take(most).last();
    start.map_or("", |(start, _)| &text[start..])
}

const SECRETS: [(&str, &str); 9] = [
    (r"(?s)-----BEGIN.*?-----END[^\n]*", "<key>"),
    (
        r"\b(sk|rk|pk|ghp|gho|ghs|github_pat|ghu|ghr|xox[abprs]|glpat|vck|fw|hf|npm|lin_api|lin_oauth)[-_][A-Za-z0-9_\-]{12,}",
        "<secret>",
    ),
    (r"\b(AKIA|ASIA)[A-Z0-9]{16}\b", "<secret>"),
    (r"eyJ[A-Za-z0-9_\-]{20,}[A-Za-z0-9_.\-]*", "<jwt>"),
    (r"(?i)(bearer|bot)\s+[A-Za-z0-9_\-.=]{20,}", "${1} <secret>"),
    (
        r#"(?i)(authorization\\*["']?\s*[:=]\s*\\*["']?basic)\s+[A-Za-z0-9+/=]{8,}"#,
        "${1} <secret>",
    ),
    (r"://[^/\s:@]+:[^@\s/]+@", "://<cred>@"),
    (
        r#"(?i)(password|passwd|secret|token|(?:api|access|private|secret)[_-]?key)(\\*["']?\s*[=:]\s*\\*["']?)[^\s"',;$\\]{8,}"#,
        "${1}${2}<secret>",
    ),
    (r"[\w.+-]+@[\w-]+\.[\w.]+", "<email>"),
];

/// Takes credentials and email addresses out.
#[derive(Debug)]
pub struct Redactor {
    rules: Vec<(Regex, &'static str)>,
}

impl Redactor {
    pub fn new() -> Result<Self, regex::Error> {
        let rules = SECRETS.map(|(pattern, stand_in)| Ok((Regex::new(pattern)?, stand_in)));
        Ok(Self {
            rules: rules.into_iter().collect::<Result<_, regex::Error>>()?,
        })
    }

    pub fn redact(&self, text: &str) -> String {
        let start = text.to_owned();
        self.rules.iter().fold(start, |text, (pattern, stand_in)| {
            pattern.replace_all(&text, *stand_in).into_owned()
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keeps_both_ends_of_long_text() {
        assert_eq!(clip("short", 10), "short");
        assert_eq!(clip("0123456789abcdefghij", 10), "0123456 […] hij");
        assert_eq!(clip("éééééééééééé", 10), "ééééééé […] ééé");
    }

    #[test]
    fn takes_secrets_out() {
        let redactor = Redactor::new().unwrap();
        for (text, expected) in [
            ("key sk-abcdefghijklmnop end", "key <secret> end"),
            ("postgres://me:hunter2@db/x", "postgres://<cred>@db/x"),
            ("API_KEY=abcdefgh123", "API_KEY=<secret>"),
            ("ask someone@example.com now", "ask <email> now"),
            (
                "Authorization: Bearer abcdefghijklmnopqrstuvwxyz",
                "Authorization: Bearer <secret>",
            ),
            (
                "AWS_SECRET_ACCESS_KEY=abc/defgh+123",
                "AWS_SECRET_ACCESS_KEY=<secret>",
            ),
            (
                r#"{\"apiKey\": \"abcdefgh123\"}"#,
                r#"{\"apiKey\": \"<secret>\"}"#,
            ),
            ("lin_api_abcdefghijkl1234", "<secret>"),
            (
                "Authorization: Basic dXNlcjpodW50ZXIyMg==",
                "Authorization: Basic <secret>",
            ),
            (
                r#"\"Authorization\":\"Basic dXNlcjpodW50ZXIyMg==\""#,
                r#"\"Authorization\":\"Basic <secret>\""#,
            ),
            ("a basic configuration", "a basic configuration"),
            ("the token bucket is full", "the token bucket is full"),
        ] {
            assert_eq!(redactor.redact(text), expected);
        }
    }
}
