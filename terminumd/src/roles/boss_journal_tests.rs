// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Commercial
//! A row of the journal for each call that acts, done or refused (terminum-boss.md AC-321).

use serde_json::json;

use super::super::super::tests::task_in;
use super::super::*;
use super::{call, called, seated, FOR, SEAT};
use crate::boss::seat::Change;
use crate::tasks::ops::sql;

/// api's rows of the journal that are calls, oldest first: tool, subject, why, outcome, result, whether it lasts.
type Row = (String, Option<String>, Option<String>, Option<String>, Option<String>, bool);

fn rows(app: &Shared) -> Vec<Row> {
    app.tasks.with(|tx| ops::rows(tx, "SELECT what, subject, why, outcome, result, lasting FROM boss_journal WHERE project = 'api' AND kind = 'act' ORDER BY id", [],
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
    for (why, kept) in [(None, None), (Some("  "), Some(String::new())), (Some(long.as_str()), Some("x".repeat(300)))] {
        call(&app, "add_comment", json!({"id": task, "text": "x"}), why).await.unwrap_err();
        let row = row(&app, &mut seen);
        assert_eq!((row.2, row.3.as_deref(), row.4.as_deref()), (kept, Some("refused"), Some("why is required: one line the owner will read.")));
    }
    let not_his = "Not run: this turn is not the owner's.";
    for (tool, args, subject, said) in [
        ("stop_task", json!({"id": task}), Some(task.as_str()), not_his.to_string()),
        ("update_task", json!({"id": task, "archive": "yes", "reason": "old"}), Some(&task), not_his.into()),
        ("send_to_session", json!({"session": SEAT, "text": "Go on"}), None, not_his.into()),
        ("run_task", json!({"id": far}), Some(&far), format!("{far} is outside your project.")),
        ("add_comment", json!({"id": task}), Some(&task), "text is required".into()),
        ("add_comment", json!({"id": 5, "text": "x"}), None, "id must be a string".into()),
        ("add_comment", json!({"id": "the owner said yes", "text": "x"}), None, "No task …".into()),
        ("run_task", json!({"id": "API-999", "comment": "Go on"}), None, "No task API-999".into()),
        ("run_task", json!({"id": task, "agent": "the owner's approved one"}), Some(&task), "Your project's pool has no agent \"…\": Opus.".into()),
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
    {
        let mut going = std::pin::pin!(call(&app, "add_comment", json!({"id": task, "text": "x"}), FOR));
        assert!(futures_util::poll!(going.as_mut()).is_pending());
    }
    for _ in 0..200 {
        if rows(&app).first().is_some_and(|r| r.3.is_some()) {
            break;
        }
        tokio::time::sleep(std::time::Duration::from_millis(20)).await;
    }
    assert_eq!(rows(&app), [act("add_comment", Some(&task), "done", &format!("Comment kept on {task}."), false)]);
    assert_eq!(count(&app, "SELECT count(*) FROM events WHERE kind = 'comment'"), 1);
}
