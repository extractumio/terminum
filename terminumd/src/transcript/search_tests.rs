// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Commercial
//! terminum-boss.md AC-330 "a search with no model", against transcripts written here.

use std::time::Duration;

use serde_json::json;

use super::lines::Budget;
use super::matcher::{near, Matcher};
use super::search::{search, Found, Query};
use super::tests::{budget, calls, prompt, result, says, Lab, NOON, ONE, TWO};
use super::turns::Source;
use super::Kind;

fn query(q: &str) -> Query {
    Query { query: q.into(), most: 50, ..Query::default() }
}

fn found(sources: &[Source], q: &Query) -> Found {
    search(sources, q, &budget()).unwrap()
}

fn pair(lab: &Lab) -> Vec<Source> {
    lab.add(&lab.claude(ONE), &[
        prompt(1, "p1", "Why does the refund\nfail for EUR?\nLook at the ledger"),
        calls(2, "t1", "Grep", json!({"pattern": "refund"})),
        result(3, "p1", "t1", "src/a.rs: fn refund()", false),
        says(9, "The Refund rounds twice.", "end_turn"),
    ]);
    lab.add(&lab.claude(TWO), &[prompt(5, "q1", "Write the refund's docs"), says(6, "Done.", "end_turn")]);
    vec![lab.source("claude", ONE), Source { number: 8, ..lab.source("claude", TWO) }]
}

#[test]
fn ac330_a_search_answers_newest_first_the_line_with_one_around_it() {
    let lab = Lab::new("search");
    let sources = pair(&lab);
    let f = found(&sources, &query("refund"));
    assert_eq!((f.count, f.unread.len(), f.refused.len()), (5, 0, 0));
    assert_eq!(f.hits.iter().map(|h| (h.at - NOON) / 1000).collect::<Vec<_>>(), [9, 5, 3, 2, 1]);
    assert!(f.hits[0].id.starts_with("c7@") && f.hits[1].id.starts_with("c8@"));
    assert_eq!(f.hits[4].lines, "Why does the refund\nfail for EUR?");
    assert_eq!(f.hits[2].tool, "Grep");
    let only = |q: Query| found(&sources, &q).hits.iter().map(|h| (h.at - NOON) / 1000).collect::<Vec<_>>();
    assert_eq!(only(Query { kinds: vec![Kind::Prompt], ..query("refund") }), [5, 1]);
    assert_eq!(only(Query { since: NOON + 3000, ..query("refund") }), [9, 5, 3]);
    assert_eq!(only(query("ledger EUR")), [1], "every word, in any order");
    assert_eq!(only(query("/fn [a-z]+\\(/")), [3]);
    assert_eq!(only(query("/Refund/")), [9], "an expression minds case");
    assert!(search(&sources, &query("/(/"), &budget()).unwrap_err().starts_with("Not a regular expression"));
    assert!(search(&sources, &query(" "), &budget()).is_err());
}

#[test]
fn ac330_a_search_shows_only_the_projects_time_and_no_secret() {
    let lab = Lab::new("search-secret");
    let mut sources = pair(&lab);
    sources[0].spans = vec![(NOON + 3000, NOON + 9000)];
    assert_eq!(found(&sources, &query("refund")).hits.iter().map(|h| (h.at - NOON) / 1000).collect::<Vec<_>>(), [5, 3]);
    lab.add(&lab.claude(TWO), &[prompt(20, "q2", "export API_TOKEN=hunter2 then go")]);
    assert_eq!(found(&sources, &query("hunter2")).count, 0, "what is hidden is not found");
    assert_eq!(found(&sources, &query("api_token")).hits[0].lines, "export API_TOKEN=[redacted] then go");
}

#[test]
fn ac330_a_search_cut_short_goes_on_with_no_row_lost_or_twice() {
    let lab = Lab::new("search-long");
    // two conversations of several parts each, their lines' times woven into each other, two in one moment
    for (id, shift) in [(ONE, 0), (TWO, 1)] {
        let lines: Vec<_> = (0..1500).map(|i| result(i * 2 + shift * i64::from(i % 3 != 0), "p", "t", &format!("needle {i} {}", "pad ".repeat(400)), false)).collect();
        lab.add(&lab.claude(id), &lines);
    }
    let sources = [lab.source("claude", ONE), Source { number: 8, ..lab.source("claude", TWO) }];
    let (mut before, mut seen, mut parts) = (None, Vec::new(), 0);
    loop {
        let small = Budget::new(3 << 20, Duration::from_secs(60));
        let f = search(&sources, &Query { before: before.clone(), most: 1000, ..query("needle") }, &small).unwrap();
        let bound = f.unread.values().map(|u| u.back_to).max().unwrap_or(0);
        let whole: Vec<_> = f.hits.into_iter().take(1000).filter(|h| f.unread.is_empty() || h.at > bound).collect();
        parts += 1;
        assert!(parts < 40);
        before = if f.unread.is_empty() { None } else { Some((bound + 1, String::new())) };
        if f.count > 1000 && whole.len() == 1000 {
            before = whole.last().map(|h| (h.at, h.id.clone()));
        }
        seen.extend(whole.into_iter().map(|h| (h.at, h.id)));
        if before.is_none() { break }
    }
    assert!(parts > 2, "{parts}");
    assert_eq!(seen.len(), 3000);
    assert!(seen.windows(2).all(|w| w[0].0 > w[1].0 || (w[0].0 == w[1].0 && w[0].1 < w[1].1)), "newest first, each once");
}

#[test]
fn ac330_a_page_of_a_search_goes_on_from_its_last_row() {
    let lab = Lab::new("search-page");
    lab.add(&lab.claude(ONE), &(0..10).map(|i| says(i / 4, &format!("needle {i}"), "end_turn")).collect::<Vec<_>>());
    let sources = [lab.source("claude", ONE)];
    let (mut before, mut seen) = (None, Vec::new());
    for left in [10, 7, 4, 1] {
        let f = found(&sources, &Query { before: before.clone(), most: 3, ..query("needle") });
        assert_eq!(f.count, left);
        let page: Vec<_> = f.hits.iter().take(3).collect();
        before = page.last().map(|h| (h.at, h.id.clone()));
        seen.extend(page.iter().map(|h| h.id.clone()));
    }
    let mut once = seen.clone();
    once.sort();
    once.dedup();
    assert_eq!((seen.len(), once.len()), (10, 10));
}

#[test]
fn ac330_a_line_of_any_length_is_cut_around_its_match() {
    let text = format!("{}needle{}", "é".repeat(1000), "b".repeat(1000));
    let shown = Matcher::new("needle").unwrap().line(&text).unwrap();
    assert!(shown.contains("needle") && shown.chars().count() == 302, "{}", shown.chars().count());
    assert_eq!(near("short", 2), "short");
    assert!(near(&text, 0).ends_with('…') && near(&text, text.len()).starts_with('…'));
    // a word's own signs are themselves
    let m = Matcher::new("a.b(c)").unwrap();
    assert!(m.find("x A.B(C) y").is_some() && m.find("aXb(c)").is_none());
    assert!(m.may(b"A.B(C)") && Matcher::new("don't").unwrap().may(b"DON'T") && !Matcher::new("needle").unwrap().may(b"need"));
}

#[test]
fn ac330_a_search_reads_no_file_that_began_after_what_is_asked_for() {
    let lab = Lab::new("search-later");
    let mut sources = pair(&lab);
    // much newer, and as long as all a call may read
    lab.add(&lab.claude(TWO), &[]);
    std::fs::write(lab.claude(TWO), "").unwrap();
    lab.add(&lab.claude(TWO), &(0..3000).map(|i| result(7200 + i, "q", "t", &format!("refund {}", "pad ".repeat(400)), false)).collect::<Vec<_>>());
    sources.swap(0, 1);
    let small = Budget::new(1 << 20, Duration::from_secs(60));
    let f = search(&sources, &Query { before: Some((NOON + 60_000, String::new())), ..query("refund") }, &small).unwrap();
    assert_eq!((f.count, f.unread.len()), (4, 0));
}

#[test]
fn ac330_a_machines_clock_is_the_same_from_call_to_call() {
    use super::ask::{Ask, Request};
    let lab = Lab::new("clock");
    let sources = pair(&lab);
    let clock = |ahead: i64| {
        let mut r = Request::new(Ask::Search(sources.clone(), query("refund")));
        r.now -= ahead;
        let Ask::Search(sources, _) = r.received().ask else { panic!() };
        sources[0].clock
    };
    assert_eq!([clock(0), clock(40), clock(700), clock(-900)], [0; 4], "a request's way is no difference");
    assert_eq!([clock(3_600_010), clock(3_600_300), clock(-3_599_900)], [3_600_000, 3_600_000, -3_600_000]);
}

#[test]
fn ac330_a_text_is_redacted_only_where_it_may_match_and_none_is_missed_for_it() {
    let m = |q: &str| Matcher::new(q).unwrap();
    assert!(m("importer").holds("Fix the Importer now") && !m("importer").holds("Fix the ledger"));
    // what stands in a secret's place is found too, and an expression is asked of the text as it is given
    assert!(m("redacted").holds("API_KEY=abc") && m("key=[redacted]").holds("API_KEY=abc") && m("/^x$/").holds("anything"));
    assert!(m("naïve").holds("a NAÏVE try"));
}

#[test]
fn ac330_a_codex_subagent_that_outlived_its_parents_last_line_is_searched_too() {
    let lab = Lab::new("search-outlived");
    let source = super::codex_tests::session(&lab);
    let child = lab.codex(super::codex_tests::CHILD);
    lab.add(&child, &[json!({"timestamp": super::tests::at(3600), "type": "event_msg", "payload": {"type": "item_completed", "item": {"type": "AgentMessage", "content": [{"type": "Text", "text": "The refund, an hour later"}], "phase": "final_answer"}}})]);
    let f = found(&[source], &Query { since: NOON + 600_000, ..query("refund") });
    assert_eq!(f.hits.iter().map(|h| (h.who.as_str(), h.lines.as_str())).collect::<Vec<_>>(), [("/root/looker", "The refund, an hour later")]);
}

#[test]
fn ac330_what_a_codex_subagent_copied_of_its_parents_lines_is_found_once() {
    let lab = Lab::new("search-copied");
    let f = found(&[super::codex_tests::session(&lab)], &query("Fix the importer"));
    assert_eq!((f.count, f.hits.iter().map(|h| h.who.as_str()).collect::<Vec<_>>()), (1, vec![""]));
}
