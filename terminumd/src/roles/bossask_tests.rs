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
    let source = || b.app.tasks.with(|tx| last(tx, ONE)).unwrap().source;
    assert_eq!(size(&b.app, SEVEN, source()).await, None, "its model said nothing of it");
    let mut told = says(70, "Counted.", "end_turn");
    told["message"]["usage"] = json!({"input_tokens": 1_000, "cache_read_input_tokens": 300_000, "cache_creation_input_tokens": 9_000, "output_tokens": 50});
    b.lab.add(&b.lab.claude(ONE), &[told]);
    assert_eq!(size(&b.app, SEVEN, source()).await, Some(310_000));
    assert!(b.app.tasks.with(|tx| last(tx, THREE)).unwrap().source.is_none());
}

#[test]
fn ac334_a_context_s_size_is_read_at_a_glance() {
    assert_eq!([7, 999, 1000, 41_318, 310_000, 1_048_576].map(grouped), ["7", "999", "1,000", "41,318", "310,000", "1,048,576"]);
}
