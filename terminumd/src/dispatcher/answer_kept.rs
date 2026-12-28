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

fn read((task, session, body, why, typing, at): Row) -> Result<Kept, String> {
    let press = serde_json::from_str(&body).map_err(|e| format!("a kept answer is not read: {e}"))?;
    Ok(Kept { task, session, press, why, typing, at })
}

/// Every kept answer, oldest first.
pub(super) fn all(tx: &Transaction) -> Result<Vec<Kept>, String> {
    rows(tx, &format!("{SELECT} ORDER BY at, rowid"), [], of_row)?.into_iter().map(read).collect()
}

/// The answer kept for the task of store key `task`.
pub(super) fn of_task(tx: &Transaction, task: &str) -> Result<Option<Kept>, String> {
    tx.query_row(&format!("{SELECT} WHERE task = ?1"), [task], of_row).optional().map_err(sql)?.map(read).transpose()
}

/// Whether an answer is kept for `task`.
pub(super) fn has(tx: &Transaction, task: &str) -> Result<bool, String> {
    tx.query_row("SELECT EXISTS (SELECT 1 FROM answer_waits WHERE task = ?1)", [task], |r| r.get(0)).map_err(sql)
}

/// Keeps `press` for `task`'s `session`, `why` it did not go now.
pub(super) fn add(tx: &Transaction, task: &str, session: &str, press: &Press, why: &str, at: i64) -> Result<(), String> {
    let body = serde_json::to_string(press).map_err(|e| e.to_string())?;
    tx.execute("INSERT INTO answer_waits (task, question, session, body, why, at) VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
        (task, &press.answered.question, session, body, why, at)).map(drop).map_err(sql)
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
/// it: whether one was kept. Its line asks for the human again (tasks/marks.rs: a line once seen would stay silent),
/// and its day without an answer counts from now (`ended`).
pub(super) fn call_off(tx: &Transaction, task: &str, author: &str, words: &str) -> Result<bool, String> {
    if !remove(tx, task)? {
        return Ok(false);
    }
    ops::log(tx, task, author, "told", words, Some(&serde_json::json!({"answer_kept": "ended"})), ops::now())?;
    tx.execute("UPDATE tasks SET line_seen = NULL WHERE id = ?1", [task]).map(|_| true).map_err(sql)
}

/// SQL: event `e` is the line of a kept answer that ended without going: a day without an answer counts from it
/// (unanswered.rs), as from a human's key that did not move the task on.
pub(crate) fn ended(e: &str) -> String {
    format!("json_extract({e}.data, '$.answer_kept') IS NOT NULL")
}

/// Why `task`'s kept answer did not go at this try; whether that changed what its card says.
pub(super) fn say(tx: &Transaction, task: &str, why: &str) -> Result<bool, String> {
    tx.execute("UPDATE answer_waits SET why = ?2 WHERE task = ?1 AND why <> ?2", (task, why)).map(|n| n > 0).map_err(sql)
}

/// The condition of a task `t` with no answer kept: one with a kept answer waits for no human (unanswered.rs,
/// tasks/marks.rs).
pub(crate) fn none_kept(t: &str) -> String {
    format!("NOT EXISTS (SELECT 1 FROM answer_waits k WHERE k.task = {t}.id)")
}

/// What each card of `keys` says of its kept answer: why it has not gone yet.
pub fn on_cards(tx: &Transaction, keys: &[&str]) -> Result<HashMap<String, String>, String> {
    if keys.is_empty() {
        return Ok(HashMap::new());
    }
    Ok(rows(tx, "SELECT task, why FROM answer_waits WHERE task IN (SELECT value FROM json_each(?1))",
        [crate::dispatcher::runs::listed_keys(keys)], |r| Ok((r.get(0)?, r.get(1)?)))?.into_iter().collect())
}
