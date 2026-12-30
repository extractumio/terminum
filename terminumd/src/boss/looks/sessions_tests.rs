// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Commercial
//! Which sessions are off their plan (terminum-boss.md AC-324), by what is seen of one.

use super::super::super::wakes::tests::{billing, ends, members, prompts, NOW, SEAT, SEVEN};
use super::*;
use crate::plans::{Plans, Update};

const MIN: i64 = 60;

/// %7's plan, one step of two done, given `minutes` at NOW.
fn planned(minutes: Option<u64>) -> Option<Details> {
    let plans = Plans::default();
    let items = ["completed", "pending"].iter().map(|s| ("step".to_string(), (*s).to_string())).collect();
    plans.mcp(SEVEN, "claude", Some("one"), Update { items: Some(items), eta_minutes: minutes, ..Update::default() }, NOW as u64);
    plans.details_since(SEVEN, false, NOW as u64, None)
}

fn idle() -> Seen {
    Seen { title: "importer".into(), busy: false, asks: false, quiet: Some((0, false)), plan: None, nobodys: true }
}

fn session(over: Option<(&str, i64)>) -> Open {
    Open { key: SEVEN.into(), came: None, task: Some("BILL-3".into()), over: over.map(|(how, at)| (how.into(), at)), marked: false, expects: false }
}

fn line(s: &Open, seen: &Seen, now: i64) -> Option<(i64, String)> {
    judged(s, seen, now).map(|o| (o.since, o.line.strip_prefix(&format!("Session {SEVEN} “importer”, BILL-3: ")).expect("its session and its task").to_string()))
}

#[test]
fn ac324_a_turn_that_ended_and_waits_is_off_its_plan_after_5_minutes() {
    let asks = session(Some(("asks", NOW)));
    assert_eq!(line(&asks, &idle(), NOW + 6 * MIN), Some((NOW, "its turn ended asking something 6 min ago and nobody has answered.".into())));
    assert_eq!(line(&asks, &idle(), NOW + 4 * MIN), None, "4 minutes");
    assert_eq!(line(&asks, &Seen { nobodys: false, ..idle() }, NOW + 6 * MIN), None, "a human is at its keys");
    assert_eq!(line(&session(Some(("failed", NOW))), &idle(), NOW + 180 * MIN), Some((NOW, "its turn failed 3 h ago and nobody has answered.".into())));
    // one that did what it was asked waits for nothing, one that stopped in the middle of its plan does
    let ended = session(Some(("ended", NOW)));
    assert_eq!(line(&ended, &idle(), NOW + 6 * MIN), None);
    assert_eq!(line(&ended, &Seen { plan: planned(None), ..idle() }, NOW + 6 * MIN), Some((NOW, "its turn ended before its plan did 6 min ago and nobody has answered.".into())));
}

#[test]
fn ac324_an_agent_at_work_that_says_nothing_for_15_minutes_is_off_its_plan() {
    let works = |quiet, tool| Seen { busy: true, quiet: Some((quiet, tool)), ..idle() };
    let now = NOW + 60 * MIN;
    assert_eq!(line(&session(None), &works(15 * MIN, false), now), Some((now - 15 * MIN, "it is at work, with no tool call and no answer for 15 min.".into())));
    assert_eq!(line(&session(None), &works(15 * MIN - 1, false), now), None);
    assert_eq!(line(&session(None), &works(40 * MIN, true), now), None, "a tool of its runs");
    assert_eq!(line(&session(None), &Seen { quiet: None, ..works(0, false) }, now), None, "its hooks have said nothing since terminumd's start");
    assert_eq!(line(&session(None), &Seen { asks: true, ..works(20 * MIN, true) }, now), Some((now - 20 * MIN, "it waits for a human in its turn, with no tool call and no answer for 20 min.".into())));
    assert_eq!(line(&session(None), &Seen { busy: false, ..works(20 * MIN, false) }, now), None, "it is idle");
}

/// A turn that left what it expects waits for nobody, whatever its plan: one that asked, or whose mark is gone, does.
#[test]
fn ac332_a_session_that_expects_a_process_is_off_neither_by_its_turn_s_end_nor_by_its_plan() {
    let late = Seen { plan: planned(Some(30)), ..idle() };
    let expects = Open { marked: true, expects: true, ..session(Some(("ended", NOW))) };
    assert_eq!(line(&expects, &late, NOW + 90 * MIN), None);
    let said = line(&Open { expects: false, ..expects }, &late, NOW + 90 * MIN).unwrap().1;
    assert!(said.starts_with("its turn ended before its plan did") && said.contains("past twice its estimate"), "{said}");
    let asks = Open { marked: true, ..session(Some(("asks", NOW))) };
    assert!(line(&asks, &idle(), NOW + 6 * MIN).is_some());
}

#[test]
fn ac324_a_plan_past_twice_its_estimate_is_off_and_one_line_says_all() {
    let seen = Seen { busy: true, plan: planned(Some(30)), ..idle() };
    assert_eq!(line(&session(None), &seen, NOW + 60 * MIN), None, "twice, not past it");
    assert_eq!(line(&session(None), &seen, NOW + 61 * MIN), Some((NOW + 60 * MIN, "its plan, 1 of 2 steps done, is past twice its estimate of 30 min.".into())));
    assert_eq!(line(&session(None), &Seen { plan: planned(None), ..seen }, NOW + 9000 * MIN), None, "it gave none");
    let both = Seen { plan: planned(Some(30)), ..idle() };
    assert_eq!(line(&session(Some(("asks", NOW + 5 * MIN))), &both, NOW + 90 * MIN), Some((NOW + 5 * MIN, "its turn ended asking something 85 min ago and nobody has answered; its plan, 1 of 2 steps done, is past twice its estimate of 30 min.".into())));
}

#[tokio::test]
async fn ac324_the_project_s_open_sessions_but_the_seat_with_their_last_turns() {
    let app = billing("look-open");
    app.tasks.with(|tx| {
        let there = |tx: &_| open(tx, "b", SEAT);
        assert_eq!(there(tx)?, [Open { key: SEVEN.into(), came: None, task: None, over: None, marked: false, expects: false }], "its turn runs");
        ends(tx, "one", "p1", "asks", NOW - 400)?;
        assert_eq!(there(tx)?[0].over, Some(("asks".into(), NOW - 400)));
        prompts(tx, SEVEN, "one", "p2", NOW - 300)?;
        assert_eq!(there(tx)?[0].over, None);
        ends(tx, "one", "p2", "failed", NOW - 200)?;
        members(tx, &[SEAT], &[SEVEN], NOW - 100)?;
        assert_eq!(there(tx)?, [], "it is Payroll's now");
        members(tx, &[SEAT, SEVEN], &[], NOW)?;
        let back = there(tx)?;
        assert_eq!((back[0].came, back[0].over.clone()), (Some(NOW * 1000), None), "back again: that end is of the time before, and what its plan shows may be");
        Ok(())
    }).unwrap();
}
