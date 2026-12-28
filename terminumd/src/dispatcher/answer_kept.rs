// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Commercial
//! An answer its session could not take at the press, kept until it can (`terminum-dispatcher.md` AC-285): one a
//! task, in the store, so it outlives terminumd. The row holds the press alone: its comment and its option are
//! written when it goes, so no agent reads an answer that was not delivered and Cancel leaves nothing behind. A kept
//! answer is no typing: what types is the walk's try (`answer_later.rs`), through the same gate as a press.

use std::collections::HashMap;

use rusqlite::{OptionalExtension, Transaction};

use super::Press;
use crate::tasks::ops::{self, rows, sql};

/// A second press while one is kept.
pub(super) const ALREADY: &str = "An answer is already kept for its session: cancel it first.";

/// One kept answer.
#[derive(Clone, Debug)]
pub(super) struct Kept {
    /// its task's store key
    pub task: String,
    /// the pane it is for: the task linked to another since ends it
    pub session: String,
    /// the press, as the page sent it
    pub press: Press,
    /// why it did not go at its last try
    pub why: String,
    /// a try claimed it and did not say how it ended: terminumd stopped, or could not write, while typing it
    pub typing: bool,
    pub at: i64,
}

type Row = (String, String, String, String, bool, i64);
const SELECT: &str = "SELECT task, session, body, why, typing, at FROM answer_waits";

fn of_row(r: &rusqlite::Row) -> rusqlite::Result<Row> {
    Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?, r.get(5)?))
}

/// The row as a kept answer, or, where this terminumd does not read its press, the press as the store holds it.
fn read((task, session, body, why, typing, at): Row) -> Result<Kept, String> {
    match serde_json::from_str(&body) {
        Ok(press) => Ok(Kept { task, session, press, why, typing, at }),
        Err(_) => Err(body),
    }
}

/// The tasks with a kept answer, by their store keys, the oldest answer first.
pub(super) fn tasks(tx: &Transaction) -> Result<Vec<String>, String> {
    rows(tx, "SELECT task FROM answer_waits ORDER BY at, rowid", [], |r| r.get(0))
}

/// What is kept for the task of store key `task`: the answer, or, of one not read, its press as the store holds it.
pub(super) fn held(tx: &Transaction, task: &str) -> Result<Option<Result<Kept, String>>, String> {
    Ok(tx.query_row(&format!("{SELECT} WHERE task = ?1"), [task], of_row).optional().map_err(sql)?.map(read))
}

/// The answer kept for the task of store key `task`.
pub(super) fn of_task(tx: &Transaction, task: &str) -> Result<Option<Kept>, String> {
    held(tx, task)?.map(|row| row.map_err(|_| "Its kept answer is not read: the next walk ends it.".to_string())).transpose()
}

/// Whether an answer is kept for `task`.
pub(super) fn has(tx: &Transaction, task: &str) -> Result<bool, String> {
    tx.query_row("SELECT EXISTS (SELECT 1 FROM answer_waits WHERE task = ?1)", [task], |r| r.get(0)).map_err(sql)
}

/// Keeps `press` for `task`'s `session`, `why` it did not go now.
pub(super) fn add(tx: &Transaction, task: &str, session: &str, press: &Press, why: &str, at: i64) -> Result<(), String> {
    let body = serde_json::to_string(press).map_err(|e| e.to_string())?;
    tx.execute("INSERT INTO answer_waits (task, session, body, why, at) VALUES (?1, ?2, ?3, ?4, ?5)", (task, session, body, why, at)).map(drop).map_err(sql)
}

/// A try takes `task`'s kept answer before tmux is touched; refused when it is gone or taken.
pub(super) fn claim(tx: &Transaction, task: &str) -> Result<(), String> {
    match tx.execute("UPDATE answer_waits SET typing = 1 WHERE task = ?1 AND typing = 0", [task]).map_err(sql)? {
        0 => Err("Its kept answer is gone.".to_string()),
        _ => Ok(()),
    }
}

/// The try typed nothing: the answer waits on.
pub(super) fn release(tx: &Transaction, task: &str) -> Result<(), String> {
    tx.execute("UPDATE answer_waits SET typing = 0 WHERE task = ?1", [task]).map(drop).map_err(sql)
}

/// The kept answer of `task` ends: it went, or was called off.
pub(super) fn remove(tx: &Transaction, task: &str) -> Result<bool, String> {
    tx.execute("DELETE FROM answer_waits WHERE task = ?1", [task]).map(|n| n > 0).map_err(sql)
}

/// The kept answer of `task` ends without going, by `author` (terminum, or the human's Cancel), `words` saying so on
/// it: that line's event, or none where no answer was kept. Its line asks for the human again (tasks/marks.rs: a line
/// once seen would stay silent), and its day without an answer counts from now (`ended`).
pub(super) fn call_off(tx: &Transaction, task: &str, author: &str, words: &str) -> Result<Option<String>, String> {
    if !remove(tx, task)? {
        return Ok(None);
    }
    tx.execute("UPDATE tasks SET line_seen = NULL WHERE id = ?1", [task]).map_err(sql)?;
    ops::log(tx, task, author, "told", words, Some(&serde_json::json!({"answer_kept": "ended"})), ops::now()).map(Some)
}

/// SQL: event `e` is the line of a kept answer that ended without going: a day without an answer counts from it
/// (unanswered.rs), as from a human's key that did not move the task on.
pub(crate) fn ended(e: &str) -> String {
    format!("({e}.kind = 'told' AND json_extract({e}.data, '$.answer_kept') IS NOT NULL)")
}

/// Why `task`'s kept answer did not go at this try; whether that changed what its card says.
pub(super) fn say(tx: &Transaction, task: &str, why: &str) -> Result<bool, String> {
    tx.execute("UPDATE answer_waits SET why = ?2 WHERE task = ?1 AND why <> ?2", (task, why)).map(|n| n > 0).map_err(sql)
}

/// SQL: task `t` of WAIT FOR HUMAN is unanswered: no answer is queued for its agent (AC-169) nor kept for its
/// session; an answered one waits for no human (unanswered.rs, tasks/marks.rs, the Supervisor's measure).
pub(crate) fn unanswered(t: &str) -> String {
    format!("(NOT {} AND NOT EXISTS (SELECT 1 FROM answer_waits k WHERE k.task = {t}.id))", crate::dispatcher::waits::queued_task(t))
}

/// What each card of `keys` says of its kept answer: why it has not gone yet.
pub fn on_cards(tx: &Transaction, keys: &[&str]) -> Result<HashMap<String, String>, String> {
    if keys.is_empty() {
        return Ok(HashMap::new());
    }
    Ok(rows(tx, "SELECT task, why FROM answer_waits WHERE task IN (SELECT value FROM json_each(?1))",
        [crate::dispatcher::runs::listed_keys(keys)], |r| Ok((r.get(0)?, r.get(1)?)))?.into_iter().collect())
}
