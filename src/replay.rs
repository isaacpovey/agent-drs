//! Reviews a past stretch of time as if the app had been running, to check a change on real work.
//! Only through Codex: work that Codex refused is left out.

use std::{
    sync::{Mutex, MutexGuard, PoisonError},
    thread,
};

use time::OffsetDateTime;

use crate::{
    model::AskError,
    reviewer::{Assignment, ReviewError, Reviewer, WorkerError, reviews_between},
    store::{Ended, Store, Vendor},
    t3::{Ordinal, Piece, Records, Stretch, T3Folder, Written, pieces},
};

/// Pieces of work reviewed at the same time.
const AT_ONCE: usize = 6;

pub struct Replay {
    pub t3: T3Folder,
    pub reviewer: Reviewer,
    pub from: OffsetDateTime,
    pub to: OffsetDateTime,
}

/// What happened to one piece of work.
#[derive(Debug)]
pub struct Replayed {
    pub title: String,
    pub reviews: usize,
    pub raw: usize,
    pub listed: usize,
    pub problem: Option<String>,
}

impl Replay {
    /// Saves into `store`, which should not be the one the app uses.
    pub fn run(&self, store: Store) -> Result<Vec<Replayed>, WorkerError> {
        let threads = self.t3.records()?.threads()?;
        let touched = pieces(threads).into_iter().filter(|piece| {
            let mut threads = piece.threads();
            threads.any(|thread| thread.updated_at >= self.from)
        });
        let queue = Mutex::new(touched.collect::<Vec<_>>());
        let store = Mutex::new(store);
        thread::scope(|scope| {
            let workers: Vec<_> = (0..AT_ONCE)
                .map(|_| scope.spawn(|| self.work_through(&queue, &store)))
                .collect();
            let stopped = |_| Err(AskError::Failed("a replay stopped".to_owned()).into());
            let done = workers.into_iter();
            let done = done.map(|worker| worker.join().unwrap_or_else(stopped));
            Ok(done
                .collect::<Result<Vec<_>, _>>()?
                .into_iter()
                .flatten()
                .collect())
        })
    }

    fn work_through(
        &self,
        queue: &Mutex<Vec<Piece>>,
        store: &Mutex<Store>,
    ) -> Result<Vec<Replayed>, WorkerError> {
        let next = || lock(queue).pop();
        std::iter::from_fn(next)
            .filter_map(|piece| self.piece(&piece, store).transpose())
            .collect()
    }

    fn piece(&self, piece: &Piece, store: &Mutex<Store>) -> Result<Option<Replayed>, WorkerError> {
        if lock(store).vendor(&piece.root.id)? == Vendor::Claude {
            return Ok(None);
        }
        let records = self.t3.records()?;
        let written = self.written(piece, &records)?;
        let mut in_order: Vec<Written> = written.iter().flatten().copied().collect();
        in_order.sort_by_key(|it| it.at);
        let reviews = reviews_between(&in_order, self.to);
        if reviews.is_empty() {
            return Ok(None);
        }
        let mut replayed = Replayed {
            title: piece.root.title.clone(),
            reviews: reviews.len(),
            raw: 0,
            listed: 0,
            problem: None,
        };
        let mut since = self.from;
        for until in reviews {
            let assignment = Assignment {
                stretches: stretches((piece, &written), (since, until)),
                piece: piece.clone(),
                until,
                shown: lock(store).findings(&piece.root.id)?,
            };
            match self.review((&records, &assignment), store) {
                Ok((raw, listed)) => {
                    replayed.raw += raw;
                    replayed.listed += listed;
                }
                Err(error) => {
                    replayed.problem = Some(error.to_string());
                    break;
                }
            }
            since = until;
        }
        Ok(Some(replayed))
    }

    /// For each thread of the piece, in order.
    fn written(&self, piece: &Piece, records: &Records) -> Result<Vec<Vec<Written>>, WorkerError> {
        let threads = piece.threads().map(|thread| {
            let written = records.written(&thread.id, (Ordinal(-1), self.from))?;
            Ok(written.into_iter().filter(|it| it.at < self.to).collect())
        });
        threads.collect()
    }

    fn review(
        &self,
        (records, assignment): (&Records, &Assignment),
        store: &Mutex<Store>,
    ) -> Result<(usize, usize), WorkerError> {
        let vendor = Vendor::Codex;
        let review = self.reviewer.review((records, assignment), vendor);
        if matches!(review, Err(ReviewError::Ask(AskError::Blocked))) {
            lock(store).send_to(Vendor::Claude, &assignment.piece)?;
        }
        let review = review.map_err(|error| match error {
            ReviewError::T3(error) => WorkerError::T3(error),
            ReviewError::Ask(error) => WorkerError::Ask(error),
        })?;
        lock(store).finish(&Ended {
            piece: &assignment.piece,
            stretches: &assignment.stretches,
            at: assignment.until,
            vendor,
            review: Some(&review),
        })?;
        Ok((review.raw.len(), review.findings.len()))
    }
}

/// What each thread got after one time and up to another. `written` is for each thread in order.
fn stretches(
    (piece, written): (&Piece, &[Vec<Written>]),
    (since, until): (OffsetDateTime, OffsetDateTime),
) -> Vec<Stretch> {
    let threads = piece.threads().zip(written);
    let stretches = threads.filter_map(|(thread, written)| {
        let mut between = written.iter().filter(|it| it.at > since && it.at <= until);
        let first = between.next()?.ordinal;
        Some(Stretch {
            thread: thread.id.clone(),
            after: Ordinal(first.0 - 1),
            through: between.next_back().map_or(first, |last| last.ordinal),
            since,
        })
    });
    stretches.collect()
}

fn lock<T>(shared: &Mutex<T>) -> MutexGuard<'_, T> {
    shared.lock().unwrap_or_else(PoisonError::into_inner)
}
