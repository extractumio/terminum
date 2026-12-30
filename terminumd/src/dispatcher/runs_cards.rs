// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Commercial
//! What the board's cards say of their tasks' newest runs (`terminum-dispatcher.md` AC-123, AC-138, AC-157).

use std::collections::HashMap;

use rusqlite::Transaction;

use super::{listed_keys, STARTING};
use crate::tasks::ops::rows;

/// What a card says of its task's run: starting, asking, or `no_result`: DONE by a move, with no result from the agent (AC-123).
pub fn card_marks(tx: &Transaction, keys: &[&str]) -> Result<HashMap<String, String>, String> {
    Ok(rows(tx, &format!("SELECT m.task, CASE WHEN {STARTING} THEN r.state ELSE 'no_result' END FROM run_tasks m JOIN runs r ON r.id = m.run JOIN tasks t ON t.id = m.task
              WHERE m.task IN (SELECT value FROM json_each(?1)) AND m.rowid = (SELECT MAX(rowid) FROM run_tasks WHERE task = m.task)
                AND ({STARTING} OR (t.status = 'DONE' AND m.result = 0 AND t.archived_at IS NULL))"), [listed_keys(keys)], |r| Ok((r.get(0)?, r.get(1)?)))?.into_iter().collect())
}

/// The agent each of `keys` stays on, and its conversation: its newest run's, as that run knew it (AC-138, AC-157).
pub fn card_agents(tx: &Transaction, keys: &[&str]) -> Result<HashMap<String, serde_json::Value>, String> {
    Ok(rows(tx, "SELECT m.task, r.agent_id, r.agent_name, r.agent_color, r.agent_session FROM run_tasks m JOIN runs r ON r.id = m.run
              WHERE m.task IN (SELECT value FROM json_each(?1)) AND m.rowid = (SELECT MAX(rowid) FROM run_tasks WHERE task = m.task)", [listed_keys(keys)],
            |r| Ok((r.get(0)?, serde_json::json!({"id": r.get::<_, String>(1)?, "name": r.get::<_, String>(2)?, "color": r.get::<_, i64>(3)?, "conversation": r.get::<_, Option<String>>(4)?}))))?.into_iter().collect())
}
