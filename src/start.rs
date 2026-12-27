use std::{
    env,
    env::JoinPathsError,
    fs::{self, File, TryLockError},
    io::{self, Write},
    path::{Path, PathBuf},
    sync::{Arc, mpsc},
    thread,
    time::Duration,
};

use agent_drs::{
    model::{Claude, Codex, Tools},
    replay::{Replay, Shelves},
    reviewer::{Books, Nudge, Reviewer, Status, Worker, WorkerError, watch},
    store::{APPEARANCE, CODEX_CEILING, Store, StoreError, USUAL_CODEX_CEILING},
    t3::{T3Error, T3Folder, Threads, parse_time},
    text::Redactor,
};
use gpui::{App, AppContext, QuitMode};
use notify::RecommendedWatcher;
use thiserror::Error;
use time::{OffsetDateTime, UtcOffset};

use crate::{
    app::{self, Desk, Parts},
    ui::{Appearance, Assets},
};

/// How far back the first review looks, so that there is something to see on the first day.
const FIRST_REVIEW: Duration = Duration::from_hours(24);

const OWN_REVIEWS: &str = "reviews.sqlite";

#[derive(Debug, Error)]
pub enum AppError {
    #[error("there is no home folder")]
    NoHome,
    #[error("Agent DRS takes no arguments, or: replay <from> <to> <file>, or: show <file>")]
    Arguments,
    #[error("Agent DRS is running already")]
    AlreadyRunning,
    #[error("a folder on the PATH cannot be used")]
    Path(#[from] JoinPathsError),
    #[error("a folder or file could not be made")]
    Files(#[from] io::Error),
    #[error("a pattern for secrets is wrong")]
    Redactor(#[from] regex::Error),
    #[error(transparent)]
    Store(#[from] StoreError),
    #[error(transparent)]
    T3(#[from] T3Error),
    #[error(transparent)]
    Worker(#[from] WorkerError),
}

fn ceiling(own: &Store) -> Result<u8, StoreError> {
    Ok(own.setting(CODEX_CEILING)?.unwrap_or(USUAL_CODEX_CEILING))
}

/// Where everything is on this Mac.
pub struct Start {
    home: PathBuf,
    folder: PathBuf,
    tools: Tools,
    /// Reading it is only safe while there is one thread.
    offset: UtcOffset,
}

/// What has to stay alive while the app runs.
struct Running {
    parts: Parts,
    appearance: Appearance,
    /// Nothing when no new work is reviewed.
    reviewing: Option<Reviewing>,
}

struct Reviewing {
    _watcher: RecommendedWatcher,
    /// A second copy would review everything twice.
    _lock: File,
}

impl Start {
    pub fn new() -> Result<Self, AppError> {
        let offset = UtcOffset::current_local_offset().unwrap_or(UtcOffset::UTC);
        let home = env::home_dir().ok_or(AppError::NoHome)?;
        let folder = home.join("Library/Application Support/Agent DRS");
        let empty = folder.join("work/empty");
        fs::create_dir_all(&empty)?;
        Ok(Self {
            tools: Tools::new(&home, empty)?,
            home,
            folder,
            offset,
        })
    }

    fn reviewer(&self, codex: Arc<Codex>) -> Result<Reviewer, AppError> {
        Ok(Reviewer {
            codex,
            claude: Arc::new(Claude::new(self.tools.clone())),
            redactor: Redactor::new()?,
        })
    }

    pub fn replay(&self, (from, to): (&str, &str), file: &str) -> Result<(), AppError> {
        let shelves = Shelves {
            reviews: Store::open(Path::new(file))?,
            own: Store::open(&self.folder.join(OWN_REVIEWS))?,
        };
        let codex = Arc::new(Codex::new(self.tools.clone(), ceiling(&shelves.own)?));
        let replay = Replay {
            t3: T3Folder::in_home(&self.home),
            reviewer: self.reviewer(codex)?,
            from: parse_time(from)?,
            to: parse_time(to)?,
        };
        let mut output = io::stdout().lock();
        for piece in replay.run(shelves)? {
            writeln!(output, "{piece:?}")?;
        }
        Ok(())
    }

    pub fn app(self) {
        let running = self.start_reviewing();
        self.run(running);
    }

    /// Shows what a replay found. Nothing new is reviewed.
    pub fn show(self, file: &Path) {
        let running = self.without_reviewing(file);
        self.run(running);
    }

    fn run(self, running: Result<Running, AppError>) {
        let application = gpui_platform::application()
            .with_assets(Assets)
            .with_quit_mode(QuitMode::Explicit);
        let reopened = async_channel::unbounded();
        application.on_reopen(move |_| {
            // An error means that the app is closing.
            reopened.0.try_send(()).unwrap_or(());
        });
        application.run(move |cx| self.open((running, reopened.1), cx));
    }

    fn open(
        &self,
        (running, reopened): (Result<Running, AppError>, async_channel::Receiver<()>),
        cx: &mut App,
    ) {
        let appearance = running.as_ref().map(|it| it.appearance);
        let ready = app::init(appearance.unwrap_or_default(), cx);
        let running = match (running, ready) {
            (Ok(running), Ok(())) => running,
            (Err(error), Ok(())) => return app::open_problem(error.to_string(), cx),
            // Without fonts there is nothing to show it with.
            (_, Err(_)) => return cx.quit(),
        };
        let Running {
            parts, reviewing, ..
        } = running;
        let desk = cx.new(|cx| Desk::new(parts, cx));
        let offset = self.offset;
        app::open((desk.clone(), offset), cx);
        cx.spawn(async move |cx| {
            // Held here for as long as the app runs.
            let _kept = reviewing;
            while reopened.recv().await.is_ok() {
                cx.update(|cx| app::open((desk.clone(), offset), cx));
            }
        })
        .detach();
    }

    fn without_reviewing(&self, file: &Path) -> Result<Running, AppError> {
        let store = Store::open(file)?;
        let (nudges, _) = mpsc::channel();
        let (say, statuses) = async_channel::unbounded();
        say.try_send(Status::SwitchedOff).unwrap_or(());
        Ok(Running {
            appearance: store.setting(APPEARANCE)?.unwrap_or_default(),
            parts: Parts {
                store,
                threads: Threads::in_home(&self.home),
                codex: Arc::new(Codex::new(self.tools.clone(), USUAL_CODEX_CEILING)),
                nudges,
                statuses,
            },
            reviewing: None,
        })
    }

    fn start_reviewing(&self) -> Result<Running, AppError> {
        let lock = File::create(self.folder.join("lock"))?;
        lock.try_lock().map_err(|error| match error {
            TryLockError::WouldBlock => AppError::AlreadyRunning,
            TryLockError::Error(error) => AppError::Files(error),
        })?;
        let file = self.folder.join(OWN_REVIEWS);
        let store = Store::open(&file)?;
        let codex = Arc::new(Codex::new(self.tools.clone(), ceiling(&store)?));
        let t3 = T3Folder::in_home(&self.home);
        let (nudges, nudged) = mpsc::channel::<Nudge>();
        let watcher = watch(t3.path(), nudges.clone())?;
        let (say, statuses) = async_channel::unbounded::<Status>();
        let worker = Worker {
            t3,
            since: store.review_from(OffsetDateTime::now_utc() - FIRST_REVIEW)?,
            books: Books::new(Store::open(&file)?),
            reviewer: self.reviewer(codex.clone())?,
            statuses: say,
        };
        thread::spawn(move || worker.run(&nudged));
        Ok(Running {
            appearance: store.setting(APPEARANCE)?.unwrap_or_default(),
            parts: Parts {
                store,
                threads: Threads::in_home(&self.home),
                codex,
                nudges,
                statuses,
            },
            reviewing: Some(Reviewing {
                _watcher: watcher,
                _lock: lock,
            }),
        })
    }
}
