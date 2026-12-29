// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Commercial
//! AC-253: a detector delivering in shadow becomes live by the owner's key alone, as a versioned change with its
//! replay and one-key revert. No rating is asked for, and nothing makes a detector live by itself.

use std::collections::{BTreeSet, HashMap};

use rusqlite::Transaction;
use serde::Serialize;

use crate::tasks::{ops::{rows, sql}, store::HUMAN};

use super::{Mode, Rule, attach::{self, Report}, config_changes, config_lifecycle, config_replay, rounds, settings::{self, Settings}, signals};

#[derive(Debug, PartialEq, Serialize)]
pub(super) struct Shadowed {
    pub detector: String,
    /// What it watches, in words.
    pub watches: &'static str,
    /// Its findings now in shadow: once live, those it finds again are raised.
    pub open: i64,
}

/// Whether the owner's key applies to `rule`: able to run, neither muted nor quiet for inactivity, and delivering in
/// shadow, because the owner set a shadow trial or the rule came after the project attached.
fn eligible(settings: &Settings, report: Option<&Report>, weekly: &BTreeSet<String>, rule: Rule, at: i64) -> bool {
    rule.configurable() && !settings.muted(rule, at) && !weekly.contains(rule.id())
        && report.is_none_or(|r| r.can_run(rule))
        && config_lifecycle::mode(settings, report, &settings.detector(rule), weekly, at) == Mode::Shadow
}

/// The detectors the owner's key applies to, with their findings in shadow, for the Supervisor screen.
pub(super) fn shadowed(tx: &Transaction, project: &str, settings: &Settings, at: i64) -> Result<Vec<Shadowed>, String> {
    let report = attach::read(tx, project)?;
    let weekly = config_lifecycle::on_weekly(tx, project)?;
    let open: HashMap<String, i64> = rows(tx, "SELECT detector, count(*) FROM supervisor_signals
        WHERE project = ?1 AND state = 'shadow' GROUP BY detector", [project], |r| Ok((r.get(0)?, r.get(1)?)))?
        .into_iter().collect();
    Ok(Rule::ALL.iter().filter(|&&rule| eligible(settings, report.as_ref(), &weekly, rule, at))
        .map(|rule| Shadowed { detector: rule.id().into(), watches: rule.watches(), open: open.get(rule.id()).copied().unwrap_or(0) }).collect())
}

/// The owner's Make live key: records the change, with its replay, and applies it.
pub(super) fn make_live(tx: &Transaction, project: &str, name: &str, at: i64) -> Result<i64, String> {
    let rule = config_changes::rule(name)?;
    let saved = settings::read(tx, project)?;
    let report = attach::read(tx, project)?;
    if !eligible(&saved.settings, report.as_ref(), &config_lifecycle::on_weekly(tx, project)?, rule, at) {
        return Err("Only a detector that is on, not muted and in shadow can be made live.".into());
    }
    let generation = rounds::enabled(tx, project)?.ok_or("The Supervisor is disabled.")?;
    let previous = saved.settings.detectors.get(name).cloned();
    let mut next = previous.clone().unwrap_or_default();
    next.mode = Some(Mode::Live);
    next.owner_live = true;
    let change = config_changes::promotion(name);
    let detector = saved.settings.detector(rule);
    let live = super::Detector { mode: Mode::Live, ..detector.clone() };
    let receipt = config_replay::run(tx, project, at, saved.revision, &change, &detector, &live)?;
    let id: i64 = tx.query_row("INSERT INTO supervisor_config_changes
            (project, detector, class, author, at, generation, revision, proposal, replay, previous, next)
        VALUES (?1, ?2, 'owner', ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10) RETURNING id",
        rusqlite::params![project, name, HUMAN, at, generation, saved.revision, signals::encode(&change)?,
            signals::encode(&receipt)?, signals::encode(&previous)?, signals::encode(&Some(&next))?],
        |r| r.get(0)).map_err(sql)?;
    let revision = config_changes::apply(tx, project, rule, Some(next), saved.revision, at)?;
    // The settings' mode may stay Live, which moves no lifecycle by itself: its inactivity clock starts now.
    config_lifecycle::mode_changed(tx, project, rule, Mode::Live, at)?;
    config_changes::applied(tx, id, revision, at)?;
    Ok(id)
}

#[cfg(test)]
#[path = "config_live_tests.rs"]
mod tests;
