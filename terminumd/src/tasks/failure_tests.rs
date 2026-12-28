// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Commercial
use serde_json::{json, Value};

use super::*;
use crate::tasks::ops::NewTask;
use crate::tasks::store::{Store, DISPATCHER, HUMAN};

fn store(name: &str) -> Store {
    Store::open(crate::testutil::fresh_store_path(name))
}

fn task(store: &Store, title: &str) -> Task {
    store.with(|tx| {
        let t = ops::create(tx, HUMAN, NewTask { title: title.into(), ..Default::default() }, 1)?;
        ops::move_to(tx, HUMAN, &t.id, "IN PROGRESS", 2)?;
        ops::get(tx, &t.id)
    }).unwrap()
}

fn failure(store: &Store, id: &str) -> Option<Value> {
    store.with(|tx| of(tx, &ops::get(tx, id)?)).unwrap()
}

#[test]
fn ac296_a_failed_task_says_who_failed_it_why_and_how_it_runs_again() {
    let s = store("failure-says");
    let t = task(&s, "unanswered");
    assert_eq!(failure(&s, &t.id), None, "a task not FAILED has no failure");
    s.with(|tx| fail(tx, DISPATCHER, &t.id, Cause::Unanswered, "No answer in 24 hours.", 30)).unwrap();
    let f = failure(&s, &t.id).unwrap();
    assert_eq!((f["why"].clone(), f["by"].clone(), f["at"].clone(), f["cause"].clone(), f["recoverable"].clone()),
        (json!("No answer in 24 hours."), json!("Dispatcher"), json!(30), json!("unanswered"), json!(true)));
    assert_eq!(f["recover"], "Write your answer as a comment, then press Run: a new conversation starts with the task's text and its comments.", "no run of it has a conversation");
    s.with(|tx| tx.execute_batch(&format!("INSERT INTO runs (id, agent_id, kind, command, folder, agent_session, state) VALUES ('r1', 'a', 'claude', 'claude', '/w', 's1', 'closed');
        INSERT INTO run_tasks (run, task) VALUES ('r1', '{}')", t.key)).map_err(sql)).unwrap();
    assert_eq!(failure(&s, &t.id).unwrap()["recover"], "Write your answer as a comment, then press Run: it goes on in its agent's conversation.", "its last run's agent has one");
    // a later comment, an agent's or a human's, is not its reason
    s.with(|tx| ops::comment(tx, HUMAN, &t.id, "Why?", 40).map(drop)).unwrap();
    assert_eq!(failure(&s, &t.id).unwrap()["why"], "No answer in 24 hours.");
    // once it runs again, nothing says it failed
    s.with(|tx| ops::move_to(tx, DISPATCHER, &t.id, "IN PROGRESS", 50)).unwrap();
    assert_eq!(failure(&s, &t.id), None);
}

#[test]
fn ac296_each_cause_says_whether_it_can_run_again() {
    let s = store("failure-causes");
    for cause in ALL {
        let code = cause.code();
        assert_eq!(Cause::of_code(Some(code)), cause);
        let t = task(&s, code);
        s.with(|tx| fail(tx, DISPATCHER, &t.id, cause, "Why.", 30)).unwrap();
        let f = failure(&s, &t.id).unwrap();
        let recoverable = match cause {
            Cause::NotWanted | Cause::AgentSaid => json!(false),
            Cause::Unknown => Value::Null,
            _ => json!(true),
        };
        assert_eq!((f["cause"].clone(), f["recoverable"].clone()), (json!(code), recoverable.clone()), "{code}");
        let steps = f["recover"].as_str().unwrap();
        assert!(steps.ends_with('.') && (recoverable != json!(true) || steps.contains("press Run") || steps.contains("Press Run")), "{code}: {steps}");
    }
    assert_eq!(Cause::of_code(None), Cause::Unknown);
    assert_eq!(Cause::of_code(Some("a cause of a newer terminum")), Cause::Unknown);
}

#[test]
fn ac296_a_failure_stays_as_it_failed_and_a_bare_move_says_its_cause_is_unknown() {
    let s = store("failure-first");
    let t = task(&s, "twice");
    s.with(|tx| {
        fail(tx, DISPATCHER, &t.id, Cause::Budget, "Time budget of 60 minutes used: the agent was ended.", 30)?;
        fail(tx, DISPATCHER, &t.id, Cause::Interrupted, "Its window was closed.", 40)
    }).unwrap();
    let f = failure(&s, &t.id).unwrap();
    assert_eq!((f["cause"].clone(), f["why"].clone(), f["at"].clone()), (json!("budget"), json!("Time budget of 60 minutes used: the agent was ended."), json!(30)));
    let history = s.with(|tx| ops::history(tx, &t.id)).unwrap();
    assert_eq!(history.as_array().unwrap().iter().filter(|e| e["kind"] == "why").count(), 1, "the second says nothing: {history}");
    // a move with no cause (none in production: a test's setup): unknown, its own words the reason
    let bare = task(&s, "bare");
    s.with(|tx| ops::move_to(tx, DISPATCHER, &bare.id, "FAILED", 30)).unwrap();
    let f = failure(&s, &bare.id).unwrap();
    assert_eq!((f["cause"].clone(), f["recoverable"].clone(), f["why"].clone()), (json!("unknown"), Value::Null, json!("Dispatcher moved it from IN PROGRESS to FAILED")));
    assert!(f["recover"].as_str().unwrap().starts_with("Its cause was not recorded"), "{f}");
    // a later note of its mover's is not its reason: one at the move's own time, one after
    let noted = task(&s, "noted");
    s.with(|tx| {
        fail(tx, HUMAN, &noted.id, Cause::NotWanted, "A human closed it as not wanted.", 30)?;
        ops::log(tx, &noted.key, HUMAN, "why", "Its agent: codex", None, 30)?;
        ops::log(tx, &noted.key, HUMAN, "why", "Requested a run.", None, 60).map(drop)
    }).unwrap();
    assert_eq!(failure(&s, &noted.id).unwrap()["why"], "A human closed it as not wanted.");
    // a run of it that ends before its agent takes it: it failed anew, and says this failure
    assert!(s.with(|tx| again(tx, DISPATCHER, &t.id, Cause::NoConversation, "Conversation unknown could not be continued: no conversation is known", 70)).unwrap());
    let f = failure(&s, &t.id).unwrap();
    assert_eq!((f["cause"].clone(), f["why"].clone(), f["at"].clone()), (json!("no_conversation"), json!("Conversation unknown could not be continued: no conversation is known"), json!(70)));
    assert!(f["recover"].as_str().unwrap().starts_with("Press Run from scratch"), "{f}");
    let open = task(&s, "open");
    assert!(!s.with(|tx| again(tx, DISPATCHER, &open.id, Cause::NotStarted, "No.", 80)).unwrap(), "one not FAILED is not failed by it");
    assert_eq!(s.with(|tx| ops::get(tx, &open.id)).unwrap().status, "IN PROGRESS");
    // an agent's move of before its reason was required: its comment just before it, never its question nor an older comment
    let agent = s.with(|tx| ops::agent_user(tx, "claude", "api")).unwrap();
    let (said, asked) = (task(&s, "said"), task(&s, "asked"));
    s.with(|tx| {
        ops::comment(tx, &agent, &said.id, "It cannot be done: the API is gone.", 28)?;
        ops::move_to(tx, &agent, &said.id, "FAILED", 30)?;
        ops::comment(tx, &agent, &asked.id, "An old note.", 3)?;
        ops::move_to(tx, &agent, &asked.id, "FAILED", 300)
    }).unwrap();
    assert_eq!(failure(&s, &said.id).unwrap()["why"], "It cannot be done: the API is gone.");
    assert_eq!(failure(&s, &asked.id).unwrap()["why"], "claude · api moved it from IN PROGRESS to FAILED");
}

#[test]
fn ac296_an_agents_move_to_failed_needs_its_reason() {
    let s = store("failure-agent");
    let (main, other) = (task(&s, "main"), task(&s, "other"));
    let agent = s.with(|tx| ops::agent_user(tx, "claude", "api")).unwrap();
    let (sub, far) = s.with(|tx| {
        tx.execute("INSERT INTO projects (id, name, color, dir, place) VALUES ('far', 'Far', 1, '', 1)", []).map_err(sql)?;
        crate::tasks::slugs::fill(tx)?;
        let sub = ops::create(tx, HUMAN, NewTask { title: "sub".into(), parent: Some(main.id.clone()), ..Default::default() }, 3)?;
        ops::move_to(tx, HUMAN, &sub.id, "IN PROGRESS", 4)?;
        Ok((sub, ops::create(tx, HUMAN, NewTask { title: "far".into(), project: Some("far".into()), ..Default::default() }, 3)?))
    }).unwrap();
    let moved = |t: &Task, args: Value| s.with(|tx| by_agent(tx, &agent, &ops::get(tx, &t.id)?, &args, 30));
    for none in [json!({}), json!({"why": ""}), json!({"why": " \n "})] {
        let refused = moved(&other, none).unwrap_err();
        assert!(refused.starts_with(&format!("{} goes to FAILED only with its reason: execute_tool(\"move_task\", {{id, to, why}})", other.id)) && refused.contains("ask_human"), "{refused}");
    }
    assert_eq!(s.with(|tx| ops::get(tx, &other.id)).unwrap().status, "IN PROGRESS", "refused, it stays");
    // it cannot be done at all: not recoverable, in its agent's words
    moved(&other, json!({"why": "The API it needs was shut down in 2025."})).unwrap();
    let f = failure(&s, &other.id).unwrap();
    assert_eq!((f["why"].clone(), f["by"].clone(), f["cause"].clone(), f["recoverable"].clone()),
        (json!("The API it needs was shut down in 2025."), json!("claude · api"), json!("agent_said"), json!(false)));
    let long = moved(&main, json!({"why": "x".repeat(crate::tasks::attrs::REASON_MOST + 1)})).unwrap_err();
    assert_eq!(long, "why: at most 1000 characters.");
    // it depends on one that failed first: recoverable once that one is dealt with, by its main task's Run
    for (wrong, why) in [(sub.id.as_str(), "itself"), (far.id.as_str(), "another project's"), (main.id.as_str(), "one that has not failed"), ("API-999", "no such task")] {
        assert!(moved(&sub, json!({"why": "It needs the other.", "waits_for": wrong})).is_err(), "{why}");
    }
    moved(&sub, json!({"why": "It needs the other.", "waits_for": other.id})).unwrap();
    let f = failure(&s, &sub.id).unwrap();
    assert_eq!((f["cause"].clone(), f["recoverable"].clone()), (json!("blocked"), json!(true)));
    assert_eq!(f["recover"], json!(format!("It depends on {0}, which failed first. Deal with {0} as its window says, then press Run on its main task {1}: what is not DONE runs again.", other.id, main.id)));
    // a main task that waits for its subtask: its own Run
    moved(&main, json!({"why": "Its subtask cannot be done.", "waits_for": sub.id})).unwrap();
    assert!(failure(&s, &main.id).unwrap()["recover"].as_str().unwrap().contains("then press Run: what is not DONE"), "its own Run");
}

/// No task fails without its cause: outside this module and the tests, nothing moves one to FAILED by `move_to`,
/// `move_marked` or `place`.
#[test]
fn ac296_every_move_to_failed_goes_through_fail() {
    fn walk(dir: &std::path::Path, found: &mut Vec<String>) {
        for entry in std::fs::read_dir(dir).unwrap().flatten() {
            let (path, name) = (entry.path(), entry.file_name().to_string_lossy().into_owned());
            if path.is_dir() {
                walk(&path, found);
            } else if name.ends_with(".rs") && !name.ends_with("tests.rs") && name != "failure.rs" {
                let text = std::fs::read_to_string(&path).unwrap();
                let code = text.split("#[cfg(test)]").next().unwrap();   // a file's own tests stand last
                found.extend(code.lines().filter(|l| l.contains("\"FAILED\"") && ["move_to(", "move_marked(", "place(", "move_one(", "move_task(", "move_all(", "Act::Move"].iter().any(|m| l.contains(m)))
                    .map(|l| format!("{}: {}", path.display(), l.trim())));
            }
        }
    }
    let mut found = Vec::new();
    walk(&std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src"), &mut found);
    assert!(found.is_empty(), "a move to FAILED without its cause (use tasks::failure::fail):\n{}", found.join("\n"));
}

/// `t` failed in a run on agent `a` as the pool has it: its window opened, its program ended.
fn did_not_start(tx: &Transaction, t: &Task) -> Result<(), String> {
    let a = agents::in_project(tx, "a", &t.project)?.unwrap();
    let like = runs::Run { agent_id: a.id, agent_name: a.name, kind: a.kind, command: a.line, project: t.project.clone(), ..Default::default() };
    let run = runs::add(tx, &like, std::slice::from_ref(&t.key), runs::Started::of(runs::How::Run), 3)?;
    runs::change(tx, &run, |r| r.gone())?;
    fail(tx, DISPATCHER, &t.id, Cause::NotStarted, &format!("{DID_NOT_START}the program ended with exit 2\n\n```\nunexpected argument\n```"), 30)
}

#[test]
fn ac296_a_session_that_did_not_start_says_what_was_run_and_what_to_put_right() {
    let s = store("failure-start");
    let t = task(&s, "a start");
    let agent = |set: &str| s.with(|tx| tx.execute_batch(&format!("UPDATE agents SET {set} WHERE id = 'a'")).map_err(sql)).unwrap();
    s.with(|tx| {
        tx.execute("INSERT INTO agents (id, project, name, kind, command, effort, color, at_once) VALUES ('a', 'default', 'Opus', 'claude', 'codex --api-key ' || ?1, 'high', 0, 1)", [["sk", "ant", "0123456789abcdef0123456789"].join("-")]).map_err(sql)?;
        did_not_start(tx, &t)
    }).unwrap();
    let f = failure(&s, &t.id).unwrap();
    let ran = f["start"]["command"].as_str().unwrap();
    assert_eq!((&f["start"]["agent"], &f["start"]["agent_id"]), (&json!("Opus"), &json!("a")));
    assert!(ran.starts_with("codex --api-key ") && ran.ends_with(" --effort high") && !ran.contains("sk-ant-"), "as it ran, its secrets left out: {ran}");
    let steps = |id: &str| failure(&s, id).unwrap()["recover"].as_str().unwrap().to_string();
    assert_eq!(steps(&t.id), "Opus's command starts Codex, and its Kind is Claude Code: change one of them in its window, then press Run: it starts on Opus.");
    // a later run still at its start, on another agent, is not the one that failed: its command is not blamed
    let later = s.with(|tx| {
        let like = runs::Run { agent_id: "b".into(), agent_name: "Later".into(), kind: "claude".into(), command: "claude".into(), project: t.project.clone(), ..Default::default() };
        runs::add(tx, &like, std::slice::from_ref(&t.key), runs::Started::of(runs::How::Run), 35)
    }).unwrap();
    assert_eq!(failure(&s, &t.id).unwrap().get("start"), None);
    s.with(|tx| tx.execute_batch(&format!("DELETE FROM run_tasks WHERE run = '{later}'; DELETE FROM runs WHERE id = '{later}'")).map_err(sql)).unwrap();
    // put right: the steps say so, the command stays as it ran
    agent("command = 'claude'");
    assert_eq!(steps(&t.id), "Opus has another command line now. Press Run: it starts on Opus.");
    assert_eq!(failure(&s, &t.id).unwrap()["start"]["command"], ran);
    // a cause only the reason knows, a schedule's task; and Run would take another agent
    let made = s.with(|tx| {
        let v = json!({"title": "Nightly", "body": "Check.", "agent": "a", "cron": "0 3 * * *", "budget_minutes": 5});
        let (id, _) = schedules::add(tx, HUMAN, &schedules::Given::of(tx, &v, 1)?, 1)?;
        let sch = schedules::by_id(tx, &id)?;
        let made = ops::create(tx, DISPATCHER, NewTask { title: "Nightly".into(), scheduled: true, ..Default::default() }, 2)?;
        schedules::fired(tx, &sch, (2, 0), Some(&made.key), "made", None, 2)?;
        did_not_start(tx, &made)?;
        Ok(made)
    }).unwrap();
    let repeats = " SCH-1 starts Opus the same way at each firing until the cause is removed.";
    assert_eq!(steps(&made.id), format!("Remove the cause named above, then press Run: it starts on Opus.{repeats}"));
    s.with(|tx| {
        tx.execute("INSERT INTO agents (id, project, name, kind, command, color, at_once) VALUES ('b', 'default', 'Fixer', 'claude', 'claude', 1, 1)", []).map_err(sql)?;
        crate::tasks::auto::set_agent(tx, &made.id, Some("b"), 40)
    }).unwrap();
    assert_eq!(steps(&made.id), format!("Press Run: it starts on Fixer, not Opus.{repeats}"));
    s.with(|tx| tx.execute_batch("UPDATE schedules SET paused = 1").map_err(sql)).unwrap();
    assert_eq!(steps(&made.id), "Press Run: it starts on Fixer, not Opus.", "a paused one starts nothing");
    // gone from the pool: its name stays, no window to open
    s.with(|tx| tx.execute_batch("DELETE FROM agents WHERE id = 'a'").map_err(sql)).unwrap();
    let f = failure(&s, &t.id).unwrap();
    assert_eq!((&f["start"]["agent_id"], &f["recover"]), (&Value::Null, &json!("Opus is no longer in the pool. Press Run: it starts on Fixer.")));
    // a start refused before anything ran names no command, nor does a window whose folder was not there
    let refused = task(&s, "refused");
    s.with(|tx| fail(tx, DISPATCHER, &refused.id, Cause::NotStarted, "It did not start: API has no folder.", 30)).unwrap();
    let f = failure(&s, &refused.id).unwrap();
    let none = (None, &json!("Remove the cause named above, then press Run."));
    assert_eq!((f.get("start"), &f["recover"]), none);
    s.with(|tx| {
        let like = runs::Run { agent_id: "b".into(), kind: "claude".into(), command: "claude".into(), folder: "/srv/api".into(), project: "default".into(), ..Default::default() };
        let run = runs::add(tx, &like, std::slice::from_ref(&refused.key), runs::Started::of(runs::How::Run), 50)?;
        runs::change(tx, &run, |r| r.gone())?;
        again(tx, DISPATCHER, &refused.id, Cause::NotStarted, &format!("{DID_NOT_START}{}", no_folder("/srv/api")), 60)
    }).unwrap();
    let f = failure(&s, &refused.id).unwrap();
    assert_eq!(f["why"], "Session did not start: The folder /srv/api does not exist there");
    assert_eq!((f.get("start"), &f["recover"]), none);
}
