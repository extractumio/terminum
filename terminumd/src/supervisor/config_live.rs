// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Commercial
//! AC-253: a detector delivering in shadow becomes live by the owner's key alone, as a versioned change with its
//! replay and one-key revert. No rating is asked for, and nothing makes a detector live by itself.

use rusqlite::Transaction;
use serde::Serialize;

use crate::tasks::{ops::sql, store::HUMAN};

use super::{Mode, Rule, attach, config_changes, config_lifecycle, config_replay, rounds, settings, signals};

#[derive(Debug, PartialEq, Serialize)]
pub(super) struct Shadowed {
    pub detector: String,
    /// Its findings now in shadow: once live, those it finds again are raised.
    pub open: i64,
}

/// The detectors the owner's key applies to: on, able to run, neither muted nor quiet for inactivity, delivering in
/// shadow, because the owner set a shadow trial or the rule came after the project attached.
pub(super) fn shadowed(tx: &Transaction, project: &str, at: i64) -> Result<Vec<Shadowed>, String> {
    let settings = settings::read(tx, project)?.settings;
    let report = attach::read(tx, project)?;
    let weekly = config_lifecycle::on_weekly(tx, project)?;
    let mut out = Vec::new();
    for &rule in Rule::ALL {
        let detector = settings.detector(rule);
        if !rule.configurable() || detector.mode == Mode::Off || settings.muted(rule, at) || weekly.contains(rule.id())
            || report.as_ref().is_some_and(|r| !r.can_run(rule))
            || config_lifecycle::mode(&settings, report.as_ref(), &detector, &weekly, at) != Mode::Shadow
        {
            continue;
        }
        let open = tx.query_row("SELECT count(*) FROM supervisor_signals WHERE project = ?1 AND detector = ?2 AND state = 'shadow'",
            (project, rule.id()), |r| r.get(0)).map_err(sql)?;
        out.push(Shadowed { detector: rule.id().into(), open });
    }
    Ok(out)
}

/// The owner's Make live key: records the change, with its replay, and applies it.
pub(super) fn make_live(tx: &Transaction, project: &str, name: &str, at: i64) -> Result<i64, String> {
    let rule = config_changes::rule(name)?;
    if !shadowed(tx, project, at)?.iter().any(|s| s.detector == name) {
        return Err("Only a detector that is on, not muted and in shadow can be made live.".into());
    }
    let generation = rounds::enabled(tx, project)?.ok_or("The Supervisor is disabled.")?;
    let saved = settings::read(tx, project)?;
    let previous = saved.settings.detectors.get(name).cloned();
    let mut next = previous.clone().unwrap_or_default();
    next.mode = Some(Mode::Live);
    next.owner_live = true;
    let change = config_changes::promotion(name);
    let detector = saved.settings.detector(rule);
    let live = super::Detector { mode: Mode::Live, ..detector.clone() };
    let receipt = config_replay::run(tx, project, at, saved.revision, &change, &detector, &live)?;
    let revision = config_changes::apply(tx, project, rule, Some(next.clone()), saved.revision, at)?;
    // The settings' mode may stay Live, which moves no lifecycle by itself: its inactivity clock starts now.
    config_lifecycle::mode_changed(tx, project, rule, Mode::Live, at)?;
    tx.query_row("INSERT INTO supervisor_config_changes (project, detector, class, author, at, generation, revision,
            proposal, replay, previous, next, applied_at, applied_revision, decision)
        VALUES (?1, ?2, 'owner', ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?4, ?11, 'applied') RETURNING id",
        rusqlite::params![project, name, HUMAN, at, generation, saved.revision, signals::encode(&change)?,
            signals::encode(&receipt)?, signals::encode(&previous)?, signals::encode(&Some(next))?, revision],
        |r| r.get(0)).map_err(sql)
}

#[cfg(test)]
#[path = "config_live_tests.rs"]
mod tests;
