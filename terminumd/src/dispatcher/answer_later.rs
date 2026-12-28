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
use super::typing::{self, Theirs, Tried, ANOTHER, UNREAD};
use super::{hold, Choice};
use crate::app::Shared;
use crate::dispatcher::places::linked_panes;
use crate::dispatcher::{gate, runs, store, unanswered, waits, Cause, Held};
use crate::tasks::api::{answer, told};
use crate::tasks::store::{DISPATCHER, HUMAN};
use crate::tasks::{choices, comments, ops};
use crate::tmux::PaneState;

/// How long an answer is kept.
const DAY: i64 = 24 * 3600;
/// No try within this of a human's key in the pane, of terminumd's start (what was typed before it is not known),
/// or of terminum's last typing there.
const QUIET: Duration = Duration::from_secs(60);

fn quiet() -> Duration {
    QUIET / crate::dispatcher::scale() as u32
}

/// What the tries remember between beats, in memory: the first beat, and when each pane last took an answer.
#[derive(Default)]
pub struct Tries {
    first: Mutex<Option<Instant>>,
    typed: Mutex<HashMap<String, Instant>>,
}

impl Tries {
    /// An answer's words went into pane `key` now.
    pub(super) fn typed(&self, key: &str) {
        let mut all = self.typed.lock();
        all.retain(|_, at| at.elapsed() < QUIET);
        all.insert(key.to_string(), Instant::now());
    }

    /// Whether pane `key` took an answer's words a moment ago: its hooks may still say the turn before is over.
    fn just_typed(&self, key: &str) -> bool {
        self.typed.lock().get(key).is_some_and(|at| at.elapsed() < quiet())
    }

    /// As a minute later: terminumd's first minute is over, and no pane took an answer a moment ago.
    #[cfg(test)]
    pub(super) fn a_minute_on(&self) {
        *self.first.lock() = Instant::now().checked_sub(2 * QUIET);
        self.typed.lock().clear();
    }
}

/// What a kept answer says when it ends without going.
fn not_gone(why: &str) -> String {
    format!("The kept answer did not go to its session: {why}.")
}

/// Ends `row` without its going, `why` on its task, which asks for its human again. The human's text stays: as the
/// human's comment while the question still `waits` (a RUN then carries it), else in the line alone, as a comment
/// would pass for the answer to a newer question.
fn end(tx: &Transaction, t: &ops::Task, row: &Kept, why: &str, waits: bool) -> Result<(), String> {
    let (press, mut words) = (&row.press, not_gone(why));
    if press.answered.choice != Choice::Answer || !waits {
        words.push_str(&format!(" It was: {}", press.words()));
    } else {
        // a file the sweep took meanwhile never keeps the text from staying
        comments::keep_human_comment(tx, &t.id, press.text.trim(), &crate::tasks::files::still_free(tx, &press.files)?, ops::now())?;
        words.push_str(" It stays here as your comment.");
    }
    kept::call_off(tx, &t.key, DISPATCHER, &words).map(drop)
}

/// A task Close or Accept and close ends: its kept answer goes with it, the text as the human's comment.
pub(super) fn closed(tx: &Transaction, t: &ops::Task) -> Result<(), String> {
    match kept::of_task(tx, &t.key)? {
        Some(row) => end(tx, t, &row, "the task was closed", true),
        None => Ok(()),
    }
}

/// What a kept answer stands for now, read anew: the session to try, or nothing more (it ended here).
fn stands(tx: &Transaction, row: &Kept, now: i64) -> Result<Option<Theirs>, String> {
    let t = ops::get(tx, &row.task)?;
    let question = &row.press.answered.question;
    let waits = choices::still_waits(tx, &t, question).is_ok();
    let over = |why: &str| end(tx, &t, row, why, waits).map(|()| None);
    if row.typing {
        return over("terminum stopped, or could not record it, while typing it: look in its window");
    }
    if !waits {
        return over("its question no longer waits for an answer");
    }
    if now - row.at >= DAY {
        let why = format!("its session did not take it in 24 hours ({})", row.why);
        end(tx, &t, row, &why, true)?;
        if unanswered::may_fail(tx, &t.key)? {
            crate::tasks::failure::fail(tx, DISPATCHER, &t.id, Cause::Unanswered, &format!("Its answer was kept, and {why}."), now)?;
        }
        return Ok(None);
    }
    if waits::of_task(tx, &t.key)?.is_some() || runs::holding(tx, &t.key)?.is_some() {
        return over("a run of the task was started or queued");
    }
    if t.session.as_deref() != Some(row.session.as_str()) {
        return over("the task is no longer linked to that session");
    }
    match typing::theirs(tx, t.clone(), question) {
        Ok(Some(theirs)) => Ok(Some(theirs)),
        Ok(None) => over("its session is its own run's now"),
        Err(_) => over("its session is Dispatcher's run of other work"),
    }
}

/// One try of `row`: whether its task's card changed.
pub(super) async fn try_one(app: &Shared, row: &Kept) -> Result<bool, String> {
    let Some(_held) = Held::take(app, |d| &d.pressing, &format!("task:{}", row.task)) else { return Ok(false) };
    let (wanted, now) = (row.clone(), ops::now());
    let Some(theirs) = store(app, move |tx| stands(tx, &wanted, now)).await? else { return Ok(true) };
    let task = row.task.clone();
    let waits_on = |why: String| async move { store(app, move |tx| kept::say(tx, &task, &why)).await };
    let over = |why: &'static str| {
        let (wanted, t) = (row.clone(), theirs.task.clone());
        async move { store(app, move |tx| end(tx, &t, &wanted, why, true)).await.map(|()| true) }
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
    match gate::human_at(app, &server, &pane, quiet()).await {
        Ok(false) => {}
        Ok(true) => return waits_on("a human was at its session's keys within the last minute".to_string()).await,
        Err(e) => return waits_on(format!("tmux does not answer: {e}")).await,
    }
    let press = &row.press;
    match typing::try_typing(app, &theirs, &press.answered, &press.words(), &press.files, true).await {
        Ok(Tried::Went | Tried::Pasted(_)) => {
            app.dispatcher.later.typed(&theirs.key);
            Ok(true)
        }
        // another conversation at two tries in a row: a program started in the pane may speak for it a moment
        Ok(Tried::Missed { why, .. }) if why == ANOTHER && row.why == ANOTHER => over(ANOTHER).await,
        Ok(Tried::Missed { why, .. }) => waits_on(why).await,
        Err(why) if why == crate::tasks::files::FILE_GONE => over("a file sent with it is gone").await,
        Err(why) => waits_on(why).await,
    }
}

/// Each kept answer in turn, oldest first (walk.rs); none in terminumd's first minute.
pub(in crate::dispatcher) async fn due(app: &Shared) {
    let first = *app.dispatcher.later.first.lock().get_or_insert_with(Instant::now);
    if first.elapsed() < quiet() {
        return;
    }
    let Ok(rows) = store(app, kept::all).await else { return };
    for row in rows {
        match try_one(app, &row).await {
            Ok(true) => told(app, &row.task),
            Ok(false) => {}
            Err(e) => tracing::warn!(event = "dispatcher.answer_later", task = %row.task, error = %e),
        }
    }
}

/// Cancel: the kept answer of task `id` is gone, its history saying only that it was cancelled; its text and files
/// go back to the page's field.
pub(super) async fn cancel(State(app): State<Shared>, Path(id): Path<String>) -> Response {
    let done = cancelled(&app, &id).await;
    if done.is_ok() {
        told(&app, &id);
    }
    answer(done)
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
