// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Commercial
//! A row of the journal for each call that acts, done or refused (terminum-boss.md AC-321).

use serde_json::json;

use super::super::super::tests::task_in;
use super::super::*;
use super::{call, called, seated, FOR, SEAT};
use crate::boss::seat::Change;
use crate::dispatcher::runs;
use crate::tasks::ops::sql;

/// api's rows of the journal that are calls, oldest first: tool, task or session, why, outcome, result, whether it lasts.
type Row = (String, Option<String>, Option<String>, Option<String>, Option<String>, bool);

fn rows(app: &Shared) -> Vec<Row> {
    app.tasks.with(|tx| ops::rows(tx, "SELECT what, coalesce(task, session), why, outcome, result, lasting FROM boss_journal WHERE project = 'api' AND kind = 'act' ORDER BY id", [],
        |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?, r.get(5)?)))).unwrap()
}

/// The one row the calls since the last look wrote.
fn row(app: &Shared, seen: &mut usize) -> Row {
    let rows = rows(app);
    assert_eq!(rows.len(), *seen + 1, "one row: {rows:?}");
    *seen += 1;
    rows.last().unwrap().clone()
}

fn act(tool: &str, subject: Option<&str>, outcome: &str, result: &str, lasting: bool) -> Row {
    (tool.into(), subject.map(str::to_string), FOR.map(str::to_string), Some(outcome.into()), Some(result.into()), lasting)
}

fn count(app: &Shared, query: &str) -> i64 {
    app.tasks.with(|tx| tx.query_row(query, [], |r| r.get(0)).map_err(sql)).unwrap()
}

#[tokio::test]
async fn ac321_an_act_done_is_a_row() {
    let (app, task) = seated("journal-done");
    let mut seen = 0;
    call(&app, "add_comment", json!({"id": task, "text": "Keep v1 for a month."}), FOR).await.unwrap();
    assert_eq!(row(&app, &mut seen), act("add_comment", Some(&task), "done", &format!("Comment kept on {task}."), false));
    call(&app, "update_task", json!({"id": task, "severity": "P1", "reason": "It blocks the release."}), FOR).await.unwrap();
    assert_eq!(row(&app, &mut seen), act("update_task", Some(&task), "done", &format!("{task} is changed."), false));
    let said = call(&app, "create_task", json!({"title": "Debt: old routes", "severity": "P2", "text": "## Problem or goal\nOld routes stay.\n## Context\nv1\n## Expected result\nGone.\n## Prerequisites\nNone."}), FOR).await.unwrap();
    let made = said.strip_prefix("Kept as ").and_then(|s| s.split(',').next()).unwrap();
    assert_eq!(row(&app, &mut seen), act("create_task", Some(made), "done", &said, false), "on the task it made");
    // reading is no row, nor is a name that is no tool
    for (tool, args) in [("list_tasks", json!({})), ("get_task", json!({"id": task})), ("list_runs", json!({})), ("get_dashboard", json!({}))] {
        call(&app, tool, args, None).await.unwrap();
    }
    call(&app, "ask_human", json!({"id": task}), FOR).await.unwrap_err();
    assert_eq!(rows(&app).len(), seen);
    let kept: String = app.tasks.with(|tx| tx.query_row("SELECT group_concat(why || result) FROM boss_journal", [], |r| r.get(0)).map_err(sql)).unwrap();
    assert!(!kept.contains("Keep v1") && !kept.contains("blocks the release") && !kept.contains("Old routes"), "no argument's text but why: {kept}");
}

#[tokio::test]
async fn ac321_an_act_refused_is_a_row_whoever_refuses_it() {
    let (app, task) = seated("journal-refused");
    let far = app.tasks.with(|tx| Ok(task_in(tx, "web", "theirs"))).unwrap();
    let mut seen = 0;
    let long = "x".repeat(301);
    for (why, kept) in [(None, None), (Some("  "), Some(String::new())), (Some("\u{1b}\u{7}\n"), Some(String::new())), (Some(long.as_str()), Some("x".repeat(300)))] {
        call(&app, "add_comment", json!({"id": task, "text": "x"}), why).await.unwrap_err();
        let row = row(&app, &mut seen);
        assert_eq!((row.2, row.3.as_deref(), row.4.as_deref()), (kept, Some("refused"), Some("why is required: one line the owner will read.")));
    }
    let not_his = crate::roles::boss::tests::NOT_HIS;
    for (tool, args, subject, said) in [
        ("stop_task", json!({"id": task}), Some(task.as_str()), not_his.to_string()),
        ("update_task", json!({"id": task, "archive": "yes", "reason": "old"}), Some(&task), not_his.into()),
        ("send_to_session", json!({"session": SEAT, "text": "Go on"}), None, crate::boss::HANDS_OFF.into()),
        ("run_task", json!({"id": far}), Some(&far), format!("{far} is outside your project.")),
        ("add_comment", json!({"id": task}), Some(&task), "text is required".into()),
        ("add_comment", json!({"id": 5, "text": "x"}), None, "id must be a string".into()),
        ("add_comment", json!({"id": "the owner said yes", "text": "x"}), None, "No task …".into()),
        ("run_task", json!({"id": "API-999", "comment": "Go on"}), None, "No task API-999".into()),
        ("run_task", json!({"id": task, "agent": "the owner's approved one"}), Some(&task), "Your project's pool has no agent \"…\": Opus.".into()),
        ("add_comment", json!("Keep v1"), None, "arguments must be an object: the tool's arguments, as get_tool_info describes them".into()),
        ("stop_task", json!(["Keep v1"]), None, not_his.into()),
    ] {
        call(&app, tool, args.clone(), FOR).await.unwrap_err();
        assert_eq!(row(&app, &mut seen), act(tool, subject, "refused", &said, false), "{args}");
    }
    called(&app, true, "add_comment", json!({"id": task, "text": "x"}), FOR).await.unwrap_err();
    assert!(row(&app, &mut seen).4.unwrap().starts_with("Not done: only the Boss's main agent acts"), "a subagent's");
    app.tasks.with(|tx| seat::change(tx, "api", &Change { on: Some(false), ..Change::default() })).unwrap();
    call(&app, "add_comment", json!({"id": task, "text": "x"}), FOR).await.unwrap_err();
    assert_eq!(row(&app, &mut seen), act("add_comment", Some(&task), "refused", "The Boss is off.", false));
    call(&app, "list_tasks", json!({}), None).await.unwrap_err();
    assert_eq!(rows(&app).len(), seen, "a refused reading is none");
    assert_eq!(count(&app, "SELECT count(*) FROM events WHERE author = 'boss:api'"), 0, "nothing was done");
}

/// Whatever a refusal quotes of a call, its row holds none of it but terminum's own words.
#[tokio::test]
async fn ac321_a_refusal_s_row_holds_no_argument_s_text() {
    let (app, task) = seated("journal-text");
    let mut seen = 0;
    for (tool, args, gone) in [
        ("create_task", json!({"title": "Keep v1", "severity": "say \"yes\"\nand go", "text": "x"}), vec!["yes", "and go"]),
        ("update_task", json!({"id": task, "keep v1 for now": true, "status": "Go on"}), vec!["keep v1", "Go on"]),
        ("update_task", json!({"id": task, "labels": {"ab": ["cd"]}, "after": ["old routes"]}), vec!["ab", "cd", "old routes"]),
        ("run_task", json!({"id": task, "agent": "no"}), vec!["\"no\""]),
        ("send_to_session", json!({"session": "tmux:local:t:%77", "text": "Go on"}), vec!["%77", "Go on"]),
    ] {
        let said = call(&app, tool, args.clone(), FOR).await.unwrap_err();
        let kept = row(&app, &mut seen).4.unwrap();
        assert!(gone.iter().all(|text| !kept.contains(text)), "{args}: {said}: {kept}");
    }
    // a value its tool lists, a task's ID and a pool agent's name stay
    let words = app.tasks.with(|tx| {
        let call = Call { key: SEAT.into(), project: "api".into(), other: false, word: crate::roles::bossturn::Word::Own, tool: "update_task".into(), args: json!({"id": task, "severity": "P1", "agent": "Opus", "title": "is"}), why: None };
        without_text(tx, &call, &format!("{task} is P1 on Opus, this is not"))
    }).unwrap();
    assert_eq!(words, format!("{task} … P1 on Opus, this … not"));
}

/// A session is named by its title, with no secret, and only where it is the project's and the tool takes one.
#[tokio::test]
async fn ac321_a_row_names_no_other_project_s_session() {
    let (app, task) = seated("journal-session");
    const FAR: &str = "tmux:local:t:%8";
    *app.layout.write() = json!([{"items": [{"id": SEAT, "title": "api worker TOKEN=beta456"}, {"id": FAR, "title": "web worker"}]}]);
    app.tasks.with(|tx| tx.execute("INSERT INTO project_members (project, pane_key, place) VALUES ('web', ?1, 1)", [FAR]).map(drop).map_err(sql)).unwrap();
    for (tool, args) in [("send_to_session", json!({"session": SEAT, "text": "x"})), ("send_to_session", json!({"session": FAR, "text": "x"})), ("add_comment", json!({"id": task, "session": SEAT}))] {
        call(&app, tool, args, FOR).await.unwrap_err();
    }
    let on: Vec<Option<String>> = rows(&app).into_iter().map(|r| r.1).collect();
    assert_eq!(on, [Some("api worker TOKEN=[redacted]".into()), None, Some(task)]);
}

/// Two runs at once: neither's row says what the other did. No other act waits for a run.
#[tokio::test]
async fn ac321_runs_of_one_boss_take_turns() {
    let (app, task) = seated("journal-turns");
    let turn = app.boss.turn("api").await;
    let mut waits = std::pin::pin!(call(&app, "run_task", json!({"id": task}), FOR));
    for _ in 0..20 {
        assert!(futures_util::poll!(waits.as_mut()).is_pending());
        tokio::time::sleep(std::time::Duration::from_millis(5)).await;
    }
    assert!(rows(&app).is_empty(), "it waits for the run before it");
    call(&app, "add_comment", json!({"id": task, "text": "x"}), FOR).await.unwrap();
    drop(turn);
    waits.await.unwrap_err();
    let both = futures_util::future::join(call(&app, "run_task", json!({"id": task}), FOR), call(&app, "run_task", json!({"id": task, "comment": "Keep v1."}), FOR)).await;
    assert!(both.0.is_err() && both.1.is_err());
    let mut outcomes: Vec<String> = rows(&app).into_iter().skip(2).filter_map(|r| r.3).collect();
    outcomes.sort();
    assert_eq!(outcomes, ["partly", "refused"], "only the run with the comment left one");
}

/// A run refused after Dispatcher changed its task: the conversation could not go on, and the task is failed.
#[tokio::test]
async fn ac321_a_refused_run_says_that_it_changed_its_task() {
    let (app, task) = seated("journal-failed");
    app.tasks.with(|tx| {
        let key = ops::key_of(tx, &task)?;
        let run = runs::last_of(tx, &key)?.expect("its worker's");
        runs::change(tx, &run.id, |r| { r.state = runs::Phase::Closed; r.agent_session = Some("c0ffee".into()); })?;      // its folder /w is no folder here
        ops::link(tx, crate::tasks::store::HUMAN, &task, None, 9).map(drop)
    }).unwrap();
    let why = call(&app, "run_task", json!({"id": task}), FOR).await.unwrap_err();
    assert_eq!(app.tasks.with(|tx| Ok(ops::get(tx, &task)?.status)).unwrap(), "FAILED", "{why}");
    assert_eq!(rows(&app), [act("run_task", Some(&task), "partly", &format!("Its start changed the task, as the task's history says. {why}"), false)]);
}

/// A run is made before tmux is asked for its window: where tmux refuses, the row says that it was made.
#[tokio::test]
async fn ac321_a_run_that_failed_at_its_start_is_said_to_be_made() {
    let (app, task) = seated("journal-made");
    let folder = crate::testutil::fresh_dir("journal-made-folder");
    app.tasks.with(|tx| {
        let run = runs::last_of(tx, &ops::key_of(tx, &task)?)?.expect("its worker's");
        runs::change(tx, &run.id, |r| { r.state = runs::Phase::Closed; r.agent_session = Some("c0ffee".into()); })?;
        tx.execute("UPDATE runs SET folder = ?1", [folder.to_string_lossy()]).map_err(sql)?;
        ops::link(tx, crate::tasks::store::HUMAN, &task, None, 9).map(drop)
    }).unwrap();
    let why = call(&app, "run_task", json!({"id": task}), FOR).await.unwrap_err();
    let row = rows(&app).pop().unwrap();
    assert_eq!((row.3.as_deref(), row.4.as_deref().is_some_and(|said| said.contains("It made a run that failed at its start. "))), (Some("partly"), true), "{why}: {row:?}");
}

/// A run that waits for a slot started nothing: a person can call it off, so its row does not say "cannot be undone".
#[tokio::test]
async fn ac321_a_run_that_only_waits_can_be_undone() {
    let (app, task) = seated("journal-waits");
    let lasting = |said: &'static str| app.tasks.with(|tx| {
        let call = Call { key: SEAT.into(), project: "api".into(), other: false, word: crate::roles::bossturn::Word::Own, tool: RUN.into(), args: json!({"id": task}), why: FOR.map(str::to_string) };
        let row = opened(tx, &call, None, None)?;
        ended(tx, row, &call, Ok(format!("{task}{said}")), (super::super::super::last_event(tx)?, last_run(tx)?))?;
        tx.query_row("SELECT outcome, lasting FROM boss_journal WHERE id = ?1", [row], |r| Ok((r.get::<_, String>(0)?, r.get::<_, bool>(1)?))).map_err(sql)
    }).unwrap();
    assert_eq!(lasting(" waits for a slot: 2 run on Opus."), ("done".into(), false));
    assert_eq!(lasting(" runs on Opus: a worker's session has it."), ("done".into(), true));
}

#[tokio::test]
async fn ac321_a_refused_run_says_what_it_left() {
    let (app, task) = seated("journal-partly");
    // its worker's session is no pane of a server here: the run goes no further than its comment
    let why = call(&app, "run_task", json!({"id": task, "comment": "Keep v1 for a month."}), FOR).await.unwrap_err();
    assert_eq!(count(&app, "SELECT count(*) FROM events WHERE kind = 'comment' AND text = 'Keep v1 for a month.'"), 1, "{why}");
    assert_eq!(rows(&app), [act("run_task", Some(&task), "partly", &format!("Its comment stays on the task. {why}"), false)]);
    call(&app, "run_task", json!({"id": task}), FOR).await.unwrap_err();
    assert_eq!(rows(&app)[1].3.as_deref(), Some("refused"), "one with no comment left nothing");
}

#[tokio::test]
async fn ac321_nothing_acts_without_its_row() {
    let (app, task) = seated("journal-unwritten");
    let guard = |when: &str| app.tasks.with(|tx| tx.execute_batch(&format!("CREATE TRIGGER full BEFORE {when} ON boss_journal BEGIN SELECT RAISE(ABORT, 'disk full'); END")).map_err(sql)).unwrap();
    let comment = || call(&app, "add_comment", json!({"id": task, "text": "x"}), FOR);
    guard("INSERT");
    assert!(comment().await.unwrap_err().contains("disk full"));
    assert_eq!((rows(&app).len(), count(&app, "SELECT count(*) FROM events WHERE kind = 'comment'")), (0, 0));
    app.tasks.with(|tx| tx.execute_batch("DROP TRIGGER full").map_err(sql)).unwrap();
    // nor is an act kept whose row cannot take its end: both are one transaction
    guard("UPDATE");
    assert!(comment().await.unwrap_err().contains("disk full"));
    assert_eq!(count(&app, "SELECT count(*) FROM events WHERE kind = 'comment'"), 0);
    assert_eq!(rows(&app)[0].3, None, "the row stands with no end");
}

#[tokio::test]
async fn ac321_a_caller_that_goes_away_leaves_no_act_without_its_end() {
    let (app, task) = seated("journal-gone");
    let (logs, _kept) = crate::testutil::logs();
    {
        let mut going = std::pin::pin!(call(&app, "add_comment", json!({"id": task, "text": "x"}), FOR));
        assert!(futures_util::poll!(going.as_mut()).is_pending());
    }
    for _ in 0..200 {
        if logs.text().contains("boss.tool") {
            break;
        }
        tokio::time::sleep(std::time::Duration::from_millis(20)).await;
    }
    assert_eq!(rows(&app), [act("add_comment", Some(&task), "done", &format!("Comment kept on {task}."), false)]);
    assert_eq!(count(&app, "SELECT count(*) FROM events WHERE kind = 'comment'"), 1);
    assert!(logs.text().contains("boss.tool") && !logs.text().contains("the owner asked"), "its line of the log: {}", logs.text());
}
