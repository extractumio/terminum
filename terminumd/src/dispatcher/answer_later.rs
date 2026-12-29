// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Commercial
//! A kept answer's tries (`terminum-dispatcher.md` AC-285, CLAUDE.md §2): at each beat of Dispatcher's walk every kept
//! answer is read anew and typed through the gate of a press (`answer_type.rs`), once, only when no human was at that
//! pane's keys for a minute. A try types or waits: it starts no run. A kept answer ends when it went, the human
//! cancelled it, its question no longer waits, its session can no longer take it, or a day passed; what ends
//! without going says so on its task, which asks for its human again, and the human's text is never lost.

use std::collections::HashMap;
use std::time::{Duration, Instant};

use axum::extract::{Path, State};
use axum::response::Response;
use parking_lot::Mutex;
use rusqlite::Transaction;
use serde_json::{json, Value};

use super::kept::{self, Kept};
pub(in crate::dispatcher) use super::typing::{READS, UNREAD};
use super::typing::{self, Theirs, Tried, ANOTHER, UNLINKED};
use super::{hold, turn, Choice};
use crate::app::Shared;
use crate::dispatcher::places::linked_panes;
use crate::dispatcher::{gate, runs, store, unanswered, waits, Cause};
use crate::tasks::api::{told, told_answer};
use crate::tasks::store::{DISPATCHER, HUMAN};
use crate::tasks::{choices, comments, ops};
use crate::tmux::PaneState;

/// How long an answer is kept.
const DAY: i64 = 24 * 3600;
/// No try within this of a human's key in the pane, of terminumd's start (what was typed before it is not known),
/// or of terminum's last typing there.
const QUIET: Duration = Duration::from_secs(60);

pub(in crate::dispatcher) fn quiet() -> Duration {
    QUIET / crate::dispatcher::scale() as u32
}

/// What the tries, a kept answer's and a Boss's text's (terminum-boss.md AC-322), remember between beats, in memory: the
/// first beat, and when each pane last took one.
#[derive(Default)]
pub struct Tries {
    first: Mutex<Option<Instant>>,
    typed: Mutex<HashMap<String, Instant>>,
}

impl Tries {
    /// Whether terminumd's first minute is over: what was typed before it is not known.
    pub(crate) fn settled(&self) -> bool {
        self.first.lock().get_or_insert_with(Instant::now).elapsed() >= quiet()
    }

    /// An answer's words, or a Boss's, went into pane `key` now.
    pub(in crate::dispatcher) fn typed(&self, key: &str) {
        let mut all = self.typed.lock();
        all.retain(|_, at| at.elapsed() < QUIET);
        all.insert(key.to_string(), Instant::now());
    }

    /// Whether pane `key` took such words a moment ago: its hooks may still say the turn before is over.
    pub(in crate::dispatcher) fn just_typed(&self, key: &str) -> bool {
        self.typed.lock().get(key).is_some_and(|at| at.elapsed() < quiet())
    }

    /// As terminumd started this moment.
    #[cfg(test)]
    pub(crate) fn just_started(&self) {
        *self.first.lock() = Some(Instant::now());
    }

    /// As a minute later: terminumd's first minute is over, and no pane took an answer a moment ago.
    #[cfg(test)]
    pub(crate) fn a_minute_on(&self) {
        *self.first.lock() = Instant::now().checked_sub(2 * QUIET);
        self.typed.lock().clear();
    }
}

/// Ends `row` without its going, `why` on its task, which asks for its human again; nothing where it is already
/// gone (cancelled since it was read). The human's text stays: as the human's comment while the question still waits
/// (a RUN then carries it), else in the line alone, its files on that line, as a comment would pass for the answer
/// to a newer question.
pub(super) fn end(tx: &Transaction, t: &ops::Task, row: &Kept, why: &str) -> Result<(), String> {
    if !kept::has(tx, &t.key)? {
        return Ok(());
    }
    let (press, mut words) = (&row.press, format!("The kept answer did not go to its session: {why}."));
    let answer = press.answered.choice == Choice::Answer;
    // a file the sweep took meanwhile never keeps the text from staying
    let files = if answer { crate::tasks::files::still_free(tx, &press.files)? } else { Vec::new() };
    if answer && choices::still_waits(tx, t, &press.answered.question).is_ok() {
        comments::keep_human_comment(tx, &t.id, press.text.trim(), &files, ops::now())?;
        words.push_str(" It stays here as your comment.");
        return kept::call_off(tx, &t.key, DISPATCHER, &words).map(drop);
    }
    words.push_str(&format!(" It was: {}", press.words()));
    match kept::call_off(tx, &t.key, DISPATCHER, &words)? {
        Some(line) => crate::tasks::files::attach(tx, &files, &t.id, Some(&line)),
        None => Ok(()),
    }
}

/// A task Close or Accept and close ends: its kept answer goes with it, the text as the human's comment.
pub(super) fn closed(tx: &Transaction, t: &ops::Task) -> Result<(), String> {
    match kept::of_task(tx, &t.key)? {
        Some(row) => end(tx, t, &row, "the task was closed"),
        None => Ok(()),
    }
}

/// What the answer kept for `task` stands for now, read anew under its task's turn: the answer and the session to
/// try, or nothing more: it is gone (cancelled, delivered), or it ended here.
fn stands(tx: &Transaction, task: &str, now: i64) -> Result<Option<(Kept, Theirs)>, String> {
    let row = match kept::held(tx, task)? {
        Some(Ok(row)) => row,
        None => return Ok(None),
        // one that is not read is never typed, and holds up no other: it ends with what the store holds of it
        Some(Err(press)) => {
            return kept::call_off(tx, task, DISPATCHER, &format!("The kept answer did not go to its session: this terminum does not read it. It was: {press}")).map(|_| None);
        }
    };
    let t = ops::get(tx, &row.task)?;
    let question = &row.press.answered.question;
    let over = |why: &str| end(tx, &t, &row, why).map(|()| None);
    if row.typing {
        return over("terminum stopped, or could not record it, while typing it, and it may not have gone: look in its window");
    }
    if choices::still_waits(tx, &t, question).is_err() {
        return over("its question no longer waits for an answer");
    }
    if now - row.at >= DAY {
        let why = format!("its session did not take it in 24 hours ({})", row.why);
        end(tx, &t, &row, &why)?;
        if unanswered::may_fail(tx, &t.key)? {
            crate::tasks::failure::fail(tx, DISPATCHER, &t.id, Cause::Unanswered, &format!("Its answer was kept, and {why}."), now)?;
        }
        return Ok(None);
    }
    if waits::of_task(tx, &t.key)?.is_some() || runs::holding(tx, &t.key)?.is_some() {
        return over("a run of the task was queued or holds it");
    }
    if t.session.as_deref() != Some(row.session.as_str()) {
        return over("the task is no longer linked to that session");
    }
    match typing::theirs(tx, t.clone(), question) {
        Ok(Some(theirs)) => Ok(Some((row, theirs))),
        Ok(None) => over("its session is its own run's now"),
        Err(_) => over("its session is Dispatcher's run of other work"),
    }
}

/// One try of the answer kept for `task` (its store key): whether its task's card changed.
pub(super) async fn try_one(app: &Shared, task: &str) -> Result<bool, String> {
    let Some(_held) = turn(app, task) else { return Ok(false) };
    let (wanted, now) = (task.to_string(), ops::now());
    let Some((row, theirs)) = store(app, move |tx| stands(tx, &wanted, now)).await? else { return Ok(true) };
    let waits_on = |why: String| async {
        if why == row.why {
            return Ok(false);
        }
        let task = row.task.clone();
        store(app, move |tx| kept::say(tx, &task, &why)).await
    };
    let over = |why: &'static str| {
        let (wanted, t) = (row.clone(), theirs.task.clone());
        async move { store(app, move |tx| end(tx, &t, &wanted, why)).await.map(|()| true) }
    };
    match linked_panes(app, &theirs.task.id, &[]).await(&theirs.key) {
        PaneState::Open => {}
        PaneState::Closed => return over("its session closed: answer again to run it on an agent").await,
        PaneState::Unread | PaneState::Unwatched => return waits_on(UNREAD.to_string()).await,
    }
    // one delivery a pane, then a minute
    if app.dispatcher.later.just_typed(&theirs.key) {
        return Ok(false);
    }
    let Some((server, pane)) = app.tmux.resolve(&theirs.key) else { return waits_on(UNREAD.to_string()).await };
    match tokio::time::timeout(READS, gate::human_at(app, &server, &pane, quiet())).await {
        Ok(Ok(false)) => {}
        Ok(Ok(true)) => return waits_on("a human was at its session's keys within the last minute".to_string()).await,
        Ok(Err(e)) => return waits_on(format!("tmux does not answer: {e}")).await,
        Err(_) => return waits_on(UNREAD.to_string()).await,
    }
    match typing::try_typing(app, &theirs, &row.press, true).await {
        Ok(Tried::Went | Tried::Pasted(_)) => Ok(true),
        // another conversation at two tries in a row: a program started in the pane may speak for it a moment
        Ok(Tried::Missed { why, .. }) if why == ANOTHER && row.why == ANOTHER => over(ANOTHER).await,
        Ok(Tried::Missed { why, .. }) => waits_on(why).await,
        Err(why) if why == crate::tasks::files::FILE_GONE => over("a file sent with it is gone").await,
        Err(why) if why == UNLINKED => over("the task is no longer linked to that session").await,
        Err(why) => waits_on(why).await,
    }
}

/// Each kept answer in turn, oldest first (walk.rs); none in terminumd's first minute.
pub(in crate::dispatcher) async fn due(app: &Shared) {
    if !app.dispatcher.later.settled() {
        return;
    }
    let tasks = match store(app, kept::tasks).await {
        Ok(tasks) => tasks,
        Err(e) => return tracing::warn!(event = "dispatcher.answer_later", error = %e),
    };
    for task in tasks {
        match try_one(app, &task).await {
            Ok(true) => told(app, &task),
            Ok(false) => {}
            Err(e) => tracing::warn!(event = "dispatcher.answer_later", task = %task, error = %e),
        }
    }
}

/// Cancel: the kept answer of task `id` is gone, its history saying only that it was cancelled; its text and files
/// go back to the page's field.
pub(super) async fn cancel(State(app): State<Shared>, Path(id): Path<String>) -> Response {
    told_answer(&app, &id, cancelled(&app, &id).await)
}

async fn cancelled(app: &Shared, id: &str) -> Result<Value, String> {
    let _held = hold(app, id).await?;
    let wanted = id.to_string();
    store(app, move |tx| {
        let key = ops::key_of(tx, &wanted)?;
        let row = kept::of_task(tx, &key)?.ok_or("No answer is kept for it.")?;
        kept::call_off(tx, &key, HUMAN, &format!("{} cancelled the answer kept for its session", ops::user_name(tx, HUMAN)?))?;
        Ok(json!({"text": row.press.text, "files": row.press.files}))
    }).await
}
