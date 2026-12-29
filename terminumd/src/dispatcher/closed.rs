// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Commercial
//! A task IN PROGRESS whose session closed is FAILED (terminum-kanban.md AC-113): nobody works on it any more, so it
//! never stays in progress. Dispatcher's own runs fail theirs by their walk (AC-123); this takes the others', a session
//! a human or an agent linked, once its server's full list lacks it or the server started anew.

use std::collections::{HashMap, HashSet};

use parking_lot::Mutex;
use rusqlite::Transaction;

use crate::app::Shared;
use crate::tasks::ops::{self, rows};
use crate::tasks::store::DISPATCHER;

/// Why a task left IN PROGRESS when its session's tmux server started anew.
pub const SERVER_ANEW: &str = "Its session closed with this task open, without a result: its tmux server started anew.";
/// What is known of a close `Closers` holds nobody for: an `exit` typed in its page is one, and so is a close
/// before terminumd started, or one tmux did not answer.
const NO_RECORD: &str = "terminum has no record of who closed it: its shell may have ended (exit, Ctrl+D), or tmux closed it";

/// Why a task left IN PROGRESS when its session closed: by `who` in terminum, or by itself.
pub fn session_closed(who: Option<&str>) -> String {
    match who {
        Some(who) => format!("Its session was closed by {who} with this task open, without a result."),
        None => format!("Its session closed with this task open, without a result; {NO_RECORD}."),
    }
}

/// Why a Dispatcher run ended when its window closed.
pub(super) fn window_closed(who: Option<&str>) -> String {
    match who {
        Some(who) => format!("Its window was closed by {who}."),
        None => format!("Its window was closed; {NO_RECORD}."),
    }
}

/// Why run `r` did not start, its window gone.
pub(super) fn start_lost(app: &Shared, r: &super::runs::Run) -> String {
    match r.pane_key.as_deref().and_then(|key| app.dispatcher.closers.who(key)) {
        Some(who) => format!("its window was closed by {who}"),
        None => "its window is gone".to_string(),
    }
}

/// The sessions closed in terminum since terminumd started, by pane key: who closed each. A pane's number names it
/// alone for its server's life.
#[derive(Default)]
pub struct Closers(Mutex<HashMap<String, String>>);

impl Closers {
    /// Who closed `key` in terminum, if that is known.
    pub fn who(&self, key: &str) -> Option<String> {
        self.0.lock().get(key).cloned()
    }

    /// The server of `prefix` started anew: its pane numbers name other panes from here on. Who closed the old ones.
    pub fn take(&self, prefix: &str) -> HashMap<String, String> {
        self.0.lock().extract_if(|key, _| key.starts_with(prefix)).collect()
    }

    /// Whether `who` is the first to close `key`.
    fn first(&self, key: &str, who: &str) -> bool {
        let mut all = self.0.lock();
        let first = !all.contains_key(key);
        if first {
            all.insert(key.to_string(), who.to_string());
        }
        first
    }
}

/// Closes session `key` for `who`, their name: known before tmux is asked, as its list may lack the pane before its
/// answer is here. A close that failed names nobody; the log keeps who asked and why it failed.
pub async fn close(app: &Shared, key: &str, who: &str) -> Result<(), String> {
    let closers = &app.dispatcher.closers;
    let first = closers.first(key, who);
    let done = crate::page::sessions::kill(app, key).await;
    if let Err(error) = &done {
        tracing::warn!(event = "session.not_closed", key = %key, by = %who, error = %error);
        if first {
            closers.0.lock().remove(key);
        }
    }
    done
}

/// A list read takes up to this long (over ssh): one read within it of a task's last move or link may predate the
/// pane the task names, so such a task waits for a later list (each server's is read at least every 30 s).
fn settle() -> i64 {
    60 / super::scale()
}

/// The tasks IN PROGRESS linked to panes of the server of `prefix` that its full list (`every`, every pane it has)
/// lacks: their sessions closed, by whom `closers` say. How many moved.
pub fn sessions_closed(tx: &Transaction, prefix: &str, every: &HashSet<String>, closers: &Closers, now: i64) -> Result<usize, String> {
    let like = format!("{}%", crate::tasks::query::like_escaped(prefix));
    let open: Vec<(String, String)> = rows(tx, "SELECT t.id, t.session_key FROM tasks t
        WHERE t.archived_at IS NULL AND t.status = 'IN PROGRESS' AND t.session_key LIKE ?1 ESCAPE '\\'
        AND coalesce((SELECT max(e.at) FROM events e WHERE e.task = t.id AND e.kind IN ('session', 'move')), 0) <= ?2",
        (like, now - settle()), |r| Ok((r.get(0)?, r.get(1)?)))?;
    let mut moved = 0;
    for (task, key) in open {
        if every.contains(&key) {
            continue;
        }
        let who = closers.who(&key);
        if session_ended(tx, &task, &session_closed(who.as_deref()), now)? {
            tracing::info!(event = "task.session_gone", task = %task, key = %key, by = who.as_deref().unwrap_or("no record"));
            moved += 1;
        }
    }
    Ok(moved)
}

/// The tasks IN PROGRESS whose sessions were closed in terminum (`by`: pane key, who) on a server that ended with its
/// last one and started anew: said before their links drop (`tasks::projects::links_dropped`).
pub fn closed_with_server(tx: &Transaction, by: &HashMap<String, String>, now: i64) -> Result<(), String> {
    for (key, who) in by {
        let tasks: Vec<String> = rows(tx, "SELECT id FROM tasks WHERE session_key = ?1", [key], |r| r.get(0))?;
        for task in tasks {
            session_ended(tx, &task, &session_closed(Some(who)), now)?;
        }
    }
    Ok(())
}

/// Task `task` (its store key), its session gone, FAILED with `why` when it is IN PROGRESS. One a Dispatcher run still holds is
/// left to its walk, which fails it or resumes it (AC-123, AC-205); a live batch's integration task ends with its
/// batch (terminum-integration.md AC-194). Whether it moved.
pub fn session_ended(tx: &Transaction, task: &str, why: &str, now: i64) -> Result<bool, String> {
    let t = ops::get(tx, task)?;
    if t.status != "IN PROGRESS" || t.archived_at.is_some() || super::runs::still_open(tx, task)?.is_some()
        || crate::integrate::store::live_by_task(tx, task)?.is_some() {
        return Ok(false);
    }
    crate::tasks::failure::fail(tx, DISPATCHER, task, super::Cause::Interrupted, why, now)?;
    Ok(true)
}

#[cfg(test)]
#[path = "closed_tests.rs"]
mod tests;
