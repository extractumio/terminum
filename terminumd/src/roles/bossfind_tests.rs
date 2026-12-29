// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Commercial
//! A search over the project's sessions as one answer (terminum-boss.md AC-330).

use super::super::bossread::tests::{Billing, SEAT, SEVEN, THREE};
use super::*;
use crate::tasks::ops::sql;
use crate::transcript::place::Refused;
use crate::transcript::search::Unread;
use crate::transcript::tests::{prompt, says, NOON, ONE, TWO};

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
    b.lab.add(&b.lab.claude(ONE), &[prompt(70, "p3", "refund typed to the agent: in its transcript already")]);
    typed_in(&b, SEVEN, "api", NOON + 71_000, Some("claude"), "refund typed to the agent: in its transcript already");
    typed_in(&b, SEVEN, "api", NOON + 80_000, Some("claude"), "refund, a prompt no transcript holds");
    typed_in(&b, SEVEN, "api", NOON + 90_000, None, "make refund");
    typed_in(&b, SEVEN, "web", NOON + 91_000, None, "refund, as web's");
    typed_in(&b, "tmux:local:t:%8", "web", NOON + 92_000, None, "refund in another project");
    typed_in(&b, SEAT, "api", NOON + 93_000, Some("claude"), "refund, to the Boss");
    let all = b.read("search_history", json!({"query": "refund"})).await;
    assert_eq!((all["found"].as_u64(), lines(&all)), (Some(5), vec!["make refund", "refund, a prompt no transcript holds", "refund typed to the agent: in its transcript already", "Green now: the refund is counted once.", "exit 2\nrefund row lost\nrefund row lost"]), "{all}");
    assert_eq!((all["rows"][0]["session"].as_str(), all["rows"][0]["item"].as_str(), all["rows"][0]["kind"].as_str()), (Some("%7"), Some("m3"), Some("prompt")));
    assert!(all["rows"][2]["item"].as_str().unwrap().starts_with("c1@"), "one row of a prompt the transcript holds too: {all}");
    let whole = b.read("get_item", json!({"session": "%7", "item": "m3"})).await;
    assert_eq!(whole["text"].as_str(), Some("make refund"));
    for other in ["m4", "m5", "m99"] {
        assert_eq!(b.call("get_item", json!({"session": "%7", "item": other})).await.unwrap_err(), format!("{other} is not there, or is not of your project's sessions."));
    }
    assert_eq!(lines(&b.read("search_history", json!({"query": "refund", "kinds": "answer"})).await), ["Green now: the refund is counted once."]);
    assert_eq!(lines(&b.read("search_history", json!({"query": "/^make (test|refund)$/", "session": "%7"})).await), ["make refund"]);
    assert_eq!(b.read("search_history", json!({"query": "nowhere"})).await, json!({"found": "nothing"}));
    assert_eq!(b.read("search_history", json!({"query": "refund", "since": "2027-01-02"})).await, json!({"found": "nothing"}));
    // on from a row
    let before = format!("{} {}", NOON + 90_000, all["rows"][0]["item"].as_str().unwrap());
    assert_eq!(lines(&b.read("search_history", json!({"query": "refund", "before": before})).await).len(), 4);
    assert!(b.call("search_history", json!({"query": "/(/"})).await.unwrap_err().starts_with("Not a regular expression"));
    // it moved no cursor
    assert_eq!(b.read("get_history", json!({"session": "%7"})).await["turns"].as_array().unwrap().len(), 3);
}

#[tokio::test]
async fn ac330_what_a_named_session_has_no_transcript_of_is_said_and_its_typed_prompts_are_found_under_its_old_number() {
    let b = Billing::new("find-none");
    typed_in(&b, SEVEN, "api", crate::transcript::ask::now_ms(), None, "make refund");
    let one = b.read("search_history", json!({"query": "refund", "session": "%7"})).await;
    assert_eq!((lines(&one), one["says"][0].as_str()), (vec!["make refund"], Some("No history for %7: its agent reports no transcript.")));
    assert!(b.read("search_history", json!({"query": "refund"})).await["says"].is_null(), "a shell of the project's is no news");
    // its tmux server made again gives it another number
    b.app.tasks.with(|tx| {
        tx.execute("UPDATE session_stays SET ended_at = ?1 WHERE pane_key = ?2", (crate::transcript::ask::now_ms() + 1, SEVEN)).map_err(sql)?;
        tx.execute("INSERT INTO session_stays (life, project, pane_key, began_at) SELECT id, 'api', 'tmux:local:t:%17', ?1 FROM session_lives WHERE pane_key = ?2", (crate::transcript::ask::now_ms() + 1, SEVEN)).map_err(sql)?;
        tx.execute("UPDATE session_lives SET pane_key = 'tmux:local:t:%17' WHERE pane_key = ?1", [SEVEN]).map(drop).map_err(sql)
    }).unwrap();
    let moved = b.read("search_history", json!({"query": "refund", "session": "%17"})).await;
    assert_eq!((lines(&moved), moved["rows"][0]["session"].as_str()), (vec!["make refund"], Some("%17")));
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
    // each row by its own conversation, which finds it again
    let all = b.read("search_history", json!({"query": "refund", "kinds": "answer prompt"})).await;
    let rows: Vec<_> = all["rows"].as_array().unwrap().iter().map(|r| (r["session"].as_str().unwrap(), r["lines"].as_str().unwrap())).collect();
    assert_eq!(rows, [("c2", "refund again"), ("c1", "Green now: the refund is counted once.")], "{all}");
    assert!(all["rows"][0]["closed"].as_str().unwrap().starts_with("20"), "{all}");
    for row in all["rows"].as_array().unwrap() {
        assert_eq!(b.read("get_item", json!({"session": row["session"], "item": row["item"]})).await["text"], row["lines"]);
    }
}

fn hit(at: i64, id: &str) -> Hit {
    Hit { of: 0, id: id.into(), at, who: String::new(), kind: Kind::Answer, tool: String::new(), error: false, lines: id.into() }
}

fn named(pane: &str, talks: &[i64]) -> Named {
    Named { pane: pane.into(), closed: None, talks: talks.to_vec() }
}

#[test]
fn ac330_a_search_cut_short_says_what_it_did_not_read_and_where_to_go_on() {
    let names = [named("%7", &[1, 5]), named("%8", &[2]), named("%9", &[3]), named("%10", &[4]), named("%11", &[6])];
    let mut all = Merged::default();
    let unread = |back_to, read| Unread { back_to, read };
    // %7's second conversation was read whole
    all.add(&vec![(0, 0), (0, 1), (1, 0)], Ok(Found { hits: vec![hit(900, "a"), hit(300, "old")], count: 2, unread: [(0, unread(500, Some(450))), (2, unread(400, None))].into(), ..Found::default() }));
    all.add(&vec![(2, 0)], Ok(Found { refused: [(0, Refused::Gone)].into(), ..Found::default() }));
    all.add(&vec![(3, 0), (4, 0)], Err("its host devbox does not answer".into()));
    // a host's own mistake: no such place was asked for
    all.add(&vec![(2, 0)], Ok(Found { hits: vec![Hit { of: 7, ..hit(950, "x") }], unread: [(9, unread(999, None))].into(), ..Found::default() }));
    let v = all.answer(&names, None, Vec::new());
    assert_eq!((lines(&v), v["before"].as_str(), v["found"].as_u64()), (vec!["a"], Some("501"), Some(2)), "{v}");
    let says = v["says"].to_string();
    for said in ["1 older matches held back", "Read in part: %7 (c1) back to 1970-01-01", "Not read: %8.", "No history for %9: its transcript is not there: its agent has written none yet, or removed it.", "No history for %10, %11: its host devbox does not answer."] {
        assert!(says.contains(said), "{said}: {says}");
    }
}

#[test]
fn ac330_a_search_goes_on_though_one_moment_holds_more_than_a_call_reads() {
    let names = [named("%7", &[1])];
    let answer = |before: (i64, &str), back_to, read| {
        let mut all = Merged::default();
        all.add(&vec![(0, 0)], Ok(Found { hits: vec![hit(9000, "a")], count: 1, unread: [(0, Unread { back_to, read })].into(), ..Found::default() }));
        let v = all.answer(&names, Some(&(before.0, before.1.to_string())), Vec::new());
        (v["before"].as_str().unwrap().parse::<i64>().unwrap(), lines(&v).len(), v["says"].to_string().contains("rows may be missing there"))
    };
    // lines may be written up to 5 s late: what was read down to 8000 bounds the unread at 13000, where the call began
    assert_eq!(answer((10_001, ""), 13_000, Some(8000)), (8001, 1, true));
    assert_eq!(answer((10_001, ""), 13_000, Some(10_000)), (10_000, 0, true), "all of one moment: past it, never the same again");
    assert_eq!(answer((9000, "c1@1"), 9000, None), (9000, 1, true), "what is left of that moment, then past it");
    assert_eq!(answer((10_001, ""), 8500, Some(3500)), (8501, 1, false));
}

#[test]
fn ac330_a_typed_prompt_is_the_transcripts_own_only_where_that_holds_it() {
    let mut all = Merged { prompts: vec![(0, 1000), (1, 1000)], ..Merged::default() };
    let typed = |of, at, id: &str| Hit { of, ..hit(at, id) };
    all.typed(vec![(typed(0, 3000, "m1"), true), (typed(0, 3001, "m2"), true), (typed(1, 7000, "m3"), true), (typed(1, 1000, "m4"), false)]);
    assert_eq!(all.hits.iter().map(|h| h.id.as_str()).collect::<Vec<_>>(), ["m2", "m3", "m4"], "one for one, near in time, never a shell's");
}
