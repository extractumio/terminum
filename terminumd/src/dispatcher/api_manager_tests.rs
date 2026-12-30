// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Commercial
//! AC-179: a manager must explicitly reopen DONE; human RUN and FAILED keep their behavior. AC-319: the Boss's press
//! waits for the owner's answer.

use std::sync::Arc;
use std::time::Duration;

use axum::body::Body;
use axum::http::{Request, StatusCode};
use tower::ServiceExt;

use super::*;
use crate::dispatcher::screen::Screen;
use crate::tasks::store::{DISPATCHER, Store};
use crate::tmux::{args::quote, server::Link};

#[test]
fn ac179_rechecks_current_done_status_and_keeps_queued_reopen_consent() {
    Store::open(crate::testutil::fresh_dir("mgr-reopen-evidence").join("kanban.sqlite")).with(|tx| {
        let task = ops::create(tx, HUMAN, ops::NewTask { title: "Finished work".into(), ..Default::default() }, 1)?;
        let mut press = Press { manager: Some("manager".into()), ..Default::default() };
        press.manager_allows(tx, &task.id)?;
        // A snapshot taken before another manager finishes must not authorize its later admission.
        ops::move_to(tx, HUMAN, &task.id, "DONE", 2)?;
        let suffix = "To run it again on purpose, call run_task with reopen \"yes\".";
        assert_eq!(press.manager_allows(tx, &task.id).unwrap_err(), format!("{} is DONE. {suffix}", task.id));
        ops::comment(tx, HUMAN, &task.id, "## Outcome:\nDone, committed at abc12345.\nDone: fixed it.", 3)?;
        ops::comment(tx, HUMAN, &task.id, "A later unrelated note", 4)?;
        let why = press.manager_allows(tx, &task.id).unwrap_err();
        assert!(why.contains("Outcome: Done, committed at abc12345.") && !why.contains("unrelated") && !why.contains("fixed it"), "{why}");
        let landing = "Integrated into origin/main at acc9e390 in batch 2.";
        ops::left_queue(tx, DISPATCHER, &task.id, landing, "landed", 5)?;
        let at: String = tx.query_row("SELECT strftime('%H:%M', 5, 'unixepoch', 'localtime')", [], |r| r.get(0)).map_err(ops::sql)?;
        assert_eq!(press.manager_allows(tx, &task.id).unwrap_err(), format!("{} is DONE ({landing}; {at}). {suffix}", task.id));
        ops::comment(tx, HUMAN, &task.id, "**Outcome:** Done, checked again at def45678.", 5)?;
        assert!(press.manager_allows(tx, &task.id).unwrap_err().contains("def45678"), "newest result wins, including equal timestamps");
        for text in ["Outcome: Done, merged at abc12345.", "**Outcome:**\nDone, merged at abc12345.", "__Outcome:__ Done, merged at abc12345."] {
            ops::comment(tx, HUMAN, &task.id, text, 6)?;
            assert!(press.manager_allows(tx, &task.id).unwrap_err().contains("Outcome: Done, merged at abc12345."));
        }
        press.manager_reopen = true;
        let queued: Press = serde_json::from_value(serde_json::to_value(&press).unwrap()).unwrap();
        queued.manager_allows(tx, &task.id)?;
        let legacy: Press = serde_json::from_value(json!({"manager": "manager"})).unwrap();
        assert!(legacy.manager_allows(tx, &task.id).is_err(), "old kept presses carry no reopening consent");
        Press::default().manager_allows(tx, &task.id)?;
        Ok(())
    }).unwrap();
}

/// The Boss's press alone, one that waited for a slot too: the rule is read at each admission.
#[test]
fn ac319_the_boss_goes_on_only_once_the_owner_answered() {
    Store::open(crate::testutil::fresh_dir("boss-question-press").join("kanban.sqlite")).with(|tx| {
        let task = ops::create(tx, HUMAN, ops::NewTask { title: "Old routes".into(), ..Default::default() }, 1)?;
        let press = |by: &str| Press { manager: Some(by.into()), ..Default::default() };
        press("boss:api").manager_allows(tx, &task.id)?;
        ops::log(tx, &task.key, DISPATCHER, "comment", "Which one?", Some(&json!({"questions": true})), 2)?;
        ops::move_to(tx, DISPATCHER, &task.id, "WAIT FOR HUMAN", 2)?;
        assert_eq!(press("boss:api").manager_allows(tx, &task.id).unwrap_err(), "This question is the owner's: prepare it with add_comment.");
        press("manager:api").manager_allows(tx, &task.id)?;
        Press::default().manager_allows(tx, &task.id)?;
        // another task of the same live session, which waits with it: a press of it would go on over the question
        let beside = ops::create(tx, HUMAN, ops::NewTask { title: "New routes".into(), ..Default::default() }, 1)?;
        let like = Run { project: task.project.clone(), agent_id: "a".into(), kind: "claude".into(), ..Default::default() };
        let run = runs::add(tx, &like, &[task.key.clone(), beside.key.clone()], Default::default(), 1)?;
        runs::change(tx, &run, |r| r.state = Phase::Working)?;
        assert!(press("boss:api").manager_allows(tx, &beside.id).is_err());
        runs::change(tx, &run, |r| r.state = Phase::Closed)?;
        press("boss:api").manager_allows(tx, &beside.id)?;
        ops::comment(tx, HUMAN, &task.id, "The first.", 3)?;
        press("boss:api").manager_allows(tx, &task.id)
    }).unwrap();
}

/// A fix task and an engine request's task wait for a human or the project's manager, the Boss being neither.
/// Its answer by a rule is taken back with the run that never took it: the question is its owner's to answer still.
#[tokio::test]
async fn ac326_a_run_that_did_not_start_answered_nothing() {
    use crate::boss::{answers::{self, Answer}, led::Place};
    let (_, app) = crate::testutil::app_with_tasks("boss-answer-missed");
    let left = app.tasks.with(|tx| {
        tx.execute("INSERT INTO agents (id, project, name, kind, command, effort, color, at_once) VALUES ('a1', 'default', 'Opus', 'claude', 'claude', '', 0, 2)", []).map_err(ops::sql)?;
        let task = ops::create(tx, HUMAN, ops::NewTask { title: "Old routes".into(), ..Default::default() }, 1)?;
        let question = ops::log(tx, &task.key, DISPATCHER, "comment", "Which one?", Some(&json!({"questions": true})), 2)?;
        let like = Run { agent_id: "a1".into(), agent_name: "Opus".into(), kind: "claude".into(), project: "default".into(), prompt: Some("Go on".into()), ..Default::default() };
        let run = runs::add(tx, &like, std::slice::from_ref(&task.key), Default::default(), 3)?;
        let answer = Answer::of(&json!({"question": question, "rule": "Keep v1."}), 1).unwrap();
        tx.execute("INSERT INTO boss_journal (id, project, at, kind, what) VALUES (1, 'default', 3, 'act', 'run_task')", []).map_err(ops::sql)?;
        answers::given(tx, &answer, Some(&run), Place::default())?;
        let count = |tx: &rusqlite::Transaction| tx.query_row("SELECT count(*) FROM boss_answers", [], |r| r.get::<_, i64>(0)).map_err(ops::sql);
        let before = count(tx)?;
        crate::dispatcher::fail_start(tx, &runs::by_id(tx, &run)?, crate::dispatcher::Cause::NotStarted, "Its window was gone.")?;
        Ok((before, count(tx)?))
    }).unwrap();
    assert_eq!(left, (1, 0));
}

#[test]
fn ac238_the_boss_starts_no_task_the_supervisor_leaves_to_people() {
    Store::open(crate::testutil::fresh_dir("boss-fix-press").join("kanban.sqlite")).with(|tx| {
        let made = |title: &str| ops::create(tx, HUMAN, ops::NewTask { title: title.into(), ..Default::default() }, 1);
        let (fix, asked, other) = (made("A fix")?, made("A request")?, made("Another")?);
        tx.execute_batch(&format!("INSERT INTO supervisor_problems (id, project, title, lens, hypothesis, disproof, options, confidence, effort, state, opened_at)
                VALUES (1, 'default', 'Slow', 'flow', 'h', 'd', '[]', 1, 1, 'confirmed', 1);
            INSERT INTO supervisor_problem_tasks (problem, task) VALUES (1, '{}');
            INSERT INTO supervisor_config_changes (project, detector, class, author, at, generation, revision, proposal, replay, previous, next, task, decision)
                VALUES ('default', 'flow.failed_repeat', 'engine', 'r', 1, 1, 0, '{{}}', '{{}}', 'null', 'null', '{}', 'queued');", fix.key, asked.key)).map_err(ops::sql)?;
        let press = |by: &str| Press { manager: Some(by.into()), ..Default::default() };
        for (task, why) in [(&fix, "is the Supervisor's fix task"), (&asked, "is the Supervisor's request")] {
            let refused = press("boss:api").manager_allows(tx, &task.id).unwrap_err();
            assert!(refused.contains(why) && refused.ends_with("a human or the project's manager starts it."), "{refused}");
            press("manager:api").manager_allows(tx, &task.id)?;
            Press::default().manager_allows(tx, &task.id)?;
        }
        press("boss:api").manager_allows(tx, &other.id)
    }).unwrap();
}

#[tokio::test]
async fn ac179_done_requires_explicit_reopen_then_runs_in_private_tmux() {
    let tm = crate::testutil::Tmux::start("mgr-reopen", (120, 24), "/bin/sh").expect("private tmux");
    let log = tm.dir.join("prompts");
    let fake = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../scripts/fake_agent.py");
    let command = format!("exec python3 -I {} /usr/bin/true --prompts {}", quote(fake.to_str().unwrap()), quote(log.to_str().unwrap()));
    let pane = tm.read(&["new-window", "-d", "-P", "-F", "#{pane_id}", &command]).trim().to_string();
    let link = Link::Local { tmux: crate::config::find_program("tmux", "TM_TMUX").unwrap(), socket: tm.socket.clone(), conf: "/dev/null".into() };
    let (root, mut app) = crate::testutil::app_linked("mgr-reopen", link);
    Arc::get_mut(&mut app).unwrap().tasks = Arc::new(Store::open(root.join("kanban.sqlite")));
    let server = &app.tmux.local;
    server.sync_clients(&["main".into()]).unwrap();
    let boss = "tmux:local:test:%manager";
    let task = app.tasks.with(|tx| {
        let task = ops::create(tx, HUMAN, ops::NewTask { title: "Finished work".into(), ..Default::default() }, 1)?;
        let like = Run { project: task.project.clone(), agent_id: "test-agent".into(), kind: "claude".into(), ..Default::default() };
        let manager = runs::add(tx, &like, &[], Default::default(), 1)?;
        runs::change(tx, &manager, |r| { r.state = Phase::Working; r.pane_key = Some(boss.into()); })?;
        let run = runs::add(tx, &like, std::slice::from_ref(&task.key), Default::default(), 1)?;
        ops::link(tx, DISPATCHER, &task.id, Some(&server.key(&pane)), 1)?;
        runs::change(tx, &run, |r| { r.state = Phase::Working; r.pane_key = Some(server.key(&pane)); r.turn_over(); })?;
        ops::move_to(tx, DISPATCHER, &task.id, "DONE", 2)?;
        ops::left_queue(tx, DISPATCHER, &task.id, "Integrated into origin/main at acc9e390 in batch 2.", "landed", 2)?;
        ops::get(tx, &task.id)
    }).unwrap();
    let run = app.tasks.with(|tx| Ok(runs::last_of(tx, &task.key)?.unwrap().id)).unwrap();
    tm.read(&["set-option", "-p", "-t", &pane, "@terminum-run", &run]);
    tokio::time::timeout(Duration::from_secs(6), async {
        while !server.connected() { tokio::time::sleep(Duration::from_millis(20)).await; }
        crate::lists::refresh_server(&app, server).await;
        while gate::read(server, &pane, "claude").await != Ok(Screen::Empty) {
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
    }).await.expect("stand-in agent's empty input");

    let before = app.tasks.with(|tx| ops::history(tx, &task.id)).unwrap();
    for options in [json!({}), json!({"reopen": "no"}), json!({"fresh": "yes", "queue": "yes"})] {
        let mut args = options;
        args["id"] = json!(task.id);
        args["comment"] = json!("Do it again");
        let why = crate::roles::in_pane(&app, boss, true, false, "run_task", &args).await.unwrap_err();
        assert!(why.starts_with(&format!("{} is DONE (", task.id)) && why.contains("acc9e390") && why.ends_with("call run_task with reopen \"yes\"."), "{why}");
        app.tasks.with(|tx| {
            assert_eq!(ops::get(tx, &task.id)?.status, "DONE");
            assert_eq!(ops::history(tx, &task.id)?, before, "refusal changes nothing");
            assert!(super::super::waits::of_task(tx, &task.key)?.is_none());
            assert_eq!(runs::last_of(tx, &task.key)?.unwrap().id, run);
            Ok(())
        }).unwrap();
        assert!(!log.exists(), "nothing was typed");
    }
    let args = json!({"id": task.id, "reopen": "yes"});
    assert!(crate::roles::in_pane(&app, boss, true, false, "run_task", &args).await.unwrap().contains("runs"));
    assert_eq!(app.tasks.with(|tx| Ok(ops::get(tx, &task.id)?.status)).unwrap(), "IN PROGRESS");
    tokio::time::timeout(Duration::from_secs(6), async {
        while !std::fs::read_to_string(&log).unwrap_or_default().contains("ran it again") {
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
    }).await.expect("explicit reopen sends the prompt to the real private pane");

    for status in ["FAILED", "DONE"] {
        app.tasks.with(|tx| {
            ops::move_to(tx, DISPATCHER, &task.id, status, ops::now())?;
            runs::change(tx, &run, |r| r.turn_over()).map(drop)
        }).unwrap();
        if status == "FAILED" {
            crate::roles::in_pane(&app, boss, true, false, "run_task", &json!({"id": task.id})).await.unwrap();
        } else {
            let api = routes().with_state(app.clone());
            let response = api.oneshot(Request::post(format!("/api/tasks/{}/run", task.id)).header("Content-Type", "application/json").body(Body::from("{}")).unwrap()).await.unwrap();
            assert_eq!(response.status(), StatusCode::OK, "a human's RUN reopens DONE");
        }
        assert_eq!(app.tasks.with(|tx| Ok(ops::get(tx, &task.id)?.status)).unwrap(), "IN PROGRESS");
    }
}
