//! The real page and store, driven by the keyboard. Only T3 Code's command is a stand-in.

use std::{
    fs,
    os::unix::fs::PermissionsExt,
    path::Path,
    sync::{Arc, mpsc},
};

use agent_drs::{
    model::{Codex, Tools},
    reviewer::Review,
    store::{
        Ended, Finding, Kind, Settled, Show, State, Store, USUAL_CODEX_CEILING, Vendor, Verdict,
    },
    t3::{Piece, Thread, ThreadId, Threads},
};
use gpui::{AppContext, Entity, Focusable, TestAppContext, VisualTestContext};
use gpui_component::Root;
use tempfile::TempDir;
use time::{OffsetDateTime, UtcOffset};

use super::{
    Desk, Parts,
    page::{Lower, Page, View},
};
use crate::ui::Appearance;

struct Shown<'a> {
    home: TempDir,
    page: Entity<Page>,
    cx: &'a mut VisualTestContext,
}

fn finding((line, topic): (&str, &str), score: u8) -> Finding {
    Finding {
        line: line.to_owned(),
        detail: "Runs even when nothing failed.".to_owned(),
        topic: topic.to_owned(),
        kind: Kind::Design,
        settled: Settled::No,
        state: State::Done,
        score,
    }
}

fn add_work(store: &mut Store, (id, at): (&str, i64), findings: Vec<Finding>) {
    let at = OffsetDateTime::from_unix_timestamp(at).unwrap();
    let root = Thread {
        id: ThreadId::new(id),
        title: id.to_owned(),
        project: "shop".to_owned(),
        agent: "Codex".to_owned(),
        parent: None,
        updated_at: at,
    };
    let review = Review {
        ticket: None,
        raw: Vec::new(),
        findings,
    };
    store
        .finish(&Ended {
            piece: &Piece {
                root,
                helpers: Vec::new(),
            },
            stretches: &[],
            at,
            vendor: Vendor::Codex,
            review: Some(&review),
        })
        .unwrap();
}

/// Keeps what it was asked to send, or refuses.
fn stand_in_for_t3(home: &Path, script: &str) {
    let command = home.join(".t3/bin/t3");
    fs::create_dir_all(command.parent().unwrap()).unwrap();
    fs::write(
        &command,
        format!("#!/bin/sh\ncd '{}'\n{script}\n", home.display()),
    )
    .unwrap();
    fs::set_permissions(&command, fs::Permissions::from_mode(0o755)).unwrap();
}

fn show(cx: &mut TestAppContext) -> Shown<'_> {
    let home = TempDir::new().unwrap();
    stand_in_for_t3(home.path(), "echo \"$@\" > sent; cat >> sent");
    let mut store = Store::open(&home.path().join("reviews.sqlite")).unwrap();
    let orders = vec![
        finding(("Hourly job re-syncs every order", "Orders"), 90),
        finding(("Refunds wait for an email", "Refunds"), 80),
        finding(("Orders keep their old id", "Orders"), 75),
        finding(("Log line names the order", "Orders"), 40),
    ];
    add_work(&mut store, ("orders", 200), orders);
    let search = vec![finding(("Search leaves out drafts", "Search"), 88)];
    add_work(&mut store, ("search", 100), search);

    let tools = Tools::new(home.path(), home.path().to_owned()).unwrap();
    let parts = Parts {
        store,
        threads: Threads::in_home(home.path()),
        codex: Arc::new(Codex::new(tools, USUAL_CODEX_CEILING)),
        nudges: mpsc::channel().0,
        statuses: async_channel::unbounded().1,
    };
    cx.update(|cx| super::init(Appearance::default(), cx).unwrap());
    let desk = cx.new(|cx| Desk::new(parts, cx));
    let mut page = None;
    let (_, cx) = cx.add_window_view(|window, cx| {
        let shown = cx.new(|cx| Page::new((desk, UtcOffset::UTC), window, cx));
        page = Some(shown.clone());
        Root::new(shown, window, cx)
    });
    cx.update(|window, _| window.activate_window());
    let page = page.unwrap();
    Shown { home, page, cx }
}

impl Shown<'_> {
    fn press(&mut self, keys: &str) {
        self.cx.simulate_keystrokes(keys);
        self.cx.run_until_parked();
    }

    fn write_note(&mut self, note: &str) {
        let field = self.page.read_with(self.cx, |page, _| page.note.clone());
        self.cx
            .update(|window, cx| field.focus_handle(cx).focus(window, cx));
        self.cx.simulate_input(note);
    }

    fn lines(&mut self) -> Vec<String> {
        self.page.read_with(self.cx, |page, _| {
            let shown = page.shown().into_iter();
            shown.map(|it| it.finding.line.clone()).collect()
        })
    }

    fn selected(&mut self) -> Option<String> {
        self.page.read_with(self.cx, |page, _| {
            page.selected().map(|it| it.finding.line.clone())
        })
    }

    fn piece(&mut self) -> Option<ThreadId> {
        self.page.read_with(self.cx, |page, _| page.piece.clone())
    }

    fn decided(&mut self) -> Vec<(String, Option<Verdict>, Option<String>)> {
        let go = |page: &mut Page, cx: &mut gpui::Context<Page>| {
            page.go_to(View::Reviews(Show::Decided), cx);
        };
        self.page.update(self.cx, go);
        self.page.read_with(self.cx, |page, _| {
            let shown = page.shown().into_iter();
            shown
                .map(|it| (it.finding.line.clone(), it.verdict, it.note.clone()))
                .collect()
        })
    }
}

#[gpui::test]
fn topics_stay_together_and_smaller_decisions_are_one_click_away(cx: &mut TestAppContext) {
    let mut shown = show(cx);
    assert_eq!(
        shown.lines(),
        [
            "Hourly job re-syncs every order",
            "Orders keep their old id",
            "Refunds wait for an email",
        ]
    );
    let page = shown.page.clone();
    page.update(shown.cx, |page, _| page.lower = Lower::Shown);
    assert!(
        shown
            .lines()
            .contains(&"Log line names the order".to_owned())
    );
}

#[gpui::test]
fn the_keyboard_answers_and_goes_on_to_the_next(cx: &mut TestAppContext) {
    let mut shown = show(cx);
    shown.press("down");
    assert_eq!(
        shown.selected().as_deref(),
        Some("Orders keep their old id")
    );
    shown.press("cmd-enter");
    assert_eq!(
        shown.selected().as_deref(),
        Some("Refunds wait for an email")
    );
    shown.press("cmd-u");
    assert_eq!(shown.lines(), ["Hourly job re-syncs every order"]);
    shown.press("shift-cmd-enter");
    assert_eq!(shown.piece(), Some(ThreadId::new("search")));

    let verdicts = [Verdict::Upheld, Verdict::Upheld, Verdict::UmpiresCall].map(Some);
    let decided = shown.decided();
    assert_eq!(
        decided.into_iter().map(|it| it.1).collect::<Vec<_>>(),
        verdicts
    );
}

#[gpui::test]
fn overturning_tells_the_agent_what_to_do_instead(cx: &mut TestAppContext) {
    let mut shown = show(cx);
    shown.write_note("Use a delayed event");
    shown.press("enter");

    let sent = fs::read_to_string(shown.home.path().join("sent")).unwrap();
    assert!(sent.starts_with("thread send orders -\n"), "{sent}");
    assert!(sent.contains("Hourly job re-syncs every order"), "{sent}");
    assert!(sent.ends_with("Use a delayed event"), "{sent}");
    let decision = (
        "Hourly job re-syncs every order".to_owned(),
        Some(Verdict::Overturned),
        Some("Use a delayed event".to_owned()),
    );
    assert_eq!(shown.decided(), [decision]);
}

#[gpui::test]
fn a_decision_stays_open_when_the_agent_was_not_told(cx: &mut TestAppContext) {
    let mut shown = show(cx);
    stand_in_for_t3(shown.home.path(), "exit 1");
    shown.press("cmd-backspace");
    assert_eq!(shown.lines().len(), 3);
    let page = shown.page.clone();
    let problem = page.read_with(shown.cx, |page, cx| page.desk.read(cx).problem.clone());
    assert!(problem.is_some());
}

#[gpui::test]
fn keys_only_answer_what_is_on_screen(cx: &mut TestAppContext) {
    let mut shown = show(cx);
    let page = shown.page.clone();
    page.update(shown.cx, |page, cx| page.go_to(View::Settings, cx));
    shown.press("cmd-backspace");
    shown.press("cmd-enter");
    shown.press("shift-cmd-enter");
    assert!(!shown.home.path().join("sent").exists());
    assert_eq!(shown.decided(), []);

    page.update(shown.cx, |page, cx| {
        page.go_to(View::Reviews(Show::Open), cx);
        page.lower = Lower::Shown;
        let small = page.shown().into_iter().find(|it| it.finding.score == 40);
        page.select(small.map(|it| it.id), cx);
        page.lower = Lower::Hidden;
        page.load(cx);
    });
    assert_eq!(
        shown.selected().as_deref(),
        Some("Hourly job re-syncs every order")
    );
}

#[gpui::test]
fn a_second_overturn_does_not_wait_for_the_first(cx: &mut TestAppContext) {
    let mut shown = show(cx);
    stand_in_for_t3(shown.home.path(), "cat >> sent");
    let page = shown.page.clone();
    shown.cx.update(|window, cx| {
        page.update(cx, |page, cx| {
            page.overturn(window, cx);
            page.answer(Verdict::Upheld, cx);
            let second = page.shown().get(1).map(|it| it.id);
            page.select(second, cx);
            page.overturn(window, cx);
        });
    });
    shown.cx.run_until_parked();
    let sent = fs::read_to_string(shown.home.path().join("sent")).unwrap();
    assert_eq!(sent.matches("I overturned").count(), 2);
    let verdicts: Vec<_> = shown.decided().into_iter().map(|it| it.1).collect();
    assert_eq!(verdicts, [Some(Verdict::Overturned); 2]);
}

#[gpui::test]
fn a_message_that_arrives_does_not_hide_one_that_did_not(cx: &mut TestAppContext) {
    let mut shown = show(cx);
    stand_in_for_t3(shown.home.path(), "! grep -q re-syncs");
    shown.press("cmd-backspace");
    shown.press("down");
    shown.press("cmd-backspace");
    let page = shown.page.clone();
    let problem = page.read_with(shown.cx, |page, cx| page.desk.read(cx).problem.clone());
    assert!(problem.is_some());
    assert_eq!(shown.decided().len(), 1);
}

#[gpui::test]
fn upholding_from_the_note_field_never_overturns(cx: &mut TestAppContext) {
    let mut shown = show(cx);
    shown.write_note("Use a delayed event");
    shown.press("cmd-enter");
    assert!(!shown.home.path().join("sent").exists());
    let note = shown
        .page
        .read_with(shown.cx, |page, cx| page.note.read(cx).value());
    assert_eq!(note, "", "it was about the decision before");
    let verdicts: Vec<_> = shown.decided().into_iter().map(|it| it.1).collect();
    assert_eq!(verdicts, [Some(Verdict::Upheld)]);
}
