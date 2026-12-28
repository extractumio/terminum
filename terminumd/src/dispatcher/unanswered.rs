// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Commercial
//! A task unanswered in WAIT FOR HUMAN for a day is FAILED (AC-294): nothing waits there without end. Its questions
//! stay on it, and RUN goes on in its conversation (AC-122). One that asked only to check a finished result fails
//! too, saying so: no clock makes a task DONE (AC-123), a human does.

use rusqlite::Transaction;

use crate::app::Shared;
use crate::tasks::ops::{self, rows};
use crate::tasks::store::{DISPATCHER, HUMAN};

/// How long a task waits for its human.
pub(crate) const AFTER: i64 = 24 * 3600;
/// In one beat: a store long unwalked empties over several, holding up nobody.
const MOST: i64 = 200;

/// What its history says; its first line is its line's reason (terminum-kanban.md AC-117).
pub(crate) const WORDS: &str = "No answer in 24 hours.";
/// Its words for a question that asked only to check a finished result (ask_human's closes, AC-285).
pub(crate) const UNCHECKED: &str = "No answer in 24 hours to a check of its result, which its agent says is landed: move it to DONE if it holds.";

/// A task `t` that waits for its human with no end of its own: what the day may fail.
fn waits_alone() -> String {
    let (queued, still) = (super::waits::queued_task("t"), super::runs::STILL);
    format!("t.archived_at IS NULL AND t.status = 'WAIT FOR HUMAN' AND NOT {queued}
        AND NOT EXISTS (SELECT 1 FROM run_tasks m JOIN runs r ON r.id = m.run WHERE m.task = t.id AND r.wait_moved AND {still})
        AND COALESCE((SELECT q.author FROM events q WHERE q.task = t.id AND q.kind = 'comment' AND json_extract(q.data, '$.questions') IS NOT NULL
            ORDER BY q.rowid DESC LIMIT 1), '') NOT LIKE 'supervisor:%'")
}

/// Whether the task of store key `task` is one the day may fail (its kept answer's day, answer_later.rs).
pub(super) fn may_fail(tx: &Transaction, task: &str) -> Result<bool, String> {
    let waits: bool = tx.query_row(&format!("SELECT EXISTS (SELECT 1 FROM tasks t WHERE t.id = ?1 AND {})", waits_alone()), [task], |r| r.get(0)).map_err(ops::sql)?;
    Ok(waits && crate::integrate::store::live_by_task(tx, task)?.is_none())
}

/// What is due at `now`, FAILED: their IDs. The day counts from the last of its move there, a question on it, a
/// human's comment or key's answer that has not moved it on, a kept answer's end without going (AC-285), and its
/// return from the archive. Left alone: one answered and queued for its agent (AC-169), which waits for no human; one
/// with an answer kept for its session, which has a day of its own (answer_later.rs); one whose agent waits in its
/// window (AC-124), its run alive and its slot held either way; one the Supervisor asked on, whose screen lists that
/// decision while it waits (terminum-supervisor.md AC-240); a batch's integration task, which ends with its batch
/// (terminum-integration.md AC-194).
pub fn due(tx: &Transaction, now: i64) -> Result<Vec<String>, String> {
    let found: Vec<(String, String)> = rows(tx, &format!("SELECT t.id, t.slug FROM tasks t WHERE {} AND {}
        AND COALESCE((SELECT max(e.at) FROM events e WHERE e.task = t.id AND (e.kind IN ('move', 'archive', 'answer') OR {}
            OR (e.kind = 'comment' AND (e.author = ?3 OR json_extract(e.data, '$.questions') IS NOT NULL)))), t.updated_at) <= ?1
        ORDER BY t.number LIMIT ?2", waits_alone(), super::answer::kept::none_kept("t"), super::answer::kept::ended("e")), (now - AFTER, MOST, HUMAN), |r| Ok((r.get(0)?, r.get(1)?)))?;
    let mut failed = Vec::new();
    for (key, id) in found {
        if crate::integrate::store::live_by_task(tx, &key)?.is_some() {
            continue;
        }
        let checks = match crate::tasks::choices::waiting(tx, &ops::get(tx, &id)?)? {
            Some(question) => crate::tasks::choices::closes(tx, &question)?,
            None => false,
        };
        crate::tasks::failure::fail(tx, DISPATCHER, &id, super::Cause::Unanswered, if checks { UNCHECKED } else { WORDS }, now)?;
        failed.push(id);
    }
    Ok(failed)
}

/// Tried again at the next beat.
pub(super) async fn beat(app: &Shared) {
    match super::store(app, |tx| due(tx, ops::now())).await {
        Ok(failed) => failed.iter().for_each(|task| crate::tasks::api::told(app, task)),
        Err(e) => tracing::warn!(event = "dispatcher.unanswered", error = %e),
    }
}

#[cfg(test)]
#[path = "unanswered_tests.rs"]
mod tests;
