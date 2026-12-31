// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Commercial
//! AC-213: whether a run's list price is money its owner pays. An account with subscription limits is paid by the
//! month, so the price of its runs is no ground for a signal, a stop or a request.

use std::collections::{BTreeMap, HashMap};

use rusqlite::Transaction;

use crate::dispatcher::{runs::Run, subscriptions::Readings, usageask};
use crate::tasks::ops::{rows, sql};
use crate::supervisor::{Evaluation, Mode, Rule, flow::LAUNCH, incidents, register, signals::{self, ACTIVE, Signal}};
use crate::transcript::place;

/// Who pays for a run's tokens, by the last known of its account, however old (terminum-dispatcher.md AC-168, AC-292).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(in crate::supervisor) enum Account {
    /// Its account has no subscription limits: each token is paid at its price.
    Paid,
    Subscription,
    /// Nothing ever said: a missing input, neither judged by dollars nor taken for free.
    Unread,
}

/// An unread account withholds judgment, as an unpriced model does: a stop needs evidence that the price is paid.
pub(in crate::supervisor) const UNREAD: &str =
    "Some runs' agent account was never read (its usage command, terminum-dispatcher.md AC-168), so their price is not judged.";

/// Words of Claude Code's command that make it pay by the token, whatever its machine's own account is.
const PAID_BY: [&str; 3] = ["ANTHROPIC_API_KEY", "CLAUDE_CODE_USE_BEDROCK", "CLAUDE_CODE_USE_VERTEX"];

/// Whether each machine's account of a kind has subscription limits (`Readings::limited`).
type Limits = BTreeMap<(String, String), bool>;

fn limits(tx: &Transaction) -> Result<Limits, String> {
    Ok(usageask::kept(tx)?.limited())
}

pub(super) struct Accounts {
    limits: Limits,
    runs: HashMap<String, Account>,
}

impl Accounts {
    pub(super) fn read(tx: &Transaction) -> Result<Self, String> {
        Ok(Self { limits: limits(tx)?, runs: HashMap::new() })
    }

    /// The account of `run`, started on `host` ("" for this machine) as an agent of `kind` by `command`.
    pub(super) fn of(&mut self, run: &str, host: &str, kind: &str, command: &str) -> Account {
        if let Some(known) = self.runs.get(run) { return *known; }
        let account = account(&self.limits, host, kind, command);
        self.runs.insert(run.into(), account);
        account
    }
}

fn account(limits: &Limits, host: &str, kind: &str, command: &str) -> Account {
    let set = place::assigned(command);
    let on = |name: &str| set.get(name).is_some_and(|value| !matches!(value.as_str(), "" | "0" | "false"));
    if kind == "claude" && PAID_BY.into_iter().any(on) { return Account::Paid; }
    // A folder of its own is an account of its own, which no reading names.
    if set.get(place::home_of(kind).0).is_some_and(|folder| !folder.is_empty()) { return Account::Unread; }
    match limits.get(&(host.into(), kind.into())) {
        Some(true) => Account::Subscription,
        Some(false) => Account::Paid,
        None => Account::Unread,
    }
}

/// The signals sized in dollars, by rule. `product.allocation` is measured in tokens instead (`spend::allocation`).
const DOLLARS: [(Rule, &[&str]); 2] = [
    (Rule::CostOutlier, &["task_dollars", "failed_run_dollars"]), (Rule::AgentScorecard, &["dollars_per_run"])];

/// AC-245: refuses to stop `run` on a dollar signal, whoever asks, unless its account pays by the token: the signal may
/// be of its task's earlier runs.
pub(in crate::supervisor) fn stops(tx: &Transaction, signal: &Signal, run: &Run) -> Result<(), String> {
    let dollars = DOLLARS.iter().any(|(rule, metrics)| signal.detector == rule.id() && metrics.contains(&signal.metric.as_str()));
    if dollars && account(&limits(tx)?, run.host.as_deref().unwrap_or_default(), &run.kind, &run.command) != Account::Paid {
        return Err("This run's account is not known to pay by the token, so a price is no ground to stop it.".into());
    }
    Ok(())
}

/// What a pass took as known of the accounts, and the dollar signals that leaves without ground: read with its
/// measurements, held against the store as its results are written (AC-217).
pub(in crate::supervisor) struct Seen {
    limits: Limits,
    withdrawn: Vec<(Rule, String)>,
}

impl Seen {
    /// The dollar signals `evaluation` measures of whose own runs, those of the window they were last seen in, none
    /// pays by the token and one is on a subscription: its account was read, or terminum learned to ask, after they fired.
    pub fn read(tx: &Transaction, evaluation: &Evaluation) -> Result<Self, String> {
        let mut accounts = Accounts::read(tx)?;
        let mut withdrawn = Vec::new();
        if !accounts.limits.values().any(|limited| *limited) { return Ok(Self { limits: accounts.limits, withdrawn }); }
        let project = &evaluation.project;
        for (rule, metrics) in DOLLARS {
            if !evaluation.detectors.iter().any(|d| d.rule == rule && d.mode != Mode::Off) { continue; }
            let mut own: BTreeMap<String, (bool, bool)> = BTreeMap::new();
            for (signal, run, host, kind, command) in rows(tx, &format!("SELECT s.fingerprint, r.id, coalesce(r.host, ''), r.kind, r.command
                FROM supervisor_signals s JOIN json_each(s.evidence) e ON json_extract(e.value, '$.table') = 'runs'
                JOIN runs r ON r.id = json_extract(e.value, '$.id')
                WHERE s.project = ?1 AND s.detector = ?2 AND s.metric IN (SELECT value FROM json_each(?3)) AND s.last_seen < ?4
                  AND (s.{ACTIVE} OR EXISTS (SELECT 1 FROM supervisor_problem_signals y JOIN supervisor_problems p ON p.id = y.problem
                    WHERE y.fingerprint = s.fingerprint AND p.state NOT IN ('resolved', 'accepted')))
                  AND (SELECT i.at FROM inputs i WHERE i.run = r.id AND {LAUNCH} ORDER BY i.at, i.id LIMIT 1) >= json_extract(s.measure, '$.window_start') * 1000
                  AND CASE s.subject_kind WHEN 'task' THEN EXISTS (SELECT 1 FROM run_tasks m WHERE m.run = r.id AND m.task = s.subject_id)
                    WHEN 'agent_task_type' THEN substr(s.subject_id, 1, length(r.agent_id) + 1) = r.agent_id || '/' ELSE 1 END"),
                (project, rule.id(), signals::encode(&metrics)?, evaluation.at),
                |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?, r.get::<_, String>(2)?, r.get::<_, String>(3)?, r.get::<_, String>(4)?)))?
            {
                let (subscribed, paid) = own.entry(signal).or_default();
                let account = accounts.of(&run, &host, &kind, &command);
                *subscribed |= account == Account::Subscription;
                *paid |= account == Account::Paid;
            }
            withdrawn.extend(own.into_iter().filter(|(_, (subscribed, paid))| *subscribed && !paid).map(|(signal, _)| (rule, signal)));
        }
        Ok(Self { limits: accounts.limits, withdrawn })
    }

    /// Whether `live` knows no account otherwise: a reading just heard is not in the store yet.
    pub fn current(&self, live: &Readings) -> bool {
        live.limited().iter().all(|(account, limited)| self.limits.get(account) == Some(limited))
    }

    /// Whether the accounts are still known as the pass took them: one read since can turn what it measured around.
    pub fn stands(&self, tx: &Transaction) -> Result<bool, String> {
        Ok(limits(tx)? == self.limits)
    }

    /// Withdraws those the pass of `at` did not raise anew. Such a signal resolves and leaves its incident, which closes
    /// unless a hold is on it. It also leaves its open problem's yardstick, so no fix is judged by a measure that is
    /// gone, and a problem left with no yardstick closes.
    pub fn withdraw(&self, tx: &Transaction, project: &str, at: i64) -> Result<(), String> {
        for (rule, signal) in &self.withdrawn {
            let raised: bool = tx.query_row("SELECT last_seen >= ?2 FROM supervisor_signals WHERE fingerprint = ?1",
                (signal, at), |r| r.get(0)).map_err(sql)?;
            if raised { continue; }
            tx.execute(&format!("UPDATE supervisor_signals SET state = 'resolved' WHERE fingerprint = ?1 AND {ACTIVE}"), [signal]).map_err(sql)?;
            register::withdraw(tx, project, signal, at)?;
            incidents::clear_resolved(tx, project, *rule, at)?;
        }
        Ok(())
    }
}
