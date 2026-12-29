// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Commercial
//! Where a reading of a transcript ends and the next begins (terminum-boss.md AC-330): nothing lost, nothing for ever, when a
//! file is met half written, is longer than a call reads, or has more to say of turns read before.

use std::time::Duration;

use serde_json::json;

use super::ask::{Answer, Ask, Reading, Request};
use super::lines::{self, Budget};
use super::rows::Which;
use super::tests::{after, budget, calls, last_words, prompt, result, rows, says, side, turns, two_turns, Lab, NOON, ONE, TWO};
use super::turns::{Conversation, Since, Source, Turns};

fn within(source: &Source, bytes: u64, since: &Since, most: usize, running: Option<&str>) -> Turns {
    let budget = Budget::new(bytes, Duration::from_secs(60));
    Conversation::open(source, &budget).unwrap().turns(since, most, running).unwrap()
}

/// The same page once more, as `from: "last"` asks for it.
fn last(since: &Since, t: &Turns) -> Since {
    Since { until: t.until.clone(), ..since.clone() }
}

fn owns(t: &Turns) -> Vec<&str> {
    t.turns.iter().take(t.given).map(|t| t.own.as_str()).collect()
}

#[test]
fn ac330_a_long_turn_at_work_is_given_and_never_passed() {
    let lab = Lab::new("long-running");
    lab.add(&lab.claude(ONE), &[prompt(1, "p1", "Go")]);
    lab.add(&lab.claude(ONE), &(2..60).map(|i| says(i, &"word ".repeat(100), "tool_use")).collect::<Vec<_>>());
    let source = lab.source("claude", ONE);
    let t = within(&source, 8000, &Since::default(), 50, Some("p1"));
    assert_eq!((owns(&t), t.turns[0].ended, t.places[""], t.turn.is_none()), (vec!["p1"], false, 0, true));
    assert!(!t.partial, "another call would read the same");
    // ended, what one call reads of it is given, and the rest is added to it, call by call
    let (mut since, mut items, mut n) = (Since { again: true, ..Since::default() }, 0, 0);
    loop {
        let t = within(&source, 8000, &since, 50, None);
        items += t.turns.iter().take(t.given).map(|t| t.items).sum::<u32>() + t.again.iter().take(t.again_given).map(|t| t.added).sum::<u32>();
        assert!(t.again.iter().all(|t| t.own == "p1" && t.byte == 0 && !t.unplaced), "{:?}", t.again);
        since = after(&t);
        n += 1;
        if !t.partial || n > 50 { break }
    }
    assert!(n > 2 && n < 50, "{n}");
    assert_eq!(items, 59);
}

#[test]
fn ac330_a_line_longer_than_what_is_read_is_passed_in_as_many_calls_as_it_takes() {
    let lab = Lab::new("long-line");
    let path = lab.claude(ONE);
    lab.add(&path, &[prompt(1, "p1", "Go"), says(2, "Done.", "end_turn"), calls(3, "t", "Write", json!({"content": "x".repeat(40 << 20)})), prompt(9, "p2", "On"), says(10, "Yes.", "end_turn")]);
    let source = lab.source("claude", ONE);
    let (mut since, mut seen, mut n) = (Since { again: true, ..Since::default() }, Vec::new(), 0);
    let most = (lines::LINE_MOST + (1 << 20)) as u64;
    while n < 10 {
        let t = within(&source, most, &since, 50, None);
        seen.extend(owns(&t).into_iter().map(str::to_string));
        since = after(&t);
        n += 1;
        if !t.partial { break }
    }
    assert_eq!((seen, n > 2 && n < 10), (vec!["p1".to_string(), "p2".into()], true), "{n}");
    // backwards too, as a search reads
    let file = std::fs::File::open(&path).unwrap();
    let (mut end, mut n) = (file.metadata().unwrap().len(), 0);
    while end > 0 && n < 100 {
        let small = Budget::new(most * 2, Duration::from_secs(60));
        let from = lines::before(&file, end, lines::PART, &small).unwrap();
        assert!(from < end && !small.spent());
        (end, n) = (from, n + 1);
    }
    assert!(n < 10, "{n}");
}

#[test]
fn ac330_a_late_addition_is_given_whatever_the_call_had_read_before_it() {
    let lab = Lab::new("late");
    let (path, sub) = (lab.claude(ONE), lab.claude(ONE).with_extension("").join("subagents/agent-a1b2.jsonl"));
    for i in 0..30 {
        lab.add(&path, &[prompt(i * 10, &format!("p{i}"), &format!("Go {i}")), says(i * 10 + 5, &"word ".repeat(200), "end_turn")]);
    }
    lab.add(&sub, &side(vec![prompt(1, "p0", "Look"), calls(2, "s", "Read", json!({}))]));
    let source = lab.source("claude", ONE);
    let read = after(&turns(&source, &Since::default(), None));
    lab.add(&sub, &side(vec![result(400, "p0", "s", "none", true)]));
    lab.add(&path, &[prompt(500, "p30", "New"), says(501, "Yes.", "end_turn")]);
    // however little is left, it comes once: with its turn's beginning, or saying that was not found
    for bytes in [1200, 3000, 6000, 200 << 20] {
        let (mut since, mut added, mut new, mut n) = (read.clone(), Vec::new(), Vec::new(), 0);
        loop {
            let t = within(&source, bytes, &since, 50, None);
            added.extend(t.again.iter().take(t.again_given).map(|t| (t.own.clone(), t.added, t.errors, t.unplaced)));
            new.extend(owns(&t).into_iter().map(str::to_string));
            since = after(&t);
            n += 1;
            if !t.partial && t.again_given == t.again.len() || n > 20 { break }
        }
        assert_eq!((new, n < 20), (vec!["p30".to_string()], true), "{bytes}");
        assert_eq!(added.iter().map(|a| (a.0.as_str(), a.1, a.2)).collect::<Vec<_>>(), [("p0", 1, 1)], "{bytes}");
        assert!(bytes < 200 << 20 || !added[0].3);
    }
}

#[test]
fn ac330_a_page_holds_additions_and_new_turns_together_and_leaves_the_rest_for_the_next() {
    let lab = Lab::new("page-added");
    let (path, sub) = (lab.claude(ONE), lab.claude(ONE).with_extension("").join("subagents/agent-a1b2.jsonl"));
    for i in 0..5 {
        lab.add(&path, &[prompt(i * 10, &format!("p{i}"), "Go"), says(i * 10 + 5, "Done", "end_turn")]);
    }
    let source = lab.source("claude", ONE);
    let mut since = after(&turns(&source, &Since::default(), None));
    for i in 0..5 {
        lab.add(&sub, &side(vec![prompt(100 + i, &format!("p{i}"), "Look"), calls(100 + i, "s", "Read", json!({}))]));
    }
    lab.add(&path, &[prompt(200, "p5", "New"), says(201, "Yes.", "end_turn")]);
    let budget = budget();
    let counted = Conversation::open(&source, &budget).unwrap().turns(&since, 0, None).unwrap();
    assert_eq!((counted.again.len(), counted.again_given, counted.turns.len(), counted.given), (5, 0, 1, 0), "get_session counts and moves nothing");
    assert_eq!((counted.places[""], counted.places["a1b2"], counted.turn.as_ref()), (since.places[""], 0, since.turn.as_ref()));
    let (mut seen, mut pages) = (Vec::new(), Vec::new());
    for _ in 0..4 {
        let t = Conversation::open(&source, &budget).unwrap().turns(&since, 2, None).unwrap();
        let page: Vec<String> = t.again.iter().take(t.again_given).map(|t| format!("{}+{}", t.own, t.added)).chain(owns(&t).into_iter().map(str::to_string)).collect();
        let again = Conversation::open(&source, &budget).unwrap().turns(&last(&since, &t), 2, None).unwrap();
        assert_eq!(again.again.iter().take(again.again_given).map(|t| t.own.as_str()).chain(owns(&again)).count(), page.len(), "the same page once more");
        pages.push(page.len());
        seen.extend(page);
        since = after(&t);
    }
    assert_eq!((pages, seen.join(" ").as_str()), (vec![2, 2, 2, 0], "p0+2 p1+2 p2+2 p3+2 p4+2 p5"));
}

#[test]
fn ac330_the_page_given_last_is_the_same_once_more_a_running_turn_and_its_subagents_with_it() {
    let lab = Lab::new("page-last");
    let source = two_turns(&lab);
    let sub = lab.claude(ONE).with_extension("").join("subagents/agent-a1b2.jsonl");
    lab.add(&lab.claude(ONE), &[prompt(120, "p3", "Now the docs"), calls(121, "t", "Bash", json!({"command": "ls"}))]);
    lab.add(&sub, &side(vec![prompt(122, "p3", "Look"), calls(123, "s", "Read", json!({}))]));
    let since = Since { again: true, ..Since::default() };
    let t = turns(&source, &since, Some("p3"));
    assert_eq!((owns(&t), t.turns[2].ended, t.turns[2].calls), (vec!["p1", "p2", "p3"], false, 2));
    lab.add(&lab.claude(ONE), &[says(130, "Written.", "end_turn"), prompt(200, "p4", "Thanks")]);
    lab.add(&sub, &side(vec![result(124, "p3", "s", "x", false), calls(125, "s2", "Read", json!({}))]));
    let again = turns(&source, &last(&since, &t), None);
    assert_eq!((owns(&again), again.turns[2].calls, again.again.len()), (vec!["p1", "p2", "p3"], 2, 0), "and nothing after it");
    // the cursor stopped before it: it comes whole once it ended
    let next = turns(&source, &after(&t), None);
    assert_eq!((owns(&next), next.turns[0].calls, next.again.len()), (vec!["p3", "p4"], 3, 0));
}

#[test]
fn ac330_last_words_that_came_after_the_cursor_are_the_last() {
    let lab = Lab::new("late-words");
    lab.add(&lab.claude(ONE), &[prompt(1, "p1", "Go"), says(2, "I look.", "tool_use")]);
    let source = lab.source("claude", ONE);
    let first = turns(&source, &Since::default(), None);
    assert_eq!(last_words(&source, &Since::default()).0, "I look.");
    lab.add(&lab.claude(ONE), &[says(3, "Found it.", "end_turn")]);
    let t = turns(&source, &after(&first), None);
    assert_eq!((t.again[0].added, t.again[0].words.as_str()), (1, "Found it."));
    for since in [after(&first), after(&t)] {
        assert_eq!(last_words(&source, &since), ("Found it.".to_string(), NOON + 3000));
    }
}

#[test]
fn ac330_a_turns_rows_go_on_past_what_one_call_reads() {
    let lab = Lab::new("rows-long");
    lab.add(&lab.claude(ONE), &[prompt(0, "p1", "Go")]);
    lab.add(&lab.claude(ONE), &(1..3000).map(|i| says(i, &format!("{i} {}", "word ".repeat(400)), "tool_use")).collect::<Vec<_>>());
    lab.add(&lab.claude(ONE), &[prompt(4000, "p2", "Another")]);
    lab.add(&lab.claude(ONE).with_extension("").join("subagents/agent-a1b2.jsonl"), &side(vec![prompt(5, "p1", "Look")]));
    let source = lab.source("claude", ONE);
    let read = |which: &Which, most: usize| {
        let budget = Budget::new(4 << 20, Duration::from_secs(60));
        Conversation::open(&source, &budget).unwrap().rows(which, most).unwrap().unwrap()
    };
    let (mut which, mut seen, mut calls) = (Which::default(), Vec::new(), 0);
    loop {
        let r = read(&which, 1000);
        seen.extend(r.rows.iter().filter(|r| r.who.is_empty()).map(|r| r.at));
        calls += 1;
        let Some(next) = r.next.filter(|_| calls < 20) else { break };
        which.after = Some(next);
    }
    assert_eq!((seen.len(), calls > 2 && calls < 20), (3000, true), "{calls}");
    assert!(seen.windows(2).all(|w| w[0] < w[1]), "each once, as time goes");
    // rows of a kind the first call does not reach
    assert!(read(&Which { kinds: vec![super::Kind::Compaction], ..Which::default() }, 100).next.is_some());
    // a subagent's alone reads none of the main agent's lines
    let one = read(&Which { agent: Some("a1b2".into()), ..Which::default() }, 100);
    assert_eq!((one.rows.len(), one.partial, one.next), (1, false, None));
    assert_eq!(rows(&source, &Which { agent: Some("nobody".into()), ..Which::default() }).rows.len(), 0);
}

#[test]
fn ac330_subagents_of_one_name_are_as_many_as_they_were() {
    let lab = Lab::new("same-name");
    let source = two_turns(&lab);
    let sub = |id: &str| lab.claude(ONE).with_extension("").join(format!("subagents/agent-{id}.jsonl"));
    for id in ["a1b2", "c3d4"] {
        lab.raw(&sub(id).with_extension("meta.json"), r#"{"agentType": "Explore", "description": "Look"}"#);
        lab.add(&sub(id), &side(vec![prompt(3, "p1", "Look around")]));
    }
    let names: Vec<_> = turns(&source, &Since::default(), None).turns[0].subagents.clone().into_iter().collect();
    assert_eq!(names, [("a1b2".to_string(), "Look".to_string()), ("c3d4".into(), "Look".into())]);
}

#[test]
fn ac330_a_subagents_file_shorter_than_it_was_read_is_read_from_its_start() {
    let lab = Lab::new("sub-shrunk");
    let source = two_turns(&lab);
    let sub = lab.claude(ONE).with_extension("").join("subagents/agent-a1b2.jsonl");
    lab.add(&sub, &side((0..20).map(|i| calls(3, &format!("s{i}"), "Read", json!({}))).collect()));
    let since = after(&turns(&source, &Since::default(), None));
    std::fs::remove_file(&sub).unwrap();
    lab.add(&sub, &side(vec![result(70, "p1", "s", "anew", true)]));
    let t = turns(&source, &since, None);
    assert_eq!(t.again.iter().map(|t| (t.own.as_str(), t.added, t.errors)).collect::<Vec<_>>(), [("p1", 1, 1)]);
    assert_eq!(t.places["a1b2"], std::fs::metadata(&sub).unwrap().len());
    // emptied, and written again to the length it had
    let was = std::fs::read(&sub).unwrap();
    std::fs::write(&sub, "").unwrap();
    let t = turns(&source, &after(&t), None);
    assert_eq!((t.again.len(), t.places.get("a1b2").copied().unwrap_or(0)), (0, 0));
    std::fs::write(&sub, was).unwrap();
    assert_eq!(turns(&source, &after(&t), None).again.len(), 1);
}

#[test]
fn ac330_a_subagent_begun_before_the_session_was_the_projects_shows_no_name_of_then() {
    let lab = Lab::new("sub-foreign");
    let all = two_turns(&lab);
    let sub = lab.claude(ONE).with_extension("").join("subagents/agent-a1b2.jsonl");
    lab.raw(&sub.with_extension("meta.json"), r#"{"agentType": "Explore", "description": "Web's payroll"}"#);
    lab.add(&sub, &side(vec![prompt(3, "p1", "Look"), prompt(62, "p2", "Once more"), result(63, "p2", "s", "anew", false)]));
    let names = |source: &Source| turns(source, &Since::default(), None).turns.last().unwrap().subagents.values().cloned().collect::<Vec<_>>();
    assert_eq!(names(&all), ["Web's payroll"]);
    let ours = Source { spans: vec![(NOON + 30_000, i64::MAX)], ..all };
    assert_eq!(names(&ours), ["a1b2"]);
    let second = turns(&ours, &Since::default(), None).turns[0].byte;
    assert!(rows(&ours, &Which { turn: second, ..Which::default() }).rows.iter().all(|r| ["", "a1b2"].contains(&r.who.as_str())));
}

#[test]
fn ac330_last_words_are_said_only_where_all_after_them_was_read() {
    let lab = Lab::new("words-cut");
    lab.add(&lab.claude(ONE), &[prompt(1, "p1", "Go"), says(2, "Not the last.", "tool_use")]);
    lab.add(&lab.claude(ONE), &(3..200).map(|i| result(i, "p1", "t", &"word ".repeat(2000), false)).collect::<Vec<_>>());
    lab.add(&lab.claude(ONE), &[says(300, "The last.", "end_turn")]);
    let source = lab.source("claude", ONE);
    let since = after(&turns(&source, &Since::default(), None));
    assert_eq!(last_words(&source, &since).0, "The last.");
    assert_eq!(within(&source, 1 << 20, &since, 0, None).words, "");
}

#[test]
fn ac330_rows_go_on_after_an_item_of_their_own_turn_alone() {
    let lab = Lab::new("rows-other");
    let source = two_turns(&lab);
    let all = turns(&source, &Since::default(), None);
    let first = rows(&source, &Which { turn: all.turns[0].byte, ..Which::default() }).rows;
    let budget = super::tests::budget();
    let of = Which { turn: all.turns[1].byte, after: Some(first[0].place.clone()), ..Which::default() };
    assert!(Conversation::open(&source, &budget).unwrap().rows(&of, 100).unwrap().is_none());
}

#[test]
fn ac330_turns_from_a_time_on_are_found_in_a_transcript_longer_than_a_call_reads() {
    let lab = Lab::new("from-long");
    for i in 0..400 {
        lab.add(&lab.claude(ONE), &[prompt(i * 20, &format!("p{i}"), "Go"), says(i * 20 + 5, &"word ".repeat(2000), "end_turn")]);
    }
    let since = Since { from: NOON + 397 * 20_000, ..Since::default() };
    let t = within(&lab.source("claude", ONE), 1 << 20, &since, 50, None);
    assert_eq!((owns(&t), t.partial), (vec!["p397", "p398", "p399"], false));
    // to the very second a turn began, the one before it is none of them
    let t = within(&lab.source("claude", ONE), 1 << 20, &Since { from: NOON + 399 * 20_000 + 1, ..Since::default() }, 50, None);
    assert_eq!((owns(&t), t.partial), (vec![], false));
}

#[test]
fn ac330_a_conversation_another_one_left_nothing_to_read_with_says_so() {
    let lab = Lab::new("starved");
    lab.add(&lab.claude(ONE), &[prompt(1, "p1", "Go")]);
    lab.add(&lab.claude(ONE), &(2..60).map(|i| says(i, &"word ".repeat(100), "tool_use")).collect::<Vec<_>>());
    lab.add(&lab.claude(TWO), &[prompt(100, "q1", "And this"), says(101, "Done.", "end_turn")]);
    let read = |id: &str| Reading { source: lab.source("claude", id), ..Reading::default() };
    let request = Request { bytes: 8000, ..Request::new(Ask::Turns(vec![read(ONE), read(TWO)], 50)) };
    let Answer::Turns(all) = request.answer() else { panic!() };
    let second = all[1].as_ref().unwrap();
    assert!(second.turns.is_empty() && second.partial, "{second:?}");
}

#[test]
fn ac330_rows_after_a_subagents_late_item_stay_its_turns() {
    let lab = Lab::new("rows-after");
    let source = two_turns(&lab);
    let sub = lab.claude(ONE).with_extension("").join("subagents/agent-a1b2.jsonl");
    // its last item is newer than the turn's own, and than the next turn's beginning
    lab.add(&sub, &side(vec![prompt(3, "p1", "Look around"), calls(4, "s1", "Read", json!({})), result(70, "p1", "s1", "none", true)]));
    let turn = turns(&source, &Since::default(), None).turns[0].byte;
    let all = rows(&source, &Which { turn, ..Which::default() });
    let ids = |r: &super::rows::Rows| r.rows.iter().map(|r| r.place.id(7)).collect::<Vec<_>>();
    assert_eq!((all.rows.len(), all.rows.last().unwrap().who.is_empty()), (8, false));
    for (i, row) in all.rows.iter().enumerate() {
        let rest = rows(&source, &Which { turn, after: Some(row.place.clone()), ..Which::default() });
        assert_eq!(ids(&rest), ids(&all)[i + 1..], "after row {i}");
    }
}
