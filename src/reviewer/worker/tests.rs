//! The worker on a small copy of T3 Code's records. Only the models are stand-ins.

use std::sync::{Arc, Condvar, Mutex};

use rusqlite::{Connection, params};
use tempfile::TempDir;

use super::*;
use crate::{
    model::{Job, Model, Question},
    replay::{Replay, Shelves},
    store::{Filter, Outcome, Show},
    text::Redactor,
};

const RECORDS: &str = "
    create table orchestration_v2_projection_threads
      (thread_id text, title text, project_id text, updated_at text, deleted_at text, payload_json text);
    create table projection_projects (project_id text, title text);
    create table orchestration_v2_projection_turn_items
      (thread_id text, run_id text, ordinal integer, type text, status text, updated_at text, payload_json text);
    create table orchestration_v2_projection_runs (thread_id text, status text);
    create table orchestration_v2_projection_messages
      (thread_id text, role text, created_at text, payload_json text);";

/// Finds one decision in everything, unless a word in the work says otherwise.
#[derive(Default)]
struct Fake {
    refuses: Option<&'static str>,
    waits_for: Option<Arc<Gate>>,
    room: Option<Room>,
    /// Reviewing is switched off here while it answers.
    switches_off: Mutex<Option<Store>>,
}

#[derive(Default)]
struct Gate {
    is_open: Mutex<bool>,
    opened: Condvar,
}

impl Gate {
    fn open(&self) {
        *self.is_open.lock().unwrap() = true;
        self.opened.notify_all();
    }

    fn pass(&self) {
        let is_open = self.is_open.lock().unwrap();
        let passed = self.opened.wait_while(is_open, |is_open| !*is_open);
        drop(passed.unwrap());
    }
}

impl Model for Fake {
    fn ask(&self, question: &Question<'_>) -> Result<String, AskError> {
        if self
            .refuses
            .is_some_and(|it| question.material.contains(it))
        {
            return Err(AskError::Blocked);
        }
        if let Some(gate) = self
            .waits_for
            .as_ref()
            .filter(|_| question.material.contains("long"))
        {
            gate.pass();
        }
        if let Some(store) = self.switches_off.lock().unwrap().as_ref() {
            store.set(IS_REVIEWING, false).unwrap();
        }
        Ok(match question.job {
            Job::Read => r#"{"decisions":["Retries refunds"]}"#,
            Job::Judge => {
                r#"{"items":[{"ids":[0],"line":"Retries refunds","detail":"d","topic":"t",
                    "kind":"A","settled":"no","state":"done","score":80}]}"#
            }
        }
        .to_owned())
    }

    fn room(&self) -> Result<Room, AskError> {
        Ok(self.room.unwrap_or(Room::Free))
    }
}

struct World {
    home: TempDir,
    worker: Worker,
    statuses: async_channel::Receiver<Status>,
}

fn world((codex, claude): (Fake, Fake)) -> World {
    let home = TempDir::new().unwrap();
    let t3 = T3Folder::in_home(home.path());
    std::fs::create_dir_all(t3.path()).unwrap();
    let records = Connection::open(t3.path().join("statev2.sqlite")).unwrap();
    records.execute_batch(RECORDS).unwrap();
    let (say, statuses) = async_channel::unbounded();
    let worker = Worker {
        watch: Watch::new(t3.path(), mpsc::channel().0).unwrap(),
        t3,
        books: Books::new(Store::open(&home.path().join("reviews.sqlite")).unwrap()),
        reviewer: Reviewer {
            codex: Arc::new(codex),
            claude: Arc::new(claude),
            redactor: Redactor::new().unwrap(),
        },
        since: OffsetDateTime::now_utc() - time::Duration::days(1),
        statuses: say,
    };
    World {
        home,
        worker,
        statuses,
    }
}

impl World {
    /// Work that an agent finished some minutes ago.
    fn add(&self, thread: &str, minutes_ago: i64) {
        let at = OffsetDateTime::now_utc() - time::Duration::minutes(minutes_ago);
        let at = crate::t3::time_text(at).unwrap();
        let file = self.home.path().join(".t3/userdata/statev2.sqlite");
        let records = Connection::open(file).unwrap();
        let thread_row =
            "insert into orchestration_v2_projection_threads values (?1, ?1, '', ?2, null, '{}')";
        records.execute(thread_row, params![thread, at]).unwrap();
        let text = serde_json::json!({ "text": format!("{thread}: I retry refunds") });
        let item = "insert into orchestration_v2_projection_turn_items
                    values (?1, 'run', 0, 'assistant_message', 'completed', ?2, ?3)";
        records
            .execute(item, params![thread, at, text.to_string()])
            .unwrap();
    }

    /// Somebody's helper that started a command just now.
    fn add_busy_helper(&self, (helper, root): (&str, &str)) {
        self.add(helper, 20);
        let now = crate::t3::time_text(OffsetDateTime::now_utc()).unwrap();
        let lineage = serde_json::json!({
            "lineage": { "relationshipToParent": "subagent", "parentThreadId": root }
        });
        let file = self.home.path().join(".t3/userdata/statev2.sqlite");
        let records = Connection::open(file).unwrap();
        let of_root = "update orchestration_v2_projection_threads set payload_json = ?2
                       where thread_id = ?1";
        let row = params![helper, lineage.to_string()];
        records.execute(of_root, row).unwrap();
        let run = "insert into orchestration_v2_projection_runs values (?1, 'running')";
        records.execute(run, [helper]).unwrap();
        let step = "insert into orchestration_v2_projection_turn_items
                    values (?1, 'run', 1, 'command_execution', 'running', ?2, '{}')";
        records.execute(step, params![helper, now]).unwrap();
    }

    fn outcomes(&self) -> Vec<(String, Outcome)> {
        let store = Store::open(&self.home.path().join("reviews.sqlite")).unwrap();
        let everything = Filter {
            show: Show::Everything,
            cut_off: 0,
            project: None,
        };
        let pieces = store.pieces(&everything).unwrap().into_iter();
        let mut outcomes: Vec<_> = pieces.map(|it| (it.title, it.outcome)).collect();
        outcomes.sort_by(|one, other| one.0.cmp(&other.0));
        outcomes
    }
}

fn reviewed(title: &str) -> (String, Outcome) {
    (title.to_owned(), Outcome::Reviewed)
}

#[test]
fn reviews_quiet_work_once_and_comes_back_for_the_rest() {
    let mut world = world((Fake::default(), Fake::default()));
    world.add("quiet", 11);
    world.add("busy", 4);
    let next = world.worker.look().unwrap().unwrap();
    assert_eq!(world.outcomes(), [reviewed("quiet")]);
    let minutes = (next - OffsetDateTime::now_utc()).whole_seconds() / 60;
    assert!((5..=6).contains(&minutes), "{minutes}");

    world.worker.look().unwrap();
    let quiet = ThreadId::new("quiet");
    assert_eq!(world.worker.books.store.findings(&quiet).unwrap().len(), 1);
}

#[test]
fn a_long_review_holds_no_other_back() {
    let gate = Arc::new(Gate::default());
    let codex = Fake {
        waits_for: Some(gate.clone()),
        ..Fake::default()
    };
    let mut world = world((codex, Fake::default()));
    world.add("long", 20);
    world.add("short", 20);
    let statuses = world.statuses.clone();
    let home = world.home.path().join("reviews.sqlite");
    thread::scope(|scope| {
        scope.spawn(|| world.worker.look().unwrap());
        let one_left = Status::Reviewing { pieces: 1 };
        while statuses.recv_blocking().unwrap() != one_left {}
        let store = Store::open(&home).unwrap();
        let short = store.findings(&ThreadId::new("short")).unwrap();
        gate.open();
        assert_eq!(short.len(), 1);
    });
    assert_eq!(world.outcomes(), [reviewed("long"), reviewed("short")]);
}

#[test]
fn what_codex_refuses_goes_to_claude_and_never_back() {
    let codex = Fake {
        refuses: Some("exploit"),
        ..Fake::default()
    };
    let mut world = world((codex, Fake::default()));
    world.add("exploit", 20);
    let again = world.worker.look().unwrap().unwrap();
    assert!(again <= OffsetDateTime::now_utc());
    assert_eq!(world.outcomes(), []);

    world.worker.look().unwrap();
    assert_eq!(world.outcomes(), [reviewed("exploit")]);
    let vendor = world.worker.books.store.vendor(&ThreadId::new("exploit"));
    assert_eq!(vendor.unwrap(), Vendor::Claude);
}

#[test]
fn says_so_when_both_refuse() {
    let refuses = || Fake {
        refuses: Some("exploit"),
        ..Fake::default()
    };
    let mut world = world((refuses(), refuses()));
    world.add("exploit", 20);
    world.worker.look().unwrap();
    world.worker.look().unwrap();
    assert_eq!(world.outcomes(), [("exploit".to_owned(), Outcome::Refused)]);
}

#[test]
fn waits_when_little_of_the_limit_is_left() {
    let until = OffsetDateTime::now_utc() + time::Duration::hours(3);
    let used = Percent(91.);
    let codex = Fake {
        room: Some(Room::Full { used, until }),
        ..Fake::default()
    };
    let mut world = world((codex, Fake::default()));
    world.add("quiet", 20);
    assert_eq!(world.worker.look().unwrap(), Some(until));
    assert_eq!(world.outcomes(), []);
    let said: Vec<_> = std::iter::from_fn(|| world.statuses.try_recv().ok()).collect();
    let held = Status::Held {
        vendor: Vendor::Codex,
        used,
        until,
    };
    assert_eq!(said.last(), Some(&held));
}

#[test]
fn a_helper_that_still_works_keeps_the_whole_thread_waiting() {
    let mut world = world((Fake::default(), Fake::default()));
    world.add("root", 20);
    world.add_busy_helper(("helper", "root"));
    let next = world.worker.look().unwrap().unwrap();
    assert_eq!(world.outcomes(), []);
    let minutes = (next - OffsetDateTime::now_utc()).whole_seconds() / 60;
    assert!((9..=10).contains(&minutes), "{minutes}");
}

#[test]
fn switching_off_stops_what_is_still_queued() {
    let mut world = world((Fake::default(), Fake::default()));
    let store = Store::open(&world.home.path().join("reviews.sqlite")).unwrap();
    world.worker.reviewer.codex = Arc::new(Fake {
        switches_off: Mutex::new(Some(store)),
        ..Fake::default()
    });
    for thread in ["1", "2", "3", "4", "5"] {
        world.add(thread, 20);
    }
    assert_eq!(world.worker.look().unwrap(), None);
    assert_eq!(world.outcomes().len(), AT_ONCE);
}

#[test]
fn a_replay_never_sends_codex_what_it_refused_before() {
    let world = world((Fake::default(), Fake::default()));
    world.add("exploit", 20);
    let asked = |codex: Fake| {
        let store = |name| Store::open(&world.home.path().join(name)).unwrap();
        let replay = Replay {
            t3: T3Folder::in_home(world.home.path()),
            reviewer: Reviewer {
                codex: Arc::new(codex),
                claude: Arc::new(Fake::default()),
                redactor: Redactor::new().unwrap(),
            },
            from: world.worker.since,
            to: OffsetDateTime::now_utc(),
        };
        let reviews = TempDir::new().unwrap();
        let shelves = Shelves {
            reviews: Store::open(&reviews.path().join("day.sqlite")).unwrap(),
            own: store("reviews.sqlite"),
        };
        let replayed = replay.run(shelves).unwrap();
        replayed.iter().map(|it| it.listed).sum::<usize>()
    };
    let refuses = Fake {
        refuses: Some("exploit"),
        ..Fake::default()
    };
    assert_eq!(asked(refuses), 1, "Claude reviews it");
    let is_never_asked = Fake {
        room: Some(Room::Full {
            used: Percent(99.),
            until: OffsetDateTime::now_utc(),
        }),
        ..Fake::default()
    };
    assert_eq!(asked(is_never_asked), 1);
}

fn open_files() -> usize {
    std::fs::read_dir("/dev/fd").unwrap().count()
}

#[test]
fn notices_what_t3_saves_also_after_it_restarts() {
    let folder = TempDir::new().unwrap();
    let start_t3 = || {
        let records = Connection::open(folder.path().join("statev2.sqlite")).unwrap();
        let start = "pragma journal_mode = wal; create table if not exists t (n)";
        records.execute_batch(start).unwrap();
        records.execute("insert into t values (0)", []).unwrap();
        records
    };
    let (say, nudges) = mpsc::channel();
    let mut watch = Watch::new(folder.path(), say).unwrap();
    for _ in 0..2 {
        let records = start_t3();
        watch.renew().unwrap();
        thread::sleep(Duration::from_millis(300));
        while nudges.try_recv().is_ok() {}
        records.execute("insert into t values (1)", []).unwrap();
        let nudge = nudges.recv_timeout(Duration::from_secs(5));
        assert_eq!(nudge, Ok(Nudge::Written));
    }
}

#[test]
fn opens_none_of_the_other_files_t3_makes() {
    let folder = TempDir::new().unwrap();
    std::fs::write(folder.path().join("statev2.sqlite"), "").unwrap();
    let mut watch = Watch::new(folder.path(), mpsc::channel().0).unwrap();
    watch.renew().unwrap();
    let before = open_files();
    for number in 0..300 {
        let other = folder.path().join(format!("cache-{number}"));
        std::fs::create_dir(&other).unwrap();
        std::fs::write(other.join("page"), "").unwrap();
        watch.renew().unwrap();
    }
    thread::sleep(Duration::from_millis(300));
    // Other tests run at the same time.
    assert!(open_files() < before + 150);
}
