// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Commercial
//! A task IN PROGRESS whose session closed is FAILED (terminum-kanban.md AC-113): nobody works on it any more, so it
//! never stays in progress. A session closed in terminum ends what stood in it there and then, a Dispatcher run too. One that
//! closed otherwise fails a run's tasks by its walk (AC-123), and the others', in a session a human or an agent linked, once
//! its server's full list lacks it or the server started anew.

use std::collections::{HashMap, HashSet};

use parking_lot::Mutex;
use rusqlite::Transaction;

use super::plan;
use super::runs::{self, Run};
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

/// Why a run did not start, its window closed by `who` meanwhile.
fn closed_by(who: &str) -> String {
    format!("its window was closed by {who}")
}

/// Why run `r` did not start, its window gone.
pub(super) fn start_lost(app: &Shared, r: &Run) -> String {
    match r.pane_key.as_deref().and_then(|key| app.dispatcher.closers.who(key)) {
        Some(who) => closed_by(&who),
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

    /// The server of `prefix` started anew: its pane numbers name other panes from here on.
    pub fn forget(&self, prefix: &str) {
        self.0.lock().retain(|key, _| !key.starts_with(prefix));
    }

    /// `who` asks to close `key`, unless somebody did before.
    fn asked(&self, key: &str, who: &str) {
        self.0.lock().entry(key.to_string()).or_insert_with(|| who.to_string());
    }

    /// tmux closed `key` for `who`: it answers so to one alone.
    fn did(&self, key: &str, who: &str) {
        self.0.lock().insert(key.to_string(), who.to_string());
    }
}

/// Closes session `key` for `who`, their name, and ends what stood in it. A turn of its own: the page that asked may go
/// before tmux answers.
pub async fn close(app: &Shared, key: &str, who: &str) -> Result<(), String> {
    let (app, key, who) = (app.clone(), key.to_string(), who.to_string());
    tokio::spawn(async move { close_now(&app, &key, &who).await }).await.map_err(|e| format!("Not closed: {e}"))?
}

const RECONNECTED: &str = "Not closed: its tmux server was reconnected meanwhile, and another window may have its place. Look and close it again.";

/// `who` is known before tmux is asked, as its list may lack the pane before its answer is here. A close that failed names
/// nobody; the log keeps who asked and why it failed.
async fn close_now(app: &Shared, key: &str, who: &str) -> Result<(), String> {
    let closers = &app.dispatcher.closers;
    let before = closers.who(key);
    closers.asked(key, who);
    // what stands in it, read first: a server that ends with it takes its links along
    let connection = || app.tmux.resolve(key).map(|(server, _)| server.epoch());
    let (seen, pane) = (connection(), key.to_string());
    let stood = super::store(app, move |tx| Stood::read(tx, &pane)).await;
    // a server started anew while the store was read gives the same key to another window
    let done = if connection() == seen { crate::page::sessions::kill(app, key).await } else { Err(RECONNECTED.to_string()) };
    match &done {
        Ok(()) => {
            closers.did(key, who);
            match stood {
                Ok(stood) => stood.ends(app, key, who).await,
                Err(error) => tracing::warn!(event = "session.closed", key = %key, by = %who, error = %error),   // left to its walk or its list
            }
        }
        Err(error) => {
            tracing::warn!(event = "session.not_closed", key = %key, by = %who, error = %error);
            if before.is_none() && closers.who(key).as_deref() == Some(who) {
                closers.0.lock().remove(key);
            }
        }
    }
    done
}

/// What stands in a session as it is closed in terminum: the Dispatcher run of its window, the tasks (store keys) linked to it.
pub(crate) struct Stood {
    run: Option<Run>,
    tasks: Vec<String>,
}

impl Stood {
    pub(crate) fn read(tx: &Transaction, key: &str) -> Result<Self, String> {
        Ok(Self { run: runs::in_pane(tx, key)?, tasks: rows(tx, "SELECT id FROM tasks WHERE session_key = ?1", [key], |r| r.get(0))? })
    }

    /// Session `key` was closed by `who`: this ends at once, not when a list or a walk misses its pane. It may have been its
    /// tmux server's last: that ends with it and comes back as another, which a run at work would resume in (AC-205).
    async fn ends(self, app: &Shared, key: &str, who: &str) {
        if let Some(run) = self.run.as_ref().filter(|r| r.is_starting()) {
            // nothing, when its agent took it meanwhile: it ends below then, as one at work
            super::start::did_not_start(app, run, None, super::start::StartMiss::Other(&closed_by(who))).await;
        }
        let (closed, by) = (key.to_string(), who.to_string());
        if let Err(error) = super::store(app, move |tx| self.end(tx, &closed, &by, ops::now())).await {
            tracing::warn!(event = "session.closed", key = %key, by = %who, error = %error);
        }
        crate::tasks::api::told(app, "");
    }

    /// The run ends by the walk's own rule for a window that is gone, and a task IN PROGRESS that no run holds fails.
    pub(crate) fn end(&self, tx: &Transaction, key: &str, who: &str, now: i64) -> Result<(), String> {
        if let Some(mut run) = self.run.as_ref().map(|r| runs::by_id(tx, &r.id)).transpose()?.filter(|r| !r.is_over()) {
            let acts = plan::step(&mut run, &plan::Facts { closed_by: Some(who.to_string()), ..Default::default() });
            runs::save(tx, &run)?;
            acts.into_iter().try_for_each(|act| super::walk::written(tx, &mut run, act).map(drop))?;
        }
        for task in &self.tasks {
            // one linked to another session meanwhile, by a human or as its server was restored, is that one's
            let elsewhere = ops::get(tx, task)?.session.is_some_and(|other| other != key);
            if !elsewhere {
                gone(tx, task, (key, Some(who)), now)?;
            }
        }
        Ok(())
    }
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
        moved += usize::from(gone(tx, &task, (&key, closers.who(&key).as_deref()), now)?);
    }
    Ok(moved)
}

/// Task `task` (its store key), its session `key` closed, by `who` if that is known. Whether it moved.
fn gone(tx: &Transaction, task: &str, (key, who): (&str, Option<&str>), now: i64) -> Result<bool, String> {
    let moved = session_ended(tx, task, &session_closed(who), now)?;
    if moved {
        tracing::info!(event = "task.session_gone", task = %task, key = %key, by = who.unwrap_or("no record"));
    }
    Ok(moved)
}

/// Task `task` (its store key), its session gone, FAILED with `why` when it is IN PROGRESS. One a Dispatcher run still holds is
/// left to its walk, which fails it or resumes it (AC-123, AC-205); a live batch's integration task ends with its
/// batch (terminum-integration.md AC-194). Whether it moved.
pub fn session_ended(tx: &Transaction, task: &str, why: &str, now: i64) -> Result<bool, String> {
    let t = ops::get(tx, task)?;
    if t.status != "IN PROGRESS" || t.archived_at.is_some() || runs::still_open(tx, task)?.is_some()
        || crate::integrate::store::live_by_task(tx, task)?.is_some() {
        return Ok(false);
    }
    crate::tasks::failure::fail(tx, DISPATCHER, task, super::Cause::Interrupted, why, now)?;
    Ok(true)
}

#[cfg(test)]
#[path = "closed_tests.rs"]
mod tests;
