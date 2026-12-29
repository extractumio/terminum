// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Commercial
use super::*;
use crate::dispatcher::plan::{step, Act, Facts};
use crate::dispatcher::runs::Run;
use crate::tasks::ops::{sql, NewTask};
use crate::tasks::store::HUMAN;

const PREFIX: &str = "tmux:local:t:";

fn known(who: &[(&str, &str)]) -> Closers {
    let all = Closers::default();
    for (pane, who) in who {
        all.put(&format!("{PREFIX}{pane}"), (who.to_string(), Instant::now()));
    }
    all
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
        let why = |id: &str| tx.query_row("SELECT e.text FROM events e JOIN tasks t ON t.id = e.task WHERE t.slug = ?1 AND e.kind = 'why' ORDER BY e.rowid DESC LIMIT 1",
            [id], |r| r.get::<_, String>(0)).map_err(sql);
        assert_eq!(why(&ids[0])?, "Its session was closed by alex with this task open, without a result.");
        assert_eq!(why(&ids[1])?, "Its session was closed by Opus reviewer · manager with this task open, without a result.");
        assert_eq!(why(&ids[2])?, "Its session closed with this task open, without a result: its shell ended or tmux closed it, nobody in terminum did.");
        Ok(())
    }).unwrap();
}

#[test]
fn ac205_a_run_whose_window_closed_says_who_closed_it() {
    let gone = |who: Option<&str>| Facts { pane: false, closed_by: who.map(str::to_string), identity: Some("a1".into()), ..Default::default() };
    let run = |status: &str| Run { task: "T".into(), status: status.into(), server_id: Some("a1".into()), pane_key: Some(format!("{PREFIX}%1")), ..Default::default() };
    let failed = |who| match step(&mut run("IN PROGRESS"), &gone(who)).pop() { Some(Act::Fail { words, .. }) => words, other => panic!("{other:?}") };
    assert_eq!(failed(Some("alex")), "Its window was closed by alex.");
    assert_eq!(failed(None), "Its window was closed: its shell ended or tmux closed it, nobody in terminum did.");
    assert_eq!(step(&mut run("DONE"), &gone(Some("Alex"))), [Act::Say("Session ended: its window was closed by Alex.".into())], "a name keeps its letters");
}

#[tokio::test]
async fn ac113_a_close_that_failed_is_nobody_s_and_a_server_started_anew_forgets() {
    let (_, app) = crate::testutil::app_with_tasks("closed-failed");
    let key = |pane: &str| format!("{PREFIX}{pane}");
    assert!(close(&app, &key("%1"), "alex").await.is_err(), "no such session");
    assert_eq!(app.dispatcher.closers.who(&key("%1")), None);
    app.dispatcher.closers.put(&key("%1"), ("alex".into(), Instant::now()));
    assert!(close(&app, &key("%1"), "sam").await.is_err(), "pressed on another page as well");
    assert_eq!(app.dispatcher.closers.who(&key("%1")).as_deref(), Some("alex"), "the first did it");
    let run = |pane: Option<&str>| Run { pane_key: pane.map(key), ..Default::default() };
    assert_eq!([Some("%1"), Some("%2"), None].map(|pane| start_lost(&app, &run(pane))), ["its window was closed by alex", "its window is gone", "its window is gone"], "a start says it too");
    app.dispatcher.closers.put("tmux:devbox:default:%1", ("alex".into(), Instant::now()));
    app.dispatcher.closers.forget(PREFIX);
    assert_eq!((app.dispatcher.closers.who(&key("%1")), app.dispatcher.closers.who("tmux:devbox:default:%1").as_deref()), (None, Some("alex")), "its numbers name other panes; another server's stay");
}
