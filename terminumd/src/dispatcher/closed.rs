// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Commercial
//! A task IN PROGRESS whose session closed is FAILED (terminum-kanban.md AC-113): nobody works on it any more, so it
//! never stays in progress. Dispatcher's own runs fail theirs by their walk (AC-123); this takes the others', a session
//! a human or an agent linked, once its server's full list lacks it or the server started anew.

use std::collections::{HashMap, HashSet};
use std::time::{Duration, Instant};

use parking_lot::Mutex;
use rusqlite::Transaction;

use crate::app::Shared;
use crate::tasks::ops::{self, rows};
use crate::tasks::store::DISPATCHER;

/// Why a task left IN PROGRESS when its session's tmux server started anew.
pub const SERVER_ANEW: &str = "Its session closed with this task open, without a result: its tmux server started anew.";
/// What closed a session when nobody closed it in terminum, an `exit` typed in its page included.
const BY_ITSELF: &str = "its shell ended or tmux closed it, nobody in terminum did";
/// Who closed a session is known this long: its server's next list, or the walk, asks.
const KNOWN_FOR: Duration = Duration::from_secs(24 * 3600);

/// Why a task left IN PROGRESS when its session closed: by `who` in terminum, or by itself.
pub fn session_closed(who: Option<&str>) -> String {
    match who {
        Some(who) => format!("Its session was closed by {who} with this task open, without a result."),
        None => format!("Its session closed with this task open, without a result: {BY_ITSELF}."),
    }
}

/// Why a Dispatcher run ended when its window closed.
pub(super) fn window_closed(who: Option<&str>) -> String {
    match who {
        Some(who) => format!("Its window was closed by {who}."),
        None => format!("Its window was closed: {BY_ITSELF}."),
    }
}

/// Why run `r` did not start, its window gone.
pub(super) fn start_lost(app: &Shared, r: &super::runs::Run) -> String {
    match r.pane_key.as_deref().and_then(|key| app.dispatcher.closers.who(key)) {
        Some(who) => format!("its window was closed by {who}"),
        None => "its window is gone".to_string(),
    }
}

/// The sessions closed in terminum, by pane key: who closed each, and when.
#[derive(Default)]
pub struct Closers(Mutex<HashMap<String, (String, Instant)>>);

impl Closers {
    /// Who closed `key` in terminum; none: nobody did.
    pub fn who(&self, key: &str) -> Option<String> {
        self.0.lock().get(key).map(|(who, _)| who.clone())
    }

    /// The server of `prefix` started anew: its pane numbers name other panes.
    pub fn forget(&self, prefix: &str) {
        self.0.lock().retain(|key, _| !key.starts_with(prefix));
    }

    fn put(&self, key: &str, who: (String, Instant)) -> Option<(String, Instant)> {
        let mut all = self.0.lock();
        all.retain(|_, (_, at)| at.elapsed() < KNOWN_FOR);
        all.insert(key.to_string(), who)
    }
}

/// Closes session `key` for `who`, their name: known before tmux is asked, as its list may lack the pane before its answer
/// is here. One that did not close is still whoever's closed it before, or nobody's.
pub async fn close(app: &Shared, key: &str, who: &str) -> Result<(), String> {
    let closers = &app.dispatcher.closers;
    let before = closers.put(key, (who.to_string(), Instant::now()));
    let done = crate::page::sessions::kill(app, key).await;
    if done.is_err() {
        match before {
            Some(first) => { closers.put(key, first); }
            None => { closers.0.lock().remove(key); }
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
        if !every.contains(&key) && session_ended(tx, &task, &session_closed(closers.who(&key).as_deref()), now)? {
            moved += 1;
        }
    }
    Ok(moved)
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
