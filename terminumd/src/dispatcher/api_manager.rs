// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Commercial
//! What an agent's press may not do, a manager's or the Boss's: start a DONE task again but by an explicit reopen
//! (AC-179); the Boss's: go on over a question of the owner's (terminum-boss.md AC-326), or start what the Supervisor
//! made for a human or the project's manager to start (terminum-supervisor.md AC-238).

use rusqlite::Transaction;

use super::Press;
use crate::boss::answers;
use crate::boss::led::Place;
use crate::dispatcher::{runs, waits};
use crate::supervisor::task_policy;
use crate::tasks::voice::Voice;
use crate::tasks::{closeout, ops, ops::Task};

impl Press {
    /// The same in the transaction that admits the press, of each of `tasks` as they were read before: what goes with the
    /// first may have changed since, and a Boss's press takes none of the others unjudged.
    pub(in crate::dispatcher) fn allows(&self, tx: &Transaction, tasks: &[Task]) -> Result<(), String> {
        if Voice::of(self.by()) == Voice::Boss { self.boss_allows(tx, &tasks.iter().map(|t| t.id.clone()).collect::<Vec<_>>())?; }
        self.manager_allows(tx, &tasks[0].id)
    }

    /// Read the current status in the transaction preparing or admitting the press, before any change.
    pub(in crate::dispatcher) fn manager_allows(&self, tx: &Transaction, id: &str) -> Result<(), String> {
        if Voice::of(self.by()) == Voice::Boss { self.boss_allows(tx, &[id.to_string()])?; }
        if self.manager.is_none() { return Ok(()) }
        // going on would take a held one out of the queue, which is the owner's to do (terminum-boss.md AC-327)
        goes_with(tx, id)?.iter().try_for_each(|t| crate::integrate::held::keeps(tx, t))?;
        if self.manager_reopen { return Ok(()) }
        let task = ops::get(tx, id)?;
        if task.status != "DONE" { return Ok(()) }
        let evidence = completion(tx, &task.key)?.map(|(line, at)| format!(" ({line}; {at})")).unwrap_or_default();
        Err(format!("{} is DONE{evidence}. To run it again on purpose, call run_task with reopen \"yes\".", task.id))
    }

    /// Of the tasks `ids` and those their run would bring, and in the conversation the first would go on in, no question waits for its owner
    /// but the one this press answers by a rule, and none was decided by them (AC-326); no human's own RUN waits for a slot;
    /// and none is the Supervisor's to have started by a human or the project's manager.
    fn boss_allows(&self, tx: &Transaction, ids: &[String]) -> Result<(), String> {
        let task = ops::get(tx, &ids[0])?;
        let last = runs::last_of(tx, &task.key)?;
        let place = match &last { Some(run) if !self.fresh => Place { conversation: run.agent_session.as_deref(), pane: run.pane_key.as_deref() }, _ => Place::default() };
        answers::may(tx, &task.project, ids, place, self.by_rule.as_ref())?;
        for t in ids.iter().map(|id| goes_with(tx, id)).collect::<Result<Vec<_>, _>>()?.concat() {
            if waits::protecting(tx, &t.key)?.is_some_and(|w| w.by_human() && !w.for_tasks()) {
                return Err(format!("The owner's own RUN of {} waits for a slot: it goes first.", t.id));
            }
            if !self.by_rule.as_ref().is_some_and(answers::Answer::is_his) { task_policy::not_a_persons(tx, &t)?; }
        }
        Ok(())
    }
}

/// Task `id` and those its run would bring: a subtask, another task its live session holds.
pub(crate) fn goes_with(tx: &Transaction, id: &str) -> Result<Vec<Task>, String> {
    let main = ops::get(tx, id)?;
    let session = runs::last_of(tx, &main.key)?.filter(|r| !r.is_over()).map(|r| r.open).unwrap_or_default();
    let beside = session.iter().map(|id| ops::get(tx, id)).collect::<Result<Vec<_>, _>>()?;
    let brought = crate::tasks::family::to_do(tx, &main.key)?;
    Ok([main].into_iter().chain(brought).chain(beside).collect())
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
