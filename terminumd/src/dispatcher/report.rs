// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Commercial
//! A run whose agent answers a Boss's request for a report (`terminum-boss.md` AC-334): that turn is no work of the run's.
//! Its clocks stand while it runs and go on from there after it, and neither its failure nor its last words' question is
//! the task's.

use rusqlite::{OptionalExtension, Transaction};

use super::plan::Facts;
use super::runs::{self, Run};
use crate::app::Shared;
use crate::tasks::ops::sql;

/// The report that pane `key`'s session was asked for took from `began` to `at` (unix ms): what the next walk of the run
/// there would count of it is kept for that walk.
pub(crate) fn reported(tx: &Transaction, key: &str, began: i64, at: i64) -> Result<(), String> {
    let Some(run) = runs::in_pane(tx, key)? else { return Ok(()) };
    tx.execute("UPDATE runs SET report_ms = report_ms + max(0, ?3 - max(?2, last_walk * 1000)) WHERE id = ?1", (&run.id, began, at)).map(drop).map_err(sql)
}

/// How much of the time since `run`'s last walk went by, until `now`, in reports (s, a begun one whole), and whether one is
/// open there still.
pub(super) fn since_last_walk(tx: &Transaction, run: &Run, now: i64) -> Result<(i64, bool), String> {
    let kept: i64 = tx.query_row("SELECT report_ms FROM runs WHERE id = ?1", [&run.id], |r| r.get(0)).map_err(sql)?;
    let open: Option<Option<i64>> = tx.query_row("SELECT a.began_at FROM boss_asks a JOIN session_lives l ON l.id = a.life WHERE l.pane_key = ?1 AND l.gone = 0", [&run.pane_key], |r| r.get(0)).optional().map_err(sql)?;
    let runs = open.flatten().map_or(0, |began| (now * 1000 - began.max(run.last_walk * 1000)).max(0));
    Ok(((kept + runs + 999) / 1000, open.is_some()))
}

pub(super) const ASKED: &str = "its project's Boss waits for a report of it";

/// That no report is asked of run `id`'s session.
pub(super) fn unasked(tx: &Transaction, id: &str) -> Result<(), String> {
    let run = runs::by_id(tx, id)?;
    if since_last_walk(tx, &run, run.last_walk)?.1 { Err(ASKED.into()) } else { Ok(()) }
}

/// The same for the walk that is made now, which counts it no more.
pub(super) fn take_since_last_walk(tx: &Transaction, run: &Run, now: i64) -> Result<(i64, bool), String> {
    let of = since_last_walk(tx, run, now)?;
    tx.execute("UPDATE runs SET report_ms = 0 WHERE id = ?1 AND report_ms > 0", [&run.id]).map_err(sql)?;
    Ok(of)
}

/// Whether the list says that pane `key`'s turn failed, and no hook that it works.
pub(crate) fn failed_there(app: &Shared, key: &str) -> bool {
    super::walk::listed(app, key).1.is_some() && !app.hooks.working(key)
}

impl Facts {
    /// What this walk read of `run`'s pane, without what a report made of it: `took` some of the time since the last one,
    /// is `open` still. `working`: its hooks say it works.
    pub(super) fn without_report(&mut self, run: &mut Run, took: bool, open: bool, working: bool) {
        self.reporting = open;
        if !run.report_turn {
            return;
        }
        // Codex has no hook for a failure: its screen's is that turn's end
        run.turn_ended |= self.failed.is_some() && !working;
        (self.failed, self.waiting) = (None, None);
        // the last of its work may be seen by the walk after its end
        if open || took {
            self.active = self.sure;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::super::plan::{step, Act};
    use super::super::runs::Phase;
    use super::*;

    fn run(status: &str) -> Run {
        Run { id: "r".into(), task: "k1".into(), ids: vec!["T-1".into()], open: vec!["T-1".into()], state: Phase::Working, status: status.into(), pane_key: Some("k".into()), agent_session: Some("s".into()), budget: Some(3600),
            turn_ended: true, idle_for: 200, closing_for: 40, budget_used: 700, asked: status == "WAIT FOR HUMAN", report_turn: true, ..Run::default() }
    }

    /// The facts of a walk: `took`: a report took some of the time since the last one, `open`: it goes on.
    fn seen(f: Facts, run: &mut Run, (took, open): (bool, bool)) -> Facts {
        let mut f = Facts { pane: true, marked: true, alive: true, dt: 5, ..f };
        f.without_report(run, took, open, false);
        f
    }

    #[test]
    fn ac334_a_report_s_turn_closes_nothing_and_neither_its_work_nor_its_question_is_the_run_s() {
        for status in ["IN PROGRESS", "WAIT FOR HUMAN", "DONE"] {
            let mut r = Run { turn_ended: false, open_tools: 1, ..run(status) };
            let was = r.clone();
            let f = seen(Facts { dt: 0, active: true, waiting: Some("Allow it?".into()), ..Facts::default() }, &mut r, (true, true));
            assert_eq!(step(&mut r, &Facts { dt: 0, ..f }), [], "{status}");
            assert_eq!(r, was, "{status}: every clock stands");
        }
    }

    /// Its first turn is over and left work of its own in the background: the Boss waits for its end still.
    #[test]
    fn ac334_no_result_is_asked_for_and_no_session_closed_while_the_boss_waits() {
        for (status, idle_for, closing_for) in [("IN PROGRESS", 3000, 0), ("DONE", 0, 3000), ("WAIT FOR HUMAN", 0, 3000)] {
            for report_turn in [true, false] {
                let mut r = Run { idle_for, closing_for, report_turn, ..run(status) };
                let f = seen(Facts::default(), &mut r, (true, true));
                assert_eq!(step(&mut r, &f), [], "{status}");
                let f = seen(Facts::default(), &mut r, (false, false));
                assert!(matches!(step(&mut r, &f)[..], [Act::Nudge | Act::Close { .. }]), "{status}: once it is over");
            }
        }
    }

    #[test]
    fn ac334_after_it_the_clocks_go_on_from_where_they_stood() {
        let mut r = run("IN PROGRESS");
        let f = seen(Facts { active: true, waiting: Some("Shall I go on?".into()), ..Facts::default() }, &mut r, (true, false));
        assert_eq!((step(&mut r, &f), r.idle_for, r.waited_for, r.budget_used), (vec![], 205, 0, 705), "its last work, and its question, are the report's");
        let f = seen(Facts { active: true, ..Facts::default() }, &mut r, (false, false));
        assert_eq!((step(&mut r, &f), r.idle_for), (vec![], 0), "older work in the background is the run's as before");
        assert!(seen(Facts { active: true, sure: true, ..Facts::default() }, &mut r, (true, true)).active, "a human's key, and a hook of another turn, count always");
    }

    #[test]
    fn ac334_a_failed_report_fails_no_task_and_ends_its_turn_where_no_hook_does() {
        let mut r = Run { turn_ended: false, ..run("IN PROGRESS") };
        let f = seen(Facts { failed: Some("rate limit".into()), ..Facts::default() }, &mut r, (true, true));
        assert_eq!((step(&mut r, &f), r.turn_ended), (vec![], true));
        r.report_turn = false;
        let f = seen(Facts { failed: Some("rate limit".into()), ..Facts::default() }, &mut r, (false, false));
        assert!(matches!(step(&mut r, &f)[..], [Act::Fail { .. }]));
    }

    /// A walk counts what went by outside a report, wherever that began and ended between two walks.
    #[tokio::test]
    async fn ac334_a_walk_leaves_out_exactly_the_time_of_reports() {
        const SEVEN: &str = "tmux:local:t:%7";
        let (_, app) = crate::testutil::app_with_tasks("report-clock");
        app.tasks.with(|tx| {
            tx.execute("INSERT INTO projects (id, name, color, dir, place) VALUES ('b', 'Billing', 1, '/w', 0)", []).map_err(sql)?;
            let like = Run { agent_id: "a1".into(), agent_name: "Opus".into(), kind: "claude".into(), project: "b".into(), ..Run::default() };
            let id = runs::add(tx, &like, &[], runs::Started { by: crate::tasks::store::HUMAN, how: runs::How::default(), led: false }, 2)?;
            let r = runs::change(tx, &id, |r| { r.state = Phase::Working; r.pane_key = Some(SEVEN.into()); r.last_walk = 1000; })?;
            assert_eq!(take_since_last_walk(tx, &r, 1030)?, (0, false));
            // two of them, the first begun before that walk
            reported(tx, SEVEN, 990_000, 1_004_000)?;
            reported(tx, SEVEN, 1_010_000, 1_012_500)?;
            assert_eq!(since_last_walk(tx, &r, 1030)?, (7, false), "a begun second whole");
            assert_eq!((take_since_last_walk(tx, &r, 1030)?, take_since_last_walk(tx, &r, 1030)?), ((7, false), (0, false)), "once");
            // one that goes on, and one asked whose turn has not begun
            tx.execute_batch("INSERT INTO session_lives (id, pane_key, project) VALUES (1, 'tmux:local:t:%7', 'b');
                INSERT INTO conversations (id, agent, session, path) VALUES (1, 'claude', 'one', '/t/one');
                INSERT INTO boss_asks (life, project, conversation, title, asked_at, before) VALUES (1, 'b', 1, '', 0, '[]');").map_err(sql)?;
            assert_eq!(take_since_last_walk(tx, &r, 1030)?, (0, true));
            tx.execute("UPDATE boss_asks SET began_at = 1025000", []).map_err(sql)?;
            assert_eq!(take_since_last_walk(tx, &r, 1030)?, (5, true));
            assert_eq!(take_since_last_walk(tx, &Run { last_walk: 1030, ..r }, 1060)?, (30, true));
            Ok(())
        }).unwrap();
    }
}
