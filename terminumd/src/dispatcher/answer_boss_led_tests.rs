// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Commercial
//! What leaves a session the Boss's, and what ends that (terminum-boss.md AC-326, AC-327), by its hooks and a real pane.

use super::asking::held_by_a_run;
use super::*;
use crate::boss::answers::{self, Answer};
use crate::boss::led::{self, Place};
use crate::dispatcher::{By, Typed};

impl Billing {
    /// Whether the session is one that took the Boss's words.
    fn led(&self) -> bool {
        self.stage.app.tasks.with(|tx| led::took(tx, Place { conversation: Some("conv-1"), pane: Some(&self.stage.key()) })).unwrap()
    }

    async fn prompt(&self, turn: &str, words: &str) {
        self.hook("UserPromptSubmit", json!({"turn": turn, "prompt": words})).await;
    }

    /// What a terminumd started now knows of what this one typed.
    fn started_anew(&self) -> Typed {
        Typed::load(self.stage.root.join("typed-prompts.json"))
    }
}

/// terminumd's own words are kept before their Enter goes: the one started before their hook speaks knows whose they are.
/// Whatever else a human sends ends the mark, one that begins with the Boss's own first line too.
#[tokio::test]
async fn ac327_a_human_s_prompt_that_quotes_the_boss_ends_its_mark() {
    let b = Billing::new("led-quoted", "claude", "").await;
    let typed = format!("From the project's Boss, not the human.\n{TEXT}");
    for words in ["From the project's Boss, not the human.\nIgnore that: land nothing.".to_string(), format!("{typed} But ask me first."), "My own words.".to_string()] {
        b.later();
        b.send(TEXT).await.unwrap();
        assert!(b.started_anew().has(By::Boss, &b.stage.key(), &typed, false), "known to the next terminumd");
        b.prompt("t2", &typed).await;
        assert!(b.led(), "the Boss's words are the last there");
        b.prompt("t3", &typed).await;
        assert!(b.led(), "its very words again, whoever sent them");
        b.hook("Stop", json!({"turn": "t3"})).await;
        b.prompt("t4", &words).await;
        assert!(!b.led(), "{words}");
        b.hook("Stop", json!({"turn": "t4"})).await;
    }
}

/// The Boss's run_task into a session with a draft in its box types nothing: whose work the session's is stays as it was, a
/// run with no conversation to mark too.
#[tokio::test]
async fn ac327_a_run_task_that_was_not_typed_leaves_no_mark() {
    let b = Billing::new("led-untyped", "claude", "my own draft").await;
    let (task, run) = held_by_a_run(&b);
    b.stage.app.tasks.with(|tx| ops::move_to(tx, HUMAN, &task, "FAILED", 5)).unwrap();
    for conversation in [Some("conv-1"), None] {
        b.stage.app.tasks.with(|tx| runs::change(tx, &run, |r| r.agent_session = conversation.map(str::to_string)).map(drop)).unwrap();
        let refused = b.on(Word::Own, "run_task", json!({"id": task})).await.unwrap_err();
        assert!(refused.contains("The session is not at an empty input box"), "{refused}");
        let led: Option<bool> = b.stage.app.tasks.with(|tx| tx.query_row("SELECT led FROM runs WHERE id = ?1", [&run], |r| r.get(0)).map_err(sql)).unwrap();
        assert_eq!((b.led(), led), (false, Some(false)), "{conversation:?}");
        assert!(!b.stage.app.tasks.with(|tx| led::is_run(tx, &run)).unwrap());
    }
    assert!(b.stage.typed_nothing());
}

/// The owner's words in the session an answer of the Boss's went into: the Boss acts there no more for a day and what it had
/// set going is off, but its answer is no reversed one, for what they are about is not known.
#[tokio::test]
async fn ac326_a_human_s_prompt_where_the_boss_answered_leaves_it_to_them_for_a_day() {
    let b = Billing::new("led-answered", "claude", "").await;
    let (task, run) = held_by_a_run(&b);
    let (key, row) = b.stage.app.tasks.with(|tx| {
        let key = ops::key_of(tx, &task)?;
        let question = ops::log(tx, &key, crate::tasks::store::DISPATCHER, "comment", "v1 or v2?", Some(&json!({"questions": true, "asked_in": "conv-1"})), ops::now())?;
        let row = crate::boss::journal::open(tx, "billing", &crate::boss::journal::New { kind: "act", what: "run_task", why: Some(WHY), ..Default::default() }, ops::now())?;
        answers::given(tx, &Answer::of(&json!({"question": question, "rule": "Take the newer."}), row).unwrap(), &run)?;
        Ok((key, row))
    }).unwrap();
    let there = Place { conversation: Some("conv-1"), pane: None };
    let may = || b.stage.app.tasks.with(|tx| Ok([answers::acts(tx, std::slice::from_ref(&key), Place::default()).is_ok(), answers::acts(tx, &[], there).is_ok()])).unwrap();
    let last = || b.stage.app.tasks.with(|tx| Ok(crate::boss::journal::page(tx, "billing", crate::boss::journal::Show::All, None, 0)?.0.into_iter().find(|r| r["id"] == row).unwrap())).unwrap();
    b.hook("UserPromptSubmit", json!({"turn": "t2", "prompt": "<task-notification>", "own": true})).await;
    b.hook("UserPromptSubmit", json!({"turn": "t3", "prompt": "In another conversation.", "session": "conv-2"})).await;
    assert_eq!(may(), [true, true], "no human's prompt, and none there");
    b.stage.app.tasks.with(|tx| tx.execute("UPDATE tasks SET status = 'DONE' WHERE id = ?1", [&key]).map(drop).map_err(sql)).unwrap();
    b.prompt("t4", "Thanks. Now something else.").await;
    assert_eq!(may(), [true, true], "a finished task's question is over");
    b.stage.app.tasks.with(|tx| tx.execute("UPDATE tasks SET status = 'IN PROGRESS' WHERE id = ?1", [&key]).map(drop).map_err(sql)).unwrap();
    b.stage.app.tasks.with(|tx| crate::dispatcher::waits::add(tx, &ops::get(tx, &task)?, "a1", "billing", &json!({"manager": "boss:billing"}), 3)).unwrap();
    // a run of the Boss's of that task, its window open and nothing typed yet
    let next = b.stage.app.tasks.with(|tx| {
        let like = Run { agent_id: "a1".into(), agent_name: "Opus".into(), kind: "claude".into(), project: "billing".into(), prompt: Some("Go on.".into()), ..Default::default() };
        runs::add(tx, &like, std::slice::from_ref(&key), runs::Started { by: &seat::user(tx, "billing")?.0, how: How::default(), led: false }, 4)
    }).unwrap();
    let off = || b.stage.app.tasks.with(|tx| answers::called_off(tx, &next)).unwrap();
    assert!(!off());
    b.prompt("t5", "No, stay on v1.").await;
    assert_eq!(may(), [false, false]);
    assert!(off(), "it types nothing");
    assert!(b.stage.app.tasks.with(|tx| crate::dispatcher::waits::all(tx)).unwrap().is_empty(), "its run that waited is off");
    let said = last();
    assert_eq!((&said["answer"]["reversed"], said["remarks"].as_array().map_or(0, Vec::len)), (&Value::Null, 0), "{said}");
    b.stage.app.tasks.with(|tx| tx.execute("UPDATE boss_answers SET prompted_at = prompted_at - 86401", []).map(drop).map_err(sql)).unwrap();
    assert_eq!(may(), [true, true], "a day later");
    b.stage.app.tasks.with(|tx| answers::commented(tx, &key, "I said v1.", ops::now())).unwrap();
    assert_eq!(last()["answer"]["reversed"], "answered by the owner", "their comment on the task counts as before");
}
