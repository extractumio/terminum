// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Commercial
//! The owner's keys while a new conversation is on its way into a seat (`terminum-boss.md` AC-325): the pane's typing queue
//! held, so that they wait in it and go in once the conversation has taken its brief's prompt. The store knows of each hold
//! from before it matters until after it is over: one that is there with no hold in memory was cut by a terminumd's end.

use std::time::Instant;

use tokio::sync::OwnedMutexGuard;

use super::{kept, late};
use crate::app::Shared;
use crate::boss::journal::Outcome;
use crate::boss::seat::Seat;
use crate::tasks::api::store;
use crate::tasks::ops;
use crate::tmux::Server;

pub(in crate::boss) struct Hold {
    /// the key of the pane whose queue it is: a seat that has another by now holds nothing by it
    pane: String,
    /// none: the keys go in already, and the store does not know it yet
    queue: Option<OwnedMutexGuard<()>>,
    since: Instant,
    /// the last chapter before the one that is on its way: its brief's prompt, its hook late, lets nothing go
    past: i64,
    /// when `/clear` was typed into that one
    cleared: Option<Instant>,
}

#[cfg(test)]
impl Hold {
    pub(super) fn since(&mut self, at: Instant) {
        self.since = at;
    }
}

/// Keeps `queue`, that of the seat's `pane` (its key), until `project`'s new conversation has its brief; `cleared`: the
/// chapter `/clear` is typed into for it, none where its agent is about to be started (`begun`). A hold that stands goes on.
pub(in crate::boss) fn keep(app: &Shared, project: &str, pane: String, queue: OwnedMutexGuard<()>, cleared: Option<i64>) {
    let now = Instant::now();
    app.boss.chapters.holds.lock().entry(project.to_string()).or_insert(Hold { pane, queue: Some(queue), since: now, past: cleared.unwrap_or(i64::MAX), cleared: cleared.map(|_| now) });
}

/// Takes the queue of the seat's `pane`, where its agent is about to be started, unless it is held already.
pub(in crate::boss) async fn starts(app: &Shared, project: &str, server: &Server, pane: &str) {
    let key = server.key(pane);
    let stands = {
        let mut holds = app.boss.chapters.holds.lock();
        // one of another pane, or whose keys go in already, is not this conversation's
        if holds.get(project).is_some_and(|h| h.pane != key || h.queue.is_none()) {
            holds.remove(project);
        }
        holds.get_mut(project).map(|h| (h.past, h.cleared) = (i64::MAX, None)).is_some()
    };
    if !stands {
        keep(app, project, key, server.typing(pane).lock_owned().await, None);
    }
}

/// The agent `starts` waited for is about to run, the chapters up to `past` over: the next one's brief lets go.
pub(in crate::boss) fn begun(app: &Shared, project: &str, past: i64) {
    if let Some(hold) = app.boss.chapters.holds.lock().get_mut(project) {
        hold.past = past;
    }
}

/// The prompt of the brief of `chapter` was taken: the keys go in behind it, unless they wait for a later one's.
pub(in crate::boss) fn taken(app: &Shared, project: &str, chapter: i64) {
    let waits = app.boss.chapters.holds.lock().get(project).is_some_and(|h| h.past < chapter);
    if waits {
        let_in(app, project);
    }
}

/// Since when `project`'s seat has its keys held.
pub(super) fn since(app: &Shared, project: &str) -> Option<Instant> {
    app.boss.chapters.holds.lock().get(project).map(|h| h.since)
}

/// Whether the keys held for `project`'s seat are another pane's than the seat's `pane`.
pub(super) fn astray(app: &Shared, project: &str, pane: Option<&str>) -> bool {
    app.boss.chapters.holds.lock().get(project).is_some_and(|h| Some(h.pane.as_str()) != pane)
}

/// Whether the queue of the pane of `project`'s seat is held, for what is typed there meanwhile.
pub(in crate::boss) fn queued(app: &Shared, project: &str) -> bool {
    app.boss.chapters.holds.lock().get(project).is_some_and(|h| h.queue.is_some())
}

/// Whether a conversation is on its way into `project`'s seat: nothing but its brief's prompt is typed there.
pub(in crate::boss) fn held(app: &Shared, project: &str) -> bool {
    since(app, project).is_some()
}

/// When `/clear` was typed into `chapter`, while no other conversation was heard of.
pub(super) fn cleared(app: &Shared, project: &str, chapter: Option<i64>) -> Option<Instant> {
    app.boss.chapters.holds.lock().get(project).filter(|h| Some(h.past) == chapter)?.cleared
}

/// The owner's keys go in now, behind the brief's prompt where it was taken; the store hears of it once they went.
pub(super) fn let_in(app: &Shared, project: &str) {
    if let Some(hold) = app.boss.chapters.holds.lock().get_mut(project) {
        hold.queue = None;
    }
}

/// The store knows that the hold is over; one taken since is another.
pub(super) fn gone(app: &Shared, project: &str) {
    let mut holds = app.boss.chapters.holds.lock();
    if holds.get(project).is_some_and(|h| h.queue.is_none()) {
        holds.remove(project);
    }
}

/// The owner's keys wait no more, the rotation under way over with them: `words` say why. Those that take longer to go in
/// are known to the store until they went (`settle`).
pub(in crate::boss) async fn let_go(app: &Shared, project: &str, outcome: Outcome, words: String) -> Result<(), String> {
    let_in(app, project);
    let (id, went) = (project.to_string(), late::went(app, project).await);
    store(app, move |tx| if went { kept::over(tx, &id, outcome, &words, ops::now()) } else { kept::through(tx, &id, outcome, &words, ops::now()) }).await?;
    if went {
        gone(app, project);
    }
    Ok(())
}

/// The keys were let in: once they went, the store forgets that they waited. Whether it did.
pub(super) async fn settle(app: &Shared, project: &str) -> Result<bool, String> {
    if late::coming(app, project) {
        return Ok(false);
    }
    let id = project.to_string();
    store(app, move |tx| kept::went_in(tx, &id)).await?;
    gone(app, project);
    Ok(true)
}

/// The keys held for a seat that is not among `live`, off by a restore or a deletion no beat saw, wait for nothing: whoever
/// has that pane next would wait for them. Whether some are on their way still.
pub(in crate::boss) async fn orphans(app: &Shared, live: &[Seat]) -> bool {
    let of: Vec<String> = app.boss.chapters.holds.lock().keys().filter(|p| !live.iter().any(|s| s.project == **p)).cloned().collect();
    for project in &of {
        let done = if queued(app, project) { let_go(app, project, Outcome::Partly, "The new conversation has no brief: the Boss is off.".into()).await } else { settle(app, project).await.map(drop) };
        if let Err(error) = done {
            tracing::warn!(event = "boss.chapter", project, %error, "what waited there is not settled");
        }
    }
    of.iter().any(|project| held(app, project))
}
