// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Commercial
//! AC-285 where terminumd holds no record of the pane's hooks (it restarted, its host's link dropped): the answer goes
//! on the turn mark the agent's own hook keeps in the pane, and on nothing less.

use axum::http::StatusCode;
use serde_json::json;

use super::stage::Theirs;
use super::*;
use crate::tmux::turnmark;

/// The pane's turn mark, as its agent's hook keeps it (cli/hookturn.rs).
fn marked(stage: &Theirs, value: &str) {
    stage.tm.read(&["set-option", "-p", "-t", &stage.pane, turnmark::OPTION, value]);
}

/// terminumd's records of this server's hooks go, as with a restart or a host's link (links.rs).
fn forgotten(stage: &Theirs) {
    crate::links::forget(&stage.app.hooks, "local");
    assert_eq!(stage.app.hooks.heard(&stage.key()), None);
}

async fn refused(stage: &Theirs, id: &str, question: &str) -> String {
    let (status, said) = stage.press(id, json!({"choice": "recommended", "question": question})).await;
    assert_eq!(status, StatusCode::BAD_REQUEST, "{said}");
    said["error"].as_str().unwrap_or_default().to_string()
}

#[tokio::test]
async fn ac285_after_a_restart_the_answer_goes_on_the_panes_own_mark() {
    for kind in ["claude", "codex"] {
        let stage = Theirs::new(&format!("answer-mark-{kind}"), kind, "").await;
        let (task, question) = stage.asked_here(kind, json!({}));
        forgotten(&stage);
        let recommended = || json!({"choice": "recommended", "question": question});
        // no mark: an agent that took no prompt since the mark is kept. The answer is kept for its next turn's end
        assert!(stage.kept(&task.id, recommended()).await.starts_with("its agent has not been heard from since terminum restarted"));
        // its turn at work as its prompt's hook marked it, or its end never marked (an interrupt, work in the background)
        marked(&stage, &turnmark::value(kind, "conv-1", "t1", false).unwrap());
        assert_eq!(stage.kept(&task.id, recommended()).await, "its agent is at work, or its last turn's end was not heard");
        assert!(stage.typed_nothing());
        assert!(!history(&stage.app.tasks, &task.id).iter().any(|e| e["kind"] == "answer"), "a press that did not go writes nothing");
        // its turn over, as that turn's own end marked it
        marked(&stage, &turnmark::value(kind, "conv-1", "t1", true).unwrap());
        let (status, said) = stage.press(&task.id, json!({"choice": "answer", "question": question, "text": "Use v2"})).await;
        assert_eq!(status, StatusCode::OK, "{kind}: {said}");
        assert_eq!(said["typed"], json!(stage.key()));
        assert_eq!(stage.prompts(1).await, vec![Choice::Answer.typed(&task.id)], "{kind}: the fixed words, once");
        assert!(commented(&history(&stage.app.tasks, &task.id), "Use v2"));
        assert_eq!(stage.app.tasks.with(|tx| ops::get(tx, &task.id)).unwrap().status, "IN PROGRESS");
    }
}

#[tokio::test]
async fn ac285_a_mark_of_another_conversation_or_agent_gets_nothing() {
    let stage = Theirs::new("answer-mark-other", "claude", "").await;
    let (task, question) = stage.asked_here("claude", json!({}));
    forgotten(&stage);
    // another conversation took the pane while terminumd was away
    marked(&stage, "claude conv-2 t1 over");
    assert_eq!(refused(&stage, &task.id, &question).await, NOT_THE_ASKER);
    // words no hook of terminum's writes: an agent not heard from, its answer kept, nothing typed
    for value in ["claude conv-1 t1 done", "conv-1 over", "claude conv-1 t1 over now"] {
        marked(&stage, value);
        let why = stage.kept(&task.id, json!({"choice": "recommended", "question": question})).await;
        assert!(why.starts_with("its agent has not been heard from"), "{value}: {why}");
    }
    // the mark names Codex's conversation, Claude Code is in front
    marked(&stage, "codex conv-1 t1 over");
    let said = refused(&stage, &task.id, &question).await;
    assert!(said.starts_with("Not delivered: another coding agent runs in front than the one that asked"), "{said}");
    assert!(stage.typed_nothing());
    assert!(!history(&stage.app.tasks, &task.id).iter().any(|e| e["kind"] == "answer" || e["text"] == RECOMMENDED));
    assert_eq!(stage.app.tasks.with(|tx| ops::get(tx, &task.id)).unwrap().status, "WAIT FOR HUMAN");
}

#[tokio::test]
async fn ac285_a_record_that_says_the_turns_state_decides_before_the_mark() {
    let stage = Theirs::new("answer-mark-record", "claude", "").await;
    let (task, question) = stage.asked_here("claude", json!({}));
    let key = stage.key();
    let now = std::time::Instant::now;
    marked(&stage, "claude conv-1 t1 over");
    // its hooks said a prompt since: the record decides, whatever the mark says
    stage.app.hooks.apply(&key, &json!({"agent": "claude", "event": "UserPromptSubmit", "session": "conv-1", "turn": "t2"}), now());
    assert_eq!(stage.kept(&task.id, json!({"choice": "recommended", "question": question})).await, "the agent is working");
    // a record made again by a late event knows its conversation alone: another one's refuses, the asker's asks the mark
    let late = |conversation: &str| {
        forgotten(&stage);
        stage.app.hooks.apply(&key, &json!({"agent": "claude", "event": "SubagentStop", "session": conversation, "sub": "a1"}), now());
        assert_eq!(stage.app.hooks.heard(&key), Some((conversation.to_string(), None)));
    };
    late("conv-2");
    assert_eq!(refused(&stage, &task.id, &question).await, NOT_THE_ASKER);
    late("conv-1");
    assert!(stage.typed_nothing());
    let (status, said) = stage.press(&task.id, json!({"choice": "recommended", "question": question})).await;
    assert_eq!(status, StatusCode::OK, "{said}");
    assert_eq!(stage.prompts(1).await, vec![Choice::Recommended.typed(&task.id)]);
}

#[tokio::test]
async fn ac285_a_record_that_came_back_since_the_press_decides_at_the_gate() {
    let stage = Theirs::new("answer-mark-back", "claude", "").await;
    let (server, pane, key) = (&stage.app.tmux.local, stage.pane.as_str(), stage.key());
    let over = "claude conv-1 t1 over";
    marked(&stage, over);
    let typed = || gate::deliver_theirs(&stage.app, server, pane, gate::Admitted { mark: None, turn: Some(over) }, "API-1", "API-1: words", std::time::Instant::now());
    let why = |r: Result<(), gate::Undelivered>| r.err().map(|u| (u.miss.to_string(), u.pasted));
    // the mark admitted the press; its hooks say a prompt before the gate types
    stage.app.hooks.apply(&key, &json!({"agent": "claude", "event": "UserPromptSubmit", "session": "conv-1", "turn": "t2"}), std::time::Instant::now());
    assert_eq!(why(typed().await), Some(("the agent is working".into(), false)));
    // another conversation's record, idle as a start leaves it: never the mark's turn
    stage.hooked("claude", "conv-2");
    assert_eq!(why(typed().await), Some(("the agent is working".into(), false)));
    assert!(stage.typed_nothing());
    // the asking conversation's record, its turn over: it goes
    stage.hooked("claude", "conv-1");
    assert_eq!(why(typed().await), None);
    assert_eq!(stage.prompts(1).await, vec!["API-1: words".to_string()]);
}

#[tokio::test]
async fn ac285_tmux_judges_the_mark_again_as_it_types() {
    let stage = Theirs::new("answer-mark-moved", "claude", "").await;
    let (server, pane) = (&stage.app.tmux.local, stage.pane.as_str());
    let (over, next) = ("claude conv-1 t1 over", "claude conv-1 t2 working");
    let typed = || gate::deliver_theirs(&stage.app, server, pane, gate::Admitted { mark: None, turn: Some(over) }, "API-1", "API-1: words", std::time::Instant::now());
    // admitted by a mark that a prompt has replaced since: tmux refuses the paste
    marked(&stage, next);
    let missed = typed().await.expect_err("refused");
    assert!(!missed.pasted && missed.miss.to_string().starts_with("tmux did not take the paste: "), "{}", missed.miss);
    // a prompt replaces it between the paste and the Enter: tmux refuses the Enter
    marked(&stage, over);
    stage.tm.read(&["set-hook", "-g", "after-paste-buffer", &format!("set-option -p -t {pane} {} '{next}'", turnmark::OPTION)]);
    let missed = typed().await.expect_err("refused");
    assert!(missed.pasted && missed.miss.to_string().starts_with("tmux did not take Enter: "), "{}", missed.miss);
    assert!(stage.typed_nothing());
}

#[tokio::test]
async fn ac285_a_plus_sessions_pane_takes_the_answer_on_its_turn_mark_under_its_runs_mark() {
    let stage = Theirs::new("answer-mark-plus", "claude", "").await;
    let (task, question) = stage.asked_here("claude", json!({}));
    let run = stage.app.tasks.with(|tx| runs::add(tx, &runs::Run { agent_id: "a".into(), project: task.project.clone(), ..Default::default() },
        &[], runs::Started::of(runs::How::Session), 1)).unwrap();
    stage.app.tasks.with(|tx| runs::change(tx, &run, |r| { r.state = runs::Phase::Working; r.pane_key = Some(stage.key()); }).map(drop)).unwrap();
    stage.tm.read(&["set-option", "-p", "-t", &stage.pane, "@terminum-run", &run]);
    forgotten(&stage);
    marked(&stage, "claude conv-1 t1 over");
    let (status, said) = stage.press(&task.id, json!({"choice": "answer", "question": question, "text": "v2"})).await;
    assert_eq!(status, StatusCode::OK, "{said}");
    assert_eq!(stage.prompts(1).await, vec![Choice::Answer.typed(&task.id)]);
}

#[tokio::test]
async fn ac285_a_pane_whose_program_changed_loses_its_mark() {
    let stage = Theirs::new("answer-mark-gone", "claude", "").await;
    let server = &stage.app.tmux.local;
    stage.hooked("claude", "conv-1");
    marked(&stage, "claude conv-1 t1 over");
    let read = || stage.tm.read(&["display", "-p", "-t", &stage.pane, &format!("#{{{}}}", turnmark::OPTION)]).trim().to_string();
    // the list's walk binds the record to the program in front; the mark stays while that program does
    crate::lists::refresh_server(&stage.app, server).await;
    assert_eq!(read(), "claude conv-1 t1 over");
    // its agent is killed, no hook says its end: a shell is in front
    stage.tm.read(&["respawn-pane", "-k", "-t", &stage.pane, "/bin/sh"]);
    tokio::time::timeout(std::time::Duration::from_secs(6), async {
        while !read().is_empty() {
            crate::lists::refresh_server(&stage.app, server).await;
            tokio::time::sleep(std::time::Duration::from_millis(50)).await;
        }
    }).await.expect("the mark goes with the program it was said under");
}
