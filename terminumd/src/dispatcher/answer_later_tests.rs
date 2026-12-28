// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Commercial
//! AC-285's kept answer: a press its session cannot take now waits in the store and is typed by the walk's try, once,
//! through the gate of a press; what ends it without going says so and loses no text.

use std::time::Instant;

use axum::http::StatusCode;
use serde_json::{json, Value};

use super::stage::Theirs;
use super::*;
use crate::dispatcher::{unanswered, Held};
use crate::tasks::ops::Task;
use crate::tasks::store::DISPATCHER;

const DAY: i64 = 24 * 3600;

/// The asking conversation's hook says `event`: a prompt puts its agent to work, a Stop ends its turn.
fn hook(stage: &Theirs, event: &str) {
    stage.app.hooks.apply(&stage.key(), &json!({"agent": "claude", "event": event, "session": "conv-1", "turn": "t2"}), Instant::now());
}

/// A stage whose agent works, a task asked there and "Use v2" answered on the board: kept.
async fn kept_at_work(name: &str) -> (Theirs, Task, String) {
    let stage = Theirs::new(name, "claude", "").await;
    let (task, question) = stage.asked_here("claude", json!({}));
    hook(&stage, "UserPromptSubmit");
    let (status, said) = stage.press(&task.id, json!({"choice": "answer", "question": question, "text": "Use v2"})).await;
    assert_eq!((status, &said), (StatusCode::OK, &json!({"kept": true, "why": "the agent is working"})));
    (stage, task, question)
}

fn row(stage: &Theirs, task: &Task) -> Option<kept::Kept> {
    stage.app.tasks.with(|tx| kept::of_task(tx, &task.key)).unwrap()
}

/// The walk's try of `task`'s kept answer: whether its card changed.
async fn tried(stage: &Theirs, task: &Task) -> bool {
    later::try_one(&stage.app, &task.key).await.unwrap()
}

/// The last line terminum wrote on the task.
fn told_last(stage: &Theirs, task: &Task) -> String {
    history(&stage.app.tasks, &task.id).iter().rev().find(|e| e["kind"] == "told").map(|e| e["text"].as_str().unwrap_or_default().to_string()).unwrap_or_default()
}

fn status(stage: &Theirs, task: &Task) -> String {
    stage.app.tasks.with(|tx| ops::get(tx, &task.id)).unwrap().status
}

fn sql(stage: &Theirs, statement: &str, task: &Task) {
    stage.app.tasks.with(|tx| tx.execute(statement, [&task.key]).map(drop).map_err(ops::sql)).unwrap();
}

#[tokio::test]
async fn ac285_a_session_that_cannot_take_it_now_keeps_the_answer_for_it() {
    let stage = Theirs::new("answer-draft", "claude", "my own draft").await;
    let (task, question) = stage.asked_here("claude", options());
    let before = history(&stage.app.tasks, &task.id).len();
    let (status, said) = stage.press(&task.id, json!({"choice": "answer", "question": question, "text": "v2"})).await;
    assert_eq!((status, &said), (StatusCode::OK, &json!({"kept": true, "why": "its input box holds a draft"})));
    // one answer a task: a second press asks for Cancel first
    for pressed in [json!({"choice": "option", "question": question, "option": "v1"}), json!({"choice": "recommended", "question": question})] {
        let (status, said) = stage.press(&task.id, pressed).await;
        assert_eq!(said["error"].as_str(), Some(kept::ALREADY), "{status} {said}");
    }
    // the press alone is kept: no agent reads by get_task an answer that was not delivered
    assert_eq!(history(&stage.app.tasks, &task.id).len(), before);
    assert_eq!(stage.app.tasks.with(|tx| ops::get(tx, &task.id)).unwrap().status, "WAIT FOR HUMAN");
    assert!(stage.typed_nothing(), "nothing typed");
    // Cancel gives the text back to the page's field; the task keeps only that it was cancelled
    assert_eq!(stage.cancel(&task.id).await, (StatusCode::OK, json!({"text": "v2", "files": []})));
    assert_eq!(stage.cancel(&task.id).await.1["error"].as_str(), Some("No answer is kept for it."));
    let h = history(&stage.app.tasks, &task.id);
    assert_eq!(h.len(), before + 1);
    assert!(h.last().unwrap()["text"].as_str().unwrap().ends_with(" cancelled the answer kept for its session") && !commented(&h, "v2"), "{h:?}");
    // an option and Continue with Recommended are kept as Answer is
    let option = json!({"choice": "option", "question": question, "option": "v1"});
    assert_eq!(stage.kept(&task.id, option).await, "its input box holds a draft");
    assert_eq!(stage.kept(&task.id, json!({"choice": "recommended", "question": question})).await, "its input box holds a draft");
}

#[tokio::test]
async fn ac285_an_answer_kept_while_its_agent_works_goes_in_once_at_its_turns_end() {
    let (stage, task, _) = kept_at_work("later-works").await;
    assert_eq!(stage.app.tasks.with(|tx| kept::on_cards(tx, &[&task.key])).unwrap().get(&task.key).map(String::as_str), Some("the agent is working"));
    // still at work: the try types nothing and its card says the same
    assert!(!tried(&stage, &task).await);
    assert!(stage.typed_nothing());
    assert!(!commented(&history(&stage.app.tasks, &task.id), "Use v2"), "no agent reads by get_task an answer that was not delivered");
    // its turn ends: the words of an answer given earlier, once
    hook(&stage, "Stop");
    assert!(tried(&stage, &task).await);
    assert_eq!(stage.prompts(1).await, vec![Choice::later(&task.id)]);
    assert!(Choice::later(&task.id).contains("earlier") && Choice::later(&task.id).ends_with("what the human told you here since then goes first."));
    let h = history(&stage.app.tasks, &task.id);
    assert!(commented(&h, "Use v2"), "the answer the agent reads by get_task");
    assert_eq!(h.iter().find(|e| e["kind"] == "answer").expect("the press is kept")["answer"]["way"], "typed");
    assert_eq!(status(&stage, &task), "IN PROGRESS");
    assert!(row(&stage, &task).is_none(), "gone with its delivery: nothing types it again");
}

#[tokio::test]
async fn ac285_a_kept_answer_waits_for_an_empty_box() {
    let stage = Theirs::new("later-draft", "claude", "my own draft").await;
    let (task, question) = stage.asked_here("claude", json!({}));
    let (_, said) = stage.press(&task.id, json!({"choice": "recommended", "question": question})).await;
    assert_eq!(said, json!({"kept": true, "why": "its input box holds a draft"}));
    assert!(!tried(&stage, &task).await);
    assert!(stage.typed_nothing());
    // the draft is sent from a terminal: its box is empty, its hooks say its turn is over
    stage.tm.read(&["send-keys", "-t", &stage.pane, "Enter"]);
    assert_eq!(stage.prompts(1).await, vec!["my own draft".to_string()]);
    assert!(tried(&stage, &task).await);
    assert_eq!(stage.prompts(2).await[1], Choice::later(&task.id));
    assert_eq!(stage.app.tasks.with(|tx| comments::answers(tx, &task.id)).unwrap(), Some(vec![RECOMMENDED.to_string()]));
}

#[tokio::test]
async fn ac285_a_kept_answer_is_not_typed_within_a_minute_of_a_humans_key_there() {
    let (stage, task, _) = kept_at_work("later-human").await;
    hook(&stage, "Stop");
    stage.app.inputs.human(&stage.key());
    assert!(tried(&stage, &task).await, "its card says why it waits");
    assert_eq!(row(&stage, &task).unwrap().why, "a human was at its session's keys within the last minute");
    assert!(stage.typed_nothing());
}

#[tokio::test]
async fn ac285_no_kept_answer_is_typed_in_terminumds_first_minute_or_twice_into_one_pane_in_a_minute() {
    let (stage, first, question) = kept_at_work("later-two").await;
    // a second task asked in the same session, answered while its agent works
    let (second, asked) = asked_by(&stage.app.tasks, &stage.root, &stage.key(), Some("conv-1"), json!({}));
    assert_ne!(asked, question);
    let (_, said) = stage.press(&second.id, json!({"choice": "recommended", "question": asked})).await;
    assert_eq!(said["kept"], true, "{said}");
    hook(&stage, "Stop");
    // terminumd's first minute: what was typed before it started is not known
    later::due(&stage.app).await;
    assert!(stage.typed_nothing());
    stage.app.dispatcher.later.a_minute_on();
    later::due(&stage.app).await;
    // one went; the other waits a minute, though its hooks still say the turn before is over
    assert_eq!(stage.prompts(1).await, vec![Choice::later(&first.id)]);
    assert!(row(&stage, &first).is_none() && row(&stage, &second).is_some());
    later::due(&stage.app).await;
    assert_eq!(stage.prompts(1).await.len(), 1);
    // nor while its session works on the first task (AC-113)
    stage.app.dispatcher.later.a_minute_on();
    later::due(&stage.app).await;
    assert!(row(&stage, &second).unwrap().why.contains(&format!("already works on {}", first.id)), "{:?}", row(&stage, &second));
    assert_eq!(stage.prompts(1).await.len(), 1);
    stage.app.tasks.with(|tx| ops::move_to(tx, HUMAN, &first.id, "DONE", ops::now())).unwrap();
    later::due(&stage.app).await;
    assert_eq!(stage.prompts(2).await[1], Choice::later(&second.id));
}

#[tokio::test]
async fn ac285_a_kept_answer_a_try_claimed_and_never_ended_is_not_typed_again() {
    let (stage, task, _) = kept_at_work("later-claimed").await;
    // terminumd stopped between the paste and its record, or could not write it
    sql(&stage, "UPDATE answer_waits SET typing = 1 WHERE task = ?1", &task);
    hook(&stage, "Stop");
    assert!(tried(&stage, &task).await);
    assert!(stage.typed_nothing() && row(&stage, &task).is_none());
    let said = told_last(&stage, &task);
    assert!(said.contains("while typing it, and it may not have gone: look in its window") && said.ends_with("It stays here as your comment."), "{said}");
    assert!(commented(&history(&stage.app.tasks, &task.id), "Use v2"), "the human's text is never lost");
    assert_eq!(status(&stage, &task), "WAIT FOR HUMAN");
    let seen: Option<String> = stage.app.tasks.with(|tx| tx.query_row("SELECT line_seen FROM tasks WHERE id = ?1", [&task.key], |r| r.get(0)).map_err(ops::sql)).unwrap();
    assert_eq!(seen, None, "its line asks for its human again");
}

#[tokio::test]
async fn ac285_a_kept_answer_tmux_took_the_paste_of_ends_whatever_follows() {
    let stage = Theirs::new("later-pasted", "claude", "").await;
    let (task, question) = stage.asked_here("claude", json!({}));
    // no record of its hooks, its mark at work: kept; then its turn ends
    crate::links::forget(&stage.app.hooks, "local");
    let mark = |value: &str| stage.tm.read(&["set-option", "-p", "-t", &stage.pane, crate::tmux::turnmark::OPTION, value]);
    mark("claude conv-1 t1 working");
    let (_, said) = stage.press(&task.id, json!({"choice": "answer", "question": question, "text": "Use v2"})).await;
    assert_eq!(said["kept"], true, "{said}");
    mark("claude conv-1 t1 over");
    // a prompt replaces the mark between the paste and the Enter: tmux refuses the Enter
    stage.tm.read(&["set-hook", "-g", "after-paste-buffer", &format!("set-option -p -t {} {} 'claude conv-1 t2 working'", stage.pane, crate::tmux::turnmark::OPTION)]);
    assert!(tried(&stage, &task).await);
    assert!(row(&stage, &task).is_none(), "ended once tmux took the paste");
    assert!(told_last(&stage, &task).starts_with("The kept answer was not sent, and may stand in its session's input box (tmux did not take Enter"), "{}", told_last(&stage, &task));
    assert!(commented(&history(&stage.app.tasks, &task.id), "Use v2"), "the words may still be sent: the agent then reads what it was told of");
    assert!(stage.typed_nothing(), "no Enter");
}

#[tokio::test]
async fn ac285_a_kept_answer_has_a_day_and_the_unanswered_day_leaves_its_task_alone() {
    let (stage, task, _) = kept_at_work("later-day").await;
    let now = ops::now();
    // AC-294's day does not fail a task whose answer is kept
    assert_eq!(stage.app.tasks.with(|tx| unanswered::due(tx, now + 2 * DAY)).unwrap(), Vec::<String>::new());
    assert_eq!(status(&stage, &task), "WAIT FOR HUMAN");
    // its own day, read before the try: its turn over, it still ends and types nothing
    sql(&stage, &format!("UPDATE answer_waits SET at = {} WHERE task = ?1", now - DAY), &task);
    hook(&stage, "Stop");
    assert!(tried(&stage, &task).await);
    assert!(stage.typed_nothing() && row(&stage, &task).is_none());
    assert_eq!(status(&stage, &task), "FAILED");
    let h = history(&stage.app.tasks, &task.id);
    assert!(commented(&h, "Use v2"));
    assert!(h.iter().any(|e| e["text"].as_str().is_some_and(|t| t.contains("Its answer was kept, and its session did not take it in 24 hours (the agent is working)."))), "{h:?}");
}

#[tokio::test]
async fn ac285_a_press_cancel_and_the_try_take_one_turn_on_a_task() {
    let (stage, task, question) = kept_at_work("later-lock").await;
    hook(&stage, "Stop");
    let held = Held::take(&stage.app, |d| &d.pressing, &format!("task:{}", task.key)).expect("free");
    assert!(!tried(&stage, &task).await, "a press or Cancel is under way: the try waits for the next beat");
    assert!(stage.typed_nothing());
    for (_, said) in [stage.cancel(&task.id).await, stage.press(&task.id, json!({"choice": "archive", "question": question})).await] {
        assert_eq!(said["error"].as_str(), Some(BUSY), "{said}");
    }
    drop(held);
    // Close ends it with the task, its text kept as the human's comment
    let (status, said) = stage.press(&task.id, json!({"choice": "archive", "question": question})).await;
    assert_eq!(status, StatusCode::OK, "{said}");
    assert!(row(&stage, &task).is_none() && commented(&history(&stage.app.tasks, &task.id), "Use v2"));
    assert!(stage.typed_nothing());
}

/// A kept answer whose turn is over, `change` made, then tried: it ended without typing; what its task says.
async fn ended_by(name: &str, change: impl AsyncFnOnce(&Theirs, &Task)) -> (Theirs, Task, String) {
    let (stage, task, _) = kept_at_work(name).await;
    hook(&stage, "Stop");
    change(&stage, &task).await;
    assert!(tried(&stage, &task).await);
    assert!(stage.typed_nothing() && row(&stage, &task).is_none(), "{name}");
    assert!(stage.app.tasks.with(|tx| runs::last_of(tx, &task.key)).unwrap().is_none_or(|r| r.agent_id == "held"), "a try starts no run");
    let said = told_last(&stage, &task);
    (stage, task, said)
}

#[tokio::test]
async fn ac285_a_try_only_types_or_waits_and_ends_what_its_session_can_no_longer_take() {
    // its session closed: no RUN on a pool agent that nobody pressed
    let (stage, task, said) = ended_by("later-closed", async |stage, _| {
        stage.tm.read(&["kill-pane", "-t", &stage.pane]);
        crate::lists::refresh_server(&stage.app, &stage.app.tmux.local).await;
    }).await;
    assert_eq!(said, "The kept answer did not go to its session: its session closed: answer again to run it on an agent. It stays here as your comment.");
    assert!(commented(&history(&stage.app.tasks, &task.id), "Use v2") && status(&stage, &task) == "WAIT FOR HUMAN");
    // unlinked
    let (_, _, said) = ended_by("later-unlinked", async |stage, task| sql(stage, "UPDATE tasks SET session_key = NULL WHERE id = ?1", task)).await;
    assert!(said.contains("the task is no longer linked to that session"), "{said}");
    // a run holds the task while it still waits
    let run = |stage: &Theirs, task: &Task| stage.app.tasks.with(|tx| {
        let run = runs::add(tx, &runs::Run { agent_id: "held".into(), project: task.project.clone(), ..Default::default() }, std::slice::from_ref(&task.key), Default::default(), 1)?;
        runs::change(tx, &run, |r| r.state = runs::Phase::Working).map(drop)
    }).unwrap();
    let (stage, task, said) = ended_by("later-run", async |stage, task| run(stage, task)).await;
    assert!(said.contains("a run of the task was queued or holds it") && commented(&history(&stage.app.tasks, &task.id), "Use v2"), "{said}");
    // a run that started moved it on: its question waits no more, the text stays in the line alone
    let (stage, task, said) = ended_by("later-ran", async |stage, task| {
        run(stage, task);
        stage.app.tasks.with(|tx| ops::move_to(tx, DISPATCHER, &task.id, "IN PROGRESS", ops::now())).unwrap();
    }).await;
    assert_eq!(said, "The kept answer did not go to its session: its question no longer waits for an answer. It was: Use v2");
    assert!(!commented(&history(&stage.app.tasks, &task.id), "Use v2"));
    // its agent asked again: the text stays in the line alone, never as the answer to the newer question
    let (stage, task, said) = ended_by("later-asked", async |stage, task| {
        let who = Who { conversation: Some("conv-1".into()), key: stage.key(), agent: "claude".into(), title: "Agent".into(), project: None, dir: None, supervisor: false };
        tools::run(&stage.app.tasks, &stage.root, &who, "ask_human", &json!({"id": task.id, "questions": ASKED})).unwrap();
    }).await;
    assert_eq!(said, "The kept answer did not go to its session: its question no longer waits for an answer. It was: Use v2");
    assert!(!commented(&history(&stage.app.tasks, &task.id), "Use v2"));
}

#[tokio::test]
async fn ac285_another_conversation_at_two_tries_in_a_row_ends_a_kept_answer() {
    let (stage, task, _) = kept_at_work("later-other").await;
    stage.hooked("claude", "conv-2");
    assert!(tried(&stage, &task).await);
    assert_eq!(row(&stage, &task).map(|r| r.why).as_deref(), Some("its session holds another conversation than the one that asked"), "once: it may pass");
    assert!(tried(&stage, &task).await);
    assert!(row(&stage, &task).is_none() && stage.typed_nothing());
    assert!(told_last(&stage, &task).contains("its session holds another conversation than the one that asked"));
    // back in time: the asking conversation again before the second try takes it
    let (stage, task, _) = kept_at_work("later-back").await;
    stage.hooked("claude", "conv-2");
    assert!(tried(&stage, &task).await);
    stage.hooked("claude", "conv-1");
    assert!(tried(&stage, &task).await);
    assert_eq!(stage.prompts(1).await, vec![Choice::later(&task.id)]);
}

#[tokio::test]
async fn ac285_the_window_and_the_card_say_an_answer_is_kept() {
    let (stage, task, _) = kept_at_work("later-card").await;
    let cards: Value = {
        let api = crate::tasks::api::routes().with_state(stage.app.clone());
        let response = tower::ServiceExt::oneshot(api, axum::http::Request::get(format!("/api/tasks/{}", task.id)).body(axum::body::Body::empty()).unwrap()).await.unwrap();
        serde_json::from_slice(&axum::body::to_bytes(response.into_body(), 256_000).await.unwrap()).unwrap()
    };
    assert_eq!(cards["answer_kept"], "the agent is working", "{cards}");
    assert!(cards["asked"].is_string(), "its question still waits: Cancel and Close stay");
}

#[tokio::test]
async fn ac285_a_task_whose_answer_is_kept_needs_no_human_until_it_ends_undelivered() {
    let (stage, task, _) = kept_at_work("later-line").await;
    let marks = || {
        stage.app.task_marks.refresh(&stage.app.tasks).unwrap();
        let told: Value = serde_json::from_str(&stage.app.task_marks.message()).unwrap();
        (told["waiting"].clone(), told["lines"].as_array().unwrap().iter().map(|l| l["words"].as_str().unwrap().to_string()).collect::<Vec<_>>())
    };
    assert_eq!(marks(), (json!(0), vec![]), "answered: neither a line nor a waiting card");
    // its line was closed before; an answer that did not go asks again
    sql(&stage, "UPDATE answer_waits SET typing = 1 WHERE task = ?1", &task);
    assert!(tried(&stage, &task).await);
    assert_eq!(marks(), (json!(1), vec![format!("{} waits for you", task.id)]));
}

#[tokio::test]
async fn ac285_a_kept_answer_whose_file_is_gone_ends_with_its_text_kept() {
    let (stage, task, _) = kept_at_work("later-file").await;
    // a file of its window the 7-day sweep took since the press
    sql(&stage, &format!("UPDATE answer_waits SET body = json_set(body, '$.files', json_array('{}')) WHERE task = ?1", "0".repeat(32)), &task);
    assert_eq!(row(&stage, &task).unwrap().press.files.len(), 1);
    hook(&stage, "Stop");
    assert!(tried(&stage, &task).await);
    assert!(stage.typed_nothing() && row(&stage, &task).is_none());
    assert_eq!(told_last(&stage, &task), "The kept answer did not go to its session: a file sent with it is gone. It stays here as your comment.");
    assert!(commented(&history(&stage.app.tasks, &task.id), "Use v2"));
}

#[tokio::test]
async fn ac285_ac294_a_kept_answers_end_without_going_starts_the_day_again() {
    let (stage, task, _) = kept_at_work("later-again").await;
    // asked two days ago, answered now
    sql(&stage, &format!("UPDATE events SET at = at - {} WHERE task = ?1", 2 * DAY), &task);
    sql(&stage, &format!("UPDATE tasks SET updated_at = updated_at - {} WHERE id = ?1", 2 * DAY), &task);
    let (now, due) = (ops::now(), |at| stage.app.tasks.with(|tx| unanswered::due(tx, at)).unwrap());
    assert_eq!(due(now), Vec::<String>::new(), "kept: its own day");
    assert_eq!(stage.cancel(&task.id).await.0, StatusCode::OK);
    assert_eq!(due(now + DAY - 60), Vec::<String>::new(), "cancelled: a day from then, as from any key that did not move it on");
    assert_eq!(due(now + DAY + 60), vec![task.id.clone()]);
}

#[tokio::test]
async fn ac285_a_try_reads_its_answer_anew_and_a_cancelled_one_leaves_nothing() {
    let (stage, task, question) = kept_at_work("later-anew").await;
    let old = row(&stage, &task).unwrap();
    // cancelled and answered again while a walk held the first: the try knows the task alone and types the newer
    assert_eq!(stage.cancel(&task.id).await.0, StatusCode::OK);
    let (_, said) = stage.press(&task.id, json!({"choice": "answer", "question": question, "text": "Use v3"})).await;
    assert_eq!(said["kept"], true, "{said}");
    hook(&stage, "Stop");
    assert!(tried(&stage, &task).await);
    assert_eq!(stage.prompts(1).await.len(), 1);
    let h = history(&stage.app.tasks, &task.id);
    assert!(commented(&h, "Use v3") && !commented(&h, "Use v2"), "{h:?}");
    // an ending with a copy read before: its answer is gone, so nothing of it is written
    let before = h.len();
    stage.app.tasks.with(|tx| later::end(tx, &ops::get(tx, &task.id)?, &old, "its session closed")).unwrap();
    let h = history(&stage.app.tasks, &task.id);
    assert!(h.len() == before && !commented(&h, "Use v2"), "{h:?}");
}

#[tokio::test]
async fn ac285_a_server_that_goes_as_tmux_takes_the_paste_ends_the_kept_answer() {
    let (stage, task, _) = kept_at_work("later-gone").await;
    hook(&stage, "Stop");
    // no answer to the paste, or none to what follows it: nothing says tmux did not take it
    stage.tm.read(&["set-hook", "-g", "after-paste-buffer", "kill-server"]);
    assert!(tried(&stage, &task).await);
    assert!(row(&stage, &task).is_none(), "never released: it could be typed again");
    assert!(told_last(&stage, &task).starts_with("The kept answer was not sent, and may stand in its session's input box ("), "{}", told_last(&stage, &task));
    assert!(commented(&history(&stage.app.tasks, &task.id), "Use v2"));
}

#[tokio::test]
async fn ac285_only_an_answer_that_could_go_is_kept_and_one_not_read_ends_by_itself() {
    let stage = Theirs::new("later-fit", "claude", "").await;
    let (task, question) = stage.asked_here("claude", options());
    hook(&stage, "UserPromptSubmit");
    // an option the question does not have, a text over a comment's size: refused at the press, as where they go at once
    let (status, said) = stage.press(&task.id, json!({"choice": "option", "question": question, "option": "v9"})).await;
    assert!(status == StatusCode::BAD_REQUEST && row(&stage, &task).is_none(), "{said}");
    let (_, said) = stage.press(&task.id, json!({"choice": "answer", "question": question, "text": "x".repeat(300_000)})).await;
    assert_eq!(said["error"].as_str(), Some("Comment: at most 256 KiB"));
    assert!(row(&stage, &task).is_none());
    // a kept answer the store holds in words this terminumd does not read: ended, saying what it holds
    let (_, said) = stage.press(&task.id, json!({"choice": "answer", "question": question, "text": "Use v2"})).await;
    assert_eq!(said["kept"], true, "{said}");
    sql(&stage, "UPDATE answer_waits SET body = '{\"was\": \"Use v2\"}' WHERE task = ?1", &task);
    assert!(tried(&stage, &task).await);
    let gone: bool = stage.app.tasks.with(|tx| kept::has(tx, &task.key)).map(|has| !has).unwrap();
    assert!(gone && told_last(&stage, &task).ends_with("It was: {\"was\": \"Use v2\"}"), "{}", told_last(&stage, &task));
}
