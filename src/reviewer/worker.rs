use std::{
    collections::HashMap,
    path::{Path, PathBuf},
    sync::mpsc::{self, Receiver, RecvTimeoutError, Sender},
    thread,
    time::Duration,
};

use notify::{RecommendedWatcher, RecursiveMode, Watcher};
use thiserror::Error;
use time::OffsetDateTime;

use super::{
    Assignment, Due, Review, ReviewError, Reviewer, due,
    due::{Waiting, finished},
};
use crate::{
    model::{AskError, Percent, Room},
    store::{Ended, IS_REVIEWING, Store, StoreError, Vendor},
    t3::{Piece, Records, Stretch, T3Error, T3Folder, ThreadId, pieces},
};

/// Agents write many times a second. One look covers everything written in this time.
const GATHER: Duration = Duration::from_secs(15);
/// Pieces of work reviewed at the same time.
const AT_ONCE: usize = 4;
const TRY_AGAIN_AFTER: Duration = Duration::from_mins(30);

#[derive(Debug, Error)]
pub enum WorkerError {
    #[error(transparent)]
    T3(#[from] T3Error),
    #[error(transparent)]
    Store(#[from] StoreError),
    #[error(transparent)]
    Ask(#[from] AskError),
    #[error("T3 Code's records could not be watched")]
    Watch(#[from] notify::Error),
    #[error("{used} of the limit is used")]
    NoRoom { used: Percent },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Nudge {
    /// T3 Code saved something.
    Written,
    /// A setting changed. Looks again at once.
    Settings,
}

#[derive(Debug, Clone, PartialEq)]
pub enum Status {
    UpToDate,
    Reviewing {
        pieces: usize,
    },
    SwitchedOff,
    /// The rest of the limit is left for other work.
    Held {
        vendor: Vendor,
        used: Percent,
        until: OffsetDateTime,
    },
    Failed(String),
}

/// Reviews work as it goes quiet, for as long as the app runs.
pub struct Worker {
    pub t3: T3Folder,
    pub watch: Watch,
    pub books: Books,
    pub reviewer: Reviewer,
    /// Work from before this is left alone.
    pub since: OffsetDateTime,
    /// The app reads the store again after each one.
    pub statuses: async_channel::Sender<Status>,
}

/// What became of the reviews.
pub struct Books {
    store: Store,
    /// Pieces that failed, and when to try again.
    failed: HashMap<ThreadId, OffsetDateTime>,
}

impl Books {
    pub fn new(store: Store) -> Self {
        Self {
            store,
            failed: HashMap::new(),
        }
    }
}

/// Notices when T3 Code saves something.
pub struct Watch {
    watcher: RecommendedWatcher,
    /// Not their folder. Everything new in it would be opened too, until macOS allows no more.
    files: [PathBuf; 2],
}

impl Watch {
    pub fn new(folder: &Path, nudges: Sender<Nudge>) -> Result<Self, WorkerError> {
        let watcher = notify::recommended_watcher(move |event: notify::Result<notify::Event>| {
            if event.is_ok() {
                // An error means that the worker ended with the app.
                nudges.send(Nudge::Written).unwrap_or(());
            }
        })?;
        let files = ["statev2.sqlite", "statev2.sqlite-wal"].map(|name| folder.join(name));
        Ok(Self { watcher, files })
    }

    /// The second file is a new one each time T3 Code starts, and is missing in between.
    fn renew(&mut self) -> Result<(), WorkerError> {
        for file in self.files.iter().filter(|file| file.exists()) {
            // An error means that it was not watched.
            self.watcher.unwatch(file).unwrap_or(());
            self.watcher.watch(file, RecursiveMode::NonRecursive)?;
        }
        Ok(())
    }
}

/// What a look at the records found.
#[derive(Default)]
struct Found {
    due: Vec<Assignment>,
    /// When the next piece of work will have been quiet for long enough.
    next: Option<OffsetDateTime>,
}

struct Task {
    vendor: Vendor,
    assignment: Assignment,
}

/// What to say, and when to look again, once everything that is due was tried.
struct Later {
    again: Option<OffsetDateTime>,
    status: Status,
}

impl Later {
    fn look_again(&mut self, at: OffsetDateTime) {
        self.again = earliest(self.again, at);
    }
}

impl Worker {
    pub fn run(mut self, nudges: &Receiver<Nudge>) {
        loop {
            let next = self.look().unwrap_or_else(|error| {
                self.say(Status::Failed(error.to_string()));
                Some(OffsetDateTime::now_utc() + TRY_AGAIN_AFTER)
            });
            if !wait(nudges, next) {
                return;
            }
        }
    }

    fn say(&self, status: Status) {
        // An error means that the app is closing.
        self.statuses.send_blocking(status).unwrap_or(());
    }

    /// Reviews what is due, and says when to look again if nothing is written before.
    fn look(&mut self) -> Result<Option<OffsetDateTime>, WorkerError> {
        if self.is_switched_off()? {
            return Ok(None);
        }
        self.watch.renew()?;
        let found = self.find(&self.t3.records()?)?;
        let mut later = Later {
            again: found.next,
            status: Status::UpToDate,
        };
        let mut waiting = found.due;
        while !waiting.is_empty() {
            if self.is_switched_off()? {
                return Ok(None);
            }
            let batch = waiting.split_off(waiting.len().saturating_sub(AT_ONCE));
            self.say(Status::Reviewing {
                pieces: waiting.len() + batch.len(),
            });
            let free = self.with_room(batch, &mut later)?;
            self.review((&free, waiting.len()), &mut later)?;
        }
        self.say(later.status);
        Ok(later.again)
    }

    fn is_switched_off(&self) -> Result<bool, WorkerError> {
        let is_off = !self.books.store.setting(IS_REVIEWING)?.unwrap_or(true);
        if is_off {
            self.say(Status::SwitchedOff);
        }
        Ok(is_off)
    }

    fn find(&self, records: &Records) -> Result<Found, WorkerError> {
        let now = OffsetDateTime::now_utc();
        let mut found = Found::default();
        for piece in pieces(records.threads()?) {
            if piece.threads().all(|thread| thread.updated_at < self.since) {
                continue;
            }
            if let Some(again) = self
                .books
                .failed
                .get(&piece.root.id)
                .filter(|at| **at > now)
            {
                found.next = earliest(found.next, *again);
                continue;
            }
            let (stretches, waiting) = self.stretches(&piece, records)?;
            match due(waiting, now) {
                Due::Nothing => {}
                Due::At(at) => found.next = earliest(found.next, at),
                Due::Now => found.due.push(Assignment {
                    shown: self.books.store.findings(&piece.root.id)?,
                    stretches,
                    piece,
                    until: now,
                }),
            }
        }
        Ok(found)
    }

    /// What was written in each thread since its last review.
    fn stretches(
        &self,
        piece: &Piece,
        records: &Records,
    ) -> Result<(Vec<Stretch>, Waiting), WorkerError> {
        let mut stretches = Vec::new();
        let mut waiting = Waiting::default();
        for thread in piece.threads().filter(|it| it.updated_at >= self.since) {
            let after = self.books.store.reviewed(&thread.id)?;
            let written = records.written(&thread.id, (after, self.since))?;
            if written.is_empty() {
                continue;
            }
            waiting.last = waiting.last.max(written.iter().map(|it| it.at).max());
            let is_running =
                records.is_running(&piece.root.id)? || records.is_running(&thread.id)?;
            let written = match is_running {
                true => finished(&written),
                false => &written,
            };
            waiting.size += written.iter().map(|it| it.size).sum::<usize>();
            let Some(through) = written.last().map(|it| it.ordinal) else {
                continue;
            };
            let stretch = Stretch {
                thread: thread.id.clone(),
                after,
                through,
                since: self.since,
            };
            stretches.push(stretch);
        }
        Ok((stretches, waiting))
    }

    /// Leaves out what is for a provider without room.
    fn with_room(
        &self,
        assignments: Vec<Assignment>,
        later: &mut Later,
    ) -> Result<Vec<Task>, WorkerError> {
        let mut free = Vec::new();
        for assignment in assignments {
            let vendor = self.books.store.vendor(&assignment.piece.root.id)?;
            match self.reviewer.room(vendor)? {
                Room::Free => free.push(Task { vendor, assignment }),
                Room::Full { used, until } => {
                    later.look_again(until);
                    later.status = Status::Held {
                        vendor,
                        used,
                        until,
                    };
                }
            }
        }
        Ok(free)
    }

    /// Keeps each review as it ends, so that a long one holds nothing back.
    fn review(
        &mut self,
        (tasks, waiting): (&[Task], usize),
        later: &mut Later,
    ) -> Result<(), WorkerError> {
        let Self {
            reviewer,
            t3,
            books,
            statuses,
            ..
        } = self;
        let (reviewer, t3) = (&*reviewer, &*t3);
        thread::scope(|scope| {
            let (done, reviews) = mpsc::channel();
            for task in tasks {
                let done = done.clone();
                scope.spawn(move || reviewer.review_task((t3, task), &done));
            }
            drop(done);
            for (at, (task, review)) in reviews.iter().enumerate() {
                books.keep((task, review), later)?;
                let pieces = waiting + tasks.len() - at - 1;
                // An error means that the app is closing.
                let said = statuses.send_blocking(Status::Reviewing { pieces });
                said.unwrap_or(());
            }
            Ok(())
        })
    }
}

impl Books {
    fn keep(
        &mut self,
        (task, review): (&Task, Result<Review, ReviewError>),
        later: &mut Later,
    ) -> Result<(), WorkerError> {
        let Task { vendor, assignment } = task;
        let piece = &assignment.piece;
        let review = match (review, vendor) {
            (Ok(review), _) => Some(review),
            (Err(ReviewError::Ask(AskError::Blocked)), Vendor::Claude) => None,
            (Err(ReviewError::Ask(AskError::Blocked)), Vendor::Codex) => {
                later.look_again(OffsetDateTime::now_utc());
                return Ok(self.store.send_to(Vendor::Claude, piece)?);
            }
            (Err(error), _) => {
                let again = OffsetDateTime::now_utc() + TRY_AGAIN_AFTER;
                self.failed.insert(piece.root.id.clone(), again);
                later.look_again(again);
                later.status = Status::Failed(error.to_string());
                return Ok(());
            }
        };
        self.failed.remove(&piece.root.id);
        Ok(self.store.finish(&Ended {
            piece,
            stretches: &assignment.stretches,
            at: assignment.until,
            vendor: *vendor,
            review: review.as_ref(),
        })?)
    }
}

type Done<'a> = (&'a Task, Result<Review, ReviewError>);

impl Reviewer {
    fn review_task<'a>(&self, (t3, task): (&T3Folder, &'a Task), done: &Sender<Done<'a>>) {
        let records = t3.records().map_err(ReviewError::from);
        let review =
            records.and_then(|records| self.review((&records, &task.assignment), task.vendor));
        // An error means that keeping another one failed.
        done.send((task, review)).unwrap_or(());
    }
}

fn earliest(known: Option<OffsetDateTime>, other: OffsetDateTime) -> Option<OffsetDateTime> {
    Some(known.map_or(other, |known| known.min(other)))
}

/// Until something is written or `next` comes. False when the app is closing.
fn wait(nudges: &Receiver<Nudge>, next: Option<OffsetDateTime>) -> bool {
    let nudge = match next {
        None => nudges.recv().map_err(RecvTimeoutError::from),
        Some(next) => {
            let left = next - OffsetDateTime::now_utc();
            nudges.recv_timeout(left.try_into().unwrap_or(Duration::ZERO))
        }
    };
    match nudge {
        Ok(Nudge::Settings) | Err(RecvTimeoutError::Timeout) => true,
        Err(RecvTimeoutError::Disconnected) => false,
        Ok(Nudge::Written) => gather(nudges),
    }
}

/// Lets writes pile up, but not once a setting changed.
fn gather(nudges: &Receiver<Nudge>) -> bool {
    let end = std::time::Instant::now() + GATHER;
    loop {
        let left = end.saturating_duration_since(std::time::Instant::now());
        match nudges.recv_timeout(left) {
            Ok(Nudge::Written) => {}
            Ok(Nudge::Settings) | Err(RecvTimeoutError::Timeout) => return true,
            Err(RecvTimeoutError::Disconnected) => return false,
        }
    }
}

#[cfg(test)]
mod tests;
