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
        // no mark: an agent that took no prompt since the mark is kept
        assert_eq!(refused(&stage, &task.id, &question).await, NOT_HEARD);
        // its turn still at work, as its prompt's hook marked it
        marked(&stage, &turnmark::value(kind, "conv-1", "t1", false).unwrap());
        assert_eq!(refused(&stage, &task.id, &question).await, "Not delivered: the agent is working");
        assert!(stage.typed_nothing());
        assert!(!history(&stage.app.tasks, &task.id).iter().any(|e| e["kind"] == "answer"), "a refused press keeps nothing");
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
    // words no hook of terminum's writes
    for value in ["claude conv-1 t1 done", "conv-1 over", "claude conv-1 t1 over now"] {
        marked(&stage, value);
        assert_eq!(refused(&stage, &task.id, &question).await, NOT_HEARD, "{value}");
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
    assert_eq!(refused(&stage, &task.id, &question).await, "Not delivered: the agent is working");
    // a record made again by a late event knows its conversation alone: another one's refuses, the asker's asks the mark
    forgotten(&stage);
    stage.app.hooks.apply(&key, &json!({"agent": "claude", "event": "SubagentStop", "session": "conv-2", "sub": "a1"}), now());
    assert_eq!(stage.app.hooks.heard(&key), Some(("conv-2".into(), false)));
    assert_eq!(refused(&stage, &task.id, &question).await, NOT_THE_ASKER);
    forgotten(&stage);
    stage.app.hooks.apply(&key, &json!({"agent": "claude", "event": "SubagentStop", "session": "conv-1", "sub": "a1"}), now());
    assert_eq!(stage.app.hooks.heard(&key), Some(("conv-1".into(), false)));
    assert!(stage.typed_nothing());
    let (status, said) = stage.press(&task.id, json!({"choice": "recommended", "question": question})).await;
    assert_eq!(status, StatusCode::OK, "{said}");
    assert_eq!(stage.prompts(1).await, vec![Choice::Recommended.typed(&task.id)]);
}

#[tokio::test]
async fn ac285_tmux_judges_the_mark_again_as_it_types() {
    let stage = Theirs::new("answer-mark-moved", "claude", "").await;
    let (server, pane) = (&stage.app.tmux.local, stage.pane.as_str());
    // admitted by a mark that a prompt has replaced since: tmux refuses the paste
    marked(&stage, "claude conv-1 t2 working");
    let by = gate::Admitted { mark: None, turn: Some("claude conv-1 t1 over") };
    let missed = gate::deliver_theirs(&stage.app, server, pane, by, "API-1", "API-1: words", std::time::Instant::now()).await.err().expect("refused");
    assert!(!missed.pasted && missed.miss.to_string().starts_with("tmux did not take the paste: "), "{}", missed.miss);
    assert!(stage.typed_nothing());
    // the mark as it admitted the press: it goes
    marked(&stage, "claude conv-1 t1 over");
    gate::deliver_theirs(&stage.app, server, pane, by, "API-1", "API-1: words", std::time::Instant::now()).await.map_err(|u| u.miss.to_string()).unwrap();
    assert_eq!(stage.prompts(1).await, vec!["API-1: words".to_string()]);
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
