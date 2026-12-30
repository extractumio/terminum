// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Commercial
//! What became of a schedule's firings (`terminum-schedules.md` AC-162 to AC-164): each written with its task, whether
//! that task ever ran, and what the schedule's card says of them. Dispatcher fires (`dispatcher/fire.rs`).

use rusqlite::{OptionalExtension, Transaction};

use super::ops::{self, rows, sql};
use super::schedules::Schedule;

/// A firing skipped, `why`; `missed`: the due times that passed before it. One after another for the same reason
/// are one row counting them all, so a long run under a short cadence writes one (AC-164).
pub fn skipped(tx: &Transaction, s: &Schedule, (due, missed): (i64, i64), why: &str, now: i64) -> Result<(), String> {
    let merged = tx.execute("UPDATE schedule_fires SET missed = missed + ?2 + 1, due_at = ?3, at = ?4
                             WHERE id = (SELECT max(id) FROM schedule_fires WHERE schedule = ?1) AND state = 'skipped' AND why = ?5", rusqlite::params![s.id, missed, due, now, why]).map_err(sql)?;
    if merged == 0 {
        fired(tx, s, (due, missed), None, "skipped", Some(why), now)?;
    }
    Ok(())
}

/// One firing written; its id.
pub fn fired(tx: &Transaction, s: &Schedule, (due, missed): (i64, i64), task: Option<&str>, state: &str, why: Option<&str>, now: i64) -> Result<i64, String> {
    tx.execute("INSERT INTO schedule_fires (schedule, due_at, at, task, state, missed, why) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
               rusqlite::params![s.id, due, now, task, state, missed, why]).map_err(sql)?;
    Ok(tx.last_insert_rowid())
}

/// `schedule`'s newest firing that made a task, by its clock or a press.
pub fn last_run(tx: &Transaction, schedule: &str) -> Result<Option<i64>, String> {
    tx.query_row("SELECT max(id) FROM schedule_fires WHERE schedule = ?1 AND task IS NOT NULL", [schedule], |r| r.get(0)).map_err(sql)
}

/// A firing's task started, or waits for room, with what it was sent (none: not known), kept for the Scheduled page, as
/// a run's own prompt goes once it is taken (AC-164). One whose program ended before this was written stays failed.
pub fn fire_started(tx: &Transaction, fire: i64, prompt: Option<&str>) -> Result<(), String> {
    tx.execute("UPDATE schedule_fires SET state = CASE state WHEN 'made' THEN 'started' ELSE state END, prompt = coalesce(?2, prompt) WHERE id = ?1", (fire, prompt)).map(drop).map_err(sql)
}

/// A press of `task` (its key) takes its slot, or a place in the line: the firing that made it is pressed, by that press and
/// no later one (AC-160, AC-162). Whether it was still to be.
pub fn pressed(tx: &Transaction, task: &str) -> Result<bool, String> {
    tx.execute("UPDATE schedule_fires SET state = 'started' WHERE task = ?1 AND state = 'made'", [task]).map(|n| n > 0).map_err(sql)
}

/// Work on `task` (its key) began: its agent took it, it went to IN PROGRESS again, or a human or an agent linked their
/// session to it. It is a task that ran from then on (AC-162).
pub fn taken(tx: &Transaction, task: &str) -> Result<(), String> {
    tx.execute("UPDATE schedule_fires SET taken = 1 WHERE task = ?1", [task]).map(drop).map_err(sql)
}

/// A start of `task` (its key) failed after its press went through, or its press from its wait was refused: the firing that
/// made it did not start, by the first line of `words`, unless it ran before (AC-162). Whether one was written.
pub fn start_failed(tx: &Transaction, task: &str, words: &str) -> Result<bool, String> {
    tx.execute(&format!("UPDATE schedule_fires SET state = 'failed', why = ?2, boss_due = {OWNER} WHERE task = ?1 AND NOT taken"), (task, words.lines().next())).map(|n| n > 0).map_err(sql)
}

/// The wait of `task` (its key) was called off, `words` saying why: the firing that made it ran nothing, unless its agent took
/// it before or its start failed (AC-162).
pub fn wait_called_off(tx: &Transaction, task: &str, words: &str) -> Result<(), String> {
    tx.execute("UPDATE schedule_fires SET state = 'called off', why = ?2 WHERE task = ?1 AND state = 'started' AND NOT taken", (task, words)).map(drop).map_err(sql)
}

/// What a Boss is still to be told of the firing that made `task` (its key): `boss_due`.
pub fn owed(tx: &Transaction, task: &str) -> Result<Option<String>, String> {
    tx.query_row("SELECT boss_due FROM schedule_fires WHERE task = ?1", [task], |r| r.get(0)).optional().map(Option::flatten).map_err(sql)
}

/// What the firing that made `task` (its key) `owed` a Boss is all it owes: what became of the task since is no failure.
pub fn owes(tx: &Transaction, task: &str, owed: Option<&str>) -> Result<(), String> {
    tx.execute("UPDATE schedule_fires SET boss_due = ?2 WHERE task = ?1", (task, owed)).map(drop).map_err(sql)
}

/// Firing `fire` ends as `state`, `why` saying it, its press not gone through; one pressed or called off before keeps its end
/// (AC-160). Whether it ended so and nobody took its task on meanwhile.
pub fn fire_is(tx: &Transaction, fire: i64, state: &str, why: &str) -> Result<bool, String> {
    tx.query_row(&format!("UPDATE schedule_fires SET state = ?2, why = ?3, boss_due = CASE ?2 WHEN 'failed' THEN {OWNER} END WHERE id = ?1 AND state = 'made' RETURNING NOT taken"), (fire, state, why), |r| r.get(0))
        .optional().map(|own| own.unwrap_or(false)).map_err(sql)
}

/// Firings, of `schedule` alone if given, whose task was made and whose press has not gone through: it is on its way, or
/// terminumd ended between the two (AC-162). Its id, its task, when it was made.
pub fn unstarted(tx: &Transaction, schedule: Option<&str>) -> Result<Vec<(i64, String, i64)>, String> {
    rows(tx, "SELECT f.id, t.slug, f.at FROM schedule_fires f JOIN tasks t ON t.id = f.task WHERE f.state = 'made' AND (?1 IS NULL OR f.schedule = ?1) ORDER BY f.id",
        [schedule], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))
}

/// Over a firing `f` and its task `t`: it did not start or was called off, nor ran since, and it stands FAILED on the board.
const NEVER_RAN: &str = "f.state IN ('failed', 'called off') AND NOT f.taken AND t.status = 'FAILED' AND t.archived_at IS NULL";

/// The tasks of `s` that never ran, by their IDs: its next task takes their place on the board (AC-162).
pub fn never_ran(tx: &Transaction, s: &Schedule) -> Result<Vec<String>, String> {
    rows(tx, &format!("SELECT t.slug FROM schedule_fires f JOIN tasks t ON t.id = f.task WHERE f.schedule = ?1 AND {NEVER_RAN}"), [&s.id], |r| r.get(0))
}

/// A routine's run that failed.
pub struct Failed {
    pub fire: i64,
    /// its schedule's number and title
    pub number: i64,
    pub title: String,
    pub at: i64,
    pub why: String,
}

/// The project a firing's failure is told to: its schedule's, as it failed.
const OWNER: &str = "(SELECT project FROM schedules WHERE id = schedule)";

/// `task` (its key) is FAILED: so is the firing that made it, where it started.
pub fn task_failed(tx: &Transaction, task: &str) -> Result<(), String> {
    tx.execute(&format!("UPDATE schedule_fires SET boss_due = {OWNER} WHERE task = ?1 AND state = 'started'"), [task]).map(drop).map_err(sql)
}

/// The runs of `project`'s schedules that failed, the last first, no digest of its Boss having told of them (`told`;
/// terminum-boss.md AC-324), whatever became of their tasks since. A schedule deleted or moved is no routine of its.
pub fn failed_untold(tx: &Transaction, project: &str) -> Result<Vec<Failed>, String> {
    rows(tx, "SELECT f.id, s.number, s.title, f.at, coalesce(nullif(f.why, ''), (SELECT slug || ' went to FAILED' FROM tasks t WHERE t.id = f.task AND t.project = ?1), 'no reason given')
        FROM schedule_fires f JOIN schedules s ON s.id = f.schedule WHERE f.boss_due = ?1 AND s.project = ?1 AND s.deleted_at IS NULL ORDER BY f.id DESC",
        [project], |r| Ok(Failed { fire: r.get(0)?, number: r.get(1)?, title: r.get(2)?, at: r.get(3)?, why: r.get(4)? }))
}

/// A digest has told of these firings.
pub fn told(tx: &Transaction, fires: &[i64]) -> Result<(), String> {
    fires.iter().try_for_each(|fire| tx.execute("UPDATE schedule_fires SET boss_due = NULL WHERE id = ?1", [fire]).map(drop).map_err(sql))
}

/// `project`'s first Boss begins: no failure before it is told.
pub fn told_before(tx: &Transaction, project: &str) -> Result<(), String> {
    tx.execute("UPDATE schedule_fires SET boss_due = NULL WHERE boss_due = ?1", [project]).map(drop).map_err(sql)
}

/// How many due times of `s` ran nothing since the last firing its agent took or that failed to start, for its card (AC-163):
/// skipped, missed, or called off while its task waited. One that waits or starts now is neither yet.
pub(super) fn ran_nothing(tx: &Transaction, s: &Schedule) -> Result<i64, String> {
    tx.query_row("SELECT coalesce(sum(missed + (state IN ('skipped', 'called off'))), 0) FROM schedule_fires WHERE schedule = ?1
                  AND id > coalesce((SELECT max(id) FROM schedule_fires WHERE schedule = ?1 AND (taken OR state = 'failed')), 0)", [&s.id], |r| r.get(0)).map_err(sql)
}

/// Why the task of `s`'s last firing never ran, for its card (AC-163); none when it did.
pub(super) fn failed_why(tx: &Transaction, s: &Schedule) -> Result<Option<String>, String> {
    let last: Option<(bool, Option<String>)> = tx.query_row(&format!("SELECT {NEVER_RAN}, f.why FROM schedule_fires f JOIN tasks t ON t.id = f.task WHERE f.schedule = ?1 ORDER BY f.id DESC LIMIT 1"),
        [&s.id], |r| Ok((r.get(0)?, r.get(1)?))).optional().map_err(sql)?;
    Ok(last.filter(|(never, _)| *never).and_then(|(_, why)| why))
}

/// A task of `s` that runs, the newest, by its ID (AC-162): one IN PROGRESS whose run is about to be asked for or not over,
/// or one a human runs again whose session starts. A wait for room is no run (`waits::of_schedule`); one left IN PROGRESS
/// with neither stops no firing.
pub fn running_task(tx: &Transaction, s: &Schedule) -> Result<Option<String>, String> {
    // a question before its box leaves a FAILED task there, where a firing's own moves to WAIT FOR HUMAN
    let starts = "SELECT t.slug FROM runs r JOIN run_tasks m ON m.run = r.id JOIN schedule_fires f ON f.task = m.task JOIN tasks t ON t.id = f.task
                  WHERE f.schedule = ?1 AND (r.state IN ('starting', 'typed') OR (r.state = 'asking' AND t.status = 'FAILED')) ORDER BY f.id DESC LIMIT 1";
    if let Some(id) = tx.query_row(starts, [&s.id], |r| r.get(0)).optional().map_err(sql)? {
        return Ok(Some(id));
    }
    // from the few tasks IN PROGRESS to their firings, never through a schedule's whole history
    tx.query_row(&format!("SELECT t.slug FROM tasks t CROSS JOIN schedule_fires f ON f.task = t.id WHERE f.schedule = ?1 AND t.status = 'IN PROGRESS' AND t.archived_at IS NULL
                  AND (f.state = 'made' OR EXISTS (SELECT 1 FROM run_tasks m JOIN runs r ON r.id = m.run WHERE m.task = t.id AND {}))
                  ORDER BY f.id DESC LIMIT 1", crate::dispatcher::runs::STILL), [&s.id], |r| r.get(0)).optional().map_err(sql)
}

/// The task of `s`'s last firing, if it made one, with its status.
pub fn last_task(tx: &Transaction, s: &Schedule) -> Result<Option<ops::Task>, String> {
    let key: Option<String> = tx.query_row("SELECT t.slug FROM schedule_fires f JOIN tasks t ON t.id = f.task WHERE f.schedule = ?1 ORDER BY f.id DESC LIMIT 1", [&s.id], |r| r.get(0))
        .optional().map_err(sql)?;
    key.map(|k| ops::get(tx, &k)).transpose()
}
