// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Commercial
//! The Boss's hand on a live session on its owner's word (terminum-boss.md AC-333): it closes one the human opened, and
//! an answer he dictates goes where its own would not, kept or not.

use super::*;

/// A task of Billing's asks its owner in the session's conversation, linked to its pane.
fn asks(b: &Billing) {
    b.stage.app.tasks.with(|tx| {
        let id = ops::create(tx, crate::tasks::store::HUMAN, ops::NewTask { title: "Refunds".into(), text: "x".into(), project: Some("billing".into()), ..Default::default() }, 1)?.id;
        let t = ops::get(tx, &id)?;
        ops::log(tx, &t.key, crate::tasks::store::DISPATCHER, "comment", "Which one?", Some(&json!({"questions": true, "question": {"kind": "strategic"}, "asked_in": "conv-1"})), ops::now())?;
        ops::move_to(tx, crate::tasks::store::DISPATCHER, &id, "WAIT FOR HUMAN", ops::now())
    }).unwrap();
}

#[tokio::test]
async fn ac333_an_answer_the_owner_dictates_goes_into_the_session_that_asked() {
    let b = Billing::new("boss-turn-says", "claude", "").await;
    asks(&b);
    assert!(b.send(TEXT).await.unwrap_err().starts_with("This question is the owner's"));
    let args = || json!({"session": b.stage.pane, "text": TEXT});
    b.on(Word::Turn, "send_to_session", args()).await.unwrap();
    assert!(b.prompts(1).await.ends_with(TEXT));
    let (row, answers): (Option<String>, i64) = b.stage.app.tasks.with(|tx| tx.query_row("SELECT (SELECT owner FROM boss_journal WHERE outcome = 'done' AND what = 'send_to_session'), (SELECT count(*) FROM boss_answers)", [], |r| Ok((r.get(0)?, r.get(1)?))).map_err(sql)).unwrap();
    assert_eq!((row.as_deref(), answers), (Some("turn"), 0));
}

#[tokio::test]
async fn ac333_one_that_waits_is_judged_as_the_owner_s_when_it_goes() {
    let b = Billing::new("boss-turn-kept", "claude", "").await;
    asks(&b);
    b.hook("UserPromptSubmit", json!({"turn": "t2", "prompt": "Go on"})).await;
    b.later();
    let said = b.on(Word::Turn, "send_to_session", json!({"session": b.stage.pane, "text": TEXT})).await.unwrap();
    assert!(said.starts_with("Kept: "), "{said}");
    b.hook("Stop", json!({"turn": "t2"})).await;
    b.later();
    b.beat().await;
    assert!(b.prompts(1).await.ends_with(TEXT), "{:?}", b.last());
}

#[tokio::test]
async fn ac333_it_closes_a_session_the_human_opened_on_the_owner_s_word_alone() {
    let b = Billing::new("boss-turn-close", "claude", "").await;
    let close = |word, session: &str| b.on(word, "close_session", json!({"session": session}));
    b.stage.app.tasks.with(|tx| tx.execute("INSERT INTO meta (key, value) VALUES ('projects_imported', '1')", []).map(drop).map_err(sql)).unwrap();
    *b.stage.app.projects.lock() = crate::page::projects::Projects::load(b.stage.app.tasks.clone(), std::path::Path::new("/none"));
    let there = || b.stage.app.tmux.local.session_of(&b.stage.pane).is_some();
    assert!(close(Word::Own, &b.stage.pane).await.unwrap_err().starts_with("Not run: this turn is not the owner's."));
    assert_eq!(close(Word::Turn, SEAT).await.unwrap_err(), crate::boss::HANDS_OFF, "never the seat");
    // a Supervisor's, for the time it is one
    b.stage.app.tasks.with(|tx| tx.execute("INSERT INTO supervisor_panes (pane_key, project, generation) VALUES (?1, 'billing', 0)", [b.stage.key()]).map(drop).map_err(sql)).unwrap();
    assert!(close(Word::Turn, &b.stage.pane).await.unwrap_err().contains("Supervisor's"));
    b.stage.app.tasks.with(|tx| tx.execute("DELETE FROM supervisor_panes", []).map(drop).map_err(sql)).unwrap();
    assert!(there());
    close(Word::Turn, &b.stage.pane).await.unwrap();
    crate::lists::refresh_server(&b.stage.app, &b.stage.app.tmux.local).await;
    assert!(!there());
}
