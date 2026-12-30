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

/// Turn `turn` of %7 ends, and leaves `running` in the background.
fn leaves(tx: &Transaction, turn: &str, running: &[&str], at: i64) -> Result<(), String> {
    lives::ended(tx, &Over { agent: "claude".into(), session: "one".into(), end: lives::End::Turn(turn.into(), "ended"), running: running.iter().map(|id| (*id).to_string()).collect(), at: at * 1000 })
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
        assert_eq!(last(tx, "b", life)?, Some(Place { conversation: 1, of: Of { turn: "r1".into(), at: (NOW + 20) * 1000, until: None } }));
        // a later one that fails takes nothing from it
        ask(tx, NOW + 100)?;
        prompt(tx, "r2", REPORT, NOW + 101)?;
        ends(tx, "one", "r2", "failed", NOW + 110)?;
        assert_eq!((told(tx)?[1].0.as_str(), last(tx, "b", life)?.unwrap().of.turn.as_str()), ("failed", "r1"));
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
    assert_eq!(close("report-closed", &|tx| { runs(tx)?; members(tx, &[SEAT], &[], NOW + 5)?; pass(tx, (NOW + 6) * 1000) }), one("gone", Some("r1")));
    assert_eq!(close("report-soon", &|tx| { runs(tx)?; pass(tx, NOW * 1000 + OPEN / scale() - 1) }), vec![], "not yet");
    // one that ends later is told as any other turn's end is (AC-323)
    assert_eq!(close("report-later", &|tx| { runs(tx)?; pass(tx, NOW * 1000 + OPEN / scale())?; ends(tx, "one", "r1", "ended", NOW + 1900)?; assert!(!holds(tx, "b", 1, "r1")?); Ok(()) }), one("late", Some("r1")));
    assert_eq!(close("report-late", &|tx| { runs(tx)?; assert!(!over(tx, NOW * 1000 + OPEN / scale())?.is_empty()); pass(tx, NOW * 1000 + OPEN / scale()) }), one("late", Some("r1")));
    // no other prompt than its own: the agent went on by itself before the words came to it, and an older turn's end came late
    assert_eq!(close("report-behind", &|tx| { prompt(tx, "a1", ITS_OWN, NOW + 1)?; ends(tx, "one", "a1", "ended", NOW + 2) }), vec![]);
}

#[tokio::test]
async fn ac334_what_it_says_to_the_plan_s_question_is_not_the_report_s() {
    billing("report-paused").tasks.with(|tx| {
        ends(tx, "one", "p1", "ended", NOW - 400)?;
        ask(tx, NOW)?;
        prompt(tx, "r1", REPORT, NOW + 1)?;
        held(tx, 1, "p1", (NOW + 5) * 1000)?;
        held(tx, 1, "r1", (NOW + 10) * 1000)?;
        held(tx, 1, "r1", (NOW + 15) * 1000)?;
        ends(tx, "one", "r1", "ended", NOW + 20)?;
        let until: i64 = tx.query_row("SELECT json_extract(data, '$.place.until') FROM boss_wakes WHERE kind = 'report'", [], |r| r.get(0)).map_err(sql)?;
        assert_eq!(until, (NOW + 10) * 1000, "what it said before the first question of that turn");
        Ok(())
    }).unwrap();
}

/// The IDs of its background work are kept in the store: a restart between the turns changes nothing.
#[tokio::test]
async fn ac334_only_background_work_begun_since_it_was_asked_is_the_report_s() {
    billing("report-background").tasks.with(|tx| {
        leaves(tx, "p1", &["server"], NOW - 400)?;
        ask(tx, NOW)?;
        prompt(tx, "r1", REPORT, NOW + 1)?;
        leaves(tx, "r1", &["server"], NOW + 10)?;
        assert_eq!(told(tx)?, one("given", Some("r1")), "it ran before");
        tx.execute("DELETE FROM boss_wakes", []).map_err(sql)?;
        ask(tx, NOW + 100)?;
        prompt(tx, "r2", REPORT, NOW + 101)?;
        let its = |tx: &Transaction, turn: &str| goes_on(tx, "b", ("claude", "one"), turn);
        assert!(!its(tx, "a1")?);
        leaves(tx, "r2", &["server", "tests"], NOW + 110)?;
        assert_eq!((told(tx)?, holds(tx, "b", 1, "r2")?, its(tx, "a1")?), (vec![], true, true), "its own runs on");
        // its end begins a turn of the agent's, which goes on with the report: its end is the report's
        prompt(tx, "a1", ITS_OWN, NOW + 200)?;
        assert!(its(tx, "a1")? && !its(tx, "a2")?);
        leaves(tx, "a1", &["server"], NOW + 210)?;
        assert_eq!((told(tx)?, holds(tx, "b", 1, "a1")?, its(tx, "a1")?), (one("given", Some("a1")), true, true), "also where Dispatcher hears of it later");
        assert!(!goes_on(tx, "b", ("claude", "two"), "a1")?);
        Ok(())
    }).unwrap();
}

/// One conversation in two panes: the request goes with the first, and the second is asked anew.
#[tokio::test]
async fn ac334_a_conversation_resumed_in_another_pane_closes_its_request() {
    const EIGHT: &str = "tmux:local:t:%8";
    billing("report-resumed").tasks.with(|tx| {
        members(tx, &[SEAT, SEVEN, EIGHT], &[], NOW - 500)?;
        ends(tx, "one", "p1", "ended", NOW - 400)?;
        ask(tx, NOW)?;
        prompt(tx, "r1", REPORT, NOW + 1)?;
        lives::heard(tx, &Heard { key: EIGHT.into(), agent: "claude".into(), session: "one".into(), path: "/t/one".into(), began: Began::Before, turn: None, at: (NOW + 5) * 1000 })?;
        assert!(!over(tx, (NOW + 6) * 1000)?.is_empty());
        let there = text(tx)?;
        let there = Kept { key: EIGHT.into(), facts: Facts { stay: lives::stay(tx, EIGHT)?, ..there.facts }, ..there };
        assert_eq!(stands(tx, &there, false)?, Ok(()), "before the beat that would close it");
        assert_eq!(told(tx)?, one("gone", Some("r1")));
        assert_eq!(rows(tx, "SELECT l.pane_key FROM boss_asks a JOIN session_lives l ON l.id = a.life", [], |r| r.get::<_, String>(0))?, [EIGHT]);
        Ok(())
    }).unwrap();
}

/// It went on in a pane of no project: that has no life to compare with.
#[tokio::test]
async fn ac334_a_conversation_resumed_in_a_pane_of_no_project_closes_its_request() {
    billing("report-nobodys").tasks.with(|tx| {
        ends(tx, "one", "p1", "ended", NOW - 400)?;
        ask(tx, NOW)?;
        lives::heard(tx, &Heard { key: "tmux:local:t:%8".into(), agent: "claude".into(), session: "one".into(), path: "/t/one".into(), began: Began::Before, turn: None, at: (NOW + 5) * 1000 })?;
        pass(tx, (NOW + 6) * 1000)?;
        assert_eq!(told(tx)?, one("gone", None));
        Ok(())
    }).unwrap();
}

/// A question that no mark of its pane carries: Codex asks it beside its turn, and terminumd started since.
#[tokio::test]
async fn ac334_a_question_the_store_alone_knows_of_is_not_cleared() {
    billing("report-asks").tasks.with(|tx| {
        ends(tx, "one", "p1", "asks", NOW - 400)?;
        assert_eq!(stands(tx, &text(tx)?, false)?, Err(Missed::question()));
        assert!(!asked(tx, "b", SEVEN)?);
        Ok(())
    }).unwrap();
}

/// Codex has no hook for a failure: its screen's, as the list has it, closes the request.
#[tokio::test]
async fn ac334_a_turn_that_failed_on_its_screen_alone_closes_its_request() {
    let app = billing("report-screen");
    app.tasks.with(|tx| { ends(tx, "one", "p1", "ended", NOW - 400)?; ask(tx, now_ms() / 1000) }).unwrap();
    let listed = |state: &str| *app.layout.write() = json!([{"items": [{"id": SEVEN, "state": state, "why": "rate limit"}]}]);
    let how = async || { look(&app).await.unwrap(); app.tasks.with(told).unwrap() };
    listed("failed");
    assert_eq!(how().await, vec![], "the failure of a turn before it");
    app.tasks.with(|tx| prompt(tx, "r1", REPORT, NOW + 1)).unwrap();
    listed("working");
    assert_eq!(how().await, vec![]);
    listed("failed");
    assert_eq!(how().await, one("failed", Some("r1")));
}

/// Its prompt is known by the open request, over a restart between the Enter and its hook too, and by nothing else.
#[tokio::test]
async fn ac334_its_prompt_is_the_one_an_open_request_waits_for() {
    let app = billing("report-prompt");
    let said = |key: &str, session: &str, prompt: &str| (key.to_string(), json!({"event": "UserPromptSubmit", "agent": "claude", "session": session, "turn": "r1", "prompt": prompt}));
    let words = super::super::typing::worded(WORDS, false);
    let is = async |(key, ev): (String, Value)| answers(&app, &key, &ev).await;
    assert!(!is(said(SEVEN, "one", &words)).await, "nothing was asked: a human's own");
    app.tasks.with(|tx| { ends(tx, "one", "p1", "ended", NOW - 400)?; ask(tx, NOW) }).unwrap();
    assert!(is(said(SEVEN, "one", &words)).await && is(said(SEVEN, "one", &super::super::typing::worded(WORDS, true))).await);
    assert!(!is(said(SEVEN, "one", WORDS)).await && !is(said(SEVEN, "one", "Go on")).await && !is(said(SEVEN, "two", &words)).await && !is(said(SEAT, "one", &words)).await);
    app.tasks.with(|tx| prompt(tx, "r1", REPORT, NOW + 1)).unwrap();
    assert!(!is(said(SEVEN, "one", &words)).await, "its turn runs");
}

#[tokio::test]
async fn ac334_a_session_gone_to_another_project_takes_its_request_and_its_wake_with_it() {
    let app = billing("report-left");
    app.tasks.with(|tx| {
        ends(tx, "one", "p1", "ended", NOW - 400)?;
        ask(tx, NOW)?;
        members(tx, &[SEAT], &[SEVEN], NOW + 5)?;
        assert!(told(tx)?.is_empty() && over(tx, (NOW + 6) * 1000)?.is_empty() && !asked(tx, "b", SEVEN)?, "it is Payroll's: nothing of it is told");
        members(tx, &[SEAT, SEVEN], &[], NOW + 10)?;
        // one closed before it left is not told to the Boss it came back to either
        ask(tx, NOW + 11)?;
        prompt(tx, "r1", REPORT, NOW + 12)?;
        ends(tx, "one", "r1", "ended", NOW + 13)?;
        let waits = |tx: &Transaction| crate::boss::wakes::tests::waiting_kinds(tx, NOW + 20);
        assert_eq!(waits(tx)?, ["report"]);
        members(tx, &[SEAT], &[SEVEN], NOW + 14)?;
        members(tx, &[SEAT, SEVEN], &[], NOW + 15)?;
        assert_eq!(waits(tx)?, Vec::<String>::new());
        Ok(())
    }).unwrap();
}

/// Turned off between the Enter and the prompt's hook: that turn is a report's still, and nobody is told of its end.
#[tokio::test]
async fn ac334_the_boss_turned_off_is_told_nothing_and_the_turn_stays_a_report_s() {
    billing("report-off").tasks.with(|tx| {
        ends(tx, "one", "p1", "ended", NOW - 400)?;
        let open = |tx: &Transaction| rows(tx, "SELECT turn FROM boss_asks", [], |r| r.get::<_, Option<String>>(0));
        ask(tx, NOW)?;
        turned_off(tx, "b")?;
        prompt(tx, "r1", REPORT, NOW + 1)?;
        assert_eq!((open(tx)?, asked(tx, "b", SEVEN)?), (vec![Some("r1".into())], false));
        ends(tx, "one", "r1", "ended", NOW + 20)?;
        assert_eq!((open(tx)?, told(tx)?), (vec![], vec![]));
        // one with no end closes by its time as ever, and one asked by the Boss turned on again takes its place
        ask(tx, NOW + 100)?;
        turned_off(tx, "b")?;
        pass(tx, (NOW + 100) * 1000 + OPEN / scale())?;
        assert_eq!((open(tx)?, told(tx)?), (vec![], vec![]));
        ask(tx, NOW + 200)?;
        turned_off(tx, "b")?;
        ask(tx, NOW + 210)?;
        assert!(asked(tx, "b", SEVEN)? && told(tx)?.is_empty());
        Ok(())
    }).unwrap();
}

/// A prompt's hook marks its pane before it posts the event: a beat between the two hears of a turn that nobody named yet.
#[tokio::test]
async fn ac334_a_turn_known_by_its_mark_alone_waits_for_its_hook_to_say_whose_it_is() {
    for (sender, how) in [(REPORT, "given"), ("human", "prompted")] {
        billing(&format!("report-marked-{how}")).tasks.with(|tx| {
            let begun = |tx: &Transaction, turn: &str, at| said_over(tx, "one", lives::End::Begun(turn.into()), at);
            ends(tx, "one", "p1", "ended", NOW - 400)?;
            ask(tx, NOW)?;
            begun(tx, "r1", NOW + 1)?;
            assert_eq!(told(tx)?, vec![], "whose it is, its hook says");
            prompt(tx, "r1", sender, NOW + 1)?;
            // the same for the turn its own background work begins
            leaves(tx, "r1", &["tests"], NOW + 10)?;
            begun(tx, "a1", NOW + 20)?;
            prompt(tx, "a1", ITS_OWN, NOW + 20)?;
            ends(tx, "one", "a1", "ended", NOW + 30)?;
            assert_eq!(told(tx)?, one(how, (sender == REPORT).then_some("a1")));
            Ok(())
        }).unwrap();
    }
}

#[tokio::test]
async fn ac334_an_over_of_an_unknown_conversation_closes_nothing() {
    billing("report-unknown").tasks.with(|tx| {
        ask(tx, NOW)?;
        lives::ended(tx, &Over { agent: "claude".into(), session: "two".into(), end: lives::End::Agent, running: Vec::new(), at: NOW * 1000 })?;
        assert_eq!(told(tx)?, vec![]);
        Ok(())
    }).unwrap();
}
