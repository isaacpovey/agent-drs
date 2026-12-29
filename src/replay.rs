//! Reviews a past stretch of time as if the app had been running, to check a change on real work.

use std::{
    sync::{Mutex, MutexGuard, PoisonError},
    thread,
};

use time::OffsetDateTime;

use crate::{
    model::{AskError, Room},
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

/// What a replay reads and writes besides T3 Code's records.
pub struct Shelves {
    /// Gets the reviews. Should not be the app's own.
    pub reviews: Store,
    /// The app's own, which knows what Codex refused. Only a new refusal is saved here.
    pub own: Store,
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
    pub fn run(&self, shelves: Shelves) -> Result<Vec<Replayed>, WorkerError> {
        let threads = self.t3.records()?.threads()?;
        let touched = pieces(threads).into_iter().filter(|piece| {
            let mut threads = piece.threads();
            threads.any(|thread| thread.updated_at >= self.from)
        });
        let queue = Mutex::new(touched.collect::<Vec<_>>());
        let shelves = Mutex::new(shelves);
        thread::scope(|scope| {
            let workers: Vec<_> = (0..AT_ONCE)
                .map(|_| scope.spawn(|| self.work_through(&queue, &shelves)))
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
        shelves: &Mutex<Shelves>,
    ) -> Result<Vec<Replayed>, WorkerError> {
        let next = || lock(queue).pop();
        std::iter::from_fn(next)
            .filter_map(|piece| self.piece(&piece, shelves).transpose())
            .collect()
    }

    fn piece(
        &self,
        piece: &Piece,
        shelves: &Mutex<Shelves>,
    ) -> Result<Option<Replayed>, WorkerError> {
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
                shown: lock(shelves).reviews.findings(&piece.root.id)?,
            };
            match self.review((&records, &assignment), shelves) {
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
        shelves: &Mutex<Shelves>,
    ) -> Result<(usize, usize), WorkerError> {
        let vendor = lock(shelves).own.vendor(&assignment.piece.root.id)?;
        if let Room::Full { used, .. } = self.reviewer.room(vendor)? {
            return Err(WorkerError::NoRoom { used });
        }
        let review = self.reviewer.review((records, assignment), vendor);
        let is_blocked = matches!(review, Err(ReviewError::Ask(AskError::Blocked)));
        if is_blocked && vendor == Vendor::Codex {
            let piece = &assignment.piece;
            lock(shelves).own.send_to(Vendor::Claude, piece)?;
            return self.review((records, assignment), shelves);
        }
        let review = review.map_err(|error| match error {
            ReviewError::T3(error) => WorkerError::T3(error),
            ReviewError::Ask(error) => WorkerError::Ask(error),
        })?;
        lock(shelves).reviews.finish(&Ended {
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
