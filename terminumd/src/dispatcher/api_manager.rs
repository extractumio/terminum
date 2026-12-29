// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Commercial
//! What an agent's press may not do, a manager's or the Boss's: start a DONE task again but by an explicit reopen
//! (AC-179); the Boss's: go on over a question of the owner's (terminum-boss.md AC-326), or start what the Supervisor
//! made for a human or the project's manager to start (terminum-supervisor.md AC-238).

use rusqlite::Transaction;

use super::Press;
use crate::dispatcher::runs;
use crate::supervisor::task_policy;
use crate::tasks::voice::Voice;
use crate::tasks::{closeout, ops, ops::Task};

impl Press {
    /// Read the current status in the transaction preparing or admitting the press, before any change.
    pub(in crate::dispatcher) fn manager_allows(&self, tx: &Transaction, id: &str) -> Result<(), String> {
        if Voice::of(self.by()) == Voice::Boss { boss_allows(tx, id)?; }
        if self.manager.is_none() || self.manager_reopen { return Ok(()) }
        let task = ops::get(tx, id)?;
        if task.status != "DONE" { return Ok(()) }
        let evidence = completion(tx, &task.key)?.map(|(line, at)| format!(" ({line}; {at})")).unwrap_or_default();
        Err(format!("{} is DONE{evidence}. To run it again on purpose, call run_task with reopen \"yes\".", task.id))
    }
}

/// Task `id` and those its run would bring: a subtask, another task its live session holds.
fn with_it(tx: &Transaction, id: &str) -> Result<Vec<Task>, String> {
    let main = ops::get(tx, id)?;
    let session = runs::last_of(tx, &main.key)?.filter(|r| !r.is_over()).map(|r| r.open).unwrap_or_default();
    let beside = session.iter().map(|id| ops::get(tx, id)).collect::<Result<Vec<_>, _>>()?;
    let brought = crate::tasks::family::to_do(tx, &main.key)?;
    Ok([main].into_iter().chain(brought).chain(beside).collect())
}

/// Whether task `id`, or one its run would bring, waits or failed on a question no human answered: until the Boss answers
/// by a rule, none of its runs goes on over one.
pub(crate) fn asks_the_owner(tx: &Transaction, id: &str) -> Result<bool, String> {
    for t in with_it(tx, id)? {
        if matches!(t.status.as_str(), "WAIT FOR HUMAN" | "FAILED") && ops::answers(tx, &t.id)?.is_some_and(|said| said.is_empty()) {
            return Ok(true);
        }
    }
    Ok(false)
}

/// Of task `id` and those its run would bring, none waits for its owner's answer, and none is the Supervisor's to have
/// started by a human or the project's manager.
fn boss_allows(tx: &Transaction, id: &str) -> Result<(), String> {
    if asks_the_owner(tx, id)? {
        return Err("This question is the owner's: prepare it with add_comment.".into());
    }
    with_it(tx, id)?.iter().try_for_each(|t| task_policy::not_a_persons(tx, t))
}

/// The newest landing or result line, skipping later unrelated comments; return only that line.
fn completion(tx: &Transaction, key: &str) -> Result<Option<(String, String)>, String> {
    let mut statement = tx.prepare_cached("SELECT coalesce(text, ''), strftime('%H:%M', at, 'unixepoch', 'localtime'),
        coalesce(json_extract(data, '$.left') = 'landed', 0) FROM events
        WHERE task = ?1 AND kind = 'comment' ORDER BY at DESC, rowid DESC").map_err(ops::sql)?;
    let mut rows = statement.query([key]).map_err(ops::sql)?;
    while let Some(row) = rows.next().map_err(ops::sql)? {
        let (text, at, landed): (String, String, bool) = (row.get(0).map_err(ops::sql)?, row.get(1).map_err(ops::sql)?, row.get(2).map_err(ops::sql)?);
        let line = if landed {
            text.lines().map(str::trim).find(|line| !line.is_empty()).map(str::to_string)
        } else {
            closeout::outcome(&text).filter(|line| !line.trim().is_empty()).map(|line| format!("Outcome: {}", line.trim()))
        };
        if let Some(line) = line {
            return Ok(Some((line, at)));
        }
    }
    Ok(None)
}
