// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Commercial
//! What a call of the Boss's may do on whose word (terminum-boss.md AC-333): in its owner's turn, in any other, and never.
//! Into and over a live session: dispatcher/answer_boss_turn_tests.rs; at a Confirm: boss/acts_tests.rs.

use serde_json::json;

use super::*;
use crate::boss::journal::{self, Show};
use crate::roles::boss::tests::{on, seated, FOR, NOT_HIS};
use crate::roles::tests::task_in;
use crate::roles::MANAGER_TOOLS;
use crate::tasks::ops::{self, sql};
use crate::tasks::schedules;
use crate::tasks::store::DISPATCHER;
use crate::tasks::voice::Voice;
use crate::boss::answers::Answer;

const CONFIRM: &str = "Not run: an agent's command and its spend limits need the owner's Confirm in every turn. Put it on a card: ask_owner {act}.";

/// The newest act of api's journal.
fn last(app: &Shared) -> Value {
    app.tasks.with(|tx| Ok(journal::page(tx, "api", Show::Acts, None, 0)?.0.swap_remove(0))).unwrap()
}

#[tokio::test]
async fn ac333_a_manager_s_tools_wait_for_the_owner_s_turn() {
    let (app, task) = seated("turn-gate");
    for tool in MANAGER_TOOLS.into_iter().filter(|tool| !OWN.contains(tool)).chain(["update_task"]) {
        let args = if tool == "update_task" { json!({"id": task, "archive": "yes", "reason": "done"}) } else { json!({}) };
        for (word, no) in [(Word::Own, if tool == "create_agent" { CONFIRM } else { NOT_HIS }), (Word::Outside, if tool == "create_agent" { CONFIRM } else { NOT_HIS_PAGE })] {
            let said = on(&app, word, false, tool, args.clone(), FOR).await.unwrap_err();
            assert!(said.starts_with(no), "{tool} on {word:?}: {said}");
        }
        assert_eq!(may(Word::Turn, tool, &args).is_ok(), tool != "create_agent", "{tool}");
    }
    // what it has in any turn, it has in each
    for word in [Word::Own, Word::Outside, Word::Turn] {
        on(&app, word, false, "add_comment", json!({"id": task, "text": "x"}), FOR).await.unwrap();
    }
    // a manager's reads too are its main agent's alone
    for (word, tool) in [(Word::Turn, "list_agents"), (Word::Turn, "get_project_setup"), (Word::Turn, "update_project_setup")] {
        assert!(on(&app, word, true, tool, json!({}), FOR).await.unwrap_err().starts_with("Not done: only the Boss's main agent"), "{tool}");
        assert!(!on(&app, word, false, tool, json!({}), FOR).await.is_err_and(|no| no.contains("main agent")), "{tool}");
    }
}

#[tokio::test]
async fn ac333_in_the_owner_s_turn_it_acts_as_the_boss_and_its_row_says_so() {
    let (app, task) = seated("turn-acts");
    let act = |tool: &'static str, args: Value| on(&app, Word::Turn, false, tool, args, FOR);
    let made = act("create_schedule", json!({"title": "Nightly", "text": "run the importer's tests", "agent": "Opus", "cron": "0 3 * * *", "budget_minutes": "30"})).await.unwrap();
    assert!(made.starts_with("SCH-1 is made"), "{made}");
    let row = last(&app);
    assert_eq!((&row["what"], &row["owner"], &row["call"], &row["why"], &row["outcome"]), (&json!("create_schedule"), &json!("turn"), &Value::Null, &json!(FOR), &json!("done")));
    let s = app.tasks.with(schedules::all).unwrap().pop().unwrap();
    assert_eq!((s.author_name.as_str(), s.by), ("api · Boss", Voice::Boss));
    act("update_project_setup", json!({"language": "German"})).await.unwrap();
    act("update_agent", json!({"agent": "Opus", "at_once": "3"})).await.expect_err("it holds the seat");
    act("update_schedule", json!({"schedule": "SCH-1", "paused": "yes"})).await.unwrap();
    act("move_task_to_project", json!({"id": app.tasks.with(|tx| Ok(task_in(tx, "api", "theirs"))).unwrap(), "project": "web", "reason": "it is web's"})).await.unwrap();
    // its own turn's rows bear no such mark
    on(&app, Word::Own, false, "add_comment", json!({"id": task, "text": "x"}), FOR).await.unwrap();
    assert_eq!(last(&app)["owner"], Value::Null);
}

#[tokio::test]
async fn ac333_it_archives_a_human_s_task_on_the_owner_s_word_alone() {
    let (app, _) = seated("turn-archive");
    let task = app.tasks.with(|tx| Ok(task_in(tx, "api", "a human's"))).unwrap();
    let archive = |word| on(&app, word, false, "update_task", json!({"id": task, "archive": "yes", "reason": "the importer is gone"}), FOR);
    let archived = || app.tasks.with(|tx| Ok(ops::get(tx, &task)?.archived_at.is_some())).unwrap();
    assert_eq!(archive(Word::Own).await.unwrap_err(), NOT_HIS);
    assert!(!archived());
    // its words stay the human's
    assert!(on(&app, Word::Turn, false, "update_task", json!({"id": task, "title": "Mine", "reason": "x"}), FOR).await.unwrap_err().contains("holds a human's words"));
    assert!(archive(Word::Turn).await.unwrap().contains("a human can bring it back"));
    assert!(archived());
    // not one that a run holds, whoever says so
    let held = app.tasks.with(|tx| tx.query_row("SELECT t.slug FROM tasks t JOIN run_tasks m ON m.task = t.id", [], |r| r.get::<_, String>(0)).map_err(sql)).unwrap();
    on(&app, Word::Turn, false, "update_task", json!({"id": held, "archive": "yes", "reason": "x"}), FOR).await.unwrap_err();
}

#[tokio::test]
async fn ac333_no_word_changes_or_deletes_the_agent_that_holds_the_seat() {
    let (app, _) = seated("turn-never");
    app.tasks.with(|tx| tx.execute("INSERT INTO agents (id, project, name, kind, command, effort, color, at_once) VALUES ('a2', 'api', 'Sonnet', 'claude', 'claude', '', 1, 1)", []).map(drop).map_err(sql)).unwrap();
    let judged = |tool: &'static str, args: Value| app.tasks.with(|tx| Ok(never(tx, "api", tool, &args))).unwrap();
    for named in ["Opus", "a1"] {
        for tool in ["update_agent", "delete_agent"] {
            assert_eq!(judged(tool, json!({"agent": named})).unwrap_err(), HOLDS_THE_SEAT, "{tool} {named}");
            assert_eq!(on(&app, Word::Turn, false, tool, json!({"agent": named}), FOR).await.unwrap_err(), HOLDS_THE_SEAT, "{tool} {named}");
        }
    }
    judged("delete_agent", json!({"agent": "Sonnet"})).unwrap();
    // though it could hold the seat no more
    app.tasks.with(|tx| tx.execute("UPDATE agents SET kind = 'codex' WHERE id = 'a1'", []).map(drop).map_err(sql)).unwrap();
    assert_eq!(judged("delete_agent", json!({"agent": "Opus"})).unwrap_err(), HOLDS_THE_SEAT);
    app.tasks.with(|tx| tx.execute("UPDATE agents SET kind = 'claude' WHERE id = 'a1'", []).map(drop).map_err(sql)).unwrap();
    // none chosen: the one its next start would take
    app.tasks.with(|tx| tx.execute("UPDATE boss_seats SET agent = NULL", []).map(drop).map_err(sql)).unwrap();
    judged("update_agent", json!({"agent": "Opus"})).unwrap();
    app.tasks.with(|tx| tx.execute("INSERT INTO supervisor_settings (project, revision, pack) VALUES ('api', 1, json_object('tiers', json_object('strong', 'a1')))", []).map(drop).map_err(sql)).unwrap();
    assert_eq!(app.tasks.with(|tx| seat::agent_of(tx, "api", None)).unwrap().map(|a| a.name).as_deref(), Some("Opus"));
    assert_eq!(judged("update_agent", json!({"agent": "Opus"})).unwrap_err(), HOLDS_THE_SEAT);
}

/// What the signed-in page alone changes has no tool, and no field of one, on any word.
#[tokio::test]
async fn ac333_no_word_reaches_what_only_the_page_changes() {
    let (app, _) = seated("turn-page");
    let kept = || app.tasks.with(|tx| tx.query_row("SELECT (SELECT json_group_array(json_array(p.id, p.name, p.dir, p.language)) FROM projects p) || (SELECT json_array(production, state, agent) FROM boss_seats)", [], |r| r.get::<_, String>(0)).map_err(sql));
    let before = kept();
    for field in ["integration", "publish", "after", "auto", "auto_dispatch", "severities", "production", "constitution", "on", "agent", "dir", "name"] {
        for word in [Word::Turn, Word::Confirm] {
            let said = on(&app, word, false, "update_project_setup", json!({(field): "x"}), FOR).await.unwrap_err();
            assert!(said.contains(field) || said.starts_with("Name a field"), "{field}: {said}");
        }
    }
    for tool in ["set_constitution", "update_constitution", "set_production", "integrate", "release", "release_hold", "set_integration", "set_auto_dispatch", "update_auto_dispatch"] {
        assert!(on(&app, Word::Turn, false, tool, json!({}), FOR).await.unwrap_err().starts_with("No tool is named"), "{tool}");
    }
    assert_eq!(kept(), before);
}

#[tokio::test]
async fn ac333_an_agent_s_command_and_limits_need_a_confirm_in_the_owner_s_turn_too() {
    let (app, _) = seated("turn-confirm");
    app.tasks.with(|tx| tx.execute("INSERT INTO agents (id, project, name, kind, command, effort, color, at_once) VALUES ('a2', 'api', 'Sonnet', 'claude', 'claude', '', 1, 1)", []).map(drop).map_err(sql)).unwrap();
    for args in [json!({"command": "claude --x"}), json!({"week_limit": "5"}), json!({"month_limit": ""})] {
        let mut args = args;
        args["agent"] = json!("Sonnet");
        assert_eq!(on(&app, Word::Turn, false, "update_agent", args.clone(), FOR).await.unwrap_err(), CONFIRM, "{args}");
    }
    assert_eq!(on(&app, Word::Turn, false, "create_agent", json!({"name": "X", "kind": "claude", "command": "claude"}), FOR).await.unwrap_err(), CONFIRM);
    on(&app, Word::Turn, false, "update_agent", json!({"agent": "Sonnet", "at_once": "2"}), FOR).await.unwrap();
}

#[tokio::test]
async fn ac333_an_answer_the_owner_dictates_is_theirs_and_no_rule_bounds_it() {
    let (app, task) = seated("turn-answer");
    app.tasks.with(|tx| {
        let t = ops::get(tx, &task)?;
        ops::log(tx, &t.key, DISPATCHER, "comment", "Which one?", Some(&json!({"questions": true, "question": {"kind": "strategic"}})), ops::now())?;
        ops::move_to(tx, DISPATCHER, &task, "WAIT FOR HUMAN", ops::now())
    }).unwrap();
    let answer = |word| on(&app, word, false, "run_task", json!({"id": task, "comment": "Take the newer."}), FOR);
    let owners = "This question is the owner's";
    assert!(answer(Word::Own).await.unwrap_err().contains(owners));
    assert!(answer(Word::Outside).await.unwrap_err().contains(owners));
    // no tmux is here to go on in: what stops it comes after AC-326's judgement
    let said = answer(Word::Turn).await.err().unwrap_or_default();
    assert!(!said.contains(owners), "{said}");
    let (kept, answers): (i64, i64) = app.tasks.with(|tx| tx.query_row("SELECT (SELECT count(*) FROM events WHERE kind = 'comment' AND text = 'Take the newer.'), (SELECT count(*) FROM boss_answers)", [], |r| Ok((r.get(0)?, r.get(1)?))).map_err(sql)).unwrap();
    assert_eq!((kept, answers), (1, 0), "kept without a rule under it, and no answer of the Boss's");
    // nor does a day's silence after a reversal
    let place = crate::boss::led::Place::default;
    let judged = |answer: Option<&Answer>| app.tasks.with(|tx| Ok(crate::boss::answers::may(tx, "api", std::slice::from_ref(&task), place(), answer))).unwrap();
    judged(Some(&Answer::his())).unwrap();
    // a human's own answer that waits goes first all the same
    app.tasks.with(|tx| tx.execute("INSERT INTO answer_waits (task, session, body, why, at) VALUES (?1, 's', '{}', 'busy', 1)", [ops::key_of(tx, &task)?]).map(drop).map_err(sql)).unwrap();
    assert!(judged(Some(&Answer::his())).unwrap_err().starts_with("A human answered this question"));
}

/// A schedule the Boss made on the owner's word: its runs say whose words they are, and are its work (AC-327).
#[tokio::test]
async fn ac333_a_boss_s_schedule_s_runs_say_its_words_are_the_boss_s() {
    let (app, _) = seated("turn-voice");
    on(&app, Word::Turn, false, "create_schedule", json!({"title": "Nightly", "text": "run the tests", "agent": "Opus", "cron": "0 3 * * *", "budget_minutes": "30"}), FOR).await.unwrap();
    let s = app.tasks.with(schedules::all).unwrap().pop().unwrap();
    let words = crate::dispatcher::fire::prompt(&s, "API-9", &s.title, &s.body, false, crate::dispatcher::fire::Initiator::Due);
    assert!(words.contains("set by the project's Boss;"), "{words}");
}
