// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Commercial
//! ask_status (terminum-boss.md AC-334) as far as a transcript decides it: how large a cold session's context is, and the
//! last report as get_session gives it. What it types, and what it does not: dispatcher/answer_boss_ask_tests.rs.

use serde_json::json;

use super::super::bossread::tests::{Billing, SEVEN, THREE};
use super::*;
use crate::boss::lives::{Began, End, Heard, Over};
use crate::transcript::tests::{calls, prompt, says, ONE};

impl Billing {
    /// %7's agent begins `turn` of `sender`'s and ends it, now.
    fn answers(&self, turn: &str, sender: &str) {
        let at = now_ms();
        self.app.tasks.with(|tx| {
            lives::heard(tx, &Heard { key: SEVEN.into(), agent: "claude".into(), session: ONE.into(), path: self.lab.claude(ONE).display().to_string(), began: Began::Before, turn: Some((turn.into(), sender.into())), at })?;
            lives::ended(tx, &Over { agent: "claude".into(), session: ONE.into(), end: End::Turn(turn.into(), "ended"), running: Vec::new(), at: at + 1 })
        }).unwrap();
    }
}

#[tokio::test]
async fn ac334_the_last_report_is_in_get_session_beside_the_last_words() {
    let b = Billing::new("ask-report");
    b.two();
    let known = async || b.call("get_session", json!({"session": "%7"})).await.unwrap();
    assert!(!known().await.contains("Its last report"));
    b.app.tasks.with(|tx| {
        let stay = lives::stay(tx, SEVEN)?;
        let text = Kept { key: SEVEN.into(), project: "api".into(), title: "Importer".into(), facts: crate::boss::kept::Facts { conversation: ONE.into(), stay, ..Default::default() }, ..Kept::default() };
        assert_eq!(reports::stands(tx, &text, false)?, Ok(()));
        Ok(())
    }).unwrap();
    // its hook comes before its agent wrote the end down
    b.lab.add(&b.lab.claude(ONE), &[prompt(300, "r1", "Report"), says(300, "I look at the plan.", "tool_use"), calls(300, "t9", "Bash", json!({"command": "git log"}))]);
    b.answers("r1", reports::REPORT);
    let said = known().await;
    assert!(said.contains(": its transcript does not have it yet. It has within a minute.\n") && !said.contains("| I look"), "{said}");
    b.lab.add(&b.lab.claude(ONE), &[says(301, "Task: BILL-12\nLeft: the docs, API_TOKEN=hunter2", "end_turn")]);
    let said = known().await;
    assert!(said.contains("Its last report to you, ") && said.contains(":\n| Task: BILL-12\n| Left: the docs, API_TOKEN=[redacted]\n"), "{said}");
    let turns = b.read("get_history", json!({"session": "%7", "from": "start"})).await;
    assert_eq!(turns["turns"].as_array().unwrap().last().unwrap()["by"], "you, the Boss, asking for a report");
    // its later turns are no report; without the transcript that is said
    b.lab.add(&b.lab.claude(ONE), &[prompt(400, "p3", "And the docs"), says(401, "Written.", "end_turn")]);
    b.answers("p3", "human");
    let said = known().await;
    assert!(said.contains("\nWritten.\n") && said.contains("| Task: BILL-12\n"), "{said}");
    std::fs::remove_file(b.lab.claude(ONE)).unwrap();
    let said = known().await;
    assert!(said.contains("Its last report to you, ") && !said.contains("BILL-12"), "{said}");
}

#[tokio::test]
async fn ac334_what_a_cold_session_would_read_again_is_the_context_of_its_last_message() {
    let b = Billing::new("ask-size");
    b.two();
    let of = |session: &str, now: i64| b.app.tasks.with(|tx| cold_one(tx, session, now)).unwrap();
    b.app.tasks.with(|tx| tx.execute_batch("UPDATE conversations SET turned_at = 1; UPDATE last_turns SET how = 'ended'").map_err(sql)).unwrap();
    let source = || of(ONE, i64::MAX).unwrap();
    assert_eq!(size(&b.app, SEVEN, source()).await, None, "its model said nothing of it");
    let mut told = says(70, "Counted.", "end_turn");
    told["message"]["usage"] = json!({"input_tokens": 1_000, "cache_read_input_tokens": 300_000, "cache_creation_input_tokens": 9_000, "output_tokens": 50});
    b.lab.add(&b.lab.claude(ONE), &[told]);
    assert_eq!(size(&b.app, SEVEN, source()).await, Some(310_000));
    assert!(of(THREE, i64::MAX).is_none(), "the store does not know it");
}

/// When its last turn was is known once its agent ended too; a conversation is new only where it was heard from its beginning on.
#[tokio::test]
async fn ac334_a_resumed_conversation_is_cold_by_its_last_turn_and_a_new_one_is_not() {
    let b = Billing::new("ask-resumed");
    let heard = |session: &str, began: Began, at: i64| Heard { key: SEVEN.into(), agent: "claude".into(), session: session.into(), path: "/t/x".into(), began, turn: None, at };
    b.app.tasks.with(|tx| {
        let cold = |tx: &rusqlite::Transaction, session: &str, now: i64| Ok::<_, String>(cold_one(tx, session, now)?.is_some());
        lives::heard(tx, &heard("s-new", Began::Anew, 1000))?;
        assert!(!cold(tx, "s-new", i64::MAX)?, "it has nothing to read again");
        lives::heard(tx, &heard("s-old", Began::Before, 1000))?;
        assert!(cold(tx, "s-old", 1000)?, "nobody knows when it last had a turn");
        lives::heard(tx, &Heard { turn: Some(("p1".into(), "human".into())), ..heard("s-new", Began::Before, 2000) })?;
        assert!(!cold(tx, "s-new", i64::MAX)?, "at work: the gate says that");
        lives::ended(tx, &Over { agent: "claude".into(), session: "s-new".into(), end: End::Turn("p1".into(), "ended"), running: Vec::new(), at: 3000 })?;
        lives::ended(tx, &Over { agent: "claude".into(), session: "s-new".into(), end: End::Agent, running: Vec::new(), at: 4000 })?;
        lives::heard(tx, &heard("s-new", Began::Before, 5000))?;
        assert_eq!((cold(tx, "s-new", 3000 + COLD / scale() - 1)?, cold(tx, "s-new", 3000 + COLD / scale())?), (false, true));
        Ok(())
    }).unwrap();
}

#[test]
fn ac334_a_context_s_size_is_read_at_a_glance() {
    assert_eq!([7, 999, 1000, 41_318, 310_000, 1_048_576].map(grouped), ["7", "999", "1,000", "41,318", "310,000", "1,048,576"]);
}
