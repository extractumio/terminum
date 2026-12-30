// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Commercial
//! The Boss asks a session for a report (terminum-boss.md AC-334) on the stage of its texts: typed, or refused with
//! nothing typed or kept; its turn wakes the Boss and is no work of the session's task.

use super::*;
use crate::boss::reports::WORDS;
use crate::dispatcher::By;

impl Billing {
    async fn ask(&self, more: Value) -> Result<String, String> {
        let mut args = json!({"session": self.stage.pane});
        args.as_object_mut().unwrap().extend(more.as_object().unwrap().clone());
        self.on(Word::Own, "ask_status", args).await
    }

    /// The request's prompt, as its hook says it, begins `turn`.
    async fn begins(&self, turn: &str) {
        self.hook("UserPromptSubmit", json!({"turn": turn, "prompt": format!("From the project's Boss, not the human.\n{WORDS}")})).await;
    }

    /// Nothing is typed, kept or open.
    fn untouched(&self) {
        assert!(self.stage.typed_nothing() && self.kept().is_empty());
        assert_eq!(self.stage.app.tasks.with(|tx| tx.query_row("SELECT count(*) FROM boss_asks", [], |r| r.get::<_, i64>(0)).map_err(sql)).unwrap(), 0);
    }

    /// The wakes of its requests: how each closed.
    fn told(&self) -> Vec<String> {
        self.stage.app.tasks.with(|tx| ops::rows(tx, "SELECT json_extract(data, '$.how') FROM boss_wakes WHERE kind = 'report' ORDER BY id", [], |r| r.get(0))).unwrap()
    }

    fn sender(&self, turn: &str) -> String {
        self.stage.app.tasks.with(|tx| tx.query_row("SELECT sender FROM conversation_turns WHERE turn = ?1", [turn], |r| r.get(0)).map_err(sql)).unwrap()
    }
}

#[tokio::test]
async fn ac334_an_idle_session_is_asked_by_terminumd_s_words_once() {
    for kind in ["claude", "codex"] {
        let b = Billing::new(&format!("ask-typed-{kind}"), kind, "").await;
        let pane = &b.stage.pane;
        assert_eq!(b.ask(json!({})).await.unwrap(), format!("{pane} is asked for a report. You are woken once it is given, or will not be: end your turn."));
        assert_eq!(b.prompts(1).await, format!("PROMPT:From the project's Boss, not the human.|{WORDS}"), "{kind}");
        assert_eq!(b.last(), ("ask_status".into(), None, Some("done".into()), Some("it is asked for a report. You are woken once it is given, or will not be: end your turn.".into())));
        assert_eq!(b.ask(json!({})).await.unwrap_err(), "Already asked.", "before its prompt's hook");
        b.begins("t2").await;
        assert_eq!(b.sender("t2"), "report");
        assert_eq!(b.ask(json!({})).await.unwrap_err(), "Already asked.", "while it runs");
        b.hook("Stop", json!({"turn": "t2"})).await;
        assert_eq!(b.told(), ["given"]);
        assert_eq!(b.ask(json!({})).await.unwrap_err(), "Already asked.", "until the Boss was told");
        assert!(b.kept().is_empty() && b.prompts(1).await.matches("PROMPT:").count() == 1);
        // it says nothing of whose the session's work is (AC-327)
        let led = b.stage.app.tasks.with(|tx| tx.query_row("SELECT count(*) FROM boss_told", [], |r| r.get::<_, i64>(0)).map_err(sql)).unwrap();
        assert_eq!(led, 0);
        // the human types the same words: theirs
        b.begins("t3").await;
        assert_eq!(b.sender("t3"), "human");
    }
}

#[tokio::test]
async fn ac334_with_the_second_line_where_a_landing_reaches_production() {
    let b = Billing::new("ask-reaches", "claude", "").await;
    b.stage.app.tasks.with(|tx| seat::change(tx, "billing", &Change { production: Some(true), ..Change::default() })).unwrap();
    b.ask(json!({})).await.unwrap();
    assert_eq!(b.prompts(1).await, format!("PROMPT:From the project's Boss, not the human.|{}|{WORDS}", crate::boss::led::SECOND_LINE));
}

#[tokio::test]
async fn ac334_at_work_or_with_a_human_there_nothing_is_typed_and_a_kept_text_stays() {
    let b = Billing::new("ask-busy", "claude", "").await;
    let pane = &b.stage.pane;
    let busy = format!("Not asked: {pane} is at work, or a human is typing. Read it with get_history.");
    b.stage.app.inputs.human(&b.stage.key());
    assert_eq!(b.ask(json!({})).await.unwrap_err(), busy);
    b.untouched();
    b.hook("UserPromptSubmit", json!({"turn": "t2", "prompt": "Go on"})).await;
    b.later();
    assert_eq!(b.ask(json!({"cold": "yes"})).await.unwrap_err(), busy);
    b.untouched();
    b.kept_for(TEXT).await;
    assert_eq!(b.ask(json!({})).await.unwrap_err(), busy);
    assert_eq!(b.kept().iter().map(|k| k["text"].clone()).collect::<Vec<_>>(), [json!(TEXT)], "the Boss's own words wait on");
    drop(b);
    let b = Billing::new("ask-draft", "claude", "my own draft").await;
    assert_eq!(b.ask(json!({})).await.unwrap_err(), format!("Not asked: {} is at work, or a human is typing. Read it with get_history.", b.stage.pane));
    b.untouched();
}

#[tokio::test]
async fn ac334_a_session_that_waits_with_a_question_keeps_it() {
    let b = Billing::new("ask-question", "claude", "").await;
    let pane = &b.stage.pane;
    let waits = format!("Not asked: {pane} waits with a question; get_session has it.");
    b.hook("UserPromptSubmit", json!({"turn": "t2", "prompt": "Go on"})).await;
    b.hook("Stop", json!({"turn": "t2", "asks": true})).await;
    b.later();
    for more in [json!({}), json!({"cold": "yes"})] {
        assert_eq!(b.ask(more).await.unwrap_err(), waits);
    }
    b.untouched();
    // the pane's mark says so where terminumd's record of the hooks is gone with it
    b.stage.forgotten();
    b.stage.marked("claude conv-1 t2 asked");
    assert_eq!(b.ask(json!({})).await.unwrap_err(), waits);
    // and the store where the mark does not either: a question Codex asked beside its turn, on a host with an older terminum
    b.stage.marked("claude conv-1 t2 over");
    assert_eq!(b.ask(json!({})).await.unwrap_err(), waits);
    b.untouched();
    // a later turn whose hooks reached the pane alone: its question, and its work
    let b = Billing::new("ask-unheard", "claude", "").await;
    b.stage.marked("claude conv-1 t2 asked");
    assert_eq!(b.ask(json!({})).await.unwrap_err(), format!("Not asked: {} waits with a question; get_session has it.", b.stage.pane));
    b.stage.marked("claude conv-1 t2 working");
    assert_eq!(b.ask(json!({})).await.unwrap_err(), format!("Not asked: {} is at work, or a human is typing. Read it with get_history.", b.stage.pane));
    b.untouched();
    // the question of its task, which is its owner's
    let b = Billing::new("ask-owner", "claude", "").await;
    b.stage.app.tasks.with(|tx| {
        let task = ops::create(tx, HUMAN, crate::tasks::ops::NewTask { title: "Import".into(), project: Some("billing".into()), session: Some(b.stage.key()), ..Default::default() }, 1)?;
        let opus = ops::agent_named(tx, "a1".into(), "Opus")?;
        tx.execute("INSERT INTO events (id, task, author, at, kind, text, data) VALUES ('q1', ?1, ?2, 5, 'comment', 'v1 or v2?', '{\"questions\": 1}')", (&task.key, &opus)).map_err(sql)?;
        tx.execute("UPDATE tasks SET status = 'WAIT FOR HUMAN' WHERE id = ?1", [&task.key]).map(drop).map_err(sql)
    }).unwrap();
    assert_eq!(b.ask(json!({})).await.unwrap_err(), format!("Not asked: {} waits with a question; get_session has it.", b.stage.pane));
    b.untouched();
}

#[tokio::test]
async fn ac334_a_cold_session_is_asked_only_where_the_boss_says_so() {
    let b = Billing::new("ask-cold", "claude", "").await;
    let cold = |b: &Billing| b.stage.app.tasks.with(|tx| tx.execute("UPDATE conversations SET turned_at = turned_at - 51 * 60000", []).map(drop).map_err(sql)).unwrap();
    cold(&b);
    assert_eq!(b.ask(json!({})).await.unwrap_err(), format!("Not asked: {} is cold, and a question makes it read its whole conversation again uncached. Its last words and what is new are in get_session. To ask anyway: cold: yes.", b.stage.pane));
    assert_eq!(b.ask(json!({"cold": "no"})).await.unwrap_err(), "cold: yes, or leave it out.");
    b.untouched();
    // who types there comes first
    b.stage.app.inputs.human(&b.stage.key());
    assert_eq!(b.ask(json!({})).await.unwrap_err(), format!("Not asked: {} is at work, or a human is typing. Read it with get_history.", b.stage.pane));
    b.later();
    b.ask(json!({"cold": "yes"})).await.unwrap();
    assert_eq!(b.prompts(1).await, format!("PROMPT:From the project's Boss, not the human.|{WORDS}"));
}

#[tokio::test]
async fn ac334_what_ac322_never_types_into_is_refused_as_there() {
    let b = Billing::new("ask-never", "claude", "").await;
    let shell = b.stage.tm.read(&["new-window", "-d", "-P", "-F", "#{pane_id}", "/bin/sh"]).trim().to_string();
    b.sessions(&[SEAT, &b.stage.key(), &b.stage.app.tmux.local.key(&shell)]);
    crate::lists::refresh_server(&b.stage.app, &b.stage.app.tmux.local).await;
    for (session, said) in [
        (shell.as_str(), format!("Not typed: no coding agent is in front in {shell}; in a shell the text would be a command.")),
        (SEAT, crate::boss::HANDS_OFF.into()),
        ("%99", "%99 is outside your project.".into()),
    ] {
        assert_eq!(b.ask(json!({"session": session})).await.unwrap_err(), said);
    }
    b.untouched();
}

#[tokio::test]
async fn ac334_what_comes_while_the_words_wait_for_the_pane_leaves_no_request() {
    let b = Billing::new("ask-meanwhile", "claude", "").await;
    let busy = format!("Not asked: {} is at work, or a human is typing. Read it with get_history.", b.stage.pane);
    for ends in [false, true] {
        b.later();
        let held = b.stage.app.tmux.local.typing(&b.stage.pane).lock_owned().await;
        let change = async {
            tokio::time::sleep(std::time::Duration::from_millis(400)).await;      // the gate's reads before the queue are over
            if ends { b.hook("UserPromptSubmit", json!({"turn": "t2", "prompt": "Go on"})).await } else { b.stage.app.inputs.human(&b.stage.key()) }
            drop(held);
        };
        assert_eq!(tokio::join!(b.ask(json!({})), change).0.unwrap_err(), busy);
        b.untouched();
    }
}

/// The conversation goes on in another pane, and its agent asks there meanwhile: the store alone has it.
#[tokio::test]
async fn ac334_a_question_asked_in_another_pane_of_the_conversation_is_not_cleared() {
    use crate::boss::lives::{ended, End, Over};
    let b = Billing::new("ask-two-panes", "claude", "").await;
    let held = b.stage.app.tmux.local.typing(&b.stage.pane).lock_owned().await;
    let change = async {
        tokio::time::sleep(std::time::Duration::from_millis(400)).await;
        let asks = Over { agent: "claude".into(), session: "conv-1".into(), end: End::Turn("t2".into(), "asks"), running: Vec::new(), at: crate::inputs::now_ms() };
        b.stage.app.tasks.with(|tx| ended(tx, &asks)).unwrap();
        drop(held);
    };
    assert_eq!(tokio::join!(b.ask(json!({})), change).0.unwrap_err(), format!("Not asked: {} waits with a question; get_session has it.", b.stage.pane));
    b.untouched();
}

/// The pane's mark changes as the words are about to go in, and no hook reaches terminumd: tmux refuses them.
#[tokio::test]
async fn ac334_a_turn_its_mark_alone_tells_of_takes_no_words() {
    let b = Billing::new("ask-marked", "claude", "").await;
    b.stage.marked("claude conv-1 t1 over");
    let held = b.stage.app.tmux.local.typing(&b.stage.pane).lock_owned().await;
    let change = async {
        tokio::time::sleep(std::time::Duration::from_millis(400)).await;
        b.stage.marked("claude conv-1 t2 asked");
        drop(held);
    };
    assert!(tokio::join!(b.ask(json!({})), change).0.unwrap_err().starts_with("Not asked: "));
    b.untouched();
}

/// What the pane's mark says and terminumd's record of the hooks does not: a turn in a conversation of which only its start
/// was heard, another conversation at work or asking, and a mark that comes where none was.
#[tokio::test]
async fn ac334_a_mark_that_disagrees_with_the_record_of_the_hooks_lets_no_words_in() {
    let b = Billing::new("ask-disagree", "claude", "").await;
    let busy = format!("Not asked: {} is at work, or a human is typing. Read it with get_history.", b.stage.pane);
    for mark in ["claude conv-1 - working", "claude conv-2 t9 working", "codex conv-2 t9 asked"] {
        b.stage.marked(mark);
        assert_eq!(b.ask(json!({"cold": "yes"})).await.unwrap_err(), busy, "{mark}");
    }
    b.stage.marked("someone's own words");
    assert_eq!(b.ask(json!({})).await.unwrap_err(), "Not typed: its pane carries a turn's mark that is not terminum's.");
    b.hook("SessionEnd", json!({})).await;
    b.hook("SessionStart", json!({"source": "resume"})).await;
    b.stage.marked("claude conv-1 t5 working");
    assert_eq!(b.ask(json!({"cold": "yes"})).await.unwrap_err(), busy, "a turn begun since its start was heard");
    b.untouched();
    // it comes as the words are about to go in: beside none, and beside one whose work in the background goes on
    for before in ["", "claude conv-1 t1 working"] {
        let b = Billing::new("ask-appears", "claude", "").await;
        if !before.is_empty() { b.stage.marked(before); }
        let held = b.stage.app.tmux.local.typing(&b.stage.pane).lock_owned().await;
        let change = async {
            tokio::time::sleep(std::time::Duration::from_millis(400)).await;
            b.stage.marked("claude conv-1 t2 working");
            drop(held);
        };
        assert!(tokio::join!(b.ask(json!({})), change).0.unwrap_err().starts_with("Not asked: "), "{before}");
        b.untouched();
    }
    // one left by an agent that this one ran in its pane is no sign of work
    let b = Billing::new("ask-inner", "claude", "").await;
    b.stage.marked("codex conv-2 t9 over");
    b.ask(json!({})).await.unwrap();
    b.prompts(1).await;
}

/// The conversation went on after its agent ended: how long ago its last turn was, it still says.
#[tokio::test]
async fn ac334_a_conversation_just_resumed_is_asked_as_it_was_before() {
    let b = Billing::new("ask-resume", "claude", "").await;
    b.hook("SessionEnd", json!({})).await;
    b.hook("SessionStart", json!({"source": "resume"})).await;
    b.later();
    b.ask(json!({})).await.unwrap();
    b.prompts(1).await;
}

/// A human's prompt that begins as the Boss's do is a human's to what counts its answers.
#[tokio::test]
async fn ac334_a_human_s_prompt_in_the_boss_s_words_counts_its_answers_anew() {
    let b = Billing::new("ask-counted", "claude", "").await;
    let replies = || b.stage.app.tasks.with(|tx| tx.query_row("SELECT replies FROM boss_sessions", [], |r| r.get::<_, i64>(0)).map_err(sql)).unwrap();
    b.stage.app.tasks.with(|tx| tx.execute("INSERT INTO boss_sessions (project, life, replies) SELECT 'billing', id, 3 FROM session_lives WHERE pane_key = ?1", [b.stage.key()]).map(drop).map_err(sql)).unwrap();
    b.hook("UserPromptSubmit", json!({"turn": "a1", "prompt": "<task-notification>", "own": true})).await;
    assert_eq!(replies(), 3);
    b.hook("UserPromptSubmit", json!({"turn": "t2", "prompt": format!("From the project's Boss, not the human.\n{TEXT}")})).await;
    assert_eq!((b.sender("t2").as_str(), replies()), ("human", 0));
}

/// terminumd restarted between the Enter and the prompt's hook: what it typed is forgotten, the request is not.
#[tokio::test]
async fn ac334_its_prompt_is_a_report_s_also_over_a_restart() {
    let b = Billing::new("ask-restart", "claude", "").await;
    b.ask(json!({})).await.unwrap();
    b.prompts(1).await;
    assert!(b.stage.app.sent.typed.has(By::Boss, &b.stage.key(), &typing::worded(WORDS, false), true));
    b.begins("t2").await;
    assert_eq!(b.sender("t2"), "report");
    b.hook("Stop", json!({"turn": "t2"})).await;
    assert_eq!(b.told(), ["given"]);
}

/// The session of a task's run, as Dispatcher holds it: the task and the run.
pub(super) fn held_by_a_run(b: &Billing) -> (String, String) {
    let (task, id) = b.stage.app.tasks.with(|tx| {
        let task = ops::create(tx, HUMAN, crate::tasks::ops::NewTask { title: "Import".into(), project: Some("billing".into()), session: Some(b.stage.key()), ..Default::default() }, 1)?;
        let like = Run { agent_id: "a1".into(), agent_name: "Opus".into(), kind: "claude".into(), project: "billing".into(), ..Default::default() };
        let id = runs::add(tx, &like, std::slice::from_ref(&task.key), runs::Started { by: HUMAN, how: How::default(), led: false }, 2)?;
        runs::change(tx, &id, |r| { r.state = Phase::Working; r.pane_key = Some(b.stage.key()); r.agent_session = Some("conv-1".into()); r.turn_ended = true; r.idle_for = 40; })?;
        Ok((task.id, id))
    }).unwrap();
    b.stage.tm.read(&["set-option", "-p", "-t", &b.stage.pane, "@terminum-run", &id]);
    b.stage.app.dispatcher.track_pane(&b.stage.key(), &id, "billing", true);
    (task, id)
}

/// Dispatcher takes its hooks in turn, a moment later.
async fn comes(b: &Billing, what: &str, is: impl Fn(&Run) -> bool) {
    let of_run = || b.stage.app.tasks.with(|tx| Ok(runs::in_pane(tx, &b.stage.key())?.unwrap())).unwrap();
    tokio::time::timeout(std::time::Duration::from_secs(10), async { while !is(&of_run()) { tokio::time::sleep(std::time::Duration::from_millis(10)).await; } }).await.unwrap_or_else(|_| panic!("{what}"));
}

/// What a report leaves running in the background, and the turn the agent begins as that ends, are the report's too: that
/// turn's failure fails no task. Its session is not closed meanwhile, whatever Dispatcher heard of it.
#[tokio::test]
async fn ac334_its_own_background_work_is_no_work_of_the_task_either() {
    let b = Billing::new("ask-goes-on", "claude", "").await;
    let (task, id) = held_by_a_run(&b);
    b.stage.app.tasks.with(|tx| tx.execute("UPDATE tasks SET status = 'IN PROGRESS'", []).map(drop).map_err(sql)).unwrap();
    let hearing = tokio::spawn(crate::dispatcher::hooks::hearing(b.stage.app.clone()));
    let run = || b.stage.app.tasks.with(|tx| runs::by_id(tx, &id)).unwrap();
    b.ask(json!({})).await.unwrap();
    b.prompts(1).await;
    // its prompt's hook has not come yet
    let closed = crate::dispatcher::acts::close(&b.stage.app, &run(), (&b.stage.app.tmux.local, &b.stage.pane), "Closed.", false, std::time::Instant::now(), |_, _| Ok(true)).await;
    assert_eq!(closed.unwrap().as_deref(), Some("its project's Boss waits for a report of it"));
    b.begins("t2").await;
    b.hook("Stop", json!({"turn": "t2", "background": true, "background_ids": ["tests"]})).await;
    comes(&b, "its first turn is over", |r| r.report_turn && r.turn_ended).await;
    b.hook("UserPromptSubmit", json!({"turn": "t3", "prompt": "<task-notification>\n<task-id>tests</task-id>", "own": true})).await;
    comes(&b, "it goes on", |r| r.report_turn && !r.turn_ended).await;
    b.hook("StopFailure", json!({"turn": "t3", "error": "rate_limit"})).await;
    comes(&b, "it failed", |r| r.turn_ended).await;
    assert_eq!((b.stage.app.tasks.with(|tx| ops::get(tx, &task)).unwrap().status.as_str(), b.told()), ("IN PROGRESS", vec!["failed".to_string()]));
    // a turn of the agent's own after it is the task's again
    b.hook("UserPromptSubmit", json!({"turn": "t4", "prompt": "<task-notification>", "own": true})).await;
    comes(&b, "it works again", |r| !r.report_turn && !r.turn_ended).await;
    hearing.abort();
}

/// While a report is asked nothing asks for the task's result, and a session that would close gains no copy of its screen;
/// what a hook of another turn says is activity, what a report's says is none.
#[tokio::test]
async fn ac334_dispatcher_waits_for_the_report_s_end() {
    let b = Billing::new("ask-waits", "claude", "").await;
    let (task, id) = held_by_a_run(&b);
    b.stage.app.tasks.with(|tx| tx.execute("UPDATE tasks SET status = 'IN PROGRESS'", []).map(drop).map_err(sql)).unwrap();
    let hearing = tokio::spawn(crate::dispatcher::hooks::hearing(b.stage.app.clone()));
    let active = || b.stage.app.dispatcher.take_active(&b.stage.key());
    b.hook("UserPromptSubmit", json!({"turn": "a1", "prompt": "<task-notification>", "own": true})).await;
    comes(&b, "a turn of the task's", |_| b.stage.app.dispatcher.active.lock().get(&b.stage.key()) == Some(&true)).await;
    b.hook("Stop", json!({"turn": "a1"})).await;
    comes(&b, "it is over", |r| r.turn_ended).await;
    b.later();
    b.ask(json!({})).await.unwrap();
    b.prompts(1).await;
    let run = b.stage.app.tasks.with(|tx| runs::by_id(tx, &id)).unwrap();
    let (server, pane) = (&b.stage.app.tmux.local, &b.stage.pane);
    let nudge = crate::dispatcher::gate::deliver_within(&b.stage.app, &run, server, pane, "Your result?", false, crate::dispatcher::firstprompt::Scope::Result).await;
    assert_eq!(nudge.unwrap_err().to_string(), "its project's Boss waits for a report of it");
    let closed = crate::dispatcher::acts::close(&b.stage.app, &run, (server, pane), "Closed.", true, std::time::Instant::now(), |_, _| Ok(true)).await;
    assert_eq!(closed.unwrap().as_deref(), Some("its project's Boss waits for a report of it"));
    assert_eq!(b.stage.app.tasks.with(|tx| tx.query_row("SELECT count(*) FROM files", [], |r| r.get::<_, i64>(0)).map_err(sql)).unwrap(), 0);
    active();
    b.begins("t2").await;
    b.hook("PreToolUse", json!({"turn": "t2", "tool": "Bash"})).await;
    comes(&b, "the report's tool runs", |r| r.report_turn && r.open_tools == 1).await;
    assert_eq!(active(), (false, false));
    // its Boss is turned off meanwhile: its failure is no task's still
    b.stage.app.tasks.with(|tx| seat::change(tx, "billing", &Change { on: Some(false), ..Change::default() })).unwrap();
    b.hook("StopFailure", json!({"turn": "t2", "error": "rate_limit"})).await;
    comes(&b, "it failed", |r| r.turn_ended).await;
    assert_eq!((b.stage.app.tasks.with(|tx| ops::get(tx, &task)).unwrap().status.as_str(), b.told()), ("IN PROGRESS", vec![]));
    hearing.abort();
}

/// A report's turn in the session of a finished task, and one that fails (AC-123's exception).
#[tokio::test]
async fn ac334_its_turn_reopens_no_task_and_its_failure_fails_none() {
    let b = Billing::new("ask-task", "claude", "").await;
    let (task, _) = held_by_a_run(&b);
    b.stage.app.tasks.with(|tx| tx.execute("UPDATE tasks SET status = 'DONE'", []).map(drop).map_err(sql)).unwrap();
    let status = || b.stage.app.tasks.with(|tx| ops::get(tx, &task)).unwrap().status;
    let of_run = || b.stage.app.tasks.with(|tx| Ok(runs::in_pane(tx, &b.stage.key())?.unwrap())).unwrap();
    let hearing = tokio::spawn(crate::dispatcher::hooks::hearing(b.stage.app.clone()));
    b.ask(json!({})).await.unwrap();
    b.prompts(1).await;
    b.begins("t2").await;
    comes(&b, "the report's turn runs", |r| r.report_turn && !r.turn_ended).await;
    assert_eq!((status().as_str(), of_run().idle_for), ("DONE", 40));
    b.stage.app.tasks.with(|tx| tx.execute("UPDATE tasks SET status = 'IN PROGRESS'", []).map(drop).map_err(sql)).unwrap();
    b.hook("StopFailure", json!({"turn": "t2", "error": "rate_limit"})).await;
    comes(&b, "it failed", |r| r.turn_ended).await;
    assert_eq!((status().as_str(), b.told()), ("IN PROGRESS", vec!["failed".to_string()]));
    // the human's next one is the task's again
    b.hook("UserPromptSubmit", json!({"turn": "t3", "prompt": "Go on"})).await;
    comes(&b, "the human's turn runs", |r| !r.report_turn && !r.turn_ended).await;
    b.hook("StopFailure", json!({"turn": "t3", "error": "rate_limit"})).await;
    comes(&b, "it failed too", |r| r.turn_ended).await;
    assert_eq!(status(), "FAILED");
    hearing.abort();
}

/// The plan's question holds the turn's end (terminum-agents.md AC-97): what was said before it is the report.
#[tokio::test]
async fn ac334_the_plan_s_question_ends_no_report_and_its_answer_is_none() {
    let b = Billing::new("ask-plan", "claude", "").await;
    b.stage.app.plans.hook(&b.stage.key(), "claude", Some("conv-1"), &json!({"op": "all", "items": [{"text": "the importer", "status": "in_progress"}]}), 1);
    b.ask(json!({})).await.unwrap();
    b.begins("t2").await;
    b.hook("Stop", json!({"turn": "t2", "stop_check": true})).await;
    assert!(b.told().is_empty(), "the turn goes on");
    let before = crate::inputs::now_ms();
    b.hook("Stop", json!({"turn": "t2", "stop_check": true, "stop_active": true})).await;
    assert_eq!(b.told(), ["given"]);
    let until = b.stage.app.tasks.with(|tx| tx.query_row("SELECT json_extract(data, '$.place.until') FROM boss_wakes WHERE kind = 'report'", [], |r| r.get::<_, i64>(0)).map_err(sql)).unwrap();
    assert!((before - 5000..=before).contains(&until), "{until} {before}");
}

/// Work the report's own turn started in the background, by the IDs its Stop lists, keeps the request open.
#[tokio::test]
async fn ac334_background_work_of_its_own_keeps_it_open_and_older_work_does_not() {
    let b = Billing::new("ask-background", "claude", "").await;
    let ends = |turn: &'static str, ids: Value| b.hook("Stop", json!({"turn": turn, "background": true, "background_ids": ids}));
    b.hook("UserPromptSubmit", json!({"turn": "t2", "prompt": "Start the server"})).await;
    ends("t2", json!(["server"])).await;
    b.later();
    b.ask(json!({})).await.unwrap();
    b.begins("t3").await;
    ends("t3", json!(["server", "tests"])).await;
    assert!(b.told().is_empty(), "its own work runs on");
    b.hook("UserPromptSubmit", json!({"turn": "t4", "prompt": "<task-notification>\n<task-id>tests</task-id>", "own": true})).await;
    ends("t4", json!(["server"])).await;
    assert_eq!(b.told(), ["given"], "the server ran before it");
}
