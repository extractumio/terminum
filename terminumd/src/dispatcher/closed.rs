// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Commercial
//! A task IN PROGRESS whose session closed is FAILED (terminum-kanban.md AC-113): nobody works on it any more, so it
//! never stays in progress. Dispatcher's own runs fail theirs by their walk (AC-123); this takes the others', a session
//! a human or an agent linked, once its server's full list lacks it or the server started anew.

use std::collections::HashSet;

use rusqlite::Transaction;

use crate::tasks::ops::{self, rows};
use crate::tasks::store::DISPATCHER;

/// Why a task left IN PROGRESS when its session closed.
pub const SESSION_CLOSED: &str = "Its session closed with this task open, without a result. RUN takes it up again.";

/// A list read takes up to this long (over ssh): one read within it of a task's last move or link may predate the
/// pane the task names, so such a task waits for a later list (each server's is read at least every 30 s).
fn settle() -> i64 {
    60 / super::scale()
}

/// The tasks IN PROGRESS linked to panes of the server of `prefix` that its full list (`every`, every pane it has)
/// lacks: their sessions closed. How many moved.
pub fn sessions_closed(tx: &Transaction, prefix: &str, every: &HashSet<String>, now: i64) -> Result<usize, String> {
    let like = format!("{}%", crate::tasks::query::like_escaped(prefix));
    let open: Vec<(String, String)> = rows(tx, "SELECT t.id, t.session_key FROM tasks t
        WHERE t.archived_at IS NULL AND t.status = 'IN PROGRESS' AND t.session_key LIKE ?1 ESCAPE '\\'
        AND coalesce((SELECT max(e.at) FROM events e WHERE e.task = t.id AND e.kind IN ('session', 'move')), 0) <= ?2",
        (like, now - settle()), |r| Ok((r.get(0)?, r.get(1)?)))?;
    let mut moved = 0;
    for (task, key) in open {
        if !every.contains(&key) && session_ended(tx, &task, now)? {
            moved += 1;
        }
    }
    Ok(moved)
}

/// Task `task` (its store key), its session gone, FAILED when it is IN PROGRESS. One a Dispatcher run still holds is
/// left to its walk, which fails it or resumes it (AC-123, AC-205); a live batch's integration task ends with its
/// batch (terminum-integration.md AC-194). Whether it moved.
pub fn session_ended(tx: &Transaction, task: &str, now: i64) -> Result<bool, String> {
    let t = ops::get(tx, task)?;
    if t.status != "IN PROGRESS" || t.archived_at.is_some() || super::runs::still_open(tx, task)?.is_some()
        || crate::integrate::store::live_by_task(tx, task)?.is_some() {
        return Ok(false);
    }
    ops::move_to(tx, DISPATCHER, task, "FAILED", now)?;
    ops::log(tx, task, DISPATCHER, "why", SESSION_CLOSED, None, now)?;
    Ok(true)
}
