// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Commercial
//! A task unanswered in WAIT FOR HUMAN for a day is FAILED (AC-294): nothing waits there without end. Its questions
//! stay on it, and RUN goes on in its conversation (AC-122).

use rusqlite::Transaction;

use crate::app::Shared;
use crate::tasks::ops::{self, rows};
use crate::tasks::store::DISPATCHER;

/// How long a task waits for its human.
pub const AFTER: i64 = 24 * 3600;
/// In one beat: a store long unwalked empties over several, holding up nobody.
const MOST: i64 = 200;

/// What its history says; its first line is its line's reason (terminum-kanban.md AC-117).
pub(crate) const WORDS: &str = "No answer in 24 hours.\nWhat it asked stays above: comment with your answer and press RUN, and it goes on in its conversation.";

/// What is due at `now`, FAILED: their IDs. The day counts from its move there, a later question or its return from
/// the archive. Never one answered and queued for its agent (AC-169), which
/// waits for no human, nor a batch's integration task, which ends with its batch (terminum-integration.md AC-194).
pub fn due(tx: &Transaction, now: i64) -> Result<Vec<String>, String> {
    let queued = super::waits::queued_task("t");
    let found: Vec<(String, String)> = rows(tx, &format!("SELECT t.id, t.slug FROM tasks t WHERE t.archived_at IS NULL AND t.status = 'WAIT FOR HUMAN' AND NOT {queued}
        AND COALESCE((SELECT max(e.at) FROM events e WHERE e.task = t.id
            AND (e.kind IN ('move', 'archive') OR (e.kind = 'comment' AND json_extract(e.data, '$.questions') IS NOT NULL))), t.updated_at) <= ?1
        AND NOT EXISTS (SELECT 1 FROM integration_batches b WHERE b.task = t.id AND b.state NOT IN ('ended', 'given up'))
        ORDER BY t.number LIMIT ?2"), (now - AFTER, MOST), |r| Ok((r.get(0)?, r.get(1)?)))?;
    for (key, id) in &found {
        ops::move_to(tx, DISPATCHER, id, "FAILED", now)?;
        ops::log(tx, key, DISPATCHER, "why", WORDS, None, now)?;
    }
    Ok(found.into_iter().map(|(_, id)| id).collect())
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
