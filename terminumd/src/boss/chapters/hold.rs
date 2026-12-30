// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Commercial
//! The owner's keys while a new conversation is on its way into a seat (`terminum-boss.md` AC-325): the pane's typing queue
//! held, so that they wait in it and go in once the conversation has taken its brief's prompt. The store knows of each hold
//! from before it matters until after it is over: one that is there with no hold in memory was cut by a terminumd's end.

use std::time::Instant;

use tokio::sync::OwnedMutexGuard;

use super::{kept, late};
use crate::app::Shared;
use crate::boss::journal::Outcome;
use crate::tasks::api::store;
use crate::tasks::ops;
use crate::tmux::Server;

pub(in crate::boss) struct Hold {
    /// the key of the pane whose queue it is: a seat that has another by now holds nothing by it
    pane: String,
    /// none: the keys go in already, and the store does not know it yet
    queue: Option<OwnedMutexGuard<()>>,
    since: Instant,
    /// the chapter `/clear` was typed into, and when
    cleared: Option<(i64, Instant)>,
}

#[cfg(test)]
impl Hold {
    pub(super) fn since(&mut self, at: Instant) {
        self.since = at;
    }
}

/// Keeps `queue`, that of the seat's `pane` (its key), until `project`'s new conversation has its brief; `cleared`: the chapter `/clear` is
/// typed into for it. A hold that stands goes on.
pub(in crate::boss) fn keep(app: &Shared, project: &str, pane: String, queue: OwnedMutexGuard<()>, cleared: Option<i64>) {
    let now = Instant::now();
    app.boss.chapters.holds.lock().entry(project.to_string()).or_insert(Hold { pane, queue: Some(queue), since: now, cleared: cleared.map(|chapter| (chapter, now)) });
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
        holds.get_mut(project).map(|h| h.cleared = None).is_some()
    };
    if !stands {
        keep(app, project, key, server.typing(pane).lock_owned().await, None);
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
    app.boss.chapters.holds.lock().get(project)?.cleared.filter(|(was, _)| Some(*was) == chapter).map(|(_, at)| at)
}

/// The owner's keys go in now, behind the brief's prompt where it was taken; the store hears of it once they went.
pub(in crate::boss) fn let_in(app: &Shared, project: &str) {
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

/// The owner's keys wait no more, the rotation under way over with them: `words` say why.
pub(in crate::boss) async fn let_go(app: &Shared, project: &str, outcome: Outcome, words: String) -> Result<(), String> {
    let_in(app, project);
    late::went(app, project).await;
    let id = project.to_string();
    store(app, move |tx| kept::over(tx, &id, outcome, &words, ops::now())).await?;
    gone(app, project);
    Ok(())
}
