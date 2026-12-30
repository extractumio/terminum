// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Commercial
//! A Boss's request for a report (terminum-boss.md AC-334) as the store and the hooks decide it; with tmux and a stand-in
//! agent: scripts/e2e_boss_reports.py.

use super::*;
use crate::boss::lives::{Began, Heard, Over};
use crate::boss::wakes::tests::{billing, ends, members, over as said_over, NOW, SEAT, SEVEN};
use crate::boss::kept::Facts;

/// A prompt of `sender`'s begins `turn` in %7.
fn prompt(tx: &Transaction, turn: &str, sender: &str, at: i64) -> Result<(), String> {
    lives::heard(tx, &Heard { key: SEVEN.into(), agent: "claude".into(), session: "one".into(), path: "/t/one".into(), began: Began::Before, turn: Some((turn.into(), sender.into())), at: at * 1000 })
}

fn text(tx: &Transaction) -> Result<Kept, String> {
    Ok(Kept { key: SEVEN.into(), project: "b".into(), title: "Importer".into(), facts: Facts { conversation: "one".into(), stay: lives::stay(tx, SEVEN)?, ..Facts::default() }, ..Kept::default() })
}

/// %7's turn p1 is over, and a report is asked at `at`.
fn ask(tx: &Transaction, at: i64) -> Result<(), String> {
    let text = text(tx)?;
    assert_eq!(stands(tx, &text, false)?, Ok(()));
    assert_eq!(stands(tx, &text, true)?, Ok(()), "still open before its Enter");
    tx.execute("UPDATE boss_asks SET asked_at = ?1", [at * 1000]).map(drop).map_err(sql)
}

/// The wakes of closed requests, the oldest first: how, and the turn.
fn told(tx: &Transaction) -> Result<Vec<(String, Option<String>)>, String> {
    rows(tx, "SELECT json_extract(data, '$.how'), json_extract(data, '$.place.turn') FROM boss_wakes WHERE kind = 'report' ORDER BY id", [], |r| Ok((r.get(0)?, r.get(1)?)))
}

fn one(how: &str, turn: Option<&str>) -> Vec<(String, Option<String>)> {
    vec![(how.into(), turn.map(str::to_string))]
}

#[tokio::test]
async fn ac334_a_report_is_the_end_of_the_turn_its_prompt_began_and_the_last_one_is_kept() {
    billing("report-given").tasks.with(|tx| {
        ends(tx, "one", "p1", "ended", NOW - 400)?;
        ask(tx, NOW)?;
        assert!(asked(tx, "b", SEVEN)? && !asked(tx, "b", SEAT)?);
        prompt(tx, "r1", REPORT, NOW + 1)?;
        assert_eq!((told(tx)?, holds(tx, "b", 1, "r1")?), (vec![], true), "it runs");
        ends(tx, "one", "r1", "ended", NOW + 20)?;
        assert_eq!(told(tx)?, one("given", Some("r1")));
        assert!(asked(tx, "b", SEVEN)?, "the Boss was not told of it yet");
        tx.execute("UPDATE boss_wakes SET state = 'given'", []).map_err(sql)?;
        assert!(!asked(tx, "b", SEVEN)? && holds(tx, "b", 1, "r1")?, "that turn's end wakes nobody else");
        let life = tx.query_row("SELECT id FROM session_lives WHERE pane_key = ?1", [SEVEN], |r| r.get(0)).map_err(sql)?;
        assert_eq!(last(tx, "b", life)?, Some(Place { conversation: 1, turn: "r1".into(), at: (NOW + 20) * 1000, until: None }));
        // a later one that fails takes nothing from it
        ask(tx, NOW + 100)?;
        prompt(tx, "r2", REPORT, NOW + 101)?;
        ends(tx, "one", "r2", "failed", NOW + 110)?;
        assert_eq!((told(tx)?[1].0.as_str(), last(tx, "b", life)?.unwrap().turn.as_str()), ("failed", "r1"));
        Ok(())
    }).unwrap();
}

#[tokio::test]
async fn ac334_another_prompt_its_agent_s_end_and_thirty_minutes_close_it_and_say_which() {
    let close = |tag: &str, by: &dyn Fn(&Transaction) -> Result<(), String>| {
        let mut out = Vec::new();
        billing(tag).tasks.with(|tx| {
            ends(tx, "one", "p1", "ended", NOW - 400)?;
            ask(tx, NOW)?;
            by(tx)?;
            out = told(tx)?;
            assert_eq!(rows(tx, "SELECT life FROM boss_asks", [], |r| r.get::<_, i64>(0))?.is_empty(), !out.is_empty());
            Ok(())
        }).unwrap();
        out
    };
    let runs = |tx: &Transaction| prompt(tx, "r1", REPORT, NOW + 1);
    assert_eq!(close("report-human", &|tx| { runs(tx)?; prompt(tx, "p2", "human", NOW + 5) }), one("prompted", Some("r1")));
    assert_eq!(close("report-first", &|tx| prompt(tx, "p2", "human", NOW + 1)), one("prompted", None), "a human's came before it");
    assert_eq!(close("report-agent", &|tx| { runs(tx)?; said_over(tx, "one", lives::End::Agent, NOW + 5) }), one("gone", Some("r1")));
    assert_eq!(close("report-closed", &|tx| { runs(tx)?; members(tx, &[SEAT], &[], NOW + 5)?; pass(tx, "b", (NOW + 6) * 1000) }), one("gone", Some("r1")));
    assert_eq!(close("report-soon", &|tx| { runs(tx)?; pass(tx, "b", NOW * 1000 + OPEN / scale() - 1) }), vec![], "not yet");
    assert_eq!(close("report-late", &|tx| { runs(tx)?; assert!(is_over(tx, "b", NOW * 1000 + OPEN / scale())?); pass(tx, "b", NOW * 1000 + OPEN / scale()) }), one("late", Some("r1")));
    // no other prompt than its own: the agent went on by itself before the words came to it, and an older turn's end came late
    assert_eq!(close("report-behind", &|tx| { prompt(tx, "a1", ITS_OWN, NOW + 1)?; ends(tx, "one", "a1", "ended", NOW + 2) }), vec![]);
}

#[tokio::test]
async fn ac334_an_end_held_by_the_plan_s_question_or_by_its_own_work_is_not_the_report_s() {
    billing("report-paused").tasks.with(|tx| {
        ends(tx, "one", "p1", "ended", NOW - 400)?;
        ask(tx, NOW)?;
        prompt(tx, "r1", REPORT, NOW + 1)?;
        paused(tx, 1, Pause::Held((NOW + 10) * 1000))?;
        paused(tx, 1, Pause::Held((NOW + 15) * 1000))?;
        ends(tx, "one", "r1", "ended", NOW + 20)?;
        let until: i64 = tx.query_row("SELECT json_extract(data, '$.place.until') FROM boss_wakes WHERE kind = 'report'", [], |r| r.get(0)).map_err(sql)?;
        assert_eq!(until, (NOW + 10) * 1000 + APART, "what it said before the first question");
        tx.execute("DELETE FROM boss_wakes", []).map_err(sql)?;
        // background work of its own: its end begins a turn of the agent's, whose end is the report's
        ask(tx, NOW + 100)?;
        prompt(tx, "r2", REPORT, NOW + 101)?;
        paused(tx, 1, Pause::GoesOn)?;
        ends(tx, "one", "r2", "ended", NOW + 110)?;
        assert_eq!((told(tx)?, holds(tx, "b", 1, "r2")?), (vec![], true));
        prompt(tx, "a1", ITS_OWN, NOW + 200)?;
        ends(tx, "one", "a1", "ended", NOW + 210)?;
        assert_eq!((told(tx)?, holds(tx, "b", 1, "a1")?), (one("given", Some("a1")), true));
        Ok(())
    }).unwrap();
}

#[test]
fn ac334_only_background_work_begun_in_its_turn_is_the_report_s() {
    let all = Background::default();
    let ids = |ids: &[&str]| ids.iter().map(|id| (*id).to_string()).collect::<HashSet<_>>();
    all.prompted("k", true);
    assert!(!all.left("k", ids(&["server"])), "what ran before terminumd started is not known");
    all.prompted("k", true);
    assert!(!all.left("k", ids(&["server"])), "it ran before");
    all.prompted("k", true);
    assert!(all.left("k", ids(&["server", "t1"])) && all.left("k", ids(&["t1"])), "its own, until that ends");
    assert!(!all.left("k", ids(&["server"])) && !all.left("k", ids(&["t2"])), "then it is over");
    all.prompted("k", true);
    all.prompted("k", false);
    assert!(!all.left("k", ids(&["t3"])), "another prompt's");
}

#[tokio::test]
async fn ac334_the_boss_turned_off_and_a_session_gone_to_another_project_leave_no_request() {
    let app = billing("report-left");
    app.tasks.with(|tx| {
        ends(tx, "one", "p1", "ended", NOW - 400)?;
        ask(tx, NOW)?;
        members(tx, &[SEAT], &[SEVEN], NOW + 5)?;
        assert_eq!((told(tx)?, is_over(tx, "b", (NOW + 6) * 1000)?), (vec![], false), "it is Payroll's: nothing of it is told");
        members(tx, &[SEAT, SEVEN], &[], NOW + 10)?;
        ask(tx, NOW + 11)?;
        turned_off(tx, "b")?;
        assert!(!asked(tx, "b", SEVEN)?);
        Ok(())
    }).unwrap();
}

#[tokio::test]
async fn ac334_an_over_of_an_unknown_conversation_closes_nothing() {
    billing("report-unknown").tasks.with(|tx| {
        ask(tx, NOW)?;
        lives::ended(tx, &Over { agent: "claude".into(), session: "two".into(), end: lives::End::Agent, at: NOW * 1000 })?;
        assert_eq!(told(tx)?, vec![]);
        Ok(())
    }).unwrap();
}
