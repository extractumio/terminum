// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Commercial
//! How large a chapter's conversation is (`terminum-boss.md` AC-325): the tokens its last message read, never the sum of a
//! session's, against those it started at.

use std::time::{Duration, Instant};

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

/// How long after a turn's end its transcript is looked at for more; then not until another's.
const SETTLES: Duration = Duration::from_secs(60);

/// A chapter as it was measured last.
#[derive(Clone, Debug)]
pub(super) struct Sized {
    chapter: i64,
    /// how long its transcript was then: nothing is read again until it grew
    len: u64,
    /// none: no size stood in it
    size: Option<i64>,
    /// the turn it was measured after, and when that was first: its last lines may come after its end
    turn: String,
    since: Instant,
    /// that turn is the chapter's first one measured: what is found after it is the size it started at
    first: bool,
}

#[cfg(test)]
impl Sized {
    pub(super) fn ended_at(&mut self, at: Instant) {
        self.since = at;
    }
}

impl super::Chapters {
    fn above(&self, s: &Seat, over: i64) -> bool {
        let Some(chapter) = &s.chapter else { return false };
        let size = self.sizes.lock().get(&s.project).filter(|z| z.chapter == chapter.id).and_then(|z| z.size);
        size.zip(chapter.start).is_some_and(|(size, start)| size - start >= over)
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
    let (Some(chapter), Some((_, _, turn, _)), true) = (s.chapter.clone(), app.hooks.turn_ended(key), s.heard && s.owed.is_none()) else { return Ok(false) };
    let known = app.boss.chapters.sizes.lock().get(&s.project).cloned().filter(|z| z.chapter == chapter.id);
    let since = known.as_ref().filter(|z| z.turn == turn).map_or_else(Instant::now, |z| z.since);
    if since.elapsed() >= SETTLES {
        return Ok(false);
    }
    let first = chapter.start.is_none() || known.as_ref().is_some_and(|z| z.first && z.turn == turn);
    let session = chapter.session;
    let Some(source) = snapshot(app, move |tx| lives::talk(tx, &session)).await? else { return Ok(false) };
    let read = off(move || {
        let Ok(opened) = place::transcript(&source.agent, &source.path, &source.session, &source.named) else { return Ok(None) };
        let len = opened.meta.len();
        Ok(Some(match known {
            Some(z) if z.len == len => Sized { turn, since, first, ..z },
            _ => Sized { chapter: chapter.id, len, size: hooktokens::last_message(&source.agent, &opened.file), turn, since, first },
        }))
    }).await?;
    let Some(sized) = read else { return Ok(false) };
    if let Some(size) = sized.size.filter(|size| first && chapter.start != Some(*size)) {
        store(app, move |tx| started_at(tx, chapter.id, size)).await?;
    }
    let was = app.boss.chapters.long(s);
    app.boss.chapters.sizes.lock().insert(s.project.clone(), sized);
    Ok(app.boss.chapters.long(s) != was)
}
