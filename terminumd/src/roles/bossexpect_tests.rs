// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Commercial
//! expect as the Boss calls it (terminum-boss.md AC-332): which sessions it may name, its row of the journal, and what
//! get_session then says. With processes: scripts/e2e_boss_expect.py.

use serde_json::json;

use super::super::boss::tests::on;
use super::super::bossread::tests::{Billing, SEAT, SEVEN};
use super::super::bossturn::Word;
use crate::tasks::cron::stamp;
use crate::tasks::ops::{self, sql};

const WHY: Option<&str> = Some("it trains until the evening");

/// The journal's acts: what, session, outcome, result, whether it lasts.
fn rows(b: &Billing) -> Vec<(String, Option<String>, String, String, bool)> {
    b.app.tasks.with(|tx| ops::rows(tx, "SELECT what, session, outcome, result, lasting FROM boss_journal WHERE kind = 'act' ORDER BY id", [], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?)))).unwrap()
}

#[tokio::test]
async fn ac332_the_boss_marks_a_session_in_any_turn_and_get_session_says_it() {
    let b = Billing::new("expect-boss");
    b.two();
    let until = stamp(ops::now() + 3600);
    let said = on(&b.app, Word::Own, false, "expect", json!({"session": "%7", "what": "training run 14", "until": until}), WHY).await.unwrap();
    let kept = said.split_once(" Only that").unwrap().0;
    assert!(kept.starts_with("Kept as mark 1 until "), "{said}");
    // what was marked is the session's words, and no row's
    let row = rows(&b).remove(0);
    assert_eq!((row.0.as_str(), row.2.as_str(), row.3.as_str(), row.4), ("expect", "done", kept, false));
    let known = b.call("get_session", json!({"session": SEVEN})).await.unwrap();
    assert!(!known.contains("It expects") || known.contains(&format!("It expects a process, mark 1, “training run 14”, until {until}, made by you: by its time alone.")), "{known}");
    let moved = on(&b.app, Word::Own, false, "expect", json!({"mark": "1", "remove": "yes"}), WHY).await.unwrap();
    assert_eq!((moved.as_str(), rows(&b)[1].3.as_str()), ("Mark 1 removed.", "Mark 1 removed."));
}

#[tokio::test]
async fn ac332_what_the_boss_may_not_mark() {
    let b = Billing::new("expect-boss-refused");
    b.two();
    let args = |session: &str| json!({"session": session, "what": "a run", "until": stamp(ops::now() + 3600)});
    let call = async |session: &str, why| on(&b.app, Word::Own, false, "expect", args(session), why).await.unwrap_err();
    assert_eq!(call(SEAT, WHY).await, "A mark is of another session, not of your seat.");
    assert_eq!(call("%99", WHY).await, "%99 is outside your project.");
    assert_eq!(call("%7", None).await, "why is required: one line the owner will read.");
    let subagent = on(&b.app, Word::Own, true, "expect", args("%7"), WHY).await.unwrap_err();
    assert!(subagent.contains("subagent"), "{subagent}");
    assert_eq!(rows(&b).iter().filter(|r| r.2 == "refused").count(), 4);
    assert_eq!(b.app.tasks.with(|tx| tx.query_row("SELECT count(*) FROM expected", [], |r| r.get::<_, i64>(0)).map_err(sql)).unwrap(), 0);
}
