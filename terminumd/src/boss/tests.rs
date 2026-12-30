// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Commercial
//! The seat's life as the store and one look decide it (terminum-boss.md AC-318); with tmux: scripts/e2e_boss.py.

use super::row::row;
use super::seat::{Change, NO_AGENT, NO_SEAT_HERE};
use super::*;
use crate::tasks::ops::sql;
use crate::tasks::store::Store;

const PANE: &str = "tmux:local:t:%9";

/// Billing with a Claude Code agent `a` and a Codex agent `c`, and two projects that can have no Boss.
pub(super) fn billing(tag: &str) -> Store {
    let s = Store::open(crate::testutil::fresh_store_path(&format!("boss-{tag}")));
    s.with(|tx| {
        tx.execute("INSERT INTO projects (id, name, color, dir, host, place) VALUES ('b', 'Billing', 1, '/w', NULL, 0), ('h', 'There', 2, '/w', 'devbox.example', 1), ('n', 'Nowhere', 3, '', NULL, 2)", []).map_err(sql)?;
        tx.execute("INSERT INTO agents (id, project, name, kind, command, effort, color, at_once) VALUES ('a', 'b', 'Opus', 'claude', 'claude --model opus', '', 0, 2),
            ('c', 'b', 'Codex', 'codex', 'codex', '', 0, 2)", []).map_err(sql)?;
        Ok(())
    }).unwrap();
    s
}

pub(super) fn press(s: &Store, on: bool) -> Result<(), String> {
    s.with(|tx| seat::change(tx, "b", &Change { on: Some(on), agent: Some("a".into()), ..Change::default() }))
}

pub(super) fn now(s: &Store) -> Seat {
    s.with(|tx| seat::of(tx, "b")).unwrap().unwrap()
}

pub(super) fn started(s: &Store, at: i64) -> bool {
    let why = now(s).again.unwrap_or_else(|| "its agent exited".into());
    let was = now(s);
    s.with(|tx| seat::starting(tx, &was, PANE, "m1", &["claude".into()], &why, at)).unwrap().is_some()
}

fn causes(s: &Store) -> Vec<(String, String, bool)> {
    s.with(|tx| seat::chapters(tx, "b")).unwrap().iter().map(|c| (c["session"].as_str().unwrap().into(), c["cause"].as_str().unwrap().into(), c["ended_at"].is_null())).collect()
}

#[test]
fn ac318_turned_on_once_by_an_agent_that_can_hold_the_seat() {
    let s = billing("on");
    let change = |project: &'static str, agent: Option<&str>, on: bool| { let to = Change { on: Some(on), agent: agent.map(str::to_string), ..Change::default() }; s.with(move |tx| seat::change(tx, project, &to)) };
    assert_eq!(change("b", None, true).unwrap_err(), NO_AGENT, "no strong tier agent is chosen: the owner chooses one");
    assert_eq!(change("b", Some("c"), true).unwrap_err(), NO_AGENT, "Codex cannot hold it");
    assert_eq!(change("h", None, true).unwrap_err(), NO_SEAT_HERE);
    assert!(change("n", None, true).unwrap_err().contains("has no folder"));
    assert!(change("default", None, true).is_err());
    assert!(s.with(|tx| seat::of(tx, "b")).unwrap().is_none(), "a refused press leaves nothing");
    press(&s, true).unwrap();
    let seat = now(&s);
    assert_eq!((seat.state, seat.production, seat.again.as_deref()), (State::On, None, Some("turned on")), "the question about production stays open");
    assert_eq!(press(&s, true).unwrap_err(), "Billing has its Boss.");
    assert_eq!(due(&seat, Seen::Gone, 100, 60), Due::Start { why: "turned on".into(), failed: None });
    // the answer is kept and changed
    for answer in [Some(false), Some(true)] {
        s.with(move |tx| seat::change(tx, "b", &Change { production: answer, ..Change::default() })).unwrap();
        assert_eq!((now(&s).production, now(&s).state), (answer, State::On));
    }
}

#[test]
fn ac318_its_agent_s_exit_a_closed_pane_and_a_restore_start_it_again() {
    let s = billing("lives");
    press(&s, true).unwrap();
    assert!(started(&s, 1000));
    let here = |exit| Seen::Here { exit };
    let look = |seen, at| due(&now(&s), seen, at, 60);
    assert_eq!(look(here(None), 1059), Due::Nothing, "it has a minute to report its session");
    assert_eq!(look(here(None), 1060), Due::Silent);
    assert!(s.with(|tx| seat::heard(tx, PANE, "s1", 1002)).unwrap());
    assert!(!s.with(|tx| seat::heard(tx, PANE, "s1", 1003)).unwrap(), "a compaction goes on with the chapter");
    assert_eq!(look(here(None), 9000), Due::Nothing);
    assert_eq!(look(Seen::Unread, 9000), Due::Nothing, "terminumd starts, a restore runs: nothing is judged");
    assert_eq!(look(here(Some(0)), 9000), Due::Start { why: "its agent exited".into(), failed: None });
    assert_eq!(look(here(Some(1)), 1030), Due::Start { why: "its agent exited".into(), failed: Some("its agent ended with exit 1".into()) }, "within a minute of its start: a failed one");
    assert_eq!(look(Seen::Gone, 9000), Due::Start { why: "its pane was closed".into(), failed: None });
    assert!(started(&s, 9001));
    s.with(|tx| seat::heard(tx, PANE, "s2", 9002)).unwrap();
    s.with(|tx| seat::heard(tx, PANE, "s3", 9500)).unwrap();
    // the machine rebooted: its pane is made again under another ID, with no agent in it
    s.with(|tx| seat::lost(tx, "b", Some("tmux:local:t:%2"), 9600)).unwrap();
    let seat = now(&s);
    assert_eq!((seat.pane.as_deref(), seat.mark.as_deref()), (Some("tmux:local:t:%2"), Some("m1")), "it keeps its mark");
    assert_eq!(due(&seat, here(None), 9600, 60), Due::Start { why: "its terminal server restarted".into(), failed: None });
    assert_eq!(causes(&s), [("s3".into(), "a new conversation".into(), false), ("s2".into(), "its agent exited".into(), false), ("s1".into(), "turned on".into(), false)]);
    // a tmux started anew names other panes with old IDs: the seat's is none of them
    s.with(|tx| seat::all_lost(tx, "tmux:local:other:", 9601)).unwrap();
    assert!(now(&s).pane.is_some(), "another server's");
    s.with(|tx| seat::all_lost(tx, "tmux:local:t:", 9601)).unwrap();
    assert_eq!(now(&s).pane, None);
    assert!(matches!(due(&now(&s), here(None), 9600, 60), Due::Start { .. }));
    // turned off while its agent still worked, it ended with its server: its chapter too
    assert!(started(&s, 9700));
    s.with(|tx| seat::heard(tx, PANE, "s4", 9701)).unwrap();
    press(&s, false).unwrap();
    s.with(|tx| seat::lost(tx, "b", None, 9800)).unwrap();
    assert_eq!((now(&s).state, now(&s).again), (State::Off, None));
    assert!(causes(&s).iter().all(|(.., going)| !going), "{:?}", causes(&s));
}

#[test]
fn ac318_a_look_that_is_out_of_date_starts_and_fails_nothing() {
    let s = billing("late");
    press(&s, true).unwrap();
    assert!(started(&s, 1000));
    // a look at the minute's end found it silent, and asks its screen while its agent reports
    let silent = now(&s);
    assert!(row(&silent, true, false, false, None)["says"].as_str().unwrap().contains("asks something"));
    s.with(|tx| seat::heard(tx, PANE, "s1", 1060)).unwrap();
    assert_eq!(s.with(|tx| seat::failed(tx, &silent, "silent", 1061)).unwrap(), None);
    assert!(s.with(|tx| seat::starting(tx, &silent, PANE, "m1", &[], "silent", 1061)).unwrap().is_none());
    assert_eq!((now(&s).started, now(&s).heard, causes(&s).len()), (1000, true, 1), "it goes on");
    assert_eq!(row(&now(&s), true, false, false, None)["says"], "Starting a new chapter…", "its question was answered; the owner's keys wait for its brief");
    // given up after three, its agent reports after all: it is kept as any
    for at in [2000, 2001, 2002] {
        let was = now(&s);
        s.with(|tx| seat::failed(tx, &was, "silent", at)).unwrap();
    }
    assert_eq!(row(&now(&s), false, false, false, None)["state"], "stopped");
    assert!(s.with(|tx| seat::heard(tx, PANE, "s2", 2003)).unwrap());
    assert_eq!((now(&s).cause.is_some(), row(&now(&s), false, false, false, None)["state"] == "on"), (false, true));
    assert!(matches!(due(&now(&s), Seen::Here { exit: Some(0) }, 9000, 60), Due::Start { .. }));
}

#[test]
fn ac318_three_failed_starts_in_ten_minutes_stop_it_until_restart() {
    let s = billing("fails");
    press(&s, true).unwrap();
    let fail = |at| { let was = now(&s); s.with(move |tx| seat::failed(tx, &was, "its agent ended with exit 1", at)).unwrap() == Some(true) };
    assert!(!fail(1000) && !fail(1300));
    assert!(!fail(1601), "the first is over ten minutes old");
    assert!(fail(1700), "the third within ten minutes");
    assert!(!fail(1701), "said once");
    let seat = now(&s);
    assert_eq!(due(&seat, Seen::Gone, 1702, 60), Due::Nothing);
    assert!(!started(&s, 1703), "and nothing starts it");
    let shown = row(&seat, false, false, false, None);
    assert_eq!((shown["says"].as_str(), shown["state"].as_str()), (Some("The Boss does not start: its agent ended with exit 1"), Some("stopped")));
    s.with(|tx| seat::restart(tx, "b")).unwrap();
    assert_eq!(due(&now(&s), Seen::Gone, 1704, 60), Due::Start { why: "restarted by the owner".into(), failed: None });
    assert!(!fail(1705), "its count begins again");
    // the report is critical, one, by the Boss's own user
    s.with(|tx| gave_up(tx, "b", "its agent ended with exit 1", "boom")).unwrap();
    let (title, critical, by): (String, bool, String) = s.with(|tx| tx.query_row("SELECT title, critical, author FROM reports", [], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?))).map_err(sql)).unwrap();
    assert_eq!((title.as_str(), critical, by.as_str()), ("The Boss of Billing does not start", true, "boss:b"));
}

#[test]
fn ac318_turned_off_its_agent_ends_and_its_row_stays() {
    let s = billing("off");
    let held = Boss::default();
    let shown = || { held.took(&s.with(seat::all).unwrap(), &Default::default()); held.row("b") };
    s.with(|tx| seat::change(tx, "b", &Change { production: Some(false), ..Change::default() })).unwrap();
    assert_eq!(shown(), None, "an answer alone makes no row");
    assert_eq!(s.with(|tx| seat::restart(tx, "b")).unwrap_err(), "The Boss is off: turn it on.");
    press(&s, true).unwrap();
    started(&s, 1000);
    s.with(|tx| seat::heard(tx, PANE, "s1", 1001)).unwrap();
    assert_eq!(shown().unwrap()["state"], "on");
    assert!(held.holds(PANE));
    press(&s, false).unwrap();
    assert_eq!(shown().unwrap()["says"], "Boss is off · its agent is ending");
    let here = |exit| Seen::Here { exit };
    assert_eq!(due(&now(&s), here(None), 2000, 60), Due::Quit);
    // turned on again while it ends: its agent keeps the seat
    press(&s, true).unwrap();
    assert_eq!((due(&now(&s), here(None), 2001, 60), now(&s).again), (Due::Nothing, None));
    press(&s, false).unwrap();
    assert_eq!(due(&now(&s), here(Some(0)), 2002, 60), Due::Off { gone: false });
    s.with(|tx| seat::off(tx, "b", false, 2003)).unwrap();
    let row = shown().unwrap();
    assert_eq!((row["state"].as_str(), row["says"].as_str(), row["key"].as_str()), (Some("off"), Some("Boss is off"), Some(PANE)));
    assert!(!held.holds(PANE));
    assert_eq!(causes(&s), [("s1".to_string(), "turned on".to_string(), false)], "its chapters stay");
    assert_eq!(due(&now(&s), here(None), 9000, 60), Due::Nothing);
    // off before its agent ever reported: its pane only closes
    press(&s, true).unwrap();
    started(&s, 3000);
    press(&s, false).unwrap();
    assert_eq!(due(&now(&s), here(None), 3001, 60), Due::Drop);
    assert_eq!(due(&now(&s), Seen::Gone, 3002, 60), Due::Off { gone: true });
}

/// A start its replacement could not follow is seen at each look: it is counted once, each try after it once.
#[tokio::test]
async fn ac318_one_failed_start_counts_once() {
    let (_, app) = crate::testutil::app_with_tasks("boss-counted");
    app.tasks.with(|tx| {
        tx.execute("INSERT INTO projects (id, name, color, dir, place) VALUES ('b', 'Billing', 1, '/w', 9)", []).map_err(sql)?;
        tx.execute("INSERT INTO agents (id, project, name, kind, command, effort, color, at_once) VALUES ('a', 'b', 'Opus', 'claude', 'claude', '', 0, 2)", []).map(drop).map_err(sql)
    }).unwrap();
    press(&app.tasks, true).unwrap();
    assert!(started(&app.tasks, ops::now()));
    app.tasks.with(|tx| tx.execute("DELETE FROM agents WHERE id = 'a'", []).map(drop).map_err(sql)).unwrap();      // no other start can be made
    let s = now(&app.tasks);
    let failed = || app.tasks.with(|tx| ops::rows(tx, "SELECT what || ': ' || why FROM boss_journal WHERE what LIKE '%failed%' ORDER BY id", [], |r| r.get::<_, String>(0))).unwrap();
    for tries in 1..=2 {
        let why = again(&app, &s, None, "its agent exited", Some("its agent ended with exit 1".into())).await.unwrap_err();
        assert_eq!((why.as_str(), failed().len()), (NO_AGENT, 1 + tries), "{:?}", failed());
    }
    assert_eq!(failed(), ["Start failed: its agent ended with exit 1".to_string(), format!("Start failed: {NO_AGENT}"), format!("Third start failed, no other follows: {NO_AGENT}")]);
}

/// The owner's own answer came between a text's Enter and its record: theirs stands (AC-326).
#[test]
fn ac326_a_text_that_answered_as_the_owner_did_is_reversed_as_it_is_kept() {
    use super::answers::{self, Answer};
    use crate::tasks::store::{DISPATCHER, HUMAN};
    let s = billing("met");
    let how = s.with(|tx| {
        let task = ops::create(tx, HUMAN, ops::NewTask { title: "Old routes".into(), project: Some("b".into()), ..Default::default() }, 1)?;
        let question = ops::log(tx, &task.key, DISPATCHER, "comment", "Which one?", Some(&serde_json::json!({"questions": true, "asked_in": "c1"})), 2)?;
        tx.execute("INSERT INTO boss_journal (id, project, at, kind, what) VALUES (1, 'b', 3, 'act', 'send_to_session')", []).map_err(sql)?;
        ops::comment(tx, HUMAN, &task.id, "Keep v1.", 4)?;
        let facts = kept::Facts { conversation: "c1".into(), tasks: vec![task.id], ..Default::default() };
        let text = kept::Kept { project: "b".into(), key: PANE.into(), text: "Take v2.".into(), facts, ..Default::default() };
        answers::typed(tx, &text, &Answer::of(&serde_json::json!({"question": question, "rule": "Take the newer."}), 1).unwrap())?;
        tx.query_row("SELECT how FROM boss_answers", [], |r| r.get::<_, Option<String>>(0)).map_err(sql)
    }).unwrap();
    assert_eq!(how.as_deref(), Some("answered by the owner"));
}
