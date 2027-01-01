// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Commercial
//! Unanswered questions expire after a day. Manual checks have no deadline (AC-294).

use rusqlite::Transaction;

use crate::app::Shared;
use crate::tasks::{choices, comments};
use crate::tasks::ops::{self, rows};
use crate::tasks::store::{DISPATCHER, HUMAN};

/// How long a task waits for its human.
pub(crate) const AFTER: i64 = 24 * 3600;
/// In one beat: a store long unwalked empties over several, holding up nobody.
const MOST: i64 = 200;

/// What its history says; its first line is its line's reason (terminum-kanban.md AC-117).
pub(crate) const WORDS: &str = "No answer in 24 hours.";

/// A task `t` that waits for its human with no end of its own: what the day may fail.
fn waits_alone() -> String {
    let (unanswered, still) = (super::answer::kept::unanswered("t"), super::runs::STILL);
    format!("t.archived_at IS NULL AND t.status = 'WAIT FOR HUMAN' AND {unanswered}
        AND NOT EXISTS (SELECT 1 FROM run_tasks m JOIN runs r ON r.id = m.run WHERE m.task = t.id AND r.wait_moved AND {still})
        AND NOT EXISTS (SELECT 1 FROM events q WHERE q.rowid = ({latest}) AND (q.author LIKE 'supervisor:%'
            OR (json_extract(q.data, '$.question.closes') = 1 AND NOT EXISTS
                (SELECT 1 FROM events n WHERE n.task = t.id AND n.rowid > q.rowid AND {ends}))))",
        latest = comments::latest_question("t.id"), ends = choices::ENDS)
}

/// Whether the task of store key `task` is one the day may fail (its kept answer's day, once that answer ended:
/// answer_later.rs).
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
    let found: Vec<(String, String)> = rows(tx, &format!("SELECT t.id, t.slug FROM tasks t WHERE {}
        AND COALESCE((SELECT max(e.at) FROM events e WHERE e.task = t.id AND (e.kind IN ('move', 'archive', 'answer') OR {}
            OR (e.kind = 'comment' AND (e.author = ?3 OR json_extract(e.data, '$.questions') IS NOT NULL)))), t.updated_at) <= ?1
        ORDER BY t.number LIMIT ?2", waits_alone(), super::answer::kept::ended("e")), (now - AFTER, MOST, HUMAN), |r| Ok((r.get(0)?, r.get(1)?)))?;
    let mut failed = Vec::new();
    for (key, id) in found {
        if crate::integrate::store::live_by_task(tx, &key)?.is_some() {
            continue;
        }
        crate::tasks::failure::fail(tx, DISPATCHER, &id, super::Cause::Unanswered, WORDS, now)?;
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
