// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Commercial
//! A task unanswered in WAIT FOR HUMAN for a day is FAILED (AC-294): nothing waits there without end. Its questions
//! stay on it, and RUN goes on in its conversation (AC-122). One whose agent asked only that the human check its
//! finished result (ask_human's closes, AC-285) is DONE instead: its work is landed, and its result stands.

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
/// What the history of one asked only to check its result says of its move to DONE.
pub(crate) const STANDS: &str = "no answer in 24 hours: its result stands, unchecked by a human";

/// What is due at `now`, FAILED, or DONE where `accepts`: their IDs. The day counts from the last of its move there, a question on it, a
/// human's comment or key's answer that has not moved it on, and its return from the archive. Left alone: one answered
/// and queued for its agent (AC-169), which waits for no human; one whose agent waits in its window (AC-124), its run
/// alive and its slot held either way; one the Supervisor asked on, whose screen lists that decision while it waits
/// (terminum-supervisor.md AC-240); a batch's integration task, which ends with its batch (terminum-integration.md
/// AC-194).
pub fn due(tx: &Transaction, now: i64) -> Result<Vec<String>, String> {
    let (queued, still) = (super::waits::queued_task("t"), super::runs::STILL);
    let found: Vec<(String, String)> = rows(tx, &format!("SELECT t.id, t.slug FROM tasks t WHERE t.archived_at IS NULL AND t.status = 'WAIT FOR HUMAN' AND NOT {queued}
        AND COALESCE((SELECT max(e.at) FROM events e WHERE e.task = t.id AND (e.kind IN ('move', 'archive', 'answer')
            OR (e.kind = 'comment' AND (e.author = ?3 OR json_extract(e.data, '$.questions') IS NOT NULL)))), t.updated_at) <= ?1
        AND NOT EXISTS (SELECT 1 FROM run_tasks m JOIN runs r ON r.id = m.run WHERE m.task = t.id AND r.wait_moved AND {still})
        AND COALESCE((SELECT q.author FROM events q WHERE q.task = t.id AND q.kind = 'comment' AND json_extract(q.data, '$.questions') IS NOT NULL
            ORDER BY q.rowid DESC LIMIT 1), '') NOT LIKE 'supervisor:%'
        ORDER BY t.number LIMIT ?2"), (now - AFTER, MOST, HUMAN), |r| Ok((r.get(0)?, r.get(1)?)))?;
    let mut moved = Vec::new();
    for (key, id) in found {
        if crate::integrate::store::live_by_task(tx, &key)?.is_some() {
            continue;
        }
        if accepts(tx, &key, &id)? {
            ops::move_marked(tx, DISPATCHER, &id, "DONE", Some(("unanswered", STANDS)), now)?;
            super::runs::finished(tx, &key)?;
        } else {
            crate::tasks::failure::fail(tx, DISPATCHER, &id, super::Cause::Unanswered, WORDS, now)?;
        }
        moved.push(id);
    }
    Ok(moved)
}

/// Whether task `id` waits on a question that asked only to check its finished result, and Accept and close would
/// take it: no subtask of its run open (AC-285).
fn accepts(tx: &Transaction, key: &str, id: &str) -> Result<bool, String> {
    let Some(question) = crate::tasks::choices::waiting(tx, &ops::get(tx, id)?)? else { return Ok(false) };
    Ok(crate::tasks::choices::closes(tx, &question)? && super::runs::subtasks_open(tx, key)?.is_empty())
}

/// Tried again at the next beat.
pub(super) async fn beat(app: &Shared) {
    match super::store(app, |tx| due(tx, ops::now())).await {
        Ok(moved) => moved.iter().for_each(|task| crate::tasks::api::told(app, task)),
        Err(e) => tracing::warn!(event = "dispatcher.unanswered", error = %e),
    }
}

#[cfg(test)]
#[path = "unanswered_tests.rs"]
mod tests;
