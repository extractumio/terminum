// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Commercial
//! A run whose agent answers a Boss's request for a report (`terminum-boss.md` AC-334): that turn is no work of the run's.
//! Its clocks stand while it runs and go on from there after it, and neither its failure nor its last words' question is
//! the task's.

use super::plan::Facts;
use super::runs::Run;
use super::Dispatcher;

impl Dispatcher {
    /// A hook of a report's turn came from pane `key`.
    pub(super) fn reported(&self, key: &str) {
        self.watch.lock().entry(key.to_string()).or_default().reported = true;
    }

    pub(super) fn take_reported(&self, key: &str) -> bool {
        self.watch.lock().get_mut(key).is_some_and(|w| std::mem::take(&mut w.reported))
    }
}

impl Facts {
    /// What this walk read of `run`'s pane, without what a report's turn made of it. `working`: its hooks say it works.
    pub(super) fn without_report(&mut self, run: &Run, working: bool) {
        if !run.report_turn {
            return;
        }
        self.reporting = !run.turn_ended || working;
        (self.failed, self.waiting) = (None, None);
        if self.reporting {
            self.dt = 0;
        }
        // the last of its work may be seen by the walk after its end; a human's key counts always
        if self.reporting || self.reported {
            self.active = self.touched;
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

    fn seen(f: Facts, run: &Run, working: bool) -> Facts {
        let mut f = Facts { pane: true, marked: true, alive: true, dt: 5, ..f };
        f.without_report(run, working);
        f
    }

    #[test]
    fn ac334_a_report_s_turn_moves_no_clock_and_closes_nothing() {
        for status in ["IN PROGRESS", "WAIT FOR HUMAN", "DONE"] {
            let mut r = Run { turn_ended: false, open_tools: 1, ..run(status) };
            let was = r.clone();
            let busy = Facts { active: true, waiting: Some("Allow it?".into()), ..Facts::default() };
            assert_eq!(step(&mut r, &seen(busy, &was, true)), [], "{status}");
            assert_eq!(r, was, "{status}: every clock stands");
        }
    }

    #[test]
    fn ac334_after_it_the_clocks_go_on_from_where_they_stood() {
        let mut r = run("IN PROGRESS");
        let f = seen(Facts { active: true, reported: true, waiting: Some("Shall I go on?".into()), ..Facts::default() }, &r, false);
        assert_eq!((step(&mut r, &f), r.idle_for, r.waited_for, r.budget_used), (vec![], 205, 0, 705), "its last work, and its question, are the report's");
        let f = seen(Facts { active: true, ..Facts::default() }, &r, false);
        assert_eq!((step(&mut r, &f), r.idle_for), (vec![], 0), "older work in the background is the run's as before");
        let f = seen(Facts { active: true, touched: true, reported: true, ..Facts::default() }, &r, true);
        assert!(f.active, "a human's key counts always");
    }

    #[test]
    fn ac334_a_failed_report_fails_no_task_at_a_later_walk_either() {
        let mut r = run("IN PROGRESS");
        let f = seen(Facts { failed: Some("rate limit".into()), ..Facts::default() }, &r, false);
        assert_eq!(step(&mut r, &f), []);
        r.report_turn = false;
        let f = seen(Facts { failed: Some("rate limit".into()), ..Facts::default() }, &r, false);
        assert!(matches!(step(&mut r, &f)[..], [Act::Fail { .. }]));
    }
}
