// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Commercial
//! What comes between a Boss's text and its session (terminum-boss.md AC-322): while the text waits for the pane, across a
//! restart of terminumd, between a hook and what it changes.

use std::time::Duration;

use super::*;

const OWN: &str = "<task-notification>\n<task-id>b1</task-id>";

impl Billing {
    /// What a text sent now comes to when `change` happens while it waits for the pane's typing queue.
    async fn meanwhile<T>(&self, change: impl Future<Output = T>) -> Result<String, String> {
        self.later();
        let held = self.stage.app.tmux.local.typing(&self.stage.pane).lock_owned().await;
        let change = async {
            tokio::time::sleep(Duration::from_millis(400)).await;      // the gate's reads before the queue are over
            assert_eq!(self.kept().len(), 1, "kept, and waiting for the pane");
            change.await;
            drop(held);
        };
        tokio::join!(self.send(TEXT), change).0
    }
}

fn kept_for(said: &Result<String, String>, why: &str) {
    assert!(said.as_ref().is_ok_and(|s| s.contains(&format!("cannot take it now ({why})"))), "{said:?}");
}

#[tokio::test]
async fn ac322_what_changes_while_a_text_waits_for_the_pane_is_seen_before_it_is_typed() {
    let b = Billing::new("boss-meanwhile", "claude", "").await;
    // a human's key, heard as it came
    let said = b.meanwhile(async { b.stage.app.inputs.human(&b.stage.key()) }).await;
    kept_for(&said, "a human typed in its pane");
    // a turn of the agent's own that ended with a question
    let said = b.meanwhile(async {
        b.hook("UserPromptSubmit", json!({"turn": "t2", "prompt": OWN, "own": true})).await;
        b.hook("Stop", json!({"turn": "t2", "asks": true})).await;
    }).await;
    kept_for(&said, "its agent's turn changed meanwhile");
    // the Boss is turned off: nothing is typed after that press
    let said = b.meanwhile(async { b.stage.app.tasks.with(|tx| seat::change(tx, "billing", &Change { on: Some(false), ..Change::default() })).unwrap() }).await;
    assert_eq!(said.unwrap_err(), "Not typed: it was cancelled, or another took its place.");
    assert!(b.kept().is_empty() && b.stage.typed_nothing());
}

#[tokio::test]
async fn ac322_a_conversation_that_began_while_a_text_waits_gets_none_of_it() {
    let b = Billing::new("boss-successor", "claude", "").await;
    let said = b.meanwhile(b.hook("SessionStart", json!({"session": "conv-2", "source": "clear", "transcript": "/w/conv-2.jsonl"}))).await;
    kept_for(&said, "its pane holds another conversation now");
    b.beat().await;
    b.beat().await;
    assert_eq!(b.last(), dropped("it holds another conversation than the one the text was sent to"));
    // named by the conversation it held before, the pane is not what the Boss means
    let first: i64 = b.stage.app.tasks.with(|tx| tx.query_row("SELECT id FROM conversations WHERE session = 'conv-1'", [], |r| r.get(0)).map_err(sql)).unwrap();
    let named = format!("c{first}");
    assert_eq!(b.call(json!({"session": named, "text": TEXT})).await.unwrap_err(), format!("Not typed: {named} is not the conversation its session holds now: name the session as list_sessions does."));
    assert!(b.kept().is_empty() && b.stage.typed_nothing());
    let second = b.stage.app.tasks.with(|tx| tx.query_row("SELECT id FROM conversations WHERE session = 'conv-2'", [], |r| r.get::<_, i64>(0)).map_err(sql)).unwrap();
    assert_eq!(b.call(json!({"session": format!("c{second}"), "text": TEXT})).await.unwrap(), format!("Typed into c{second}. get_history shows what it does with it."));
}

/// terminumd's record of the hooks is gone with it: the pane's own mark still says the turn ended with a question.
#[tokio::test]
async fn ac322_a_question_asked_before_a_restart_still_holds_the_text() {
    let b = Billing::new("boss-asked", "claude", "").await;
    b.hook("UserPromptSubmit", json!({"turn": "t2", "prompt": "Go on"})).await;
    b.later();
    b.kept_for(TEXT).await;
    b.stage.forgotten();
    b.stage.marked("claude conv-1 t2 asked");
    b.later();
    b.beat().await;
    assert_eq!(b.kept()[0]["why"], "its agent asked a question after the text was sent: a text sent now would answer it");
    assert!(b.stage.typed_nothing());
    b.stage.marked("claude conv-1 t2 over");
    b.beat().await;
    assert_eq!(b.prompts(1).await, format!("PROMPT:From the project's Boss, not the human.|{TEXT}"), "without the question it goes");
}

/// A human's prompt may stand unheard behind the first one terminumd hears after its start.
#[tokio::test]
async fn ac322_a_prompt_in_terminumd_s_first_minute_drops_what_was_kept_before_it() {
    let b = Billing::new("boss-restarted", "claude", "").await;
    b.hook("UserPromptSubmit", json!({"turn": "t2", "prompt": "Go on"})).await;
    b.later();
    b.kept_for(TEXT).await;
    b.stage.app.dispatcher.later.just_started();
    b.hook("UserPromptSubmit", json!({"turn": "t4", "prompt": OWN, "own": true})).await;
    while !b.kept().is_empty() { tokio::time::sleep(Duration::from_millis(10)).await; }
    assert_eq!(b.last(), dropped("a prompt went into it while terminumd was starting, and one before it may not have been heard"));
}

/// The hook of a human's prompt drops the text that waited then, not the one the Boss sent after it.
#[tokio::test]
async fn ac322_a_late_hook_takes_no_newer_text() {
    let b = Billing::new("boss-newer", "claude", "my own draft").await;
    b.kept_for(TEXT).await;
    let id = b.kept()[0]["id"].as_i64().unwrap();
    // one thread: what the hook started runs only once this test waits
    kept::heard(&b.stage.app, &b.stage.key(), &json!({"event": "UserPromptSubmit"}), HUMAN);
    let newer = b.stage.app.tasks.with(|tx| {
        let was = kept::get(tx, id)?.unwrap();
        kept::keep(tx, &kept::Kept { text: "Land it.".into(), ..was })
    }).unwrap();
    assert!(newer.0 > id && newer.1);
    tokio::time::sleep(Duration::from_millis(300)).await;
    assert_eq!(b.kept().len(), 1);
    assert_eq!(b.kept()[0]["text"], "Land it.");
}

/// A text a try was typing when terminumd ended is told of, also where the next one replaces it before any beat.
#[tokio::test]
async fn ac322_a_text_cut_off_and_replaced_keeps_its_row() {
    let b = Billing::new("boss-cut", "claude", "my own draft").await;
    b.kept_for(TEXT).await;
    let id = b.kept()[0]["id"].as_i64().unwrap();
    let row = b.stage.app.tasks.with(|tx| kept::claim(&b.stage.app, tx, id, None)).unwrap();
    assert_eq!(b.stage.app.tasks.with(|tx| kept::claim(&b.stage.app, tx, id, None)).unwrap(), row, "the same try asks again before its Enter");
    b.kept_for("Land it.").await;
    let ended: (String, String) = b.stage.app.tasks.with(|tx| tx.query_row("SELECT outcome, result FROM boss_journal WHERE id = ?1", [row], |r| Ok((r.get(0)?, r.get(1)?))).map_err(sql)).unwrap();
    assert_eq!(ended, ("partly".into(), "Not known to be sent: terminumd stopped while typing it; its words may be in the session already.".into()));
    assert!(b.stage.typed_nothing());
}
