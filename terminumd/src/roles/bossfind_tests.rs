// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Commercial
//! A search over the project's sessions as one answer (terminum-boss.md AC-330).

use super::super::bossread::tests::{Billing, SEAT, SEVEN, THREE};
use super::*;
use crate::tasks::ops::sql;
use crate::transcript::place::Refused;
use crate::transcript::search::Unread;
use crate::transcript::tests::{prompt, says, NOON, TWO};

fn typed_in(b: &Billing, pane: &str, project: &str, at: i64, agent: Option<&str>, text: &str) {
    b.app.tasks.with(|tx| tx.execute("INSERT INTO messages (at, sender, via, agent, pane, host, cwd, project, text) VALUES (?1, 'human', 'hook', ?2, ?3, 'local', '/w', ?4, ?5)", (at, agent, pane, project, text)).map(drop).map_err(sql)).unwrap();
}

fn lines(v: &Value) -> Vec<&str> {
    v["rows"].as_array().map(|r| r.iter().map(|r| r["lines"].as_str().unwrap()).collect()).unwrap_or_default()
}

#[tokio::test]
async fn ac330_a_search_joins_the_sessions_and_the_prompts_typed_in_their_panes() {
    let b = Billing::new("find-all");
    b.two();
    typed_in(&b, SEVEN, "api", NOON + 60_000, Some("claude"), "refund typed to the agent: in its transcript already");
    typed_in(&b, SEVEN, "api", NOON + 90_000, None, "make refund");
    typed_in(&b, SEVEN, "web", NOON + 91_000, None, "refund, as web's");
    typed_in(&b, "tmux:local:t:%8", "web", NOON + 92_000, None, "refund in another project");
    typed_in(&b, SEAT, "api", NOON + 93_000, Some("claude"), "refund, to the Boss");
    let all = b.read("search_history", json!({"query": "refund"})).await;
    assert_eq!((all["found"].as_u64(), lines(&all)), (Some(3), vec!["make refund", "Green now: the refund is counted once.", "exit 2\nrefund row lost\nrefund row lost"]), "{all}");
    assert_eq!((all["rows"][0]["session"].as_str(), all["rows"][0]["item"].as_str(), all["rows"][0]["kind"].as_str()), (Some("%7"), Some("m2"), Some("prompt")));
    let whole = b.read("get_item", json!({"session": "%7", "item": "m2"})).await;
    assert_eq!(whole["text"].as_str(), Some("make refund"));
    for other in ["m3", "m4", "m99"] {
        assert_eq!(b.call("get_item", json!({"session": "%7", "item": other})).await.unwrap_err(), format!("{other} is not there, or is not of your project's sessions."));
    }
    assert_eq!(lines(&b.read("search_history", json!({"query": "refund", "kinds": "answer"})).await), ["Green now: the refund is counted once."]);
    assert_eq!(lines(&b.read("search_history", json!({"query": "/^make (test|refund)$/", "session": "%7"})).await), ["make refund"]);
    assert_eq!(b.read("search_history", json!({"query": "nowhere"})).await, json!({"found": "nothing"}));
    assert_eq!(b.read("search_history", json!({"query": "refund", "since": "2027-01-02"})).await, json!({"found": "nothing"}));
    // on from a row
    let before = format!("{} {}", NOON + 90_000, all["rows"][0]["item"].as_str().unwrap());
    assert_eq!(lines(&b.read("search_history", json!({"query": "refund", "before": before})).await).len(), 2);
    assert!(b.call("search_history", json!({"query": "/(/"})).await.unwrap_err().starts_with("Not a regular expression"));
    // it moved no cursor
    assert_eq!(b.read("get_history", json!({"session": "%7"})).await["turns"].as_array().unwrap().len(), 2);
}

#[tokio::test]
async fn ac330_a_search_pages_through_more_than_it_gives() {
    let b = Billing::new("find-page");
    b.hears(SEVEN, "claude", TWO, "p", "human");
    b.lab.add(&b.lab.claude(TWO), &(0..120).map(|i| says(i, &format!("needle {i}"), "end_turn")).collect::<Vec<_>>());
    let (mut before, mut seen) = (None, Vec::new());
    for left in [120, 70, 20] {
        let mut args = json!({"query": "needle"});
        if let Some(before) = before { args["before"] = before; }
        let page = b.read("search_history", args).await;
        assert_eq!(page["found"].as_u64(), Some(left));
        seen.extend(lines(&page).into_iter().map(str::to_string));
        before = Some(page["before"].clone()).filter(|v| !v.is_null());
    }
    assert!(before.is_none());
    assert_eq!(seen, (0..120).rev().map(|i| format!("needle {i}")).collect::<Vec<_>>());
}

#[tokio::test]
async fn ac330_a_closed_session_is_named_by_its_conversation() {
    let b = Billing::new("find-closed");
    b.two();
    b.hears(SEVEN, "claude", THREE, "q", "human");
    b.lab.add(&b.lab.claude(THREE), &[prompt(500, "q", "refund again")]);
    b.put(&[SEAT], &[]);
    let all = b.read("search_history", json!({"query": "refund", "kinds": "answer"})).await;
    let name = all["rows"][0]["session"].as_str().unwrap();
    assert!(name.starts_with("c2 (closed 20"), "{name}");
    assert_eq!(b.read("get_history", json!({"session": "c2"})).await["turns"][0]["prompt"].as_str(), Some("refund again"));
}

fn hit(at: i64, id: &str) -> Hit {
    Hit { of: 0, id: id.into(), at, who: String::new(), kind: Kind::Answer, tool: String::new(), error: false, lines: id.into() }
}

#[test]
fn ac330_a_search_cut_short_says_what_it_did_not_read_and_where_to_go_on() {
    let names = ["%7".to_string(), "%8".into(), "%9".into(), "%10".into()];
    let mut all = Merged::default();
    let unread = |back_to, any_read| Unread { back_to, any_read };
    all.add(vec![(0, 0), (1, 0)], Ok(Found { hits: vec![hit(900, "a"), hit(300, "old")], count: 2, unread: [(0, unread(500, true)), (1, unread(400, false))].into(), ..Found::default() }));
    all.add(vec![(2, 0)], Ok(Found { refused: [(0, Refused::Gone)].into(), ..Found::default() }));
    all.add(vec![(3, 0)], Err("its host devbox does not answer".into()));
    assert_eq!(all.read, [(0, 0), (1, 0)]);
    let v = all.answer(&names, false);
    assert_eq!((lines(&v), v["before"].as_str(), v["found"].as_u64()), (vec!["a"], Some("501"), Some(2)), "{v}");
    let says = v["says"].to_string();
    for said in ["1 older matches held back", "Read in part: %7 back to 1970-01-01", "Not read: %8.", "No history for %9: its transcript is not there: its agent has written none yet, or removed it.", "No history for %10: its host devbox does not answer."] {
        assert!(says.contains(said), "{said}: {says}");
    }
}
