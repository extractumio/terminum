// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Commercial
use super::*;
use crate::dispatcher::plan::{step, Act, Facts};
use crate::dispatcher::runs::{self, Phase, Run};
use crate::tasks::ops::{sql, NewTask};
use crate::tasks::store::HUMAN;

const PREFIX: &str = "tmux:local:t:";

fn known(who: &[(&str, &str)]) -> Closers {
    let all = Closers::default();
    for (pane, who) in who {
        all.did(&format!("{PREFIX}{pane}"), who);
    }
    all
}

/// Why task `id` failed, as its history says it.
fn why(tx: &Transaction, id: &str) -> Result<String, String> {
    tx.query_row("SELECT e.text FROM events e JOIN tasks t ON t.id = e.task WHERE t.slug = ?1 AND e.kind = 'why' ORDER BY e.rowid DESC LIMIT 1", [id], |r| r.get(0)).map_err(sql)
}

#[test]
fn ac113_a_task_whose_session_closed_says_who_closed_it() {
    crate::tasks::store::Store::open(crate::testutil::fresh_store_path("closed-by")).with(|tx| {
        let mut ids = Vec::new();
        for pane in ["%1", "%2", "%3"] {
            let t = ops::create(tx, HUMAN, NewTask { title: format!("in {pane}"), ..Default::default() }, 1)?;
            ops::link(tx, HUMAN, &t.id, Some(&format!("{PREFIX}{pane}")), 1)?;
            ops::move_to(tx, HUMAN, &t.id, "IN PROGRESS", 1)?;
            ids.push(t.id);
        }
        let closers = known(&[("%1", "alex"), ("%2", "Opus reviewer · manager")]);
        assert_eq!(sessions_closed(tx, PREFIX, &HashSet::new(), &closers, 500)?, 3);
        assert_eq!(why(tx, &ids[0])?, "Its session was closed by alex with this task open, without a result.");
        assert_eq!(why(tx, &ids[1])?, "Its session was closed by Opus reviewer · manager with this task open, without a result.");
        assert_eq!(why(tx, &ids[2])?, "Its session closed with this task open, without a result; terminum has no record of who closed it: its shell may have ended (exit, Ctrl+D), or tmux closed it.");
        Ok(())
    }).unwrap();
}

/// Two press at once: the one tmux answered is named, whoever asked first.
#[test]
fn ac113_of_two_who_close_at_once_the_one_tmux_answered_is_named() {
    let all = Closers::default();
    all.asked("k", "alex");
    all.asked("k", "Reviewer · manager");
    assert_eq!(all.who("k").as_deref(), Some("alex"), "asked first");
    all.did("k", "Reviewer · manager");
    assert_eq!(all.who("k").as_deref(), Some("Reviewer · manager"));
}

/// tmux ends with its last pane, and terminumd starts it anew: the close is still who's it was, as it was written at once.
#[test]
fn ac113_the_last_session_of_a_server_closed_says_who_closed_it() {
    crate::tasks::store::Store::open(crate::testutil::fresh_store_path("closed-last")).with(|tx| {
        let mut ids = Vec::new();
        for pane in ["%1", "%2"] {
            let t = ops::create(tx, HUMAN, NewTask { title: format!("in {pane}"), ..Default::default() }, 1)?;
            ops::link(tx, HUMAN, &t.id, Some(&format!("{PREFIX}{pane}")), 1)?;
            ops::move_to(tx, HUMAN, &t.id, "IN PROGRESS", 1)?;
            ids.push(t.id);
        }
        for pane in ["%1", "%9"] {
            assert_eq!(closed_in(tx, &format!("{PREFIX}{pane}"), "alex", 2)?, None, "no run of Dispatcher's");
        }
        assert_eq!(crate::tasks::projects::links_dropped(tx, PREFIX, 2)?, 2);
        assert_eq!(why(tx, &ids[0])?, "Its session was closed by alex with this task open, without a result.");
        assert_eq!(why(tx, &ids[1])?, SERVER_ANEW);
        Ok(())
    }).unwrap();
}

/// A run at work in `pane`, its conversation known, its server last seen as "a1", of a task in each of `statuses`: its ID, theirs.
fn at_work(tx: &Transaction, pane: &str, statuses: &[&str]) -> Result<(String, Vec<String>), String> {
    let (r, tasks) = runs::tests::working(tx, pane, &vec!["at work"; statuses.len()]);
    runs::change(tx, &r.id, |r| (r.server_id, r.agent_session) = (Some("a1".into()), Some("c1".into())))?;
    for (t, status) in tasks.iter().zip(statuses) {
        ops::move_to(tx, DISPATCHER, &t.id, status, 3)?;
    }
    Ok((r.id, tasks.into_iter().map(|t| t.id).collect()))
}

/// What the walk does with run `id` once its server ended and is back as another, which has no pane of it.
fn back(tx: &Transaction, id: &str) -> Result<Vec<Act>, String> {
    let live = runs::live(tx)?.into_iter().find(|r| r.id == id);
    Ok(live.map(|mut r| step(&mut r, &Facts { identity: Some("b2".into()), ..Default::default() })).unwrap_or_default())
}

/// Closed in terminum, a window ends its run at once: its server, which ends with its last window and comes back as another,
/// or is restored with that window made again, finds nothing there to resume.
#[test]
fn ac205_a_run_whose_window_was_closed_with_its_server_is_not_resumed() {
    for restored in [false, true] {
        crate::tasks::store::Store::open(crate::testutil::fresh_store_path("closed-run-last")).with(|tx| {
            let (closed, mine) = at_work(tx, "1", &["IN PROGRESS", "DONE"])?;
            let (cut_off, other) = at_work(tx, "2", &["IN PROGRESS"])?;
            assert_eq!(closed_in(tx, &format!("{PREFIX}%1"), "alex", 4)?.map(|r| r.id), Some(closed.clone()));
            if restored {
                crate::tasks::projects::links_restored(tx, PREFIX, &[("%1".into(), "%7".into()), ("%2".into(), "%8".into())], 5)?;
                assert_eq!(runs::by_id(tx, &closed)?.pane_key, Some(format!("{PREFIX}%7")), "still a worker's pane (terminum-agents.md AC-174)");
            } else {
                crate::tasks::projects::links_dropped(tx, PREFIX, 5)?;
            }
            assert_eq!([&mine[0], &mine[1], &other[0]].map(|id| ops::get(tx, id).unwrap().status), ["FAILED", "DONE", "IN PROGRESS"], "what was done stays done");
            assert_eq!((runs::by_id(tx, &closed)?.state, why(tx, &mine[0])?.as_str()), (Phase::Closed, "Its window was closed by alex."));
            assert_eq!(back(tx, &closed)?, []);
            assert_eq!(back(tx, &cut_off)?, [Act::Resume { identity: "b2".into() }], "the server ended under the other, which goes on");
            Ok(())
        }).unwrap();
    }
}

/// One closed while it starts is its start's to fail, and says who closed it before its server's end can drop the pane it is known by.
#[tokio::test]
async fn ac113_a_window_closed_while_its_run_starts_says_who_closed_it() {
    let (root, app) = crate::testutil::app_with_tasks("closed-starting");
    let id = app.tasks.with(|tx| {
        let (r, tasks) = runs::tests::working(tx, "1", &["starting"]);
        runs::change(tx, &r.id, |r| r.state = Phase::Starting)?;
        Ok(tasks[0].id.clone())
    }).unwrap();
    let key = format!("{PREFIX}%1");
    app.dispatcher.closers.did(&key, "alex");
    ended(&app, &key, "alex").await;
    app.tasks.with(|tx| {
        assert_eq!((ops::get(tx, &id)?.status.as_str(), why(tx, &id)?.as_str()), ("FAILED", "Session did not start: its window was closed by alex"));
        Ok(())
    }).unwrap();
    drop(app);
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn ac205_a_run_whose_window_closed_says_who_closed_it() {
    let gone = |who: Option<&str>| Facts { pane: false, closed_by: who.map(str::to_string), identity: Some("a1".into()), ..Default::default() };
    let run = |status: &str| Run { task: "T".into(), status: status.into(), server_id: Some("a1".into()), pane_key: Some(format!("{PREFIX}%1")), ..Default::default() };
    let failed = |who| match step(&mut run("IN PROGRESS"), &gone(who)).pop() { Some(Act::Fail { words, .. }) => words, other => panic!("{other:?}") };
    assert_eq!(failed(Some("alex")), "Its window was closed by alex.");
    assert_eq!(failed(None), "Its window was closed; terminum has no record of who closed it: its shell may have ended (exit, Ctrl+D), or tmux closed it.");
    assert_eq!(step(&mut run("DONE"), &gone(Some("Alex"))), [Act::Say("Session ended: its window was closed by Alex.".into())], "a name keeps its letters");
}

#[tokio::test]
async fn ac113_a_close_that_failed_is_nobody_s_and_a_server_started_anew_forgets() {
    let (_, app) = crate::testutil::app_with_tasks("closed-failed");
    let key = |pane: &str| format!("{PREFIX}{pane}");
    assert!(close(&app, &key("%1"), "alex").await.is_err(), "no such session");
    assert_eq!(app.dispatcher.closers.who(&key("%1")), None);
    app.dispatcher.closers.did(&key("%1"), "alex");
    assert!(close(&app, &key("%1"), "sam").await.is_err(), "pressed on another page as well");
    assert_eq!(app.dispatcher.closers.who(&key("%1")).as_deref(), Some("alex"), "the first did it");
    let run = |pane: Option<&str>| Run { pane_key: pane.map(key), ..Default::default() };
    assert_eq!([Some("%1"), Some("%2"), None].map(|pane| start_lost(&app, &run(pane))), ["its window was closed by alex", "its window is gone", "its window is gone"], "a start says it too");
    app.dispatcher.closers.did("tmux:devbox:default:%1", "alex");
    app.dispatcher.closers.forget(PREFIX);
    assert_eq!((app.dispatcher.closers.who(&key("%1")), app.dispatcher.closers.who("tmux:devbox:default:%1").as_deref()), (None, Some("alex")), "its numbers name other panes; another server's stay");
}
