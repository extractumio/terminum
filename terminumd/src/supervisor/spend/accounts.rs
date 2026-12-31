// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Commercial
//! AC-213: whether a run's list price is money its owner pays. An account with subscription limits is paid by the
//! month, so the price of its runs is no ground for a signal, a stop or a request.

use std::collections::{BTreeMap, HashMap};

use rusqlite::Transaction;

use crate::dispatcher::{subscriptions::Readings, usageask};
use crate::tasks::ops::{rows, sql};
use crate::supervisor::{Evaluation, Mode, Rule, incidents, register, signals::{self, ACTIVE}};
use crate::transcript::place;

/// Who pays for a run's tokens, by the last known of its account, however old (terminum-dispatcher.md AC-168, AC-292).
/// Of several runs the greatest says it: `Paid` once all are, `Unread` once any is.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord)]
pub(in crate::supervisor) enum Account {
    /// Its account has no subscription limits: each token is paid at its price.
    #[default]
    Paid,
    Subscription,
    /// Nothing ever said: a missing input, neither judged by dollars nor taken for free.
    Unread,
}

/// An unread account withholds judgment, as an unpriced model does: a stop needs evidence that the price is paid.
pub(super) const UNREAD: &str =
    "Some runs' agent account was never read (its usage command, terminum-dispatcher.md AC-168), so their price is not judged.";

/// Words of an agent's command that make it pay by the token, whatever its machine's own account is.
const PAID_BY: [&str; 3] = ["ANTHROPIC_API_KEY", "CLAUDE_CODE_USE_BEDROCK", "CLAUDE_CODE_USE_VERTEX"];

pub(super) struct Accounts {
    readings: Readings,
    runs: HashMap<String, Account>,
}

impl Accounts {
    pub(super) fn read(tx: &Transaction) -> Result<Self, String> {
        Ok(Self { readings: usageask::kept(tx)?, runs: HashMap::new() })
    }

    /// The account of `run`, started on `host` ("" for this machine) as an agent of `kind` by `command`.
    pub(super) fn of(&mut self, run: &str, host: &str, kind: &str, command: &str) -> Account {
        if let Some(known) = self.runs.get(run) { return *known; }
        let account = account(&self.readings, host, kind, command);
        self.runs.insert(run.into(), account);
        account
    }
}

fn account(readings: &Readings, host: &str, kind: &str, command: &str) -> Account {
    if place::assigned(command).any(|(name, value)| PAID_BY.contains(&name) && !matches!(value, "" | "0" | "false")) {
        return Account::Paid;
    }
    // A folder of its own is an account of its own, which no reading names.
    if !place::named_in(command).is_empty() { return Account::Unread; }
    match readings.limited(host, kind) {
        Some(true) => Account::Subscription,
        Some(false) => Account::Paid,
        None => Account::Unread,
    }
}

/// The signals sized in dollars, by rule. `product.allocation` is measured in tokens instead (`spend::allocation`).
const DOLLARS: [(Rule, &[&str]); 2] = [
    (Rule::CostOutlier, &["task_dollars", "failed_run_dollars"]), (Rule::AgentScorecard, &["dollars_per_run"])];

/// Withdraws the dollar signals `evaluation` measured and no longer raises whose own runs are on a subscription (none
/// unread): their account was read, or terminum learned to ask, after they fired. The signal resolves and leaves its
/// incident, which closes unless a hold is on it. It also leaves its open problem's yardstick, so no fix is judged by
/// a measure that is gone, and a problem left with no yardstick closes.
pub(in crate::supervisor) fn withdraw(tx: &Transaction, evaluation: &Evaluation) -> Result<(), String> {
    let (project, at) = (&evaluation.project, evaluation.at);
    let mut accounts = Accounts::read(tx)?;
    if !accounts.readings.any_limited() { return Ok(()); }
    for (rule, metrics) in DOLLARS {
        if !evaluation.detectors.iter().any(|d| d.rule == rule && d.mode != Mode::Off) { continue; }
        let mut own: BTreeMap<String, Account> = BTreeMap::new();
        for (signal, run, host, kind, command) in rows(tx, &format!("SELECT s.fingerprint, r.id, coalesce(r.host, ''), r.kind, r.command
            FROM supervisor_signals s JOIN json_each(s.evidence) e ON json_extract(e.value, '$.table') = 'runs'
            JOIN runs r ON r.id = json_extract(e.value, '$.id')
            WHERE s.project = ?1 AND s.detector = ?2 AND s.metric IN (SELECT value FROM json_each(?3)) AND s.last_seen < ?4
              AND (s.{ACTIVE} OR EXISTS (SELECT 1 FROM supervisor_problem_signals y JOIN supervisor_problems p ON p.id = y.problem
                WHERE y.fingerprint = s.fingerprint AND p.state <> 'resolved'))
              AND CASE s.subject_kind WHEN 'task' THEN EXISTS (SELECT 1 FROM run_tasks m WHERE m.run = r.id AND m.task = s.subject_id)
                WHEN 'agent_task_type' THEN substr(s.subject_id, 1, length(r.agent_id) + 1) = r.agent_id || '/' ELSE 1 END"),
            (project, rule.id(), signals::encode(&metrics)?, at), |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?,
                r.get::<_, String>(2)?, r.get::<_, String>(3)?, r.get::<_, String>(4)?)))?
        {
            let by = own.entry(signal).or_default();
            *by = accounts.of(&run, &host, &kind, &command).max(*by);
        }
        own.retain(|_, by| *by == Account::Subscription);
        for signal in own.keys() {
            tx.execute(&format!("UPDATE supervisor_signals SET state = 'resolved' WHERE fingerprint = ?1 AND {ACTIVE}"), [signal]).map_err(sql)?;
            register::withdraw(tx, project, signal, at)?;
        }
        if !own.is_empty() { incidents::clear_resolved(tx, project, rule, at)?; }
    }
    Ok(())
}
