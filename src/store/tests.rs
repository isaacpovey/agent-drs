use rusqlite::Connection;
use tempfile::TempDir;
use time::OffsetDateTime;

use super::*;
use crate::t3::Thread;

type Result<T = ()> = std::result::Result<T, Box<dyn std::error::Error>>;

struct Shelf {
    /// Deleted when dropped.
    folder: TempDir,
    store: Store,
}

fn shelf() -> Result<Shelf> {
    let folder = TempDir::new()?;
    let store = Store::open(&folder.path().join("made/reviews.sqlite"))?;
    Ok(Shelf { folder, store })
}

fn piece(id: &str) -> Piece {
    Piece {
        root: Thread {
            id: ThreadId::new(id),
            title: "Export orders".to_owned(),
            project: "shop".to_owned(),
            agent: "Codex".to_owned(),
            parent: None,
            updated_at: OffsetDateTime::UNIX_EPOCH,
        },
        helpers: Vec::new(),
    }
}

fn finding(line: &str, score: u8) -> Finding {
    Finding {
        line: line.to_owned(),
        detail: String::new(),
        topic: "Export".to_owned(),
        kind: Kind::Design,
        settled: Settled::No,
        state: State::Done,
        score,
    }
}

fn reviewed(findings: Vec<Finding>) -> Review {
    Review {
        ticket: Some("SHOP-1".to_owned()),
        raw: vec!["Adds a retry".to_owned()],
        findings,
    }
}

fn finish(store: &mut Store, piece: &Piece, review: Option<&Review>) -> Result {
    finish_at(store, (piece, OffsetDateTime::UNIX_EPOCH), review)
}

fn finish_at(
    store: &mut Store,
    (piece, at): (&Piece, OffsetDateTime),
    review: Option<&Review>,
) -> Result {
    let stretch = Stretch {
        thread: piece.root.id.clone(),
        after: Ordinal(-1),
        through: Ordinal(7),
        since: OffsetDateTime::UNIX_EPOCH,
    };
    store.finish(&Ended {
        piece,
        stretches: &[stretch],
        at,
        vendor: Vendor::Codex,
        review,
    })?;
    Ok(())
}

fn filter(show: Show) -> Filter {
    Filter {
        show,
        cut_off: USUAL_CUT_OFF,
        project: None,
    }
}

fn lines(store: &Store, piece: &Piece, show: Show) -> Result<Vec<String>> {
    let decisions = store.decisions(&piece.root.id, &filter(show))?;
    Ok(decisions.into_iter().map(|it| it.finding.line).collect())
}

#[test]
fn only_significant_choices_nobody_asked_for_are_open() -> Result {
    let mut shelf = shelf()?;
    let work = piece("root");
    let asked_for = Finding {
        settled: Settled::Human,
        ..finding("Asked for", 95)
    };
    let undone = Finding {
        state: State::Replaced,
        ..finding("Undone", 95)
    };
    let findings = vec![
        finding("At the cut-off", 70),
        finding("Below it", 69),
        finding("Significant", 90),
        asked_for,
        undone,
    ];
    finish(&mut shelf.store, &work, Some(&reviewed(findings)))?;

    assert_eq!(
        lines(&shelf.store, &work, Show::Open)?,
        ["Significant", "At the cut-off"]
    );
    assert_eq!(lines(&shelf.store, &work, Show::Everything)?.len(), 5);
    assert_eq!(
        shelf.store.projects(USUAL_CUT_OFF)?,
        [("shop".to_owned(), 2)]
    );
    Ok(())
}

#[test]
fn an_answer_moves_a_decision_and_reopening_brings_it_back() -> Result {
    let mut shelf = shelf()?;
    let work = piece("root");
    let findings = vec![finding("Retries", 90), finding("Batches", 80)];
    finish(&mut shelf.store, &work, Some(&reviewed(findings)))?;
    let open = shelf.store.decisions(&work.root.id, &filter(Show::Open))?;
    let retries = open.first().ok_or("nothing is open")?.id;

    let answer = (Verdict::Overturned, Some("Let it fail"));
    shelf.store.decide(retries, answer)?;
    assert_eq!(lines(&shelf.store, &work, Show::Open)?, ["Batches"]);
    assert_eq!(lines(&shelf.store, &work, Show::Decided)?, ["Retries"]);

    shelf.store.uphold_rest(&work.root.id, USUAL_CUT_OFF)?;
    let decided = filter(Show::Decided);
    let verdicts = shelf.store.decisions(&work.root.id, &decided)?;
    let verdicts: Vec<_> = verdicts.iter().map(|it| it.verdict).collect();
    let expected = [Verdict::Overturned, Verdict::Upheld].map(Some);
    assert_eq!(verdicts, expected);

    shelf.store.reopen(retries)?;
    assert_eq!(lines(&shelf.store, &work, Show::Open)?, ["Retries"]);
    Ok(())
}

#[test]
fn work_that_nobody_would_read_stays_until_it_is_seen() -> Result {
    let mut shelf = shelf()?;
    let work = piece("root");
    finish(&mut shelf.store, &work, None)?;

    let open = shelf.store.pieces(&filter(Show::Open))?;
    let outcomes: Vec<_> = open.iter().map(|it| it.outcome).collect();
    assert_eq!(outcomes, [Outcome::Refused]);

    let later = OffsetDateTime::UNIX_EPOCH + Duration::from_hours(1);
    let empty = reviewed(Vec::new());
    finish_at(&mut shelf.store, (&work, later), Some(&empty))?;
    let open = shelf.store.pieces(&filter(Show::Open))?;
    assert_eq!(open.len(), 1, "a later review does not hide it");

    shelf.store.see_refusal(&work.root.id)?;
    assert!(shelf.store.pieces(&filter(Show::Open))?.is_empty());
    assert_eq!(shelf.store.pieces(&filter(Show::Everything))?.len(), 1);
    Ok(())
}

#[test]
fn a_restart_goes_on_where_it_stopped() -> Result {
    let mut shelf = shelf()?;
    let work = piece("root");
    let first = OffsetDateTime::UNIX_EPOCH;
    shelf.store.review_from(first)?;
    finish(&mut shelf.store, &work, Some(&reviewed(Vec::new())))?;
    shelf.store.send_to(Vendor::Claude, &work)?;

    let again = Store::open(&shelf.folder.path().join("made/reviews.sqlite"))?;
    assert_eq!(again.reviewed(&work.root.id)?, Ordinal(7));
    assert_eq!(again.reviewed(&ThreadId::new("other"))?, Ordinal(-1));
    assert_eq!(again.vendor(&work.root.id)?, Vendor::Claude);
    assert_eq!(again.review_from(first + Duration::from_hours(1))?, first);
    Ok(())
}

#[test]
fn a_review_that_cannot_be_saved_leaves_nothing_behind() -> Result {
    let mut shelf = shelf()?;
    let work = piece("root");
    let file = shelf.folder.path().join("made/reviews.sqlite");
    Connection::open(file)?.execute_batch("drop table progress")?;

    let review = reviewed(vec![finding("Retries", 90)]);
    assert!(finish(&mut shelf.store, &work, Some(&review)).is_err());
    assert!(shelf.store.findings(&work.root.id)?.is_empty());
    Ok(())
}
