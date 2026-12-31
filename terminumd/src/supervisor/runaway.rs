// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Commercial
//! AC-213, AC-245: `flow.cost_outlier`'s measured escalate rule. A task's current marked run whose own priced spend
//! is decisively past its type's norm and a large share of the project's week raises the signal's impact to 3, so
//! code stops that run without a round (`holds::automatic`). It is judged on the present only, never in replay or
//! weekly samples, and lapses at the next evaluation once the run no longer works: the recorded scores return to
//! the measured ones. Usage arrives as turns end, so the stop acts between turns, never inside one. Only a run whose
//! account pays by the token is judged (`accounts`): the others' price is never spent.

use rusqlite::{OptionalExtension, Transaction};
use serde::{Deserialize, Serialize};

use super::{Finding, Window, signals, spend};
use crate::tasks::ops::sql;

pub(super) const RULE: &str = "runaway_run";
/// The run's own spend must reach this many times its type's threshold (the p95 of earlier tasks, or the floor).
const TIMES_THRESHOLD: f64 = 3.0;
/// ... and this share of the project's priced spend in the week to the evaluation.
const WEEK_SHARE: f64 = 0.10;
/// ... and these dollars, so a small project's few dollars never stop a run.
const FLOOR_DOLLARS: f64 = 20.0;
/// Earlier tasks of the type behind the threshold: with fewer, a p95 is just the largest.
const BASELINE_TASKS: usize = 20;
/// The run's last usage report is at most this old: it is still spending.
const FRESH_SECONDS: i64 = 15 * 60;
/// AC-224: a run alerts the owner again once its own spend reaches this many times what it last alerted at.
const ALERT_AGAIN: f64 = 1.5;

/// Unpriced usage makes the week's priced total a lower bound, which would overstate the run's share.
pub(super) const UNPRICED_WEEK: &str =
    "A current run may be a runaway, but some of the week's usage reports have no price, so code does not raise it to Incident level.";

/// Which score the rule raised, from what, and the run it names with the numbers that decided it.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub(crate) struct Raised {
    pub score: String,
    /// The measured score, set where the finding is scored (`evaluation`).
    pub from: u8,
    pub rule: String,
    pub run: String,
    pub run_dollars: f64,
    pub week_dollars: f64,
}

/// A run of the current reading: its own priced spend and its last report's time.
pub(super) struct RunSpend<'a> {
    pub run: &'a str,
    pub dollars: f64,
    pub last: i64,
}

/// The most the project can have paid in the week to the evaluation, read once per detector pass: its runs' prices,
/// those on a subscription left out; `None` once unpriced.
#[derive(Default)]
pub(super) struct Week(Option<Option<f64>>);

impl Week {
    fn priced(&mut self, tx: &Transaction, project: &str, at: i64) -> Result<Option<f64>, String> {
        if self.0.is_none() {
            let reports = spend::usage_reports(tx, project, Window::week(at).start, at)?;
            self.0 = Some(reports.iter().map(spend::UsageReport::at_most).sum());
        }
        Ok(self.0.flatten())
    }
}

/// The raise of task `task`'s reading, if fresh, decisive evidence names its marked run. An unpriced week that
/// withholds a raise is said in `unavailable`.
#[allow(clippy::too_many_arguments)]
pub(super) fn judge(tx: &Transaction, project: &str, at: i64, task: &str, runs: &[RunSpend<'_>], threshold: f64,
    baseline: usize, week: &mut Week, unavailable: &mut Vec<&'static str>) -> Result<Option<Raised>, String>
{
    let bar = FLOOR_DOLLARS.max(TIMES_THRESHOLD * threshold);
    let decisive = |r: &&RunSpend<'_>| r.last >= at - FRESH_SECONDS && r.dollars >= bar;
    if baseline < BASELINE_TASKS || !runs.iter().any(|r| decisive(&r)) { return Ok(None); }
    let Some(marked) = super::holds::marked_run_of(tx, project, task)? else { return Ok(None) };
    let Some(run) = runs.iter().filter(decisive).find(|r| r.run == marked.id) else { return Ok(None) };
    let Some(week) = week.priced(tx, project, at)? else {
        if !unavailable.contains(&UNPRICED_WEEK) { unavailable.push(UNPRICED_WEEK); }
        return Ok(None);
    };
    Ok((run.dollars >= WEEK_SHARE * week).then(|| Raised { score: "impact".into(), from: 0, rule: RULE.into(),
        run: marked.id, run_dollars: run.dollars, week_dollars: week }))
}

/// AC-224: the incident that already alerted the owner of the run behind signal `fingerprint`, when `finding` says too
/// little new to alert again: a raise of that run under half again the spend it alerted at, or no raise while the run
/// still works, its reading only stale between two turns. An incident that closed unacknowledged covers nothing.
pub(super) fn covered(tx: &Transaction, project: &str, fingerprint: &str, finding: &Finding) -> Result<Option<i64>, String> {
    let last = tx.query_row("SELECT i.id, a.baseline, i.closed_at IS NULL OR i.acknowledged_at IS NOT NULL
        FROM supervisor_actions a JOIN supervisor_incidents i ON i.id = CAST(a.target AS INTEGER)
        WHERE a.project = ?1 AND a.kind = 'alert' AND a.fingerprint = ?2 AND a.baseline <> '' ORDER BY a.id DESC LIMIT 1",
        (project, fingerprint), |r| Ok((r.get::<_, i64>(0)?, signals::decode::<Raised>(r, 1)?, r.get::<_, bool>(2)?)))
        .optional().map_err(sql)?;
    let Some((incident, alerted, true)) = last else { return Ok(None) };
    let same = match &finding.raised {
        Some(now) => now.run == alerted.run && now.run_dollars < ALERT_AGAIN * alerted.run_dollars,
        None => super::holds::marked_run_of(tx, project, &finding.subject_id)?.is_some_and(|run| run.id == alerted.run),
    };
    Ok(same.then_some(incident))
}
