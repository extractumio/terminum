// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Commercial
//! How large a chapter's conversation is (`terminum-boss.md` AC-325): the tokens its last message read, never the sum of a
//! session's, against those it started at.

use super::kept::started_at;
use crate::app::Shared;
use crate::boss::lives;
use crate::boss::seat::Seat;
use crate::cli::hooktokens;
use crate::http::off;
use crate::tasks::api::{snapshot, store};
use crate::transcript::place;

/// Above its start, a chapter is rotated at the next look; and is so long that its row says it, where that cannot be.
const SOFT: i64 = 40_000;
const HARD: i64 = 100_000;

/// A chapter as it was measured last.
#[derive(Clone, Copy, Debug)]
pub(super) struct Sized {
    chapter: i64,
    /// how long its transcript was then: nothing is read again until it grew
    len: u64,
    size: i64,
    start: i64,
}

impl super::Chapters {
    fn above(&self, s: &Seat, over: i64) -> bool {
        self.sizes.lock().get(&s.project).is_some_and(|z| s.chapter.as_ref().is_some_and(|c| c.id == z.chapter) && z.size - z.start >= over)
    }

    /// Whether the seat's row says that its conversation is long.
    pub(in crate::boss) fn long(&self, s: &Seat) -> bool {
        self.above(s, HARD)
    }
}

/// Whether the chapter of the seat `s` has grown so far that it is to be rotated.
pub(super) fn grown(app: &Shared, s: &Seat) -> bool {
    app.boss.chapters.above(s, SOFT)
}

/// Measures the chapter of the seat `s` at a turn's end, once it has read its brief, where its transcript grew since:
/// whether what its row says of it changed.
pub(super) async fn measure(app: &Shared, s: &Seat, key: &str) -> Result<bool, String> {
    let Some(chapter) = s.chapter.clone().filter(|_| s.heard && s.owed.is_none() && app.hooks.turn_ended(key).is_some()) else { return Ok(false) };
    let known = app.boss.chapters.sizes.lock().get(&s.project).copied().filter(|z| z.chapter == chapter.id);
    let session = chapter.session;
    let Some(source) = snapshot(app, move |tx| lives::talk(tx, &session)).await? else { return Ok(false) };
    let read = off(move || {
        let Ok(opened) = place::transcript(&source.agent, &source.path, &source.session, &source.named) else { return Ok(None) };
        let len = opened.meta.len();
        Ok(if known.is_some_and(|z| z.len == len) { None } else { hooktokens::last_message(&source.agent, &opened.file).map(|size| (len, size)) })
    }).await?;
    let Some((len, size)) = read else { return Ok(false) };
    if chapter.start.is_none() {
        store(app, move |tx| started_at(tx, chapter.id, size)).await?;
    }
    let was = app.boss.chapters.long(s);
    app.boss.chapters.sizes.lock().insert(s.project.clone(), Sized { chapter: chapter.id, len, size, start: chapter.start.or(known.map(|z| z.start)).unwrap_or(size) });
    Ok(app.boss.chapters.long(s) != was)
}
