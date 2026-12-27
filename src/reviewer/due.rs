use std::time::Duration;

use time::OffsetDateTime;

use crate::t3::Written;

/// Each review repeats the conversation, so one per turn would cost several times as much.
pub const QUIET: Duration = Duration::from_mins(10);
/// About what one call to the judge can take. Agents that never pause are reviewed this often.
pub const MOST_WAITING: usize = 1_200_000;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Due {
    Nothing,
    At(OffsetDateTime),
    Now,
}

/// When what is written in a piece of work should be reviewed.
pub fn due<'a>(written: impl IntoIterator<Item = &'a Written>, now: OffsetDateTime) -> Due {
    let (size, last) = written.into_iter().fold((0, None), |(size, last), it| {
        (size + it.size, last.max(Some(it.at)))
    });
    match last.map(|last| last + QUIET) {
        None => Due::Nothing,
        Some(quiet) if quiet <= now || size >= MOST_WAITING => Due::Now,
        Some(quiet) => Due::At(quiet),
    }
}

/// While a turn runs, what comes after an unfinished step waits with it.
pub fn finished(written: &[Written]) -> &[Written] {
    let finished = written.iter().take_while(|it| it.is_finished).count();
    &written[..finished]
}

/// When reviews would have happened if the app had been running. `written` is in order of time.
pub fn reviews_between(written: &[Written], end: OffsetDateTime) -> Vec<OffsetDateTime> {
    let mut reviews = Vec::new();
    let mut size = 0;
    for (at, it) in written.iter().enumerate() {
        size += it.size;
        let next = written.get(at + 1).map_or(end, |next| next.at);
        if next - it.at >= QUIET || size >= MOST_WAITING {
            reviews.push(it.at);
            size = 0;
        } else if at + 1 == written.len() {
            reviews.push(it.at);
        }
    }
    reviews
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::t3::Ordinal;

    fn written(minute: i64, size: usize) -> Written {
        Written {
            ordinal: Ordinal(minute),
            at: OffsetDateTime::UNIX_EPOCH + time::Duration::minutes(minute),
            is_finished: true,
            size,
        }
    }

    #[test]
    fn waits_for_quiet_unless_too_much_is_waiting() {
        let now = OffsetDateTime::UNIX_EPOCH + time::Duration::minutes(30);
        let later = OffsetDateTime::UNIX_EPOCH + time::Duration::minutes(35);
        for (items, expected) in [
            (vec![], Due::Nothing),
            (vec![written(5, 10), written(20, 10)], Due::Now),
            (vec![written(5, 10), written(25, 10)], Due::At(later)),
            (vec![written(5, MOST_WAITING), written(25, 10)], Due::Now),
        ] {
            assert_eq!(due(&items, now), expected);
        }
    }

    #[test]
    fn replays_the_same_rule() {
        let at = |minute| OffsetDateTime::UNIX_EPOCH + time::Duration::minutes(minute);
        let work = [
            written(0, 10),
            written(5, 10),
            written(20, MOST_WAITING),
            written(22, 10),
        ];
        assert_eq!(reviews_between(&work, at(24)), [at(5), at(20), at(22)]);
    }

    #[test]
    fn holds_back_from_the_first_unfinished_step() {
        let unfinished = Written {
            is_finished: false,
            ..written(2, 1)
        };
        let steps = [written(1, 1), unfinished, written(3, 1)];
        assert_eq!(finished(&steps).len(), 1);
    }
}
