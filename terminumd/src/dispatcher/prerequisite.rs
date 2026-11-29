// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Commercial
//! AC-210: a registered dependency wait supplies the choice that otherwise needs a picking round.
use rusqlite::Transaction;
use super::{auto::over_limit, pool, press};
use crate::tasks::{agents, auto::{self, Candidate, Setting}, ops::{self, Task}};

#[derive(Clone, Debug, PartialEq)]
pub(super) struct Pick {
    pub project: String,
    pub task: Candidate,
}

/// Read both the durable wait and current Auto-Dispatch eligibility. A Blocked by link alone is advisory.
pub(super) fn pick(tx: &Transaction, project: &str, setting: &Setting, only: Option<&str>, at: i64) -> Result<Option<Pick>, String> {
    let waiting: bool = tx.query_row("SELECT EXISTS(SELECT 1 FROM run_waits WHERE project = ?1 AND after IS NOT NULL)",
        [project], |r| r.get(0)).map_err(ops::sql)?;
    if !waiting || !setting.on || auto::started_in_day(tx, project, at)? >= setting.day_most {
        return Ok(None);
    }
    let candidates = auto::prerequisites(tx, project, setting, at, only)?;
    if candidates.is_empty() { return Ok(None); }
    let slots = pool::Slots::read(tx)?;
    let spent = super::usage::of_agents(tx, at)?;
    for task in candidates {
        let Some(agent) = agents::in_project(tx, &task.agent, project)? else { continue };
        let family = press::members(tx, &task.id, &[])?;
        if over_limit(&spent, &agent).is_none()
            && super::api::no_room(tx, &slots, &agent, project, (&family[0], family.len() == 1), None)?.is_none() {
            return Ok(Some(Pick { project: project.into(), task }));
        }
    }
    Ok(None)
}

pub(super) const PREPARING: &str = "A Run is already being prepared.";

impl Pick {
    pub(super) fn current(&self, tx: &Transaction, at: i64) -> Result<bool, String> {
        let setting = auto::setting(tx, &self.project)?;
        Ok(setting.on && auto::tripped(tx, &self.project, setting.on_at)?.is_none()
            && pick(tx, &self.project, &setting, Some(&self.task.id), at)?.as_ref() == Some(self))
    }

    /// The grant, membership, task, executor and limits must still hold in the transaction creating the run.
    pub(super) fn admits(&self, tx: &Transaction, tasks: &[Task], at: i64) -> Result<bool, String> {
        if !self.current(tx, at)? {
            return Ok(false);
        }
        Ok(press::members(tx, &self.task.id, &[])?.iter().map(|t| &t.key).eq(tasks.iter().map(|t| &t.key)))
    }

    pub(super) fn failed(&self, tx: &Transaction, error: &str, at: i64) -> Result<Option<String>, String> {
        if error == PREPARING || !self.current(tx, at)? { return Ok(None); }
        let why = format!("it could not start prerequisite {}: {error}", self.task.id);
        auto::turn_off(tx, &self.project, &why)?;
        Ok(Some(why))
    }

    pub(super) fn record(&self, tx: &Transaction, at: i64) -> Result<(), String> {
        auto::started(tx, &self.task.key, None, &self.project, at)?;
        let words = format!("Auto-Dispatcher started this prerequisite because {} waits for it.", self.task.waiter.as_deref().ok_or("The prerequisite has no waiting task.")?);
        ops::log(tx, &self.task.key, super::DISPATCHER, "why", &words, None, at).map(drop)
    }
}
