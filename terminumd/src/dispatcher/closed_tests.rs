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

/// A run of a task in progress in `pane`, its server last seen as "a1".
fn run_in(pane: &str) -> Run {
    Run { task: "T".into(), status: "IN PROGRESS".into(), kind: "claude".into(), project: "default".into(), server_id: Some("a1".into()), pane_key: Some(format!("{PREFIX}{pane}")), ..Default::default() }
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

/// tmux ends with its last pane, and terminumd starts it anew: the close is still who's it was.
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
        closed_with_server(tx, &known(&[("%1", "alex"), ("%9", "alex")]).take(PREFIX), 2)?;
        assert_eq!(crate::tasks::projects::links_dropped(tx, PREFIX, 2)?, 2);
        assert_eq!(why(tx, &ids[0])?, "Its session was closed by alex with this task open, without a result.");
        assert_eq!(why(tx, &ids[1])?, SERVER_ANEW);
        Ok(())
    }).unwrap();
}

#[test]
fn ac205_a_run_whose_window_closed_says_who_closed_it() {
    let gone = |who: Option<&str>| Facts { pane: false, closed_by: who.map(str::to_string), identity: Some("a1".into()), ..Default::default() };
    let run = |status: &str| Run { status: status.into(), ..run_in("%1") };
    let failed = |who| match step(&mut run("IN PROGRESS"), &gone(who)).pop() { Some(Act::Fail { words, .. }) => words, other => panic!("{other:?}") };
    assert_eq!(failed(Some("alex")), "Its window was closed by alex.");
    assert_eq!(failed(None), "Its window was closed; terminum has no record of who closed it: its shell may have ended (exit, Ctrl+D), or tmux closed it.");
    assert_eq!(step(&mut run("DONE"), &gone(Some("Alex"))), [Act::Say("Session ended: its window was closed by Alex.".into())], "a name keeps its letters");
}

/// Closed in terminum, a window that was its server's last ends its run: neither the walk that finds the server back
/// first, nor the links dropped before a walk, takes that for a server that ended under it.
#[test]
fn ac205_a_run_whose_window_was_closed_with_its_server_is_not_resumed() {
    let at_work = Run { state: Phase::Working, agent_session: Some("c1".into()), ..run_in("%1") };
    let back = |pane: bool, who: Option<&str>| Facts { pane, closed_by: who.map(str::to_string), identity: Some("b2".into()), ..Default::default() };
    for pane in [false, true] {
        assert!(matches!(step(&mut at_work.clone(), &back(pane, None))[..], [Act::Resume { .. }]), "nobody closed it: its server ended under it");
        assert_eq!(step(&mut at_work.clone(), &back(pane, Some("alex"))), [Act::Fail { cause: crate::dispatcher::Cause::Interrupted, words: "Its window was closed by alex.".into() }], "the new server may have a pane of its number");
    }
    crate::tasks::store::Store::open(crate::testutil::fresh_store_path("closed-run-last")).with(|tx| {
        let started = |tx: &Transaction, pane: &str, statuses: &[&str]| -> Result<(String, Vec<String>), String> {
            let tasks = statuses.iter().map(|_| ops::create(tx, HUMAN, NewTask { title: format!("in {pane}"), ..Default::default() }, 1)).collect::<Result<Vec<_>, _>>()?;
            let id = runs::add(tx, &at_work, &tasks.iter().map(|t| t.key.clone()).collect::<Vec<_>>(), Default::default(), 1)?;
            runs::change(tx, &id, |r| { r.state = Phase::Working; r.pane_key = Some(format!("{PREFIX}{pane}")); r.server_id = Some("a1".into()); })?;
            for (t, status) in tasks.iter().zip(statuses) {
                ops::link(tx, DISPATCHER, &t.id, Some(&format!("{PREFIX}{pane}")), 1)?;
                ops::move_to(tx, DISPATCHER, &t.id, status, 1)?;
            }
            Ok((id, tasks.into_iter().map(|t| t.id).collect()))
        };
        let (closed, mine) = started(tx, "%1", &["IN PROGRESS", "DONE"])?;
        let (cut_off, other) = started(tx, "%2", &["IN PROGRESS"])?;
        assert_eq!(closed_with_server(tx, &known(&[("%1", "alex")]).take(PREFIX), 2)?, 1);
        crate::tasks::projects::links_dropped(tx, PREFIX, 2)?;
        assert_eq!((runs::by_id(tx, &closed)?.state, why(tx, &mine[0])?.as_str()), (Phase::Closed, "Its window was closed by alex."));
        assert_eq!([&mine[0], &mine[1], &other[0]].map(|id| ops::get(tx, id).unwrap().status), ["FAILED", "DONE", "IN PROGRESS"], "what was done stays done");
        assert!(matches!(step(&mut runs::by_id(tx, &cut_off)?, &back(false, None))[..], [Act::Resume { .. }]), "the server ended under the other, which goes on");
        Ok(())
    }).unwrap();
}

/// A window closed just before its server ended is made again with it: its run and its task do not follow it there.
#[tokio::test]
async fn ac205_a_closed_window_made_again_with_its_server_takes_up_no_run() {
    let (root, app) = crate::testutil::app_with_tasks("closed-restored");
    let ids = app.tasks.with(|tx| ["%1", "%2"].iter().map(|pane| {
        let t = ops::create(tx, HUMAN, NewTask { title: format!("in {pane}"), ..Default::default() }, 1)?;
        let id = runs::add(tx, &run_in(pane), std::slice::from_ref(&t.key), Default::default(), 1)?;
        runs::change(tx, &id, |r| { r.state = Phase::Working; r.pane_key = Some(format!("{PREFIX}{pane}")); })?;
        ops::link(tx, DISPATCHER, &t.id, Some(&format!("{PREFIX}{pane}")), 1)?;
        ops::move_to(tx, DISPATCHER, &t.id, "IN PROGRESS", 1)?;
        Ok((id, t.id))
    }).collect::<Result<Vec<_>, String>>()).unwrap();
    app.dispatcher.closers.did(&format!("{PREFIX}%1"), "alex");
    crate::page::projects::restarted(&app, PREFIX, &[("%1".into(), "%7".into()), ("%2".into(), "%8".into())]).await;
    app.tasks.with(|tx| {
        let is = |(run, task): &(String, String)| -> Result<_, String> { let t = ops::get(tx, task)?; Ok((t.status, t.session, runs::by_id(tx, run)?.pane_key)) };
        assert_eq!(is(&ids[0])?, ("FAILED".into(), None, None), "closed: it is not the pane made in its place");
        let new = Some(format!("{PREFIX}%8"));
        assert_eq!(is(&ids[1])?, ("IN PROGRESS".into(), new.clone(), new), "the other follows its pane");
        Ok(())
    }).unwrap();
    assert_eq!(app.dispatcher.closers.who(&format!("{PREFIX}%1")), None);
    drop(app);
    std::fs::remove_dir_all(root).unwrap();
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
    assert_eq!(app.dispatcher.closers.take(PREFIX), HashMap::from([(key("%1"), "alex".to_string())]));
    assert_eq!((app.dispatcher.closers.who(&key("%1")), app.dispatcher.closers.who("tmux:devbox:default:%1").as_deref()), (None, Some("alex")), "its numbers name other panes; another server's stay");
}
