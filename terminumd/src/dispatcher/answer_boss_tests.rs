// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Commercial
//! A Boss's text on AC-285's stage (terminum-boss.md AC-322): its own call into a live session of its project, a private
//! tmux and the native stand-in in front; typed under terminumd's first line, kept and typed later, refused, dropped.

use serde_json::{json, Value};

use super::stage::Theirs;
use super::*;
use crate::boss::seat::{self, Change};
use crate::boss::{kept, typing};
use crate::dispatcher::runs::{self, How, Phase, Run};
use crate::page::projects::Project;
use crate::roles::boss::{run, Call};
use crate::roles::bossturn::Word;
use crate::tasks::ops::sql;
use crate::tasks::projects::{write, Saved};

#[path = "answer_boss_race_tests.rs"]
mod race;
#[path = "answer_boss_ask_tests.rs"]
mod asking;
#[path = "answer_boss_led_tests.rs"]
mod led_marks;
#[path = "answer_boss_question_tests.rs"]
mod question;
#[path = "answer_boss_turn_tests.rs"]
mod turn;

const SEAT: &str = "tmux:local:elsewhere:%9";
const TEXT: &str = "Apply only findings of P1 and above, then land.";
const WHY: &str = "four review rounds, only P3 left";
/// Why a text waits behind a question of its session's agent.
const ASKED: &str = "its agent asked a question after the text was sent: a text sent now would answer it";

/// Billing, whose Boss is on in SEAT, and its session: a pane with the stand-in, its agent's turn t1 a human's and over.
struct Billing {
    stage: Theirs,
    kind: &'static str,
}

/// A row of the journal: what, typed, outcome, result.
type Row = (String, Option<String>, Option<String>, Option<String>);

impl Billing {
    async fn new(name: &str, kind: &'static str, draft: &str) -> Billing {
        let b = Billing { stage: Theirs::new(name, kind, draft).await, kind };
        b.sessions(&[SEAT, &b.stage.key()]);
        b.stage.app.tasks.with(|tx| {
            tx.execute("INSERT INTO agents (id, project, name, kind, command, effort, color, at_once) VALUES ('a1', 'billing', 'Opus', 'claude', 'claude', '', 0, 2)", []).map_err(sql)?;
            seat::change(tx, "billing", &Change { on: Some(true), agent: Some("a1".into()), production: Some(false) })?;
            let seat = seat::of(tx, "billing")?.unwrap();
            assert!(seat::starting(tx, &seat, SEAT, "mark", &["claude".into()], "turned on", 5)?.is_some());
            Ok(())
        }).unwrap();
        crate::lists::refresh_server(&b.stage.app, &b.stage.app.tmux.local).await;
        // terminumd's first minute is over: in it a prompt drops, a moment later, whatever text is kept by then
        b.stage.app.dispatcher.later.a_minute_on();
        b.hook("SessionStart", json!({"source": "startup"})).await;
        b.hook("UserPromptSubmit", json!({"turn": "t1", "prompt": "Fix the importer"})).await;
        b.hook("Stop", json!({"turn": "t1"})).await;
        b.later();
        b
    }

    /// The project's sessions as the list has them now.
    fn sessions(&self, members: &[&str]) {
        let project = Project { id: "billing".into(), name: "Billing".into(), color: 1, host: None, dir: "/w".into(), members: members.iter().map(|m| (*m).to_string()).collect() };
        self.stage.app.tasks.with(|tx| write(tx, &Saved { list: vec![project], ..Saved::default() })).unwrap();
    }

    /// A minute with nobody at the keys.
    fn later(&self) {
        self.stage.app.inputs.a_minute_on();
        self.stage.app.dispatcher.later.a_minute_on();
    }

    /// What `act` comes to when `change` happens while it waits for the pane's typing queue, the gate's reads before it over.
    async fn behind<T, U>(&self, act: impl Future<Output = T>, change: impl Future<Output = U>) -> T {
        let queue = self.stage.app.tmux.local.typing(&self.stage.pane);
        let held = queue.clone().lock_owned().await;
        let change = async {
            // the server's, this one's and the holder's; the fourth is the act's
            let waits = async { while std::sync::Arc::strong_count(&queue) < 4 { tokio::time::sleep(std::time::Duration::from_millis(5)).await } };
            tokio::time::timeout(std::time::Duration::from_secs(60), waits).await.expect("the act never waited for the pane");
            change.await;
            drop(held);
        };
        tokio::join!(act, change).0
    }

    /// The pane's agent says `event`, as its hook posts it.
    async fn hook(&self, event: &str, extra: Value) {
        let mut ev = json!({"agent": self.kind, "event": event, "pane": self.stage.pane, "session": "conv-1", "cwd": "/w", "transcript": "/w/conv-1.jsonl"});
        ev.as_object_mut().unwrap().extend(extra.as_object().unwrap().clone());
        crate::sock::hook_on(self.stage.app.clone(), Some(self.stage.app.tmux.local.clone()), ev).await;
        crate::boss::lives::caught_up(&self.stage.app).await.unwrap();
    }

    async fn call(&self, args: Value) -> Result<String, String> {
        self.on(Word::Own, "send_to_session", args).await
    }

    async fn on(&self, word: Word, tool: &str, args: Value) -> Result<String, String> {
        run(&self.stage.app, Call { key: SEAT.into(), project: "billing".into(), other: false, word, tool: tool.into(), args, why: Some(WHY.into()) }).await
    }

    async fn send(&self, text: &str) -> Result<String, String> {
        self.call(json!({"session": self.stage.pane, "text": text})).await
    }

    /// Why a text is kept; nothing was typed.
    async fn kept_for(&self, text: &str) -> String {
        let said = self.send(text).await.unwrap();
        let (_, why) = said.split_once(&format!("Kept: {} cannot take it now (", self.stage.pane)).unwrap_or_else(|| panic!("{said}"));
        let (why, rest) = why.split_once("). It is typed once when it can, within 24 hours.").unwrap_or_else(|| panic!("{said}"));
        assert!(rest.is_empty() || rest == " It takes the place of the text kept there before, which is not typed.", "{said}");
        why.to_string()
    }

    fn kept(&self) -> Vec<Value> {
        self.stage.app.tasks.with(|tx| kept::list(tx, "billing")).unwrap()
    }

    /// Nothing is kept any more: a hook's drop comes a moment after it.
    async fn emptied(&self) {
        tokio::time::timeout(std::time::Duration::from_secs(10), async { while !self.kept().is_empty() { tokio::time::sleep(std::time::Duration::from_millis(10)).await; } }).await.expect("the text is dropped");
    }

    /// The journal's rows of texts, the oldest first.
    fn rows(&self) -> Vec<Row> {
        self.stage.app.tasks.with(|tx| ops::rows(tx, "SELECT what, typed, outcome, result FROM boss_journal WHERE kind = 'act' ORDER BY id", [], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)))).unwrap()
    }

    fn last(&self) -> Row {
        self.rows().pop().unwrap()
    }

    /// One beat of the walk's tries.
    async fn beat(&self) {
        typing::due(&self.stage.app).await;
    }

    /// Everything the stand-in took as prompts, its line ends as "|".
    async fn prompts(&self, count: usize) -> String {
        self.stage.prompts(count).await;
        std::fs::read_to_string(&self.stage.log).unwrap().trim_end().replace(['\r', '\n'], "|")
    }
}

fn dropped(why: &str) -> Row {
    ("Kept text dropped".into(), None, Some("done".into()), Some(format!("Not typed: {why}.")))
}

#[tokio::test]
async fn ac322_a_text_goes_under_terminumd_s_first_line_into_a_session_the_human_opened() {
    for kind in ["claude", "codex"] {
        let b = Billing::new(&format!("boss-typed-{kind}"), kind, "").await;
        let said = b.send(TEXT).await.unwrap();
        assert_eq!(said, format!("Typed into {}. get_history shows what it does with it.", b.stage.pane));
        assert_eq!(b.prompts(1).await, format!("PROMPT:From the project's Boss, not the human.|{TEXT}"), "{kind}");
        assert_eq!(b.last(), ("send_to_session".into(), Some(TEXT.into()), Some("done".into()), Some("Typed into the session, with Enter.".into())));
        assert!(b.kept().is_empty() && !b.stage.app.boss.text_waits(&b.stage.key()));
        // the prompt its hook says is the Boss's: no human was there, and no other text goes for a minute
        b.hook("UserPromptSubmit", json!({"turn": "t2", "prompt": format!("From the project's Boss, not the human.\n{TEXT}")})).await;
        let by = |turn: &str| b.stage.app.tasks.with(|tx| tx.query_row("SELECT sender FROM conversation_turns WHERE turn = ?1", [turn], |r| r.get::<_, String>(0)).map_err(sql)).unwrap();
        assert_eq!((by("t1"), by("t2")), ("human".into(), "boss".into()));
        assert!(!b.stage.app.inputs.human_since(&b.stage.key(), std::time::Instant::now().checked_sub(std::time::Duration::from_secs(50)).unwrap()), "no human's prompt");
        b.hook("Stop", json!({"turn": "t2"})).await;
        assert_eq!(b.kept_for("And push.").await, "other words were typed into it within the last minute");
        // the same words again, typed by the human: theirs
        b.hook("UserPromptSubmit", json!({"turn": "t3", "prompt": format!("From the project's Boss, not the human.\n{TEXT}")})).await;
        assert_eq!(by("t3"), "human", "an imitated first line gives nothing");
    }
}

#[tokio::test]
async fn ac322_a_text_its_session_cannot_take_is_kept_and_typed_once_when_it_can() {
    let b = Billing::new("boss-kept", "claude", "").await;
    b.hook("UserPromptSubmit", json!({"turn": "t2", "prompt": "Go on"})).await;
    assert_eq!(b.kept_for("Stop after the tests.").await, "a human was at its keys within the last minute");
    b.later();
    assert_eq!(b.kept_for(TEXT).await, "the agent is working");
    assert_eq!(b.kept().len(), 1, "one a session: the second took its place");
    assert_eq!((&b.kept()[0]["text"], &b.kept()[0]["reason"]), (&json!(TEXT), &json!(WHY)));
    assert!(b.stage.app.boss.text_waits(&b.stage.key()), "its row says so");
    let (what, typed, outcome, result) = b.last();
    assert_eq!((what.as_str(), typed.as_deref(), outcome.as_deref()), ("send_to_session", Some(TEXT), Some("done")));
    assert_eq!(result.as_deref(), Some("Kept: it cannot take it now (the agent is working). It is typed once when it can, within 24 hours. It takes the place of the text kept there before, which is not typed."));
    b.beat().await;
    assert!(b.stage.typed_nothing() && b.kept().len() == 1);
    // its turn ends; every check anew: a human at the keys keeps it
    b.hook("Stop", json!({"turn": "t2"})).await;
    b.stage.app.inputs.human(&b.stage.key());
    b.beat().await;
    assert_eq!(b.kept()[0]["why"], "a human was at its keys within the last minute");
    b.later();
    b.beat().await;
    assert_eq!(b.prompts(1).await, format!("PROMPT:From the project's Boss, not the human.|{TEXT}"));
    assert_eq!(b.last(), ("Kept text typed".into(), Some(TEXT.into()), Some("done".into()), Some("Typed into the session, with Enter.".into())));
    b.later();
    b.beat().await;
    b.beat().await;
    assert!(b.kept().is_empty() && b.prompts(1).await.matches("PROMPT:").count() == 1, "never twice");
    assert!(!b.stage.app.boss.text_waits(&b.stage.key()));
}

#[tokio::test]
async fn ac322_a_draft_keeps_it_and_so_does_a_question_asked_after_it() {
    let b = Billing::new("boss-draft", "claude", "my own draft").await;
    assert_eq!(b.kept_for(TEXT).await, "its input box holds a draft");
    drop(b);
    let b = Billing::new("boss-question", "claude", "").await;
    b.hook("UserPromptSubmit", json!({"turn": "t2", "prompt": "Go on"})).await;
    b.later();
    b.kept_for(TEXT).await;
    b.hook("Stop", json!({"turn": "t2", "asks": true})).await;
    b.beat().await;
    assert_eq!(b.kept()[0]["why"], ASKED);
    assert!(b.stage.typed_nothing());
    // one sent now knows the question, and answers it
    assert!(b.send("Yes, v2.").await.unwrap().ends_with("It takes the place of the text kept there before, which is not typed. get_history shows what it does with it."));
    assert_eq!(b.prompts(1).await, "PROMPT:From the project's Boss, not the human.|Yes, v2.");
}

#[tokio::test]
async fn ac322_what_is_never_typed_is_refused_and_nothing_is_kept() {
    let b = Billing::new("boss-refused", "claude", "").await;
    let pane = &b.stage.pane;
    let shell = b.stage.tm.read(&["new-window", "-d", "-P", "-F", "#{pane_id}", "/bin/sh"]).trim().to_string();
    let far = b.stage.tm.read(&["new-window", "-d", "-P", "-F", "#{pane_id}", "/bin/sh"]).trim().to_string();
    b.sessions(&[SEAT, &b.stage.key(), &b.stage.app.tmux.local.key(&shell)]);
    crate::lists::refresh_server(&b.stage.app, &b.stage.app.tmux.local).await;
    for (args, said) in [
        (json!({"session": shell, "text": TEXT}), format!("Not typed: no coding agent is in front in {shell}; in a shell the text would be a command.")),
        (json!({"session": far, "text": TEXT}), format!("{far} is outside your project.")),
        (json!({"session": SEAT, "text": TEXT}), crate::boss::HANDS_OFF.into()),
        (json!({"session": pane, "text": "a\u{1b}[31mb"}), "Not typed: the text has control or invisible characters.".into()),
        (json!({"session": pane, "text": "a\rb"}), "Not typed: the text has control or invisible characters.".into()),
        (json!({"session": pane, "text": "\u{200b}land"}), "Not typed: the text has control or invisible characters.".into()),
        (json!({"session": pane, "text": "x".repeat(2001)}), "Not typed: the text is 2001 characters: at most 2000.".into()),
        (json!({"session": pane, "text": format!("{} ", "x".repeat(2000))}), "Not typed: the text is 2001 characters: at most 2000.".into()),
        (json!({"session": pane, "text": TEXT, "enter": "no"}), "enter is no argument of yours: a text goes with Enter, once.".into()),
    ] {
        assert_eq!(b.call(args.clone()).await.unwrap_err(), said, "{args}");
        assert_eq!(b.last().2.as_deref(), Some("refused"));
    }
    assert_eq!(b.rows()[0].3.as_deref(), Some("Not typed: no coding agent is in front in it; in a shell the text would be a command."), "its row names no pane");
    // a session that takes no words but its own prompt's
    for how in [How::Integration, How::Supervisor] {
        let id = b.stage.app.tasks.with(|tx| {
            let like = Run { agent_id: "a1".into(), agent_name: "Opus".into(), kind: "claude".into(), project: "billing".into(), ..Default::default() };
            let id = runs::add(tx, &like, &[], runs::Started { by: HUMAN, how, led: false }, 2)?;
            runs::change(tx, &id, |r| { r.state = Phase::Working; r.pane_key = Some(b.stage.key()); })?;
            Ok(id)
        }).unwrap();
        assert_eq!(b.send(TEXT).await.unwrap_err(), format!("Not typed: {pane} is a Supervisor's session or an integration task's: those take no words but their own prompt's."));
        b.stage.app.tasks.with(|tx| runs::change(tx, &id, |r| r.state = Phase::Closed)).unwrap();
    }
    // the batch's own task, whoever ran it; and the window of a run that let it go
    let id = b.stage.app.tasks.with(|tx| {
        let task = ops::create(tx, HUMAN, crate::tasks::ops::NewTask { title: "Integrate batch 7".into(), project: Some("billing".into()), ..Default::default() }, 1)?;
        tx.execute("INSERT INTO integration_batches (project, number, task, tasks, base_sha, state, created_at) VALUES ('billing', 7, ?1, '[]', 'c0', 'red', 1)", [&task.key]).map_err(sql)?;
        let like = Run { agent_id: "a1".into(), agent_name: "Opus".into(), kind: "claude".into(), project: "billing".into(), ..Default::default() };
        let id = runs::add(tx, &like, std::slice::from_ref(&task.key), runs::Started { by: HUMAN, how: How::default(), led: false }, 2)?;
        runs::change(tx, &id, |r| { r.state = Phase::Working; r.pane_key = Some(b.stage.key()); })?;
        Ok(id)
    }).unwrap();
    let never = format!("Not typed: {pane} is a Supervisor's session or an integration task's: those take no words but their own prompt's.");
    assert_eq!(b.send(TEXT).await.unwrap_err(), never);
    b.stage.app.tasks.with(|tx| runs::change(tx, &id, |r| r.state = Phase::Closed)).unwrap();
    let batch = |to: Option<&str>| b.stage.app.tasks.with(|tx| {
        let task: String = tx.query_row("SELECT t.slug FROM tasks t JOIN integration_batches b ON b.task = t.id", [], |r| r.get(0)).map_err(sql)?;
        ops::link(tx, HUMAN, &task, to, 3)
    }).unwrap();
    batch(Some(&b.stage.key()));
    assert_eq!(b.send(TEXT).await.unwrap_err(), never, "a human linked it to a session of theirs");
    batch(None);
    b.stage.tm.read(&["set-option", "-p", "-t", pane, "@terminum-run", &id]);
    assert_eq!(b.send(TEXT).await.unwrap_err(), never, "its window's mark");
    assert!(b.kept().is_empty() && b.stage.typed_nothing());
}

/// AC-326's first word on this tool: a question of the owner's is not answered, by a text sent now or one kept before.
#[tokio::test]
async fn ac322_a_session_whose_task_asks_its_owner_takes_none() {
    let b = Billing::new("boss-owner", "claude", "").await;
    b.hook("UserPromptSubmit", json!({"turn": "t2", "prompt": "Go on"})).await;
    let link = |b: &Billing| b.stage.app.tasks.with(|tx| ops::create(tx, HUMAN, crate::tasks::ops::NewTask { title: "Import".into(), project: Some("billing".into()), session: Some(b.stage.key()), ..Default::default() }, 1)).unwrap();
    let task = link(&b);
    b.later();
    b.kept_for(TEXT).await;
    b.stage.app.tasks.with(|tx| {
        tx.execute("INSERT INTO events (id, task, author, at, kind, text, data) SELECT 'q1', ?1, id, 5, 'comment', 'v1 or v2?', '{\"questions\": 1}' FROM users WHERE kind = 'agent' LIMIT 1", [&task.key]).map_err(sql)?;
        tx.execute("UPDATE tasks SET status = 'WAIT FOR HUMAN' WHERE id = ?1", [&task.key]).map(drop).map_err(sql)
    }).unwrap();
    b.hook("Stop", json!({"turn": "t2"})).await;
    b.beat().await;
    assert_eq!(b.last(), dropped("its task asks its owner a question, which is theirs to answer"));
    let owners = "This question is the owner's: prepare it with add_comment.";
    assert_eq!(b.send(TEXT).await.unwrap_err(), owners);
    // the session that asked it lets the task go: the question still waits, and was asked in this conversation
    b.stage.app.tasks.with(|tx| ops::link(tx, HUMAN, &task.id, None, 6)).unwrap();
    b.later();
    b.stage.app.tasks.with(|tx| tx.execute("UPDATE events SET data = '{\"questions\": 1, \"asked_in\": \"conv-1\"}' WHERE id = 'q1'", []).map(drop).map_err(sql)).unwrap();
    assert_eq!(b.send(TEXT).await.unwrap_err(), owners, "asked in its conversation");
    assert!(b.kept().is_empty() && b.stage.typed_nothing());
}

#[tokio::test]
async fn ac322_a_kept_text_is_dropped_with_a_row_once_its_session_is_not_the_one_it_was_sent_to() {
    let b = Billing::new("boss-dropped", "claude", "").await;
    let key = b.stage.key();
    let busy = || async {
        b.sessions(&[SEAT, &key]);
        b.hook("UserPromptSubmit", json!({"turn": "t2", "prompt": "<task-notification>\n<task-id>b1</task-id>"})).await;
        b.later();
        b.kept_for(TEXT).await;
    };
    let gone = |why: &'static str| {
        assert_eq!(b.last(), dropped(why));
        assert!(b.kept().is_empty() && b.stage.typed_nothing(), "{why}");
    };
    // the human's prompt, heard by its hook
    busy().await;
    b.hook("UserPromptSubmit", json!({"turn": "t3", "prompt": "Leave it, I decide."})).await;
    b.emptied().await;
    gone("a human's prompt went into it after the text was sent");
    // one terminumd did not hear: it was not there
    busy().await;
    b.stage.app.hooks.apply(&key, &json!({"agent": "claude", "event": "UserPromptSubmit", "session": "conv-1", "turn": "t4"}), std::time::Instant::now());
    b.beat().await;
    gone("a prompt terminumd did not hear of went into it after the text was sent");
    // the human's answer in the agent's own dialog
    busy().await;
    b.hook("PostToolUse", json!({"turn": "t2", "tool": "AskUserQuestion"})).await;
    b.emptied().await;
    gone("a human answered its question meanwhile");
    // another task, another run
    busy().await;
    let task = b.stage.app.tasks.with(|tx| ops::create(tx, HUMAN, crate::tasks::ops::NewTask { title: "New".into(), project: Some("billing".into()), session: Some(key.clone()), ..Default::default() }, 1)).unwrap();
    b.beat().await;
    gone("the session's task changed");
    b.stage.app.tasks.with(|tx| ops::link(tx, HUMAN, &task.id, None, 2)).unwrap();
    // the same one, let go and taken again between two tries
    b.stage.app.tasks.with(|tx| ops::link(tx, HUMAN, &task.id, Some(&key), 3)).unwrap();
    busy().await;
    b.stage.app.tasks.with(|tx| { ops::link(tx, HUMAN, &task.id, None, 4)?; ops::link(tx, HUMAN, &task.id, Some(&key), 5) }).unwrap();
    b.beat().await;
    gone("the session's task changed");
    // a question its agent asked and its owner answered between two tries
    busy().await;
    b.stage.app.tasks.with(|tx| {
        tx.execute("INSERT INTO events (id, task, author, at, kind, text, data) SELECT 'q1', ?1, id, 5, 'comment', 'v1 or v2?', '{\"questions\": 1}' FROM users WHERE kind = 'agent' LIMIT 1", [&task.key]).map_err(sql)?;
        tx.execute("INSERT INTO events (id, task, author, at, kind, text) VALUES ('a1', ?1, 'human', 6, 'comment', 'v2')", [&task.key]).map(drop).map_err(sql)
    }).unwrap();
    b.beat().await;
    gone("its agent asked its owner a question after the text was sent");
    b.stage.app.tasks.with(|tx| ops::link(tx, HUMAN, &task.id, None, 7)).unwrap();
    // a day
    busy().await;
    b.stage.app.tasks.with(|tx| tx.execute("UPDATE boss_texts SET at = at - 86400", []).map(drop).map_err(sql)).unwrap();
    b.beat().await;
    gone("the session did not take it in 24 hours (the agent is working)");
    // its session left the project
    busy().await;
    b.sessions(&[SEAT]);
    b.beat().await;
    gone("the session left the project");
    // it left and came back between two tries
    busy().await;
    b.sessions(&[SEAT]);
    b.sessions(&[SEAT, &key]);
    b.beat().await;
    gone("the session left the project");
    // the Boss turned off, in that press itself
    busy().await;
    b.stage.app.tasks.with(|tx| seat::change(tx, "billing", &Change { on: Some(false), ..Change::default() })).unwrap();
    gone("the Boss was turned off");
}

#[tokio::test]
async fn ac322_another_conversation_gets_none_of_it() {
    let b = Billing::new("boss-another", "claude", "").await;
    b.hook("UserPromptSubmit", json!({"turn": "t2", "prompt": "Go on"})).await;
    b.later();
    b.kept_for(TEXT).await;
    b.hook("SessionStart", json!({"session": "conv-2", "source": "clear", "transcript": "/w/conv-2.jsonl"})).await;
    b.beat().await;
    assert_eq!(b.kept()[0]["why"], "it holds another conversation than the one the text was sent to", "a program may speak for the pane a moment");
    b.beat().await;
    assert_eq!(b.last(), dropped("it holds another conversation than the one the text was sent to"));
    assert!(b.kept().is_empty() && b.stage.typed_nothing());
}

#[tokio::test]
async fn ac322_the_owner_cancels_a_kept_text_and_one_cut_off_is_never_typed_again() {
    let b = Billing::new("boss-cancel", "claude", "my own draft").await;
    b.kept_for(TEXT).await;
    let id = b.kept()[0]["id"].as_i64().unwrap();
    let cancel = |project: &'static str| b.stage.app.tasks.with(move |tx| kept::cancel(tx, project, id));
    assert_eq!(cancel("web").unwrap_err(), "That text is not kept any more: it was typed, dropped or replaced.", "another project's page has no say");
    cancel("billing").unwrap();
    assert_eq!(b.last(), ("Kept text cancelled".into(), None, Some("done".into()), Some("Cancelled by the owner; not typed.".into())));
    assert!(cancel("billing").is_err() && b.kept().is_empty());
    // terminumd ended while it typed one: its try's row stands with no end
    b.kept_for(TEXT).await;
    b.stage.app.tasks.with(|tx| {
        let id: i64 = tx.query_row("SELECT id FROM boss_texts", [], |r| r.get(0)).map_err(sql)?;
        kept::claim(&b.stage.app, tx, id, None).map(|row| assert!(row.is_ok()))
    }).unwrap();
    assert_eq!((b.last().0.as_str(), b.last().2), ("Kept text typed", None));
    b.beat().await;
    assert_eq!(b.last(), ("Kept text typed".into(), Some(TEXT.into()), Some("partly".into()), Some("Not known to be sent: terminumd stopped while typing it; its words may be in the session already.".into())));
    assert!(b.kept().is_empty() && b.stage.typed_nothing());
}
