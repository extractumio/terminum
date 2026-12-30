// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Commercial
//! The Boss's questions to its owner and its answers in their place, by its own calls (terminum-boss.md AC-326).

use rusqlite::OptionalExtension;
use serde_json::json;

use super::super::*;
use super::{call, seated, FOR};
use crate::boss::answers::{self, Answer};
use crate::boss::led::Place;
use crate::boss::kept;
use crate::dispatcher::{runs, waits};
use crate::tasks::ops::sql;
use crate::tasks::store::{DISPATCHER, HUMAN};

const THEIRS: &str = "This question is the owner's: prepare it with add_comment.";
const RULE: &str = "Green, finished work is landed without asking.";
const DECIDED: &str = "The owner decided here.";

/// api's Boss with a constitution of its owner's own rules.
fn ruled(tag: &str) -> (Shared, String) {
    let (app, task) = seated(tag);
    app.tasks.with(|tx| tx.execute("INSERT INTO boss_constitutions (project, parts, rev) VALUES ('api', ?1, 1)",
        [json!({"rules": format!("Landing:\n  1.  Green, finished   work is landed without asking.\n- Keep v1 for a month.\n# {RULE}s\n"), "works": "I read it at night."}).to_string()]).map(drop).map_err(sql)).unwrap();
    (app, task)
}

/// Task `id` waits with a question of `kind`, asked in `conversation`: the question's ID.
fn asks(app: &Shared, id: &str, kind: Option<&str>, conversation: Option<&str>) -> String {
    let question = kind.map(|kind| json!({"kind": kind}));
    asks_with(app, id, question.unwrap_or(Value::Null), conversation)
}

fn asks_with(app: &Shared, id: &str, question: Value, conversation: Option<&str>) -> String {
    app.tasks.with(|tx| {
        let t = ops::get(tx, id)?;
        let event = ops::log(tx, &t.key, DISPATCHER, "comment", "Land it now, or wait?", Some(&json!({"questions": true, "question": question, "asked_in": conversation})), ops::now())?;
        if t.status != "WAIT FOR HUMAN" { ops::move_to(tx, DISPATCHER, id, "WAIT FOR HUMAN", ops::now())?; }
        Ok(event)
    }).unwrap()
}

/// What the call's words come to where the question is `question` and the rule `rule`, by the judgment every way in goes through.
fn may(app: &Shared, id: &str, place: Place, question: &str, rule: &str) -> Result<(), String> {
    let answer = Answer::of(&json!({"question": question, "rule": rule}), 1);
    app.tasks.with(|tx| Ok(answers::may(tx, "api", &[id.to_string()], place, answer.as_ref()))).unwrap()
}

fn status(app: &Shared, id: &str, to: &str) {
    app.tasks.with(|tx| tx.execute("UPDATE tasks SET status = ?2 WHERE id = ?1", (ops::key_of(tx, id)?, to)).map(drop).map_err(sql)).unwrap();
}

/// A row of the journal for an answer.
fn a_row(app: &Shared) -> i64 {
    app.tasks.with(|tx| journal::open(tx, "api", &New { kind: ACT, what: "run_task", why: FOR, ..New::default() }, ops::now())).unwrap()
}

/// The Boss's answer to `question` reached its agent.
fn answered(app: &Shared, question: &str, run: Option<&str>, place: Place) -> i64 {
    let row = a_row(app);
    app.tasks.with(|tx| {
        if let Some(run) = run { return answers::given(tx, &Answer::of(&json!({"question": question, "rule": RULE}), row).unwrap(), run); }
        // a text's, typed into a session, names no run
        tx.execute("INSERT INTO boss_answers (row, project, task, question, rule, session, conversation, given_at) SELECT ?1, t.project, t.id, q.id, ?3, ?4, ?5, ?6 FROM events q JOIN tasks t ON t.id = q.task WHERE q.id = ?2",
            (row, question, RULE, place.pane, place.conversation, ops::now())).map_err(sql)?;
        Ok(())
    }).unwrap();
    row
}

fn page(app: &Shared, row: i64) -> Value {
    app.tasks.with(|tx| Ok(journal::page(tx, "api", journal::Show::All, None, 0)?.0.into_iter().find(|r| r["id"] == row).unwrap())).unwrap()
}

#[tokio::test]
async fn ac326_a_standing_rule_answers_an_operational_question_alone() {
    let (app, task) = ruled("answer-rule");
    let q = asks(&app, &task, Some("operational"), None);
    let nowhere = Place::default();
    assert_eq!(may(&app, &task, nowhere, &q, RULE), Ok(()));
    assert_eq!(may(&app, &task, nowhere, &q, " Green, finished work\n is landed without asking. "), Ok(()), "its spaces are nothing");
    assert_eq!(may(&app, &task, nowhere, &q, "1.  Green, finished   work is landed without asking."), Ok(()), "the line as it stands, its number with it");
    for (rule, says) in [("", "no rule"), ("Land everything.", "no line of them"), ("Green, finished work", "a part of a line"), ("I read it at night.", "a line of another part"),
        ("Green, finished work is landed without asking.s", "a heading")] {
        assert_eq!(may(&app, &task, nowhere, &q, rule), Err(THEIRS.into()), "{says}");
    }
    assert_eq!(may(&app, &task, nowhere, "", RULE), Err(THEIRS.into()), "no question named");
    for (question, says) in [(json!({"kind": "strategic"}), "strategic"), (Value::Null, "no kind"), (json!({"kind": "operational", "closes": true}), "a finished result to accept")] {
        let q = asks_with(&app, &task, question, None);
        assert_eq!(may(&app, &task, nowhere, &q, RULE), Err(THEIRS.into()), "{says}");
        status(&app, &task, "FAILED");
        assert_eq!(may(&app, &task, nowhere, &q, RULE), Err(THEIRS.into()), "{says}, unanswered for a day");
    }
    let newer = asks(&app, &task, Some("operational"), None);
    assert_eq!(may(&app, &task, nowhere, &q, RULE), Err("The question changed: read it again.".into()));
    assert_eq!(may(&app, &task, nowhere, &newer, RULE), Ok(()));
    app.tasks.with(|tx| ops::comment(tx, HUMAN, &task, "Wait.", ops::now())).unwrap();
    assert_eq!(may(&app, &task, nowhere, &newer, RULE), Err("The question changed: read it again.".into()), "a human answered it");
    assert_eq!(may(&app, &task, nowhere, "", ""), Ok(()), "and the Boss goes on after them");
    assert_eq!(may(&app, &task, nowhere, "", RULE), Err("rule goes with question: the ID of the question it answers.".into()));
}

/// Every task and conversation the call goes on with is judged: a subtask, a task no longer linked to the session that asked.
#[tokio::test]
async fn ac326_the_refusal_holds_for_all_a_call_goes_on_with() {
    let (app, task) = ruled("answer-all");
    let sub = app.tasks.with(|tx| ops::create(tx, HUMAN, ops::NewTask { title: "part".into(), parent: Some(task.clone()), ..Default::default() }, 1).map(|t| t.id)).unwrap();
    let q = asks(&app, &task, Some("operational"), None);
    let part = asks(&app, &sub, Some("operational"), None);
    assert_eq!(may(&app, &task, Place::default(), &q, RULE), Err(THEIRS.into()), "its subtask asks too");
    assert_eq!(may(&app, &sub, Place::default(), &part, RULE), Ok(()));
    let (free, elsewhere) = app.tasks.with(|tx| Ok((super::task_in(tx, "api", "free"), super::task_in(tx, "api", "asked there")))).unwrap();
    asks(&app, &elsewhere, None, Some("conv-1"));
    let there = Place { conversation: Some("conv-1"), pane: None };
    assert_eq!((may(&app, &free, there, "", ""), may(&app, &free, Place::default(), "", "")), (Err(THEIRS.into()), Ok(())));
    // run_task goes on in the conversation of the task's last run
    app.tasks.with(|tx| {
        let like = runs::Run { agent_id: "a1".into(), agent_name: "Opus".into(), kind: "claude".into(), project: "api".into(), agent_session: Some("conv-1".into()), ..Default::default() };
        let id = runs::add(tx, &like, &[ops::key_of(tx, &free)?], runs::Started::default(), 2)?;
        runs::change(tx, &id, |r| r.state = runs::Phase::Closed).map(drop)
    }).unwrap();
    assert_eq!(call(&app, "run_task", json!({"id": free}), FOR).await.unwrap_err(), THEIRS);
}

/// Its answer to the question a human's kept answer is for would come before theirs.
#[tokio::test]
async fn ac326_a_human_s_kept_answer_and_waiting_run_go_first() {
    let (app, task) = ruled("answer-kept");
    let q = asks(&app, &task, Some("operational"), None);
    app.tasks.with(|tx| tx.execute("INSERT INTO answer_waits (task, session, body, why, at) VALUES (?1, 'tmux:local:t:%4', '{}', 'busy', 1)", [ops::key_of(tx, &task)?]).map(drop).map_err(sql)).unwrap();
    for (question, rule) in [(q.as_str(), RULE), ("", "")] {
        assert_eq!(may(&app, &task, Place::default(), question, rule).unwrap_err(), "A human answered this question: their answer goes in as soon as its session can take it.");
    }
    let free = app.tasks.with(|tx| Ok(super::task_in(tx, "api", "free"))).unwrap();
    let wait = |body: Value| app.tasks.with(|tx| waits::add(tx, &ops::get(tx, &free)?, "a1", "api", &body, 3)).unwrap();
    wait(json!({"comment": "Mine."}));
    assert_eq!(call(&app, "run_task", json!({"id": free, "agent": "Opus", "queue": "yes"}), FOR).await.unwrap_err(), format!("The owner's own RUN of {free} waits for a slot: it goes first."));
}

/// The call's own answer: words are needed, the rule stands under them, and one whose run never took them answers nothing.
#[tokio::test]
async fn ac326_an_answer_counts_only_once_its_agent_has_it() {
    let (app, task) = ruled("answer-missed");
    let folder = crate::testutil::fresh_dir("answer-missed-folder");
    app.tasks.with(|tx| {
        let run = runs::last_of(tx, &ops::key_of(tx, &task)?)?.expect("its worker's");
        runs::change(tx, &run.id, |r| { r.state = runs::Phase::Closed; r.agent_session = Some("c0ffee".into()); })?;
        tx.execute("UPDATE runs SET folder = ?1", [folder.to_string_lossy()]).map_err(sql)?;
        ops::link(tx, HUMAN, &task, None, 9)
    }).unwrap();
    let q = asks(&app, &task, Some("operational"), None);
    let args = |comment: Value| json!({"id": task, "question": q, "rule": RULE, "comment": comment});
    assert_eq!(call(&app, "run_task", args(Value::Null), FOR).await.unwrap_err(), "comment is required with question: the answer its agent reads.");
    assert_eq!(call(&app, "run_task", json!({"id": task, "question": 7, "rule": RULE}), FOR).await.unwrap_err(), "question must be a string");
    call(&app, "run_task", args(json!("Take the recommended option.")), FOR).await.unwrap_err();       // tmux has no such window here
    let (words, author): (String, String) = app.tasks.with(|tx| tx.query_row("SELECT e.text, u.name FROM events e JOIN users u ON u.id = e.author WHERE e.kind = 'comment' AND e.author GLOB 'boss:*'", [], |r| Ok((r.get(0)?, r.get(1)?))).map_err(sql)).unwrap();
    assert_eq!((words.as_str(), author.as_str()), ("Take the recommended option.\n\nBy the standing rule: “Green, finished work is landed without asking.”", "api · Boss"));
    let marked = || app.tasks.with(|tx| Ok(journal::page(tx, "api", journal::Show::All, None, 0)?.0.iter().any(|r| !r["answer"].is_null()))).unwrap();
    // while its start is watched it counts; the watcher's end takes it back (dispatcher's ac326), and so does a closed window
    let run = app.tasks.with(|tx| Ok(runs::last_of(tx, &ops::key_of(tx, &task)?)?.unwrap().id)).unwrap();
    assert!(marked());
    let given = || app.tasks.with(|tx| tx.query_row("SELECT given_at IS NOT NULL FROM boss_answers", [], |r| r.get::<_, bool>(0)).map_err(sql)).unwrap();
    assert!(!given(), "AC-329: not given yet");
    app.tasks.with(|tx| runs::change(tx, &run, |r| { r.state = runs::Phase::Closed; r.prompt = Some("Go".into()); }).map(drop)).unwrap();
    assert_eq!((may(&app, &task, Place::default(), &q, RULE), marked()), (Ok(()), false));
    status(&app, &task, "WAIT FOR HUMAN");
    app.tasks.with(|tx| runs::change(tx, &run, |r| r.prompt = None).map(drop)).unwrap();
    assert_eq!((may(&app, &task, Place::default(), &q, RULE), marked()), (Err(THEIRS.into()), true), "its agent took it: answered once, and asked again");
}

/// The three ways the owner decides otherwise: each is counted once, reaches the Boss in their words, stops its acts there for a
/// day and calls off what had not happened.
#[tokio::test]
async fn ac326_the_owner_s_word_against_an_answer_stops_the_boss_there_for_a_day() {
    for how in ["answered by the owner", "reopened by the owner", "marked wrong"] {
        let (app, task) = ruled(&format!("answer-{}", how.split(' ').next().unwrap()));
        let q = asks(&app, &task, Some("operational"), None);
        let there = Place { conversation: Some("conv-1"), pane: Some("tmux:local:t:%3") };
        let row = answered(&app, &q, None, there);
        assert_eq!((page(&app, row)["answer"]["rule"].as_str(), &page(&app, row)["answer"]["reversed"]), (Some(RULE), &Value::Null), "its row is marked");
        assert_eq!(page(&app, row)["answer"]["question"], "Land it now, or wait?");
        status(&app, &task, if how.starts_with("reopened") { "DONE" } else { "IN PROGRESS" });
        let (other, key) = app.tasks.with(|tx| Ok((super::task_in(tx, "api", "beside"), ops::key_of(tx, &task)?))).unwrap();
        app.tasks.with(|tx| {
            let text = |key: &str, conversation: &str, task: &str| kept::Kept { key: key.into(), project: "api".into(), title: "it".into(), text: "Go on.".into(), reason: "x".into(), at: ops::now(),
                facts: kept::Facts { conversation: conversation.into(), tasks: vec![task.into()], ..Default::default() }, ..Default::default() };
            for (pane, conversation, of) in [("tmux:local:t:%3", "x", &other), ("tmux:local:t:%5", "conv-1", &other), ("tmux:local:t:%6", "y", &task), ("tmux:local:t:%7", "z", &other)] {
                kept::keep(tx, &text(pane, conversation, of))?;
            }
            let boss = json!({"manager": "boss:api"});
            waits::add(tx, &ops::get(tx, &task)?, "a1", "api", &boss, 3)?;
            waits::add(tx, &ops::get(tx, &other)?, "a1", "api", &boss, 3)
        }).unwrap();
        let act = |id: String| { let app = app.clone(); async move { call(&app, "add_comment", json!({"id": id, "text": "x"}), FOR).await } };
        act(task.clone()).await.unwrap();
        // a call on a card about it is off with it (AC-333)
        for id in [&task, &other] {
            let archive = json!({"tool": "update_task", "arguments": {"id": id, "archive": "yes", "reason": "Done with."}});
            call(&app, "ask_owner", json!({"about": "a", "why_you": "b", "recommended": "c", "act": archive}), None).await.unwrap();
        }
        app.tasks.with(|tx| match how {
            "marked wrong" => answers::wrong(tx, "api", row, ops::now()),
            "reopened by the owner" => ops::move_to(tx, HUMAN, &task, "TODO", ops::now()),
            _ => answers::commented(tx, &key, "No: wait for the tests.", ops::now()),
        }).unwrap();
        assert_eq!(page(&app, row)["answer"]["reversed"], how);
        let remark = match how { "marked wrong" => "Wrong.", "reopened by the owner" => "Reopened.", _ => "No: wait for the tests." };
        assert_eq!(page(&app, row)["remarks"][0]["text"], remark);
        let woke: i64 = app.tasks.with(|tx| tx.query_row("SELECT count(*) FROM boss_wakes WHERE kind = 'remark'", [], |r| r.get(0)).map_err(sql)).unwrap();
        assert_eq!(woke, 1, "it hears of it");
        let left: (Vec<String>, Vec<String>) = app.tasks.with(|tx| Ok((ops::rows(tx, "SELECT pane_key FROM boss_texts", [], |r| r.get(0))?, waits::all(tx)?.into_iter().map(|w| ops::get(tx, &w.task).unwrap().id).collect()))).unwrap();
        assert_eq!(left, (vec!["tmux:local:t:%7".to_string()], vec![other.clone()]), "only what is of another task and session goes on");
        let cards: Vec<Option<String>> = app.tasks.with(|tx| ops::rows(tx, "SELECT how FROM boss_cards ORDER BY id", [], |r| r.get(0))).unwrap();
        assert_eq!(cards, [Some("called off".to_string()), None], "{how}");
        // every act on the task, and any word into that session or conversation
        assert_eq!(act(task.clone()).await.unwrap_err(), DECIDED);
        for (tool, args) in [("update_task", json!({"id": task, "severity": "P1", "reason": "x"})), ("run_task", json!({"id": task})),
            ("create_task", json!({"title": "Debt: x", "severity": "P2", "text": "x", "parent": task}))] {
            assert_eq!(call(&app, tool, args, FOR).await.unwrap_err(), DECIDED, "{tool}");
        }
        super::on(&app, super::Word::Turn, false, "add_comment", json!({"id": task, "text": "x"}), FOR).await.expect("on the owner's own word it goes on there (AC-333)");
        act(other.clone()).await.unwrap();
        assert_eq!(may(&app, &other, there, "", ""), Err(DECIDED.into()));
        assert_eq!(may(&app, &other, Place { conversation: Some("conv-1"), pane: None }, "", ""), Err(DECIDED.into()), "resumed elsewhere too");
        call(&app, "note", json!({"text": "The owner wants the tests first."}), None).await.unwrap();
        call(&app, "get_task", json!({"id": task}), None).await.unwrap();
        // once: another word there is no second reversal
        app.tasks.with(|tx| answers::commented(tx, &key, "And again.", ops::now())).unwrap();
        assert_eq!(page(&app, row)["remarks"].as_array().unwrap().len(), 1);
        assert_eq!(app.tasks.with(|tx| answers::wrong(tx, "api", row, ops::now())).unwrap_err(), "That row holds no answer of the Boss's that still stands.");
        app.tasks.with(|tx| tx.execute("UPDATE boss_answers SET reversed_at = reversed_at - 86401", []).map(drop).map_err(sql)).unwrap();
        act(task.clone()).await.unwrap();
        status(&app, &task, "FAILED");
        assert_eq!(may(&app, &task, Place::default(), &q, RULE), Err(THEIRS.into()), "what the owner overruled stays theirs");
    }
}

/// What the agent failed of after the answer is no question; one it asked since is.
#[tokio::test]
async fn ac326_an_answered_question_holds_nothing_and_a_newer_one_is_judged_anew() {
    let (app, task) = ruled("answer-after");
    let q = asks(&app, &task, Some("operational"), None);
    answered(&app, &q, None, Place::default());
    let key = app.tasks.with(|tx| ops::key_of(tx, &task)).unwrap();
    status(&app, &task, "FAILED");
    assert_eq!(may(&app, &task, Place::default(), "", ""), Ok(()));
    status(&app, &task, "WAIT FOR HUMAN");
    assert_eq!(may(&app, &task, Place::default(), &q, RULE), Err(THEIRS.into()), "moved back to the owner, it is theirs");
    let newer = asks(&app, &task, Some("operational"), None);
    assert_eq!(may(&app, &task, Place::default(), &newer, RULE), Ok(()));
    app.tasks.with(|tx| answers::commented(tx, &key, "The first.", ops::now())).unwrap();
    let reversed: i64 = app.tasks.with(|tx| tx.query_row("SELECT count(*) FROM boss_answers WHERE reversed_at IS NOT NULL", [], |r| r.get(0)).map_err(sql)).unwrap();
    assert_eq!(reversed, 0, "their answer to the newer question goes against none of the Boss's");
}

#[tokio::test]
async fn ac326_a_card_asks_the_owner_and_their_answer_wakes_the_boss() {
    let (app, _) = seated("card");
    let ask = |more: Value| {
        let mut args = json!({"about": "Refunds are rounded down.\nTwo clients asked.", "why_you": "Money.", "recommended": "Round half up: it is the law.", "options": ["Leave it: no work."]});
        args.as_object_mut().unwrap().extend(more.as_object().unwrap().clone());
        let app = app.clone();
        async move { call(&app, "ask_owner", args, None).await }
    };
    assert!(ask(json!({})).await.unwrap().starts_with("Asked as card 1: the owner is told now, and their answer wakes you. It waits for their answer"));
    let said = ask(json!({"default_at": "2099-01-01 09:00"})).await.unwrap();
    assert!(said.contains("With no answer by 2099-01-01 09:00 go on with what you recommended."), "{said}");
    for (args, no) in [(json!({"about": " "}), "about is required"),
        (json!({"options": "one"}), "options must be an array of strings: what to do, and what it leads to"), (json!({"default_at": "2020-01-01 09:00"}), "default_at is a time to come"),
        (json!({"recommended": "x".repeat(1501)}), "recommended is 1501 characters: at most 1500."), (json!({"options": vec!["x"; 9]}), "options: at most 8.")] {
        let refused = ask(args).await.unwrap_err();
        assert!(refused.starts_with(no), "{refused}");
    }
    let rows: Vec<(String, String, Option<String>)> = app.tasks.with(|tx| ops::rows(tx, "SELECT what, outcome, result FROM boss_journal WHERE what = 'ask_owner' ORDER BY id LIMIT 3", [], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))).unwrap();
    assert_eq!(rows[0], ("ask_owner".into(), "done".into(), Some("Asked as card 1.".into())));
    assert_eq!(rows[2].1, "refused");
    // every browser has its line and its count, closed or not, until it is answered
    let marks = crate::tasks::marks::Marks::default();
    let told = || { marks.refresh(&app.tasks).unwrap(); serde_json::from_str::<Value>(&marks.message()).unwrap() };
    let first = told();
    assert_eq!((&first["waiting"], &first["asked"], first["lines"].as_array().unwrap().len()), (&json!(2), &json!(2), 2));
    assert_eq!(first["lines"][1], json!({"id": "card 1", "project": "api", "failed": false, "words": "api's Boss asks you", "key": "card|1", "report": false, "card": 1}));
    let press = async |path: &str, body: Value| {
        use tower::ServiceExt;
        let request = axum::http::Request::post(format!("/api/task-projects/api/boss/cards/{path}")).header("content-type", "application/json").body(axum::body::Body::from(body.to_string())).unwrap();
        let said = crate::boss::routes().with_state(app.clone()).oneshot(request).await.unwrap();
        serde_json::from_slice::<Value>(&axum::body::to_bytes(said.into_body(), usize::MAX).await.unwrap()).unwrap()
    };
    press("1/seen", json!({})).await;
    assert_eq!((told()["waiting"].clone(), told()["lines"].as_array().unwrap().len()), (json!(2), 1), "its line closed, it waits still");
    let brief = |of: &str| app.tasks.with(|tx| Ok(json!(crate::boss::cards::of_brief(tx, "api", ops::now())?).to_string().contains(of))).unwrap();
    assert!(brief("Refunds are rounded down.") && brief("2099-01-01 09:00"), "a new conversation knows what it asked");
    let after = press("1", json!({"answer": " Leave it. "})).await;
    assert_eq!(after["cards"][1]["answer"], "Leave it.", "{after}: the open one first");
    assert!(press("1", json!({"answer": "Round it."})).await.to_string().contains("It was answered already"), "the first answer stands");
    assert!(press("1", json!({"answer": " "})).await.to_string().contains("An answer: 1 to 4000 characters."));
    assert!(press("2", json!({"answer": "\u{1F600}".repeat(2001)})).await.to_string().contains("An answer: 1 to 4000 characters."), "each of these is two in a prompt's measure");
    // an answer whose wake a restart lost is read all the same with the next brief, for a day
    assert!(brief("Leave it."), "answered, it is told of still");
    app.tasks.with(|tx| tx.execute("UPDATE boss_cards SET answered_at = answered_at - 86401 WHERE id = 1", []).map(drop).map_err(sql)).unwrap();
    assert!(!brief("Leave it.") && brief("2099-01-01 09:00"));
    assert_eq!((told()["waiting"].clone(), told()["asked"].clone()), (json!(1), json!(1)));
    let (kind, data): (String, String) = app.tasks.with(|tx| tx.query_row("SELECT kind, data FROM boss_wakes", [], |r| Ok((r.get(0)?, r.get(1)?))).map_err(sql)).unwrap();
    assert!(kind == "card" && data.contains("Leave it.") && data.contains("Refunds are rounded down."), "{data}");
}

/// What a session that took the Boss's words sets going is the Boss's work, a schedule it runs now too (AC-327).
#[tokio::test]
async fn ac327_a_schedule_run_by_a_session_the_boss_wrote_to_is_the_boss_s_work() {
    use super::super::super::tests::MANAGER;
    use crate::boss::led;
    let (app, _) = seated("led-schedule");
    let manager = async |tool: &'static str, args: Value| super::super::super::in_pane(&app, MANAGER, true, false, tool, &args).await;
    manager("create_schedule", json!({"title": "Nightly", "text": "Check them.", "cron": "0 3 * * *", "agent": "Opus", "budget_minutes": "30"})).await.unwrap();
    let folder = crate::testutil::fresh_dir("led-schedule-folder");
    app.tasks.with(|tx| {
        tx.execute("UPDATE projects SET dir = ?1 WHERE id = 'api'", [folder.to_string_lossy()]).map_err(sql)?;
        tx.execute("UPDATE agents SET at_once = 1 WHERE id = 'a1'", []).map(drop).map_err(sql)      // its worker has the slot: a run waits
    }).unwrap();
    let led_run = || app.tasks.with(|tx| tx.query_row("SELECT json_extract(body, '$.led') FROM run_waits ORDER BY rowid DESC LIMIT 1", [], |r| r.get::<_, Option<bool>>(0)).optional().map(Option::flatten).map_err(sql)).unwrap();
    manager("run_schedule", json!({"schedule": "SCH-1"})).await.unwrap();
    assert_eq!(led_run(), Some(false));
    app.tasks.with(|tx| led::told(tx, "api", Place { conversation: Some("conv-m"), pane: Some(MANAGER) }, None, 5)).unwrap();
    manager("run_schedule", json!({"schedule": "SCH-1"})).await.unwrap();
    assert_eq!(led_run(), Some(true), "kept with its wait, so the run it becomes is held");
}

/// What such a session makes or changes of a schedule stands in it until a human saves it (AC-327).
#[tokio::test]
async fn ac327_a_schedule_made_or_changed_by_a_session_the_boss_wrote_to_holds_its_words() {
    use super::super::super::tests::MANAGER;
    use crate::boss::led;
    use crate::tasks::schedules::{self, Given};
    let (app, _) = seated("led-schedule-fires");
    let manager = async |tool: &'static str, args: Value| super::super::super::in_pane(&app, MANAGER, true, false, tool, &args).await.unwrap();
    let nightly = |title: &str| json!({"title": title, "text": "Check them.", "cron": "0 3 * * *", "agent": "Opus", "budget_minutes": "30"});
    let led = || app.tasks.with(|tx| Ok(schedules::all(tx)?.into_iter().map(|s| s.led).collect::<Vec<_>>())).unwrap();
    manager("create_schedule", nightly("Own")).await;
    let there = Place { conversation: Some("conv-m"), pane: Some(MANAGER) };
    app.tasks.with(|tx| led::told(tx, "api", there, None, 5)).unwrap();
    manager("create_schedule", nightly("Made")).await;
    assert_eq!(led(), [false, true]);
    manager("update_schedule", json!({"schedule": "SCH-1", "text": "Fix them."})).await;
    app.tasks.with(|tx| led::prompted(tx, there, 6)).unwrap();
    manager("update_schedule", json!({"schedule": "SCH-1", "cron": "0 4 * * *"})).await;
    assert_eq!(led(), [true, true], "the manager's own change since leaves the words that were there");
    app.tasks.with(|tx| {
        let was = schedules::all(tx)?.remove(0);
        let shown = json!({"title": was.title, "body": was.body, "project": was.project, "agent": was.agent, "cron": was.cron, "budget_minutes": 30});
        schedules::change(tx, crate::tasks::store::HUMAN, &was.id, &Given::of(tx, &shown, 7)?, 7)
    }).unwrap();
    assert_eq!(led(), [false, true], "a human saved it as it is");
    // a human's + Session that took the Boss's words with no conversation known to mark: its run is
    app.tasks.with(|tx| {
        let run = runs::add(tx, &runs::Run { project: "api".into(), agent_id: "a1".into(), kind: "claude".into(), ..Default::default() }, &[], runs::Started { by: HUMAN, how: Default::default(), led: true }, 8)?;
        runs::change(tx, &run, |r| { r.state = runs::Phase::Working; r.pane_key = Some(MANAGER.into()); }).map(drop)
    }).unwrap();
    manager("create_schedule", nightly("Of its run")).await;
    assert_eq!(led(), [false, true, true]);
}

/// The question is this project's, and a text answers it only in the session that asked.
#[tokio::test]
async fn ac326_a_question_is_answered_in_its_own_project_and_session() {
    let (app, task) = ruled("answer-where");
    let q = asks(&app, &task, Some("operational"), Some("conv-2"));
    let text = |conversation: &str| {
        let answer = Answer::of(&json!({"question": q, "rule": RULE}), 1);
        let text = kept::Kept { project: "api".into(), key: "tmux:local:t:%5".into(), answer, facts: kept::Facts { conversation: conversation.into(), tasks: vec![task.clone()], ..Default::default() }, ..Default::default() };
        app.tasks.with(|tx| Ok(kept::may(tx, &text))).unwrap()
    };
    assert_eq!(text("conv-2"), Ok(()));
    assert_eq!(text("conv-1"), Err("The question was asked in another session: answer it there, or with run_task.".into()));
    assert_eq!(may(&app, &task, Place::default(), &q, RULE), Ok(()));
    app.tasks.with(|tx| tx.execute("UPDATE tasks SET project = 'web' WHERE id = ?1", [ops::key_of(tx, &task)?]).map(drop).map_err(sql)).unwrap();
    assert_eq!(may(&app, &task, Place { conversation: Some("conv-2"), pane: None }, &q, RULE), Err(THEIRS.into()), "moved to another project, it is that owner's");
}

/// A human's word that came as the Boss's was on its way is the one that stands.
#[tokio::test]
async fn ac326_a_human_s_answer_meanwhile_reverses_the_boss_s_as_it_is_kept() {
    let (app, task) = ruled("answer-met");
    let q = asks(&app, &task, Some("operational"), None);
    app.tasks.with(|tx| ops::comment(tx, HUMAN, &task, "No: wait.", ops::now())).unwrap();
    let run = app.tasks.with(|tx| runs::add(tx, &runs::Run { project: "api".into(), ..Default::default() }, &[ops::key_of(tx, &task)?], runs::Started::default(), 2)).unwrap();
    let row = answered(&app, &q, Some(&run), Place::default());
    assert_eq!((&page(&app, row)["answer"]["reversed"], &page(&app, row)["remarks"][0]["text"]), (&json!("answered by the owner"), &json!("No: wait.")));
}

/// The day holds for every task of the run the answer went to, and for a call that was judged before the owner's word.
#[tokio::test]
async fn ac326_the_day_holds_for_the_run_s_other_tasks_and_for_a_call_under_way() {
    let (app, task) = ruled("answer-run");
    let q = asks(&app, &task, Some("operational"), None);
    let beside = app.tasks.with(|tx| Ok(super::task_in(tx, "api", "beside"))).unwrap();
    let run = app.tasks.with(|tx| runs::add(tx, &runs::Run { project: "api".into(), ..Default::default() }, &[ops::key_of(tx, &task)?, ops::key_of(tx, &beside)?], runs::Started::default(), 2)).unwrap();
    let row = answered(&app, &q, Some(&run), Place::default());
    let comment = || async { call(&app, "add_comment", json!({"id": beside, "text": "x"}), FOR).await };
    comment().await.unwrap();
    // judged before it, one writes after it
    let of = |tool: &str, args: Value| super::super::Call { key: super::SEAT.into(), project: "api".into(), other: false, word: super::Word::Own, tool: tool.into(), args, why: FOR.map(str::to_string) };
    let judged = |call: &super::super::Call| app.tasks.with(|tx| super::super::judge(tx, call)).unwrap();
    let (writes, reads) = (of("add_comment", json!({"id": task, "text": "x"})), of("get_task", json!({"id": task})));
    let before = (judged(&writes), judged(&reads));
    app.tasks.with(|tx| answers::wrong(tx, "api", row, ops::now())).unwrap();
    assert_eq!(comment().await.unwrap_err(), DECIDED);
    assert_eq!(super::super::acted(&app, writes, before.0, None, |_| Ok(())).await.unwrap_err(), DECIDED);
    super::super::acted(&app, reads, before.1, None, |_| Ok(())).await.unwrap();
}
