// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Commercial
//! AC-285: Answer, Continue with Recommended, Accept and close and Close through their route, a private tmux server and a native
//! stand-in for the agent of a session the human opened.

use axum::body::Body;
use axum::http::{Request, StatusCode};
use serde_json::{json, Value};
use tower::ServiceExt;

use super::typing::{NOT_THE_ASKER, OTHER_RUN};
use super::*;
use crate::tasks::closeout::ASKED;
use crate::tasks::ops::{NewTask, Task};
use crate::tasks::store::Store;
use crate::tasks::tools::{self, Who};
#[path = "answer_stage.rs"]
mod stage;
#[path = "answer_mark_tests.rs"]
mod mark;
#[path = "answer_later_tests.rs"]
mod kept_later;
#[path = "answer_boss_tests.rs"]
mod boss_text;
use stage::Theirs;

/// A task linked to session `key`, its agent's questions asked there by `conversation`: the task and the question's event.
fn asked_by(store: &Store, dir: &std::path::Path, key: &str, conversation: Option<&str>, extra: Value) -> (Task, String) {
    let who = Who { conversation: conversation.map(str::to_string), key: key.into(), agent: "claude".into(), title: "Agent".into(), project: None, dir: None, supervisor: false };
    let task = store.with(|tx| ops::create(tx, HUMAN, NewTask { title: "Choose the API".into(), session: Some(key.into()), ..Default::default() }, 1)).unwrap();
    let mut args = json!({"id": task.id, "questions": ASKED});
    if let (Some(a), Some(more)) = (args.as_object_mut(), extra.as_object()) {
        a.extend(more.clone());
    }
    tools::run(store, dir, &who, "ask_human", &args).unwrap();
    let question = store.with(|tx| Ok(choices::waiting(tx, &ops::get(tx, &task.id)?)?.unwrap())).unwrap();
    (task, question)
}

fn asked(store: &Store, dir: &std::path::Path, key: &str, extra: Value) -> (Task, String) {
    asked_by(store, dir, key, None, extra)
}

/// Whether the task's history keeps a comment with this text.
fn commented(h: &[Value], text: &str) -> bool {
    h.iter().any(|e| e["kind"] == "comment" && e["text"] == text)
}

fn history(store: &Store, id: &str) -> Vec<Value> {
    store.with(|tx| ops::history(tx, id)).unwrap().as_array().unwrap().clone()
}

fn answered(choice: Choice, question: &str) -> Answered {
    Answered { choice, question: question.into(), option: None, options: None }
}

#[test]
fn ac285_archive_fails_archives_and_keeps_what_was_chosen() {
    let dir = crate::testutil::fresh_dir("answer-archive");
    let store = Store::open(dir.join("kanban.sqlite"));
    let (task, question) = asked(&store, &dir, "tmux:local:terminum:%7", json!({}));
    store.with(|tx| archive(tx, &task.id, &answered(Choice::Archive, &question), "Not needed after all", &[])).unwrap();
    let t = store.with(|tx| ops::get(tx, &task.id)).unwrap();
    assert_eq!(t.status, "FAILED");
    assert!(t.archived_at.is_some());
    let h = history(&store, &task.id);
    assert!(h.iter().any(|e| e["kind"] == "comment" && e["text"] == "Not needed after all" && e["author_kind"] == "human"));
    let line = h.iter().find(|e| e["kind"] == "answer").expect("the press is kept");
    assert_eq!(line["answer"], json!({"choice": "archive", "question": question, "from": "WAIT FOR HUMAN", "way": "archive"}), "{line}");
    let moved: String = store.with(|tx| tx.query_row("SELECT data FROM events WHERE task = ?1 AND kind = 'move' ORDER BY rowid DESC LIMIT 1",
        [&task.key], |r| r.get(0)).map_err(ops::sql)).unwrap();
    assert_eq!(serde_json::from_str::<Value>(&moved).unwrap(), json!({"from": "WAIT FOR HUMAN", "to": "FAILED", "cause": "not_wanted"}), "its move is kept, with its cause (terminum-kanban.md AC-296)");
    // a second press, as from another browser: refused, nothing more kept
    let again = store.with(|tx| archive(tx, &task.id, &answered(Choice::Archive, &question), "", &[]));
    assert_eq!(again.unwrap_err(), "That question is no longer waiting for an answer.");
    assert_eq!(history(&store, &task.id).len(), h.len());
}

#[test]
fn ac285_accept_and_close_makes_it_done_only_on_a_question_that_closes() {
    let dir = crate::testutil::fresh_dir("answer-accept");
    let store = Store::open(dir.join("kanban.sqlite"));
    // a question that does not ask to check a finished result: refused, nothing moves or is kept
    let (plain, asked_plain) = asked(&store, &dir, "tmux:local:terminum:%6", json!({}));
    let before = history(&store, &plain.id).len();
    let refused = store.with(|tx| accept(tx, &plain.id, &answered(Choice::Accept, &asked_plain), "Looks right", &[])).unwrap_err();
    assert_eq!(refused, "Its agent did not ask to check a finished result: answer it, or close it as not wanted.");
    assert_eq!(store.with(|tx| ops::get(tx, &plain.id)).unwrap().status, "WAIT FOR HUMAN");
    assert_eq!(history(&store, &plain.id).len(), before);
    // one that does: DONE, not archived, the comment and the press kept
    let (task, question) = asked(&store, &dir, "tmux:local:terminum:%7", json!({"closes": "yes"}));
    store.with(|tx| accept(tx, &task.id, &answered(Choice::Accept, &question), "Looks right", &[])).unwrap();
    let t = store.with(|tx| ops::get(tx, &task.id)).unwrap();
    assert_eq!(t.status, "DONE");
    assert!(t.archived_at.is_none(), "it stays on the board, as a finished task does");
    let h = history(&store, &task.id);
    assert!(h.iter().any(|e| e["kind"] == "comment" && e["text"] == "Looks right" && e["author_kind"] == "human"));
    let line = h.iter().find(|e| e["kind"] == "answer").expect("the press is kept");
    assert_eq!(line["answer"], json!({"choice": "accept", "question": question, "from": "WAIT FOR HUMAN", "way": "accept"}), "{line}");
    assert!(line["text"].as_str().unwrap().ends_with("accepted the result and closed it"), "{line}");
    let again = store.with(|tx| accept(tx, &task.id, &answered(Choice::Accept, &question), "", &[]));
    assert_eq!(again.unwrap_err(), "That question is no longer waiting for an answer.");
}

#[test]
fn ac285_accept_and_close_waits_for_open_subtasks() {
    let dir = crate::testutil::fresh_dir("answer-accept-subtasks");
    let store = Store::open(dir.join("kanban.sqlite"));
    let (task, question) = asked(&store, &dir, "tmux:local:terminum:%7", json!({"closes": "yes"}));
    let sub = store.with(|tx| ops::create(tx, HUMAN, NewTask { title: "Part".into(), parent: Some(task.id.clone()), ..Default::default() }, 2)).unwrap();
    // their run is over: its agent asked and its window closed
    store.with(|tx| {
        let run = runs::add(tx, &runs::Run { agent_id: "x".into(), ..Default::default() }, &[task.key.clone(), sub.key.clone()], Default::default(), 2)?;
        runs::change(tx, &run, |r| r.state = runs::Phase::Closed)
    }).unwrap();
    let refused = store.with(|tx| accept(tx, &task.id, &answered(Choice::Accept, &question), "", &[])).unwrap_err();
    assert!(refused.starts_with(&format!("Its subtasks are not DONE: {}", sub.id)), "{refused}");
    assert_eq!(store.with(|tx| ops::get(tx, &task.id)).unwrap().status, "WAIT FOR HUMAN");
}

#[test]
fn ac285_a_question_no_longer_waiting_is_refused() {
    let dir = crate::testutil::fresh_dir("answer-stale");
    let store = Store::open(dir.join("kanban.sqlite"));
    let key = "tmux:local:terminum:%7";
    let (task, first) = asked(&store, &dir, key, json!({}));
    // the agent asks again: the first question is answered by nothing
    let who = Who { conversation: None, key: key.into(), agent: "claude".into(), title: "Agent".into(), project: None, dir: None, supervisor: false };
    tools::run(&store, &dir, &who, "ask_human", &json!({"id": task.id, "questions": ASKED})).unwrap();
    store.with(|tx| {
        let t = ops::get(tx, &task.id)?;
        let second = choices::waiting(tx, &t)?.unwrap();
        assert_ne!(second, first);
        assert!(choices::still_waits(tx, &t, &first).is_err());
        choices::still_waits(tx, &t, &second)?;
        // once a key answered it, it waits no more, though the task may still wait for room
        keep(tx, &task.id, &answered(Choice::Answer, &second), "run")?;
        assert_eq!(choices::waiting(tx, &t)?, None);
        Ok(())
    }).unwrap();
}

#[tokio::test]
async fn ac285_answer_into_a_live_session_the_human_opened_types_fixed_words_only() {
    for kind in ["claude", "codex"] {
        let stage = Theirs::new(&format!("answer-typed-{kind}"), kind, "").await;
        let (task, question) = stage.asked_here(kind, json!({}));
        let (status, said) = stage.press(&task.id.to_lowercase(), json!({"choice": "answer", "question": question, "text": "Use v2, keep v1 a month"})).await;
        assert_eq!(status, StatusCode::OK, "{kind}: {said}");
        assert_eq!(said["typed"], json!(stage.key()));
        let prompts = stage.prompts(1).await;
        assert_eq!(prompts, vec![Choice::Answer.typed(&task.id)], "{kind}: only the fixed words with the task's own ID");
        assert!(!prompts[0].contains("Use v2"), "the human's text is never typed");
        let h = history(&stage.app.tasks, &task.id);
        assert!(commented(&h, "Use v2, keep v1 a month"), "the answer the agent reads by get_task");
        let line = h.iter().find(|e| e["kind"] == "answer").expect("the press is kept");
        assert_eq!(line["answer"], json!({"choice": "answer", "question": question, "from": "WAIT FOR HUMAN", "way": "typed"}));
        assert_eq!(stage.app.tasks.with(|tx| ops::get(tx, &task.id)).unwrap().status, "IN PROGRESS");
        // the same press again, as from another browser: refused
        let (status, said) = stage.press(&task.id, json!({"choice": "recommended", "question": question})).await;
        assert_eq!((status, said["error"].as_str()), (StatusCode::BAD_REQUEST, Some("That question is no longer waiting for an answer.")), "{said}");
    }
}

#[tokio::test]
async fn ac285_claude_code_under_a_name_no_list_holds_takes_the_answer_by_its_hooks() {
    let stage = Theirs::new("answer-any-name", "claude-next", "").await;
    let (task, question) = stage.asked_here("claude", options());
    // its prompt's hook, as `terminum hook` sends it: terminumd reads the program in front from tmux, never the sender's
    let prompt = json!({"agent": "claude", "event": "UserPromptSubmit", "session": "conv-1", "pane": stage.pane, "front": "vim"});
    crate::sock::hook_on(stage.app.clone(), Some(stage.app.tmux.local.clone()), prompt).await;
    // bound once tmux names it, after the event is applied (TERM-1488)
    tokio::time::timeout(std::time::Duration::from_secs(6), async {
        while stage.app.hooks.agent_in_front(&stage.key(), "claude-next").is_none() { tokio::time::sleep(std::time::Duration::from_millis(20)).await; }
    }).await.expect("tmux names the program in front");
    stage.app.hooks.apply(&stage.key(), &json!({"agent": "claude", "event": "Stop", "session": "conv-1"}), std::time::Instant::now());
    let (status, said) = stage.press(&task.id, json!({"choice": "recommended", "question": question})).await;
    assert_eq!(status, StatusCode::OK, "{said}");
    assert_eq!(stage.prompts(1).await, vec![Choice::Recommended.typed(&task.id)]);
}

#[tokio::test]
async fn ac285_recommended_into_a_live_session_records_the_recommended_option() {
    let stage = Theirs::new("answer-recommended", "claude", "").await;
    let options = options();
    let (task, question) = stage.asked_here("claude", options);
    let (status, said) = stage.press(&task.id, json!({"choice": "recommended", "question": question, "text": "a draft that stays unsent"})).await;
    assert_eq!(status, StatusCode::OK, "{said}");
    assert_eq!(stage.prompts(1).await, vec![Choice::Recommended.typed(&task.id)]);
    let h = history(&stage.app.tasks, &task.id);
    assert!(h.iter().any(|e| e["choice"] == json!({"question": question, "option": "v2"})), "the recommended option is the choice");
    assert!(commented(&h, RECOMMENDED), "its comment, as RUN keeps it");
    assert!(!h.iter().any(|e| e["text"] == "a draft that stays unsent"));
    assert_eq!(h.iter().find(|e| e["kind"] == "answer").unwrap()["answer"]["choice"], "recommended");
}

#[tokio::test]
async fn ac285_recommended_into_a_live_session_without_options_keeps_its_comment() {
    let stage = Theirs::new("answer-recommended-plain", "claude", "").await;
    let (task, question) = stage.asked_here("claude", json!({}));
    let (status, said) = stage.press(&task.id, json!({"choice": "recommended", "question": question})).await;
    assert_eq!(status, StatusCode::OK, "{said}");
    assert_eq!(stage.prompts(1).await, vec![Choice::Recommended.typed(&task.id)]);
    // the answer the agent reads by get_task
    assert_eq!(stage.app.tasks.with(|tx| comments::answers(tx, &task.id)).unwrap(), Some(vec![RECOMMENDED.to_string()]));
}

#[tokio::test]
async fn ac285_another_conversation_in_the_pane_gets_nothing() {
    // a pane number tmux gave again after a restart: another agent, its own conversation
    let stage = Theirs::new("answer-other", "claude", "").await;
    let (task, question) = stage.asked_here("claude", json!({}));
    stage.hooked("claude", "conv-2");
    let (_, said) = stage.press(&task.id, json!({"choice": "answer", "question": question, "text": "v2"})).await;
    assert_eq!(said["error"].as_str(), Some(NOT_THE_ASKER), "{said}");
    // a question whose asker no hook said: refused too
    stage.app.tasks.with(|tx| tx.execute("UPDATE events SET data = json_remove(data, '$.asked_in') WHERE id = ?1", [&question]).map(drop).map_err(ops::sql)).unwrap();
    stage.hooked("claude", "conv-1");
    let (_, said) = stage.press(&task.id, json!({"choice": "recommended", "question": question})).await;
    assert_eq!(said["error"].as_str(), Some(NOT_THE_ASKER), "{said}");
    assert!(stage.typed_nothing());
    assert!(!history(&stage.app.tasks, &task.id).iter().any(|e| e["kind"] == "answer" || e["text"] == "v2"));
}

#[tokio::test]
async fn ac285_the_gate_types_only_into_an_idle_agent_of_a_pane_no_run_marked() {
    let stage = Theirs::new("answer-gate", "claude", "").await;
    let (server, pane, key) = (&stage.app.tmux.local, stage.pane.as_str(), stage.key());
    let typed = |since| gate::deliver_theirs(&stage.app, server, pane, gate::Admitted::default(), "API-1", "API-1: words", since);
    let why = |r: Result<(), gate::Undelivered>| r.err().map(|u| (u.miss.to_string(), u.pasted));
    // words that are not plain
    assert_eq!(why(gate::deliver_theirs(&stage.app, server, pane, gate::Admitted::default(), "API-1", "API-1\r: words", std::time::Instant::now()).await),
        Some(("the words have control or invisible characters".into(), false)));
    // no hook record: its box reads empty, yet nothing says its turn ended
    assert_eq!(why(typed(std::time::Instant::now()).await), Some(("the agent is working".into(), false)));
    stage.hooked("claude", "conv-1");
    // a human typed in it since the press
    let since = std::time::Instant::now();
    stage.app.inputs.human(&key);
    assert_eq!(why(typed(since).await), Some(("a human typed in its pane".into(), false)));
    // the agent at work
    stage.app.hooks.apply(&key, &json!({"agent": "claude", "event": "UserPromptSubmit", "session": "conv-1", "prompt": "work"}), std::time::Instant::now());
    assert_eq!(why(typed(std::time::Instant::now()).await), Some(("the agent is working".into(), false)));
    stage.app.hooks.apply(&key, &json!({"agent": "claude", "event": "Stop", "session": "conv-1"}), std::time::Instant::now());
    // a tmux mode
    stage.tm.read(&["copy-mode", "-t", pane]);
    assert_eq!(why(typed(std::time::Instant::now()).await), Some(("the pane is in a tmux mode".into(), false)));
    stage.tm.read(&["send-keys", "-t", pane, "-X", "cancel"]);
    // a run's mark: Dispatcher's pane, never typed by this path
    stage.tm.read(&["set-option", "-p", "-t", pane, "@terminum-run", "r1"]);
    assert_eq!(why(typed(std::time::Instant::now()).await), Some(("its pane is Dispatcher's".into(), false)));
    stage.tm.read(&["set-option", "-p", "-u", "-t", pane, "@terminum-run"]);
    // a shell in front
    let shell = stage.tm.read(&["new-window", "-d", "-P", "-F", "#{pane_id}", "/bin/sh"]).trim().to_string();
    stage.app.hooks.apply(&stage.app.tmux.local.key(&shell), &json!({"agent": "claude", "event": "SessionStart", "session": "conv-9"}), std::time::Instant::now());
    let missed = gate::deliver_theirs(&stage.app, server, &shell, gate::Admitted::default(), "API-1", "API-1: words", std::time::Instant::now()).await;
    let (said, pasted) = why(missed).unwrap();
    assert!(!pasted && said.starts_with("no coding agent runs in front (its program: ") && said.ends_with("): answer in its window"), "{said}");
    assert!(stage.typed_nothing());
    // all clear: it goes
    typed(std::time::Instant::now()).await.map_err(|u| u.miss.to_string()).unwrap();
    assert_eq!(stage.prompts(1).await, vec!["API-1: words".to_string()]);
}

#[tokio::test]
async fn ac285_elsewhere_the_answer_goes_on_as_run() {
    let stage = Theirs::new("answer-run", "claude", "").await;
    // its session closed: the page goes on with RUN, the answer its comment
    let (task, question) = asked(&stage.app.tasks, &stage.root, &stage.app.tmux.local.key("%999"), json!({}));
    let (status, said) = stage.press(&task.id, json!({"choice": "recommended", "question": question})).await;
    assert_eq!(status, StatusCode::OK, "{said}");
    assert_eq!(said, json!({"run": true, "comment": RECOMMENDED}));
    let (status, said) = stage.press(&task.id, json!({"choice": "answer", "question": question, "text": "  "})).await;
    assert_eq!((status, said["error"].as_str()), (StatusCode::BAD_REQUEST, Some("Write the answer first.")), "{said}");
    // RUN for a question no longer waiting is refused before anything starts, and keeps no line
    let api = crate::dispatcher::api::routes().with_state(stage.app.clone());
    let response = api.oneshot(Request::post(format!("/api/tasks/{}/run", task.id)).header("Content-Type", "application/json")
        .body(Body::from(json!({"comment": "v2", "answer": {"choice": "answer", "question": "gone"}}).to_string())).unwrap()).await.unwrap();
    assert_ne!(response.status(), StatusCode::OK);
    assert!(!history(&stage.app.tasks, &task.id).iter().any(|e| e["kind"] == "answer" || e["text"] == "v2"));
}

#[tokio::test]
async fn ac285_ask_human_through_the_agent_socket_records_the_conversation_that_asks() {
    let stage = Theirs::new("answer-asks", "claude", "").await;
    stage.hooked("claude", "conv-7");
    let task = stage.app.tasks.with(|tx| ops::create(tx, HUMAN, NewTask { title: "Choose".into(), session: Some(stage.key()), ..Default::default() }, 1)).unwrap();
    let server = stage.app.tmux.local.clone();
    let said = crate::agentapi::agent_on(stage.app.clone(), Some(server), json!({"pane": stage.pane, "tool": "ask_human",
        "args": {"id": task.id, "questions": ASKED}}), None).await;
    assert_eq!(said.0["error"], json!(false), "{}", said.0);
    let question = stage.app.tasks.with(|tx| Ok(choices::waiting(tx, &ops::get(tx, &task.id)?)?.unwrap())).unwrap();
    assert_eq!(stage.app.tasks.with(|tx| choices::asked_in(tx, &question)).unwrap().as_deref(), Some("conv-7"));
    let (status, said) = stage.press(&task.id, json!({"choice": "answer", "question": question, "text": "v2"})).await;
    assert_eq!(status, StatusCode::OK, "{said}");
    assert_eq!(stage.prompts(1).await, vec![Choice::Answer.typed(&task.id)]);
}

#[tokio::test]
async fn ac285_a_session_the_human_started_by_plus_session_takes_the_words_under_its_own_mark() {
    let stage = Theirs::new("answer-plus", "claude", "").await;
    let (task, question) = stage.asked_here("claude", json!({}));
    // + Session's run: no task, started as a session (AC-142, AC-204); its mark on the pane
    let run = stage.app.tasks.with(|tx| runs::add(tx, &runs::Run { agent_id: "a".into(), project: task.project.clone(), ..Default::default() },
        &[], runs::Started::of(runs::How::Session), 1)).unwrap();
    stage.app.tasks.with(|tx| runs::change(tx, &run, |r| { r.state = runs::Phase::Working; r.pane_key = Some(stage.key()); }).map(drop)).unwrap();
    stage.tm.read(&["set-option", "-p", "-t", &stage.pane, "@terminum-run", &run]);
    let (status, said) = stage.press(&task.id, json!({"choice": "answer", "question": question, "text": "v2"})).await;
    assert_eq!(status, StatusCode::OK, "{said}");
    assert_eq!(stage.prompts(1).await, vec![Choice::Answer.typed(&task.id)]);
}

#[tokio::test]
async fn ac285_a_supervisor_round_s_pane_gets_nothing() {
    let stage = Theirs::new("answer-round", "claude", "").await;
    let (task, question) = stage.asked_here("claude", json!({}));
    let run = stage.app.tasks.with(|tx| runs::add(tx, &runs::Run { agent_id: "a".into(), project: task.project.clone(), ..Default::default() },
        &[], runs::Started::of(runs::How::Supervisor), 1)).unwrap();
    stage.app.tasks.with(|tx| runs::change(tx, &run, |r| { r.state = runs::Phase::Working; r.pane_key = Some(stage.key()); }).map(drop)).unwrap();
    stage.tm.read(&["set-option", "-p", "-t", &stage.pane, "@terminum-run", &run]);
    let (_, said) = stage.press(&task.id, json!({"choice": "answer", "question": question, "text": "v2"})).await;
    assert_eq!(said["error"].as_str(), Some(OTHER_RUN), "{said}");
    assert!(stage.typed_nothing());
}

#[tokio::test]
async fn ac285_recommended_as_run_keeps_its_choice_only_once_the_run_went() {
    let stage = Theirs::new("answer-going", "claude", "").await;
    let options = options();
    let (task, question) = asked(&stage.app.tasks, &stage.root, &stage.app.tmux.local.key("%999"), options);
    let mark = || Some(answered(Choice::Recommended, &question));
    let chosen = |h: &[Value]| h.iter().any(|e| e["choice"] == json!({"question": question, "option": "v2"}));
    // a RUN refused, or one that only found the queue full: nothing kept
    assert!(going(&stage.app, &task.id, mark(), async { Err("refused".to_string()) }).await.is_err());
    going(&stage.app, &task.id, mark(), async { Ok(json!({"full": {"words": "no room"}})) }).await.unwrap();
    let h = history(&stage.app.tasks, &task.id);
    assert!(!chosen(&h) && !h.iter().any(|e| e["kind"] == "answer"), "nothing kept before it went");
    // it went: the option and the press's line, together
    going(&stage.app, &task.id, mark(), async { Ok(json!({"ok": true})) }).await.unwrap();
    let h = history(&stage.app.tasks, &task.id);
    assert!(chosen(&h), "the recommended option is the choice");
    assert_eq!(h.iter().find(|e| e["kind"] == "answer").unwrap()["answer"]["way"], "run");
}

#[tokio::test]
async fn ac285_the_gate_types_only_once_the_hooks_recorded_the_turn_s_end() {
    let stage = Theirs::new("answer-turn", "claude", "").await;
    let (server, pane, key) = (&stage.app.tmux.local, stage.pane.as_str(), stage.key());
    let typed = || gate::deliver_theirs(&stage.app, server, pane, gate::Admitted::default(), "API-1", "API-1: words", std::time::Instant::now());
    let hook = |ev: Value| stage.app.hooks.apply(&key, &ev, std::time::Instant::now());
    hook(json!({"agent": "claude", "event": "SessionStart", "session": "conv-1"}));
    hook(json!({"agent": "claude", "event": "UserPromptSubmit", "session": "conv-1", "prompt": "work"}));
    // a permission asked, then granted in its window: the tool still runs, its box reads empty
    hook(json!({"agent": "claude", "event": "PermissionRequest", "session": "conv-1", "tool": "Bash"}));
    assert_eq!(typed().await.err().map(|u| u.miss.to_string()).as_deref(), Some("the agent is working"));
    // its turn ended asking the user: it waits for an answer, and takes it
    hook(json!({"agent": "claude", "event": "Stop", "session": "conv-1", "asks": true}));
    typed().await.map_err(|u| u.miss.to_string()).unwrap();
    assert_eq!(stage.prompts(1).await, vec!["API-1: words".to_string()]);
}

#[tokio::test]
async fn ac285_a_choice_refused_refuses_the_press_before_the_run() {
    let stage = Theirs::new("answer-refused", "claude", "").await;
    let options = options();
    let (task, question) = asked(&stage.app.tasks, &stage.root, &stage.app.tmux.local.key("%999"), options);
    // the human already chose the other option (AC-230)
    stage.app.tasks.with(|tx| choices::record(tx, &ops::get(tx, &task.id)?, &question, &["v1".to_string()], ops::now())).unwrap();
    let ran = std::sync::atomic::AtomicBool::new(false);
    let done = going(&stage.app, &task.id, Some(answered(Choice::Recommended, &question)), async {
        ran.store(true, std::sync::atomic::Ordering::SeqCst);
        Ok(json!({"ok": true}))
    }).await;
    assert_eq!(done.unwrap_err(), "An option was already chosen for this question.");
    assert!(!ran.load(std::sync::atomic::Ordering::SeqCst), "the RUN never went");
    assert!(!history(&stage.app.tasks, &task.id).iter().any(|e| e["kind"] == "answer"));
}

/// A question's recorded options v1 and v2, v2 recommended (terminum-supervisor.md AC-230).
fn options() -> Value {
    json!({"kind": "operational", "options": [{"id": "v1", "label": "v1"}, {"id": "v2", "label": "v2"}], "recommended": "v2"})
}

#[tokio::test]
async fn ac285_ac230_an_option_into_a_live_session_types_fixed_words_and_records_it() {
    let stage = Theirs::new("answer-option", "claude", "").await;
    let (task, question) = stage.asked_here("claude", options());
    // an option not on the question is refused before anything is typed
    let (_, said) = stage.press(&task.id, json!({"choice": "option", "question": question, "option": "v9"})).await;
    assert_eq!(said["error"].as_str(), Some("That option is not on the question."), "{said}");
    assert!(stage.typed_nothing());
    let (status, said) = stage.press(&task.id, json!({"choice": "option", "question": question, "option": "v1", "text": "a draft that stays unsent"})).await;
    assert_eq!(status, StatusCode::OK, "{said}");
    assert_eq!(stage.prompts(1).await, vec![Choice::Option.typed(&task.id)]);
    assert!(!Choice::Option.typed(&task.id).contains("v1"), "the words are fixed: the agent reads its option by get_task");
    let h = history(&stage.app.tasks, &task.id);
    assert!(h.iter().any(|e| e["choice"] == json!({"question": question, "option": "v1"})), "the pressed option is the choice");
    assert!(commented(&h, "Go ahead with option v1."), "its comment, as RUN keeps it");
    assert!(!h.iter().any(|e| e["text"] == "a draft that stays unsent"));
    let line = &h.iter().find(|e| e["kind"] == "answer").unwrap()["answer"];
    assert_eq!((&line["choice"], &line["option"], &line["way"]), (&json!("option"), &json!("v1"), &json!("typed")), "{line}");
    assert_eq!(store_status(&stage, &task.id), "IN PROGRESS");
}

#[tokio::test]
async fn ac285_ac230_an_option_elsewhere_goes_on_as_run_with_it() {
    let stage = Theirs::new("answer-option-run", "claude", "").await;
    let (task, question) = asked(&stage.app.tasks, &stage.root, &stage.app.tmux.local.key("%999"), options());
    for wrong in [json!({"choice": "option", "question": question}), json!({"choice": "answer", "question": question, "text": "v1", "option": "v1"})] {
        let (status, said) = stage.press(&task.id, wrong).await;
        assert_eq!((status, said["error"].as_str()), (StatusCode::BAD_REQUEST, Some("An option goes with the option's press alone.")), "{said}");
    }
    let (_, said) = stage.press(&task.id, json!({"choice": "option", "question": question, "option": "v9"})).await;
    assert_eq!(said["error"].as_str(), Some("That option is not on the question."), "refused before a RUN window opens: {said}");
    let (status, said) = stage.press(&task.id, json!({"choice": "option", "question": question, "option": "v1"})).await;
    assert_eq!(status, StatusCode::OK, "{said}");
    assert_eq!(said, json!({"run": true, "comment": "Go ahead with option v1."}));
    // RUN carries the press: the option is the choice once the run went
    let pressed: Answered = serde_json::from_value(json!({"choice": "option", "question": question, "option": "v1"})).unwrap();
    going(&stage.app, &task.id, Some(pressed), async { Ok(json!({"ok": true})) }).await.unwrap();
    let h = history(&stage.app.tasks, &task.id);
    assert!(h.iter().any(|e| e["choice"] == json!({"question": question, "option": "v1"})));
    assert_eq!(h.iter().find(|e| e["kind"] == "answer").unwrap()["answer"]["way"], "run");
}

#[tokio::test]
async fn ac285_ac230_the_supervisor_s_own_card_records_the_option_and_starts_nothing() {
    let stage = Theirs::new("answer-card", "claude", "").await;
    let card = || stage.app.tasks.with(|tx| {
        let t = ops::create(tx, HUMAN, NewTask { title: "Supervisor configuration decision".into(), ..Default::default() }, 1)?;
        let by = crate::roles::supervisor::author(tx, &t.project)?;
        let q = crate::tasks::comments::wait_for_owner(tx, &by, &t, ASKED, &options(), 2)?;
        Ok((t, q))
    }).unwrap();
    for (choice, chosen) in [("option", "v1"), ("recommended", "v2")] {
        let (task, question) = card();
        let (status, said) = stage.press(&task.id, json!({"choice": choice, "question": question, "option": (choice == "option").then_some("v1")})).await;
        assert_eq!((status, said.clone()), (StatusCode::OK, json!({"recorded": true})), "{choice}: no RUN, nothing typed");
        let h = history(&stage.app.tasks, &task.id);
        assert!(h.iter().any(|e| e["choice"] == json!({"question": question, "option": chosen})), "{choice}: the owner's decision is recorded");
        assert_eq!(h.iter().find(|e| e["kind"] == "answer").unwrap()["answer"]["way"], "recorded");
        let (_, again) = stage.press(&task.id, json!({"choice": "option", "question": question, "option": "v1"})).await;
        assert_eq!(again["error"].as_str(), Some("That question is no longer waiting for an answer."), "{again}");
    }
    // the Supervisor's question handed to the human on a task an agent held (AC-213): its agent goes on with it
    let (task, _) = asked(&stage.app.tasks, &stage.root, &stage.app.tmux.local.key("%999"), json!({}));
    let question = stage.app.tasks.with(|tx| {
        let by = crate::roles::supervisor::author(tx, &task.project)?;
        crate::tasks::comments::wait_for_owner(tx, &by, &ops::get(tx, &task.id)?, ASKED, &options(), 3)
    }).unwrap();
    let (status, said) = stage.press(&task.id, json!({"choice": "option", "question": question, "option": "v1"})).await;
    assert_eq!((status, said.clone()), (StatusCode::OK, json!({"run": true, "comment": "Go ahead with option v1."})), "{said}");
    assert!(stage.typed_nothing());
}

#[tokio::test]
async fn ac285_ac210_dispatcher_s_go_on_key_goes_on_in_the_task_s_conversation() {
    let stage = Theirs::new("answer-go-on", "claude", "").await;
    let (task, question) = stage.app.tasks.with(|tx| {
        let t = ops::create(tx, HUMAN, NewTask { title: "Waited for API-9".into(), session: Some(stage.app.tmux.local.key("%999")), ..Default::default() }, 1)?;
        let q = crate::tasks::comments::wait_for_owner(tx, crate::tasks::store::DISPATCHER, &t, ASKED, &json!({"kind": "operational",
            "options": [{"id": "without-api-9", "label": "Go on without API-9"}], "recommended": "without-api-9"}), 2)?;
        Ok((t, q))
    }).unwrap();
    let (status, said) = stage.press(&task.id, json!({"choice": "option", "question": question, "option": "without-api-9"})).await;
    assert_eq!((status, said.clone()), (StatusCode::OK, json!({"run": true, "comment": "Go ahead with option without-api-9."})), "a RUN, not a recorded card: {said}");
    let pressed: Answered = serde_json::from_value(json!({"choice": "option", "question": question, "option": "without-api-9"})).unwrap();
    going(&stage.app, &task.id, Some(pressed), async { Ok(json!({"ok": true})) }).await.unwrap();
    assert!(history(&stage.app.tasks, &task.id).iter().any(|e| e["choice"] == json!({"question": question, "option": "without-api-9"})));
}

fn store_status(stage: &Theirs, id: &str) -> String {
    stage.app.tasks.with(|tx| ops::get(tx, id)).unwrap().status
}

#[path = "answer_several_tests.rs"]
mod several;

#[tokio::test]
async fn ac294_keep_an_expired_question_once_then_check_and_close_without_contacting_its_session() {
    let stage = Theirs::new("answer-remind", "claude", "").await;
    let (t, q) = stage.asked_here("claude", json!({}));
    let store = &stage.app.tasks;
    store.with(|tx| super::super::unanswered::due(tx, ops::now() + 90000)).unwrap();
    let press = json!({"question": q, "choice": "remind"});
    assert_eq!(stage.press(&t.id, press.clone()).await.0, StatusCode::OK);
    assert_eq!(stage.press(&t.id, press).await.0, StatusCode::BAD_REQUEST);
    let next = store.with(|tx| choices::waiting(tx, &ops::get(tx, &t.id)?)).unwrap().unwrap();
    assert_ne!(next, q);
    assert!(history(store, &t.id).iter().any(|e| e["answer"]["choice"] == "remind" && e["answer"]["from"] == "FAILED"));
    for choice in ["answer", "recommended"] {
        assert_eq!(stage.press(&t.id, json!({"question": next, "choice": choice, "text": "OK"})).await.0, StatusCode::BAD_REQUEST);
    }
    assert_eq!(stage.press(&t.id, json!({"question": next, "choice": "accept"})).await.0, StatusCode::OK);
    assert_eq!(store.with(|tx| ops::get(tx, &t.id)).unwrap().status, "DONE");
    assert!(stage.typed_nothing());
}
