// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Commercial
//! A search over the project's sessions as one answer (terminum-boss.md AC-330).

use super::super::bossread::tests::{Billing, SEAT, SEVEN, THREE};
use super::*;
use crate::files::Refused;
use crate::transcript::turns::Source;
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
    typed_in(&b, SEVEN, "api", crate::inputs::now_ms(), None, "make refund");
    let one = b.read("search_history", json!({"query": "refund", "session": "%7"})).await;
    assert_eq!((lines(&one), one["says"][0].as_str()), (vec!["make refund"], Some("No history for %7: its agent reports no transcript.")));
    assert!(b.read("search_history", json!({"query": "refund"})).await["says"].is_null(), "a shell of the project's is no news");
    // its tmux server made again gives it another number
    b.app.tasks.with(|tx| {
        tx.execute("UPDATE session_stays SET ended_at = ?1 WHERE pane_key = ?2", (crate::inputs::now_ms() + 1, SEVEN)).map_err(sql)?;
        tx.execute("INSERT INTO session_stays (life, project, pane_key, began_at) SELECT id, 'api', 'tmux:local:t:%17', ?1 FROM session_lives WHERE pane_key = ?2", (crate::inputs::now_ms() + 1, SEVEN)).map_err(sql)?;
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

fn named(pane: &str, talks: &[i64]) -> Asked {
    let talks = talks.iter().map(|n| Source { number: *n, spans: vec![(0, i64::MAX)], ..Source::default() }).collect();
    Asked { name: pane.into(), session: Session { open: true, talks, ..Session::default() }, seat: false }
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
    let v = all.answer(&names, None);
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
        let v = all.answer(&names, Some(&(before.0, before.1.to_string())));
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
    let mut all = Merged { prompts: vec![(0, 1000, "go".into()), (1, 1000, "go".into())], ..Merged::default() };
    let typed = |of, at, id: &str| Hit { of, ..hit(at, id) };
    let go = || Some("go".to_string());
    all.typed(vec![(typed(0, 3000, "m1"), go()), (typed(0, 3001, "m2"), go()), (typed(1, 7000, "m3"), go()), (typed(1, 1000, "m4"), None), (typed(1, 1000, "m5"), Some("going".into()))]);
    assert_eq!(all.hits.iter().map(|h| h.id.as_str()).collect::<Vec<_>>(), ["m2", "m3", "m4", "m5"], "one for one, near in time, of the same words, never a shell's");
}

#[tokio::test]
async fn ac330_two_prompts_a_moment_apart_are_two() {
    let b = Billing::new("find-near");
    b.hears(SEVEN, "claude", ONE, "p1", "human");
    b.lab.add(&b.lab.claude(ONE), &[prompt(70, "p1", "refund\n  EUR")]);
    typed_in(&b, SEVEN, "api", NOON + 70_000, Some("claude"), "refund EUR");
    typed_in(&b, SEVEN, "api", NOON + 71_000, Some("claude"), "refund USD");
    typed_in(&b, SEVEN, "api", NOON + 70_500, Some("claude"), "refundEUR");
    let all = b.read("search_history", json!({"query": "refund"})).await;
    assert_eq!((all["found"].as_u64(), lines(&all)), (Some(3), vec!["refund USD", "refundEUR", "refund\n  EUR"]), "{all}");
}

#[tokio::test]
async fn ac330_a_search_over_the_project_leaves_out_the_seats_panes_of_before() {
    let b = Billing::new("find-seat");
    b.two();
    b.hears(SEAT, "claude", TWO, "s1", "dispatcher");
    b.app.tasks.with(|tx| crate::boss::seat::heard(tx, SEAT, TWO, NOON / 1000)).unwrap();
    b.lab.add(&b.lab.claude(TWO), &[prompt(300, "s1", "refund, said to the Boss")]);
    typed_in(&b, SEAT, "api", NOON + 300_000, Some("claude"), "refund, said to the Boss");
    // the seat's pane closed, and started anew under another number
    b.put(&["tmux:local:t:%11", SEVEN], &[]);
    b.app.tasks.with(|tx| tx.execute("UPDATE boss_seats SET pane_key = 'tmux:local:t:%11'", []).map(drop).map_err(sql)).unwrap();
    let rows = super::snapshot(&b.app, |tx| super::searched(tx, "api", &json!({}))).await.unwrap();
    assert_eq!(rows.iter().map(|a| a.name.as_str()).collect::<Vec<_>>(), ["%7"]);
    // the chapter over, its conversation goes on in a session of the project's, and that pane has a shell
    b.put(&["tmux:local:t:%11", SEVEN, SEAT], &[]);
    b.app.tasks.with(|tx| tx.execute("UPDATE boss_chapters SET ended_at = ?1", [NOON / 1000 + 400]).map(drop).map_err(sql)).unwrap();
    let rows = super::snapshot(&b.app, |tx| super::searched(tx, "api", &json!({}))).await.unwrap();
    let from: Vec<_> = rows.iter().map(|a| (a.name.as_str(), a.session.stays[0].from, a.session.talks[0].spans[0].0)).collect();
    assert_eq!(from, [("%9", NOON + 400_999, NOON + 400_999), ("%7", 0, 0)], "what it did there from the chapter's end on");
}

#[tokio::test]
async fn ac330_a_session_whose_conversation_the_seat_took_up_is_searched_as_before() {
    let b = Billing::new("find-taken");
    b.two();
    let second = now_ms() / 1000;
    let h = lives::Heard { key: SEAT.into(), agent: "claude".into(), session: ONE.into(), path: b.lab.claude(ONE).display().to_string(), began: lives::Began::Before, turn: None, end: None, at: second * 1000 + 500 };
    b.app.tasks.with(|tx| { lives::heard(tx, &h)?; crate::boss::seat::heard(tx, SEAT, ONE, second).map(drop) }).unwrap();
    let rows = super::snapshot(&b.app, |tx| super::searched(tx, "api", &json!({}))).await.unwrap();
    assert_eq!(rows.iter().map(|a| (a.name.as_str(), a.session.talks[0].spans.clone())).collect::<Vec<_>>(), [("%7", vec![(0, second * 1000 + 500)])]);
}

/// A search's own words for a prompt: whatever is between them, and no word taken for a part of another.
#[test]
fn ac330_two_long_prompts_are_one_by_their_words_alone() {
    let gap = " ".repeat(5000);
    assert_eq!(head(&format!("refund{gap}EUR\n")), head("refund EUR"));
    assert_ne!(head(&format!("refund{gap}EUR")), head(&format!("refund{gap}USD")));
    assert_eq!(head(&"é ".repeat(300)), head(&"é ".repeat(400)));
}

#[test]
fn ac330_a_search_past_a_full_moment_passes_over_nothing_of_another_conversation() {
    let names = [named("%7", &[1]), named("%8", &[2])];
    let mut all = Merged::default();
    let unread = |back_to, read| Unread { back_to, read };
    // the first holds more of one moment than a call reads; the second, on another machine, was read down to 9500
    all.add(&vec![(0, 0)], Ok(Found { hits: vec![hit(9900, "a"), hit(9400, "b")], count: 2, unread: [(0, unread(13_000, Some(2000)))].into(), ..Found::default() }));
    all.add(&vec![(1, 0)], Ok(Found { unread: [(0, unread(9500, Some(9400)))].into(), ..Found::default() }));
    let v = all.answer(&names, Some(&(10_001, String::new())));
    assert_eq!((v["before"].as_str(), lines(&v)), (Some("9501"), vec!["a"]), "{v}");
}

/// Neither a row nor the count of rows of a session that is another project's by the time a search ends.
#[tokio::test]
async fn ac330_a_search_of_a_session_that_moved_meanwhile_is_refused_whole() {
    let b = Billing::new("find-moved");
    b.two();
    let was = || super::snapshot(&b.app, |tx| super::searched(tx, "api", &json!({})));
    let before = was().await.unwrap();
    assert!(super::unmoved(&b.app, "api", &json!({}), before.clone()).await.is_ok());
    // its conversation goes on in web's pane, by a hook the store has not taken yet
    b.app.boss.talks.lock().push(lives::Heard { key: "tmux:local:t:%8".into(), agent: "claude".into(), session: ONE.into(), path: b.lab.claude(ONE).display().to_string(), began: lives::Began::Before, turn: None, end: None, at: now_ms() });
    assert_eq!(super::unmoved(&b.app, "api", &json!({}), before).await.err().unwrap(), "%7 moved, closed or went on in another pane while it was read: ask again.");
    let before = was().await.unwrap();
    b.put(&[SEAT], &["tmux:local:t:%8", SEVEN]);
    assert!(super::unmoved(&b.app, "api", &json!({}), before).await.err().unwrap().starts_with("%7 moved"));
}

#[test]
fn ac330_a_search_goes_on_from_a_place_it_gave_or_a_time_and_nothing_else() {
    let of = |s: &str| before(&json!({"before": s}));
    assert_eq!(of("1798545600000 c1@5").unwrap(), Some((NOON, "c1@5".into())));
    assert_eq!(of("1798545600000").unwrap(), Some((NOON, String::new())));
    assert!(of("2h").unwrap().unwrap().0 > NOON - 100 * 86_400_000);
    for bad in ["0 c1@5", "-5 c1@5", "9223372036854775807 c1@5", "-9223372036854775808", "soon", "1798545600000000"] {
        assert!(of(bad).unwrap_err().starts_with("before: how long ago"), "{bad}");
    }
}
