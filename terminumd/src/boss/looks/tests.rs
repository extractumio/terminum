// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Commercial
//! When a look is due, what holds it back, and what follows one that is missed (terminum-boss.md AC-324), by a clock the
//! tests move; with tmux and a seat: scripts/e2e_boss_look.py.

use serde_json::{json, Value};

use super::super::wakes::tests::{billing, ends, prompts, SEAT, SEVEN};
use super::super::wakes::{given, Told};
use super::*;
use crate::boss::brief;
use crate::plans::Update;

const MIN: i64 = 60;

fn seat_of(app: &Shared) -> Seat {
    crate::boss::tests::now(&app.tasks)
}

/// The last digest was taken `minutes` ago.
fn taken_ago(app: &Shared, minutes: i64) {
    app.tasks.with(|tx| tx.execute("UPDATE boss_seats SET digest_at = ?1", [ops::now() - minutes * MIN]).map_err(sql)).unwrap();
}

/// The list's row of %7.
fn lists(app: &Shared, row: Value) {
    let mut it = json!({"id": SEVEN, "agent": "claude", "title": "importer", "state": "done"});
    it.as_object_mut().unwrap().extend(row.as_object().unwrap().clone());
    *app.layout.write() = json!([{"items": [it, {"id": SEAT, "agent": "claude", "state": "working"}]}]);
}

fn plans(app: &Shared, statuses: &[&str]) {
    let items = statuses.iter().map(|s| ("step".to_string(), (*s).to_string())).collect();
    app.plans.mcp(SEVEN, "claude", Some("one"), Update { items: Some(items), ..Update::default() }, ops::now() as u64);
}

async fn every(app: &Shared) -> Option<i64> {
    due(app, &seat_of(app)).await.unwrap().map(|s| s / MIN)
}

#[tokio::test]
async fn ac324_a_look_is_due_after_15_minutes_while_anything_is_active_and_after_50_otherwise() {
    let app = billing("look-rhythm");
    for (row, what) in [(json!({"state": "working"}), "an agent works"), (json!({"state": "waiting"}), "it asks in the middle of its turn"), (json!({"background": true}), "its turn left work running")] {
        lists(&app, row);
        taken_ago(&app, 14);
        assert_eq!(every(&app).await, None, "{what}");
        taken_ago(&app, 15);
        assert_eq!(every(&app).await, Some(15), "{what}");
    }
    // the seat's own turn is no activity of the project's
    lists(&app, json!({}));
    for (minutes, comes) in [(15, None), (49, None), (50, Some(50))] {
        taken_ago(&app, minutes);
        assert_eq!(every(&app).await, comes, "nothing is active, {minutes} min");
    }
    plans(&app, &["completed", "in_progress"]);
    taken_ago(&app, 15);
    assert_eq!(every(&app).await, Some(15), "a plan under 100%");
    plans(&app, &["completed", "completed"]);
    assert_eq!(every(&app).await, None, "a plan that is done");
    // its agent gone, its plan's rest is nobody's
    plans(&app, &["completed", "in_progress"]);
    lists(&app, json!({"agent": null}));
    assert_eq!(every(&app).await, None);
    lists(&app, json!({"state": "working"}));
    for not_there in ["cause = 'its agent ended'", "again = 'its agent exited'", "heard = 0", "state = 'ending'"] {
        app.tasks.with(|tx| tx.execute(&format!("UPDATE boss_seats SET {not_there}"), []).map_err(sql)).unwrap();
        assert_eq!(every(&app).await, None, "{not_there}");
        app.tasks.with(|tx| tx.execute("UPDATE boss_seats SET cause = NULL, again = NULL, heard = 1, state = 'on'", []).map_err(sql)).unwrap();
    }
}

/// What is expected is no activity: its session's row may say its agent works, as it does of any work left running.
#[tokio::test]
async fn ac332_what_an_expected_process_leaves_is_no_activity() {
    let app = billing("look-expects");
    let now = ops::now();
    app.tasks.with(|tx| {
        tx.execute("UPDATE session_stays SET began_at = 0", []).map_err(sql)?;
        ends(tx, "one", "p1", "ended", now - 60)
    }).unwrap();
    plans(&app, &["completed", "in_progress"]);
    lists(&app, json!({"state": "working", "background": true}));
    taken_ago(&app, 15);
    assert_eq!(every(&app).await, Some(15), "no mark");
    app.tasks.with(|tx| tx.execute("INSERT INTO expected (project, life, title, what, until, by, procs, made_at, conversation, turn)
        SELECT 'b', r.life, 't', 'the dev server', ?1, 'session', '[]', 0, c.id, 'p1' FROM conversations c JOIN conversation_runs r ON r.conversation = c.id WHERE c.session = 'one'", [now + 600]).map_err(sql)).unwrap();
    assert_eq!(every(&app).await, None, "15 min");
    taken_ago(&app, 50);
    assert_eq!(every(&app).await, Some(50));
    taken_ago(&app, 15);
    lists(&app, json!({"state": "working", "subagents": 1}));
    assert_eq!(every(&app).await, Some(15), "its subagents work");
    // a later turn's plan is not what the mark is of
    lists(&app, json!({}));
    app.tasks.with(|tx| prompts(tx, SEVEN, "one", "p2", now - 30).and_then(|()| ends(tx, "one", "p2", "ended", now - 20))).unwrap();
    assert_eq!(every(&app).await, Some(15));
    plans(&app, &["completed", "completed"]);
    assert_eq!(every(&app).await, None);
}

#[test]
fn ac324_a_look_is_missed_after_two_intervals_with_nothing_that_holds_it_back() {
    let mut c = Clock::default();
    let every = 15 * MIN;
    let beat = |c: &mut Clock, due: bool, held: bool, now: i64| { c.beat((1, 1), due, now); c.missed(held, every, now) };
    for now in 0..90 { assert!(!beat(&mut c, false, false, now * 10)); }
    for now in 90..180 { assert!(!beat(&mut c, true, false, now * 10), "{now}"); }
    assert!(beat(&mut c, true, false, 1800), "15 minutes after the first was due");
    // the owner's draft, or the Boss's turn, and it counts from its end
    assert!(!beat(&mut c, true, true, 1810));
    assert!(!beat(&mut c, true, false, 1820) && c.due == Some(1810));
    // terminumd was away, or the machine slept: nobody knows whether one was held back
    assert!(!beat(&mut c, true, false, 9000) && c.due == Some(9000));
    // its agent was started anew, however fast: it has an interval of its own
    c.beat((1, 2), true, 9010);
    assert!(!c.missed(false, every, 9010) && c.due == Some(9010));
    // a digest was taken: all begins anew
    c.draft = true;
    c.beat((2, 2), false, 9020);
    assert_eq!(c, Clock { from: (2, 2), beat: 9020, ..Clock::default() });
}

#[tokio::test]
async fn ac324_a_seat_that_takes_none_is_restarted_once_then_reported_once() {
    let app = billing("look-missed");
    let digest = ops::now() - 31 * MIN;
    taken_ago(&app, 31);
    let restart = |was: &Seat| {
        let mut was = was.clone();
        was.missed = Some(Missed::Restarted);
        app.tasks.with(|tx| seat::starting(tx, &was, SEAT, "mark", &["claude".into()], "no look since 10:15", ops::now())).unwrap().is_some()
    };
    let report = |was: &Seat| app.tasks.with(|tx| reported(tx, was, ops::now())).unwrap();
    let reports = || app.tasks.with(|tx| ops::rows(tx, "SELECT title, summary, critical FROM reports", [], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?, r.get::<_, bool>(2)?)))).unwrap();
    let was = seat_of(&app);
    // a start that cannot be made is a failed one, and no restart: its agent's kind is another by now, say
    app.tasks.with(|tx| seat::failed(tx, &was, seat::NO_AGENT, ops::now())).unwrap();
    assert_eq!(seat_of(&app).missed, None);
    assert!(restart(&seat_of(&app)));
    let since = none_since(digest, ops::now());
    let now = seat_of(&app);
    assert_eq!(now.missed, Some(Missed::Restarted));
    assert_eq!(said(&now, false, "The Boss is starting".into()), format!("{since} · The Boss is starting"));
    assert!(!restart(&was), "once");
    app.tasks.with(|tx| tx.execute("UPDATE boss_seats SET heard = 1", []).map_err(sql)).unwrap();
    // a digest it took meanwhile, or a start: it is judged anew
    for meanwhile in ["digest_at = digest_at + 1", "started_at = started_at + 1", "again = 'restarted by the owner'"] {
        let as_it_was = seat_of(&app);
        app.tasks.with(|tx| tx.execute(&format!("UPDATE boss_seats SET {meanwhile}"), []).map_err(sql)).unwrap();
        assert!(!report(&as_it_was), "{meanwhile}");
    }
    app.tasks.with(|tx| tx.execute("UPDATE boss_seats SET again = NULL, digest_at = ?1", [digest]).map_err(sql)).unwrap();
    // it started again, and takes none still
    assert!(reports().is_empty());
    assert!(report(&seat_of(&app)));
    let was = seat_of(&app);
    assert_eq!((was.missed, was.again.clone(), said(&was, true, String::new())), (Some(Missed::Reported), None, since.clone()), "its row says it on");
    assert_eq!(reports(), [("The Boss of Billing takes no look".to_string(), format!("{since}: it was restarted once, and takes none still."), true)]);
    // the next digest it takes, or the owner's press, ends it
    app.tasks.with(|tx| taken(tx, "b", &Shown { look: false, fires: Vec::new() }, ops::now())).unwrap();
    assert_eq!(said(&seat_of(&app), false, String::new()), "");
    app.tasks.with(|tx| tx.execute("UPDATE boss_seats SET missed = 'reported'", []).map_err(sql)).unwrap();
    app.tasks.with(|tx| seat::restart(tx, "b")).unwrap();
    assert_eq!(seat_of(&app).missed, None);
}

#[tokio::test]
async fn ac324_the_row_says_what_holds_a_look_back() {
    let app = billing("look-row");
    let on = seat_of(&app);
    assert_eq!(said(&on, true, String::new()), "Looks paused: your draft");
    assert_eq!(said(&on, false, String::new()), "", "nothing while a turn runs");
    assert_eq!(said(&on, true, "The Boss has not read its brief: press Restart".into()), "The Boss has not read its brief: press Restart");
    let mut off = on.clone();
    (off.state, off.missed) = (State::Off, Some(Missed::Reported));
    assert_eq!(said(&off, true, "Boss is off".into()), "Boss is off");
    let yesterday = none_since(1_800_000_000 - 86_400, 1_800_000_000);
    assert!(yesterday.starts_with("No look since 2027-01-1") && yesterday.len() > none_since(1_800_000_000, 1_800_000_000).len(), "{yesterday}");
}

#[tokio::test]
async fn ac324_a_digest_that_was_shown_restarts_the_clock_and_a_look_has_its_row() {
    let app = billing("look-taken");
    let now = ops::now();
    let rows = || app.tasks.with(|tx| ops::rows(tx, "SELECT j.what || ' ' || coalesce(j.outcome, 'open') || ' ' || coalesce(j.result, '') || ' ' || l.turn FROM boss_journal j JOIN boss_looks l ON l.row = j.id ORDER BY j.id", [], |r| r.get::<_, String>(0))).unwrap();
    let take = |turn| app.tasks.with(|tx| begun(tx, "b", ("boss", turn), now)).unwrap();
    // whatever it came with: a prompt, or the brief
    for by in ["Given to the Boss with a prompt.", "Given to the Boss with its brief."] {
        taken_ago(&app, 40);
        app.tasks.with(|tx| given(tx, "b", &Told { digest: Some(Shown { look: false, fires: Vec::new() }), ..Told::default() }, by, now)).unwrap();
        assert_eq!((seat_of(&app).digest, seat_of(&app).look, rows().len()), (now, None, 0), "a wake's has none, and restarts the clock");
    }
    take("p2");
    let look = seat_of(&app).look;
    assert_eq!((look.is_some(), rows()), (true, vec!["Look open  p2".to_string()]));
    take("p3");
    assert_eq!(rows(), ["Look refused Over before terminum read its answer. p2", "Look open  p3"], "one is open at a time");
    // the conversation ends: a restart, a new one, the end of the seat's agent
    assert!(app.tasks.with(|tx| seat::heard(tx, SEAT, "boss2", now)).unwrap());
    assert_eq!((seat_of(&app).look, rows()[1].clone()), (None, "Look refused Over before terminum read its answer. p3".to_string()));
    // a brief that brings no wake shows no digest: the look comes in its time
    taken_ago(&app, 40);
    app.tasks.with(|tx| given(tx, "b", &Told::default(), "Given to the Boss with its brief.", now)).unwrap();
    assert_eq!(seat_of(&app).digest, now - 40 * MIN);
}

#[test]
fn ac324_the_look_s_words_carry_nothing_and_are_terminumd_s() {
    assert_eq!(WORDS, "Look.");
    assert!(super::super::ours("Look.") && !super::super::ours("Look at this.") && !brief::asks(WORDS));
}
