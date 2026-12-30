// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Commercial
//! A card's call from its proposal to its end (terminum-boss.md AC-333), by the Boss's own ask_owner and the page's routes.

use axum::body::Body;
use axum::http::Request;
use serde_json::json;
use tower::ServiceExt;

use super::*;
use crate::boss::seat::{self, Change};
use crate::roles::boss::tests::{on, seated, sonnet, FOR};
use crate::roles::bossact::STALE;
use crate::roles::bossturn::Word;
use crate::roles::tests::task_in;

const SCHEDULE: &str = "SCH-1";

/// api with its Boss in a turn of its own, a second agent, a schedule of a human's and a task of theirs.
struct Board {
    app: Shared,
    task: String,
}

impl Board {
    fn new(tag: &str) -> Board {
        let (app, _) = seated(tag);
        let task = app.tasks.with(|tx| {
            sonnet(tx)?;
            let nightly = json!({"title": "Nightly", "body": "Run the tests.", "project": "api", "agent": "a2", "cron": "0 3 * * *", "budget_minutes": 30});
            let given = crate::tasks::schedules::Given::of(tx, &nightly, 1)?;
            crate::tasks::schedules::add(tx, crate::tasks::store::HUMAN, &given, 1)?;
            task_in(tx, "api", "Old");
            Ok(task_in(tx, "api", "Refunds"))
        }).unwrap();
        Board { app, task }
    }

    async fn ask(&self, more: Value) -> Result<String, String> {
        let mut args = json!({"about": "The nightly run is red.", "why_you": "It is your routine.", "recommended": "Pause it: three red nights."});
        args.as_object_mut().unwrap().extend(more.as_object().unwrap().clone());
        on(&self.app, Word::Own, false, "ask_owner", args, None).await
    }

    /// A card that holds the call: its number.
    async fn card(&self, tool: &str, args: Value) -> i64 {
        let said = self.ask(json!({"act": {"tool": tool, "arguments": args}})).await.unwrap_or_else(|no| panic!("{tool}: {no}"));
        said.strip_prefix("Proposed as card ").and_then(|s| s.split(':').next()).unwrap().parse().unwrap()
    }

    async fn pauses(&self) -> i64 {
        self.card("update_schedule", json!({"schedule": SCHEDULE, "paused": "yes"})).await
    }

    /// The owner's press on the page: its cards, or why not.
    async fn press(&self, card: i64, how: &str) -> Result<Value, String> {
        let request = Request::post(format!("/api/task-projects/api/boss/cards/{card}{how}")).header("content-type", "application/json").body(Body::from(r#"{"answer": "Yes."}"#)).unwrap();
        let said = crate::boss::routes().with_state(self.app.clone()).oneshot(request).await.unwrap();
        let ok = said.status().is_success();
        let body: Value = serde_json::from_slice(&axum::body::to_bytes(said.into_body(), usize::MAX).await.unwrap()).unwrap();
        if ok && body["error"].is_null() { Ok(body) } else { Err(body["error"].as_str().unwrap_or_default().to_string()) }
    }

    fn sql(&self, change: &str) {
        self.app.tasks.with(|tx| tx.execute_batch(change).map_err(sql)).unwrap();
    }

    fn one<T: rusqlite::types::FromSql>(&self, query: &str) -> T {
        self.app.tasks.with(|tx| tx.query_row(query, [], |r| r.get(0)).map_err(sql)).unwrap()
    }

    /// What became of the card's call, as the page has it.
    fn act(&self, card: i64) -> Value {
        let cards: Value = self.app.tasks.with(|tx| Ok(json!(cards::list(tx, "api", 0)?))).unwrap();
        cards.as_array().unwrap().iter().find(|c| c["id"] == card).unwrap()["act"].clone()
    }

    fn paused(&self) -> bool {
        self.one("SELECT paused FROM schedules WHERE number = 1")
    }

    fn wakes(&self) -> Vec<(String, String)> {
        self.app.tasks.with(|tx| ops::rows(tx, "SELECT kind, data FROM boss_wakes ORDER BY id", [], |r| Ok((r.get(0)?, r.get(1)?)))).unwrap()
    }
}

#[tokio::test]
async fn ac333_a_card_holds_one_call_that_waits_for_the_owner_and_no_other() {
    let b = Board::new("act-refused");
    let web = b.app.tasks.with(|tx| Ok(task_in(tx, "web", "web's"))).unwrap();
    let archive = |id: &str| json!({"tool": "update_task", "arguments": {"id": id, "archive": "yes", "reason": "done"}});
    for (act, no) in [
        (json!("update_schedule"), "act: {tool, arguments}, one call"),
        (json!({"tool": "update_schedule", "arguments": "SCH-1"}), "act: {tool, arguments}, one call"),
        (json!({"tool": "update_schedule", "arguments": {}, "then": {}}), "act: {tool, arguments}, one call"),
        (json!({"tool": "finish_task"}), "No tool is named \"finish_task\"."),
        (json!({"tool": "list_schedules"}), "act: list_schedules is no call for a card: it only reads."),
        (json!({"tool": "run_task", "arguments": {"id": b.task, "agent": "Sonnet"}}), "act: run_task is no call for a card: you may call it in any turn."),
        (json!({"tool": "ask_owner"}), "act: ask_owner is no call for a card"),
        (json!({"tool": "update_task", "arguments": {"id": b.task, "severity": "P1"}}), "act: update_task is no call for a card"),
        (json!({"tool": "create_agent", "arguments": {"name": "X", "kind": "claude", "command": "claude\u{202e}"}}), "act has control or invisible characters."),
        (json!({"tool": "create_agent", "arguments": {"name": "X", "kind": "claude", "command": format!("claude --key {}{}", "ghp_", "A1b2".repeat(9))}}), "act holds what looks like a secret"),
        (json!({"tool": "create_schedule", "arguments": {"title": "Long", "text": "x".repeat(12_000), "agent": "Sonnet", "cron": "0 3 * * *"}}), "act is 12"),
        (archive(&web), "WEB-1 is outside your project."), (archive("API-999"), "No task"),
        (json!({"tool": "update_schedule", "arguments": {"schedule": "SCH-9", "paused": "yes"}}), "Your project has no schedule \"SCH-9\""),
        // what no press may do either
        (json!({"tool": "update_agent", "arguments": {"agent": "Opus", "command": "claude --x"}}), "That agent holds your own seat"),
        (json!({"tool": "delete_agent", "arguments": {"agent": "Opus"}}), "That agent holds your own seat"),
    ] {
        let said = b.ask(json!({"act": act})).await.expect_err(&act.to_string());
        assert!(said.starts_with(no), "{act}: {said}");
    }
    let said = b.ask(json!({"act": {"tool": "delete_schedule", "arguments": {"schedule": SCHEDULE}}, "default_at": "2099-01-01 09:00"})).await.unwrap_err();
    assert!(said.starts_with("default_at goes with no act"), "{said}");
    assert_eq!(b.one::<i64>("SELECT count(*) FROM boss_cards"), 0);
}

#[tokio::test]
async fn ac333_a_confirm_runs_the_exact_call_once_and_its_row_keeps_it() {
    let b = Board::new("act-confirm");
    let card = b.pauses().await;
    let act = b.act(card);
    assert_eq!(act, json!({"call": {"tool": "update_schedule", "arguments": {"schedule": SCHEDULE, "paused": "yes"}}, "says": "Change the routine SCH-1 “Nightly” (Every day at 03:00): paused → “yes”.", "how": null, "outcome": null, "result": null}));
    assert!(!b.paused(), "nothing ran at the proposal");
    assert_eq!(b.press(card, "").await.unwrap_err(), "This card holds a call: Confirm or Decline it.", "words confirm nothing");
    // two pages at once: one press counts
    let (one, two) = tokio::join!(b.press(card, "/confirm"), b.press(card, "/confirm"));
    assert_eq!([&one, &two].iter().filter(|p| p.is_ok()).count(), 1);
    assert_eq!(one.and(two).unwrap_err(), cards::TAKEN);
    assert!(b.paused());
    let act = b.act(card);
    assert_eq!((&act["how"], &act["outcome"]), (&json!("confirmed"), &json!("done")), "{act}");
    assert!(act["result"].as_str().unwrap().starts_with("SCH-1"), "{act}");
    for how in ["/confirm", "/decline", ""] {
        assert_eq!(b.press(card, how).await.unwrap_err(), cards::TAKEN, "{how}");
    }
    let rows = b.app.tasks.with(|tx| ops::rows(tx, "SELECT owner, call, why, outcome FROM boss_journal WHERE what = 'update_schedule'", [], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?, r.get::<_, String>(2)?, r.get::<_, String>(3)?)))).unwrap();
    assert_eq!(rows.len(), 1);
    assert_eq!((rows[0].0.as_str(), rows[0].2.as_str(), rows[0].3.as_str()), ("confirm", "Pause it: three red nights.", "done"));
    assert_eq!(serde_json::from_str::<Value>(&rows[0].1).unwrap(), act["call"]);
    assert!(b.wakes().is_empty(), "a Confirm wakes nobody: the brief says what became of it");
    let brief = b.app.tasks.with(|tx| Ok(json!(cards::of_brief(tx, "api", ops::now())?))).unwrap();
    assert!(brief[0]["call"].as_str().unwrap().starts_with("Change the routine SCH-1") && brief[0]["result"].as_str().unwrap().starts_with("SCH-1"), "{brief}");
    assert_eq!(b.press(99, "/confirm").await.unwrap_err(), cards::GONE);
    b.ask(json!({})).await.unwrap();
    assert_eq!(b.press(card + 1, "/confirm").await.unwrap_err(), "That card holds no call.");
}

#[tokio::test]
async fn ac333_every_kind_of_call_runs_at_a_confirm_as_it_stands_on_the_card() {
    let b = Board::new("act-kinds");
    let mut ran = Vec::new();
    let other: String = b.app.tasks.with(|tx| Ok(ops::get(tx, &tx.query_row("SELECT id FROM tasks WHERE title = 'Old'", [], |r| r.get::<_, String>(0)).map_err(sql)?)?.id)).unwrap();
    for (tool, args, says, query) in [
        ("create_agent", json!({"name": "Haiku", "kind": "claude", "command": "claude --model haiku", "week_limit": "5"}), "Add an agent to the pool: ", "SELECT command = 'claude --model haiku' FROM agents WHERE name = 'Haiku'"),
        ("update_agent", json!({"agent": "Sonnet", "command": "claude --model sonnet"}), "Change the pool's agent Sonnet: command → “claude --model sonnet”. Its command runs in your login shell at each start.", "SELECT command = 'claude --model sonnet' FROM agents WHERE id = 'a2'"),
        ("update_project_setup", json!({"language": "German"}), "Change the project's setup: language → “German”.", "SELECT count(*) FROM projects WHERE id = 'api' AND language = 'German'"),
        ("update_task", json!({"id": b.task, "archive": "yes", "reason": "It is done."}), &format!("Archive {} “Refunds”: It is done. Its DONE subtasks go with it", b.task), "SELECT archived_at IS NOT NULL FROM tasks WHERE title = 'Refunds'"),
        ("move_task_to_project", json!({"id": other, "project": "web", "reason": "web's"}), &format!("Move {other} “Old” to the project web."), "SELECT project = 'web' FROM tasks WHERE title = 'Old'"),
        ("create_schedule", json!({"title": "Weekly", "text": "x", "agent": "Sonnet", "cron": "0 4 * * 1", "budget_minutes": "30"}), "Add a routine: ", "SELECT author = 'boss:api' OR author IN (SELECT id FROM users WHERE id LIKE 'boss:%') FROM schedules WHERE number = 2"),
        ("delete_schedule", json!({"schedule": SCHEDULE}), "Delete the routine SCH-1 “Nightly”", "SELECT deleted_at IS NOT NULL FROM schedules WHERE number = 1"),
        ("delete_agent", json!({"agent": "Haiku"}), "Take the agent Haiku out of the pool.", "SELECT count(*) = 0 FROM agents WHERE name = 'Haiku'"),
    ] {
        let card = b.card(tool, args).await;
        assert!(b.act(card)["says"].as_str().unwrap().starts_with(says), "{tool}: {}", b.act(card)["says"]);
        b.press(card, "/confirm").await.unwrap();
        assert_eq!(b.act(card)["outcome"], "done", "{tool}: {}", b.act(card));
        assert!(b.one::<bool>(query), "{tool}");
        ran.push(tool);
    }
    // the others' cards: roles/bossact.rs must say in words, and hold, each that waits for the owner
    ran.extend(["promote_queued_task", "stop_task", "update_schedule", "run_schedule", "close_session", "set_supervisor_charter"]);
    for tool in crate::roles::MANAGER_TOOLS.into_iter().filter(|tool| crate::roles::bossturn::waits(tool, &json!({})) && !crate::roles::reads(tool)) {
        assert!(ran.contains(&tool), "{tool}");
    }
}

#[tokio::test]
async fn ac333_a_decline_and_seven_days_run_nothing_and_wake_the_boss_with_which() {
    let b = Board::new("act-no");
    let (declined, late, seen) = (b.pauses().await, b.pauses().await, b.pauses().await);
    b.press(declined, "/decline").await.unwrap();
    assert_eq!(b.press(declined, "/confirm").await.unwrap_err(), cards::TAKEN);
    // a second short of 7 days it waits; then a press comes too late, and with none the beat closes it
    let now: i64 = b.one("SELECT max(at) FROM boss_cards");
    let is = |at| b.app.tasks.with(|tx| is_late(tx, "api", at)).unwrap();
    assert!(!is(now + WAITS - 1) && is(now + WAITS));
    b.sql(&format!("UPDATE boss_cards SET at = at - {WAITS} WHERE id IN ({late}, {seen})"));
    b.press(late, "/confirm").await.unwrap();
    b.app.tasks.with(|tx| pass(tx, "api", ops::now())).unwrap();
    assert!(!is(ops::now()));
    assert_eq!([declined, late, seen].map(|c| b.act(c)["how"].clone()), ["declined", "late", "late"].map(Value::from));
    assert_eq!((b.paused(), b.one::<i64>("SELECT count(*) FROM boss_journal WHERE owner = 'confirm'")), (false, 0));
    let wakes = b.wakes();
    assert_eq!(wakes.iter().map(|(kind, data)| (kind.as_str(), serde_json::from_str::<Value>(data).unwrap()["card"].as_i64().unwrap())).collect::<Vec<_>>(), [("declined", declined), ("late", late), ("late", seen)]);
}

#[tokio::test]
async fn ac333_a_call_whose_ground_changed_does_not_run() {
    let archive = |b: &Board| ("update_task", json!({"id": b.task, "archive": "yes", "reason": "done"}));
    let pause = |_: &Board| ("update_schedule", json!({"schedule": SCHEDULE, "paused": "yes"}));
    let agent = |_: &Board| ("update_agent", json!({"agent": "Sonnet", "command": "claude --x"}));
    let setup = |_: &Board| ("update_project_setup", json!({"language": "German"}));
    type Case<'a> = (&'a str, &'a dyn Fn(&Board) -> (&'static str, Value), &'a str, Option<&'a str>);
    let run = |_: &Board| ("run_schedule", json!({"schedule": SCHEDULE}));
    let charter = |_: &Board| ("set_supervisor_charter", json!({"revision": "0", "charter": r#"{"mission": "Bills are right."}"#}));
    let cases: [Case; 20] = [
        ("title", &archive, "UPDATE tasks SET title = 'Refunds, now' WHERE title = 'Refunds'", Some(STALE)),
        ("text", &archive, "UPDATE tasks SET body = 'more' WHERE title = 'Refunds'", Some(STALE)),
        ("status", &archive, "UPDATE tasks SET status = 'WAIT FOR HUMAN' WHERE title = 'Refunds'", Some(STALE)),
        ("run", &archive, "INSERT INTO runs (id, project, agent_id, kind, command, folder, state) VALUES ('r9', 'api', 'a2', 'claude', 'claude', '/w', 'left'); INSERT INTO run_tasks (run, task) SELECT 'r9', id FROM tasks WHERE title = 'Refunds'", Some(STALE)),
        ("wait", &archive, "INSERT INTO run_waits (task, agent_id, project, status, body, at, pos) SELECT id, 'a2', 'api', 'TODO', '{}', 1, 1 FROM tasks WHERE title = 'Refunds'", Some(STALE)),
        ("question", &archive, "INSERT INTO events (id, task, author, kind, text, data, at) SELECT 'q9', id, 'dispatcher', 'comment', 'Which?', '{\"questions\": true}', 1 FROM tasks WHERE title = 'Refunds'", Some(STALE)),
        ("subtask", &archive, "UPDATE tasks SET parent = (SELECT id FROM tasks WHERE title = 'Refunds') WHERE title = 'Old'", Some(STALE)),
        ("runs on", &run, "UPDATE agents SET command = 'claude --y' WHERE id = 'a2'", Some(STALE)),
        ("charter", &charter, "INSERT INTO supervisor_settings (project, revision, pack) VALUES ('api', 1, '{}')", Some(STALE)),
        ("severity", &archive, "UPDATE tasks SET severity = 'P1' WHERE title = 'Refunds'", None),
        ("words", &pause, "UPDATE schedules SET body = 'Run them all.' WHERE number = 1", Some(STALE)),
        ("time", &pause, "UPDATE schedules SET cron = '0 5 * * *' WHERE number = 1", Some(STALE)),
        ("paused", &pause, "UPDATE schedules SET paused = 1 WHERE number = 1", Some(STALE)),
        ("fired", &pause, "UPDATE schedules SET last_due = last_due + 86400 WHERE number = 1", None),
        ("command", &agent, "UPDATE agents SET command = 'claude --y' WHERE id = 'a2'", Some(STALE)),
        ("replaced", &agent, "UPDATE agents SET name = 'Old' WHERE id = 'a2'; INSERT INTO agents (id, project, name, kind, command, effort, color, at_once) VALUES ('a3', 'api', 'Sonnet', 'claude', 'claude', '', 1, 1)", Some(STALE)),
        ("gone", &agent, "DELETE FROM schedules; DELETE FROM agents WHERE id = 'a2'", Some("Your project's pool has no agent \"Sonnet\"")),
        ("deleted", &pause, "UPDATE schedules SET deleted_at = 1 WHERE number = 1", Some("Your project has no schedule \"SCH-1\"")),
        ("language", &setup, "UPDATE projects SET language = 'Dutch' WHERE id = 'api'", Some(STALE)),
        ("another field", &setup, "UPDATE projects SET dir = '/other' WHERE id = 'api'", None),
    ];
    for (what, call, change, no) in cases {
        let b = Board::new(&format!("act-stale-{}", what.replace(' ', "-")));
        let card = { let (tool, args) = call(&b); b.card(tool, args).await };
        b.sql(change);
        let state = || b.one::<String>("SELECT group_concat(command) || (SELECT coalesce(group_concat(paused), '') FROM schedules) || (SELECT coalesce(language, '') FROM projects WHERE id = 'api') || (SELECT group_concat(coalesce(archived_at, 0)) FROM tasks) FROM agents");
        let before = state();
        b.press(card, "/confirm").await.unwrap();
        let act = b.act(card);
        match no {
            Some(no) => {
                assert!(act["result"].as_str().unwrap().starts_with(no), "{what}: {act}");
                assert_eq!((&act["how"], &act["outcome"]), (&json!("confirmed"), &json!("refused")), "{what}");
                assert_eq!(before, state(), "{what}: nothing ran");
            }
            None => assert_eq!(act["outcome"], "done", "{what}: {act}"),
        }
    }
}

#[tokio::test]
async fn ac333_a_call_s_ground_is_judged_again_where_it_writes() {
    let b = Board::new("act-between");
    let card = b.pauses().await;
    let taken = b.app.tasks.with(|tx| take(tx, "api", card, None, ops::now())).unwrap().unwrap();
    b.sql("UPDATE schedules SET cron = '0 5 * * *' WHERE number = 1");
    runs(&b.app, taken).await;
    let act = b.act(card);
    assert_eq!((act["result"].as_str(), act["outcome"].as_str(), b.paused()), (Some(STALE), Some("refused"), false), "{act}");
    // so is what no word allows
    let card = b.card("update_agent", json!({"agent": "Sonnet", "command": "claude --x"})).await;
    let taken = b.app.tasks.with(|tx| take(tx, "api", card, None, ops::now())).unwrap().unwrap();
    b.sql("UPDATE boss_seats SET agent = 'a2'");
    runs(&b.app, taken).await;
    assert!(b.act(card)["result"].as_str().unwrap().starts_with("That agent holds your own seat"), "{}", b.act(card));
    assert_eq!(b.one::<String>("SELECT command FROM agents WHERE id = 'a2'"), "claude");
}

/// Judged at the press too: a tool that reaches tmux first runs none of it.
#[tokio::test]
async fn ac333_a_call_whose_ground_changed_is_not_given_to_run() {
    let b = Board::new("act-taken");
    let card = b.pauses().await;
    b.sql("UPDATE schedules SET cron = '0 5 * * *' WHERE number = 1");
    assert!(b.app.tasks.with(|tx| take(tx, "api", card, None, ops::now())).unwrap().is_none());
    assert_eq!((b.act(card)["result"].as_str(), b.act(card)["outcome"].as_str()), (Some(STALE), Some("refused")));
}

#[tokio::test]
async fn ac333_a_confirm_whose_page_goes_away_runs_whole() {
    let b = Board::new("act-gone");
    let card = b.pauses().await;
    let mut press = Box::pin(confirm(State(b.app.clone()), Path(("api".into(), card))));
    assert!(futures_util::poll!(&mut press).is_pending());
    drop(press);
    tokio::time::timeout(std::time::Duration::from_secs(10), async { while b.act(card)["outcome"] != "done" { tokio::time::sleep(std::time::Duration::from_millis(10)).await; } }).await.expect("it ran to its end");
    assert!(b.paused());
}

#[tokio::test]
async fn ac333_a_restart_in_the_middle_leaves_the_outcome_not_known_and_runs_nothing_again() {
    let b = Board::new("act-unknown");
    let card = b.pauses().await;
    b.app.tasks.with(|tx| take(tx, "api", card, None, ops::now())).unwrap().unwrap();
    let outcome = |up: i64| b.app.tasks.with(|tx| Ok(cards::list(tx, "api", up)?[0]["act"]["outcome"].clone())).unwrap();
    assert_eq!((outcome(0), outcome(ops::now() + 1)), (json!("running"), json!("unknown")));
    assert_eq!(b.press(card, "/confirm").await.unwrap_err(), cards::TAKEN);
    assert!(!b.paused());
}

#[tokio::test]
async fn ac333_a_card_is_called_off_where_the_owner_decided_otherwise_or_turned_the_boss_off() {
    let b = Board::new("act-off");
    let about = b.card("update_task", json!({"id": b.task, "archive": "yes", "reason": "done"})).await;
    let another = b.pauses().await;
    let key = b.app.tasks.with(|tx| ops::key_of(tx, &b.task)).unwrap();
    b.app.tasks.with(|tx| decided(tx, "api", &[key], Place::default(), ops::now())).unwrap();
    assert_eq!((b.act(about)["how"].as_str(), b.act(another)["how"].as_str()), (Some("called off"), None));
    assert_eq!(b.press(about, "/confirm").await.unwrap_err(), cards::TAKEN);
    // where the seat has no pane yet, a press may come again; off, none is left to press
    b.sql("UPDATE boss_seats SET pane_key = NULL");
    assert_eq!(b.press(another, "/confirm").await.unwrap_err(), STARTING);
    b.app.tasks.with(|tx| seat::change(tx, "api", &Change { on: Some(false), ..Change::default() }).map(drop)).unwrap();
    assert_eq!(b.act(another)["how"], "called off");
    assert!(!b.paused() && b.wakes().is_empty(), "nobody is there to wake");
}

/// A call on a session is about it, and about the conversation that ran there, wherever it is resumed.
#[test]
fn ac333_a_call_on_a_session_is_about_its_pane_and_its_conversation() {
    let relies = json!({"session": {"key": "tmux:local:t:%3", "conversation": "conv-1"}});
    for (conversation, pane, is) in [(None, Some("tmux:local:t:%3"), true), (Some("conv-1"), Some("tmux:local:t:%9"), true), (Some("conv-2"), Some("tmux:local:t:%9"), false), (None, None, false)] {
        assert_eq!(bossact::is_about(&relies, &[], Place { conversation, pane }), is, "{conversation:?} {pane:?}");
    }
}

/// The Boss's subagent, or another conversation in its pane, proposes nothing.
#[tokio::test]
async fn ac333_only_the_main_agent_proposes() {
    let b = Board::new("act-sub");
    let args = json!({"about": "a", "why_you": "b", "recommended": "c", "act": {"tool": "delete_schedule", "arguments": {"schedule": SCHEDULE}}});
    assert!(on(&b.app, Word::Turn, true, "ask_owner", args, FOR).await.unwrap_err().starts_with("Not done: only the Boss's main agent"));
    assert_eq!(b.one::<i64>("SELECT count(*) FROM boss_cards"), 0);
}
