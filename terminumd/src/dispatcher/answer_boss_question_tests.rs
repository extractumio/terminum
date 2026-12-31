// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Commercial
//! A question that Codex asks beside its turn, by its tool that does not wait, over terminumd's restart (terminum-boss.md
//! AC-322): the store has it where the turn's end was heard, the pane's mark where it was not.

use super::*;

/// Billing with a Codex at work in t2, a text kept from before the question it then asks, its turn going on.
async fn asked_beside(name: &str) -> Billing {
    let b = Billing::new(name, "codex", "").await;
    b.hook("UserPromptSubmit", json!({"turn": "t2", "prompt": "Go on"})).await;
    b.stage.marked("codex conv-1 t2 working");
    b.later();
    assert_eq!(b.kept_for(TEXT).await, "the agent is working");
    b.hook("PreToolUse", json!({"turn": "t2", "tool": "request_user_input_async", "message": "v1 or v2?"})).await;
    b
}

#[tokio::test]
async fn ac322_a_question_codex_asked_beside_its_turn_outlives_terminumd() {
    for heard in [true, false] {
        let b = asked_beside(if heard { "boss-beside-heard" } else { "boss-beside-within" }).await;
        if heard {
            // the pane's mark has no word of it, as a host's older terminum leaves it
            b.hook("Stop", json!({"turn": "t2"})).await;
            b.stage.marked("codex conv-1 t2 over");
            b.stage.forgotten();
        } else {
            // terminumd starts anew within the turn: the end it hears says nothing of a question
            b.stage.marked("codex conv-1 t2 asking");
            b.stage.forgotten();
            b.hook("Stop", json!({"turn": "t2"})).await;
            // its hook posts the end before it marks it
            b.later();
            b.beat().await;
            assert_eq!(b.kept()[0]["why"], kept::BESIDE);
            b.stage.marked("codex conv-1 t2 asked");
        }
        b.later();
        b.beat().await;
        b.beat().await;
        assert!(b.stage.typed_nothing(), "heard: {heard}");
        assert_eq!(b.kept()[0]["why"], ASKED, "heard: {heard}");
        // one sent now knows the question: kept for the human at the keys alone, then typed as its answer
        b.stage.app.inputs.human(&b.stage.key());
        assert_eq!(b.kept_for("Yes, v2.").await, "a human was at its keys within the last minute");
        b.later();
        b.beat().await;
        assert_eq!(b.prompts(1).await, "PROMPT:From the project's Boss, not the human.|Yes, v2.", "heard: {heard}");
    }
}

/// The question the store has is of the conversation's last turn: one its pane is at that nobody heard begin is newer and
/// left it behind, one heard before it did not.
#[tokio::test]
async fn ac322_a_question_is_left_behind_by_a_later_turn_alone() {
    let b = asked_beside("boss-beside-later").await;
    b.hook("Stop", json!({"turn": "t2"})).await;
    b.stage.forgotten();
    let asks = async |mark: &str| {
        b.stage.marked(mark);
        crate::dispatcher::front(&b.stage.app, &b.stage.key()).await.unwrap().asks
    };
    assert!(asks("codex conv-1 t2 over").await);
    assert!(asks("codex conv-1 t1 over").await, "tmux did not take the mark of t2's prompt");
    assert!(!asks("codex conv-1 t3 over").await, "t3 began while terminumd was away");
    assert!(!asks("codex conv-2 t2 over").await, "another conversation");
    // the text kept from before t3 is typed no more: a human may have begun it
    b.stage.marked("codex conv-1 t3 over");
    b.later();
    b.beat().await;
    assert_eq!(b.last(), dropped("a prompt terminumd did not hear of went into it after the text was sent"));
    assert!(b.stage.typed_nothing());
}

/// The end of the turn before comes late, the first that a terminumd started anew hears: the turn at work is the mark's, and
/// so is the question it asks.
#[tokio::test]
async fn ac322_a_late_end_of_the_turn_before_hides_no_question() {
    let b = Billing::new("boss-late-end", "codex", "").await;
    b.hook("UserPromptSubmit", json!({"turn": "t2", "prompt": "Go on"})).await;
    b.stage.forgotten();
    b.hook("Stop", json!({"turn": "t1"})).await;
    b.stage.marked("codex conv-1 t2 working");
    b.later();
    assert_eq!(b.kept_for(TEXT).await, "the agent is working");
    b.hook("Stop", json!({"turn": "t2", "asks": true})).await;
    b.stage.marked("codex conv-1 t2 asked");
    b.later();
    b.beat().await;
    b.beat().await;
    assert_eq!(b.kept()[0]["why"], ASKED);
    assert!(b.stage.typed_nothing());
}

/// A text sent while the turn goes on beside its question may be followed by another question of the same turn: it is no
/// answer, and one sent once the turn is over is.
#[tokio::test]
async fn ac322_a_text_sent_beside_a_question_answers_none() {
    let b = asked_beside("boss-beside-two").await;
    b.stage.marked("codex conv-1 t2 asking");
    assert_eq!(b.kept_for("Yes, v2.").await, kept::BESIDE);
    b.hook("PreToolUse", json!({"turn": "t2", "tool": "request_user_input_async", "message": "Drop the v1 tables?"})).await;
    b.hook("Stop", json!({"turn": "t2"})).await;
    b.stage.marked("codex conv-1 t2 asked");
    b.beat().await;
    assert_eq!(b.kept()[0]["why"], ASKED);
    assert!(b.stage.typed_nothing());
    b.send("Yes, v2; keep the tables.").await.unwrap();
    assert_eq!(b.prompts(1).await, "PROMPT:From the project's Boss, not the human.|Yes, v2; keep the tables.");
}

/// A prompt reached its pane's mark and not terminumd, whose record stays at the turn before: what that turn asked is over,
/// and a text that knew it answers no later question.
#[tokio::test]
async fn ac322_a_turn_the_mark_alone_has_is_not_the_one_a_text_was_kept_for() {
    for ended in ["asked", "over"] {
        let b = Billing::new(&format!("boss-unheard-{ended}"), "claude", "").await;
        b.hook("UserPromptSubmit", json!({"turn": "t2", "prompt": "Go on"})).await;
        b.hook("Stop", json!({"turn": "t2", "asks": true})).await;
        b.stage.marked("claude conv-1 t2 asked");
        assert_eq!(b.kept_for("Yes, v2.").await, "a human was at its keys within the last minute");
        b.stage.marked(&format!("claude conv-1 t3 {ended}"));
        let at = crate::dispatcher::front(&b.stage.app, &b.stage.key()).await.unwrap();
        assert_eq!((at.turn.as_deref(), at.asks), (Some("t3"), ended == "asked"));
        b.later();
        b.beat().await;
        assert_eq!(b.last(), dropped("a prompt terminumd did not hear of went into it after the text was sent"), "{ended}");
        assert!(b.stage.typed_nothing());
    }
}

/// Neither turn was heard to begin: the mark moves with a prompt that terminumd did not hear, its record does not.
#[tokio::test]
async fn ac322_of_two_turns_begun_unheard_the_marks_is_the_newer() {
    let b = Billing::new("boss-unheard-both", "claude", "").await;
    b.stage.forgotten();
    b.hook("Stop", json!({"turn": "t2", "asks": true})).await;
    b.stage.marked("claude conv-1 t2 asked");
    b.stage.app.inputs.human(&b.stage.key());
    assert_eq!(b.kept_for("Yes, v2.").await, "a human was at its keys within the last minute");
    b.stage.marked("claude conv-1 t3 asked");
    b.later();
    b.beat().await;
    assert_eq!(b.last(), dropped("a prompt terminumd did not hear of went into it after the text was sent"));
    assert!(b.stage.typed_nothing());
}
