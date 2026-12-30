// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Commercial
//! A chapter's end and the next one's beginning in the store (`terminum-boss.md` AC-325): what the beat (mod.rs) and the
//! seat's hooks write of them.

use rusqlite::{OptionalExtension, Transaction};

use crate::boss::constitution::words;
use crate::boss::journal::{self, Outcome};
use crate::boss::seat::{self, Seat, State};
use crate::tasks::ops::{self, sql};

/// The most words a chapter's note has.
const NOTE_MOST: usize = 300;
/// The journal's row of a rotation, open from the note's request until the new conversation has its brief.
const ROTATION: &str = "New chapter";

/// The chapter of a seat that goes on.
#[derive(Clone, Debug, PartialEq)]
pub struct Chapter {
    pub(super) id: i64,
    pub(super) session: String,
    /// the size it started at, once measured
    pub(super) start: Option<i64>,
    /// its client compacted its conversation, or is about to
    pub(super) compacted: bool,
}

/// Its column in a read of the seats: none where no conversation goes on.
pub(in crate::boss) const COLUMN: &str = "(SELECT json_array(c.id, c.session, c.start_size, c.compacted) FROM boss_chapters c WHERE c.project = boss_seats.project AND c.ended_at IS NULL)";

impl Chapter {
    pub(in crate::boss) fn of(column: Option<String>) -> Option<Chapter> {
        let (id, session, start, compacted): (i64, String, Option<i64>, i64) = serde_json::from_str(&column?).ok()?;
        Some(Chapter { id, session, start, compacted: compacted != 0 })
    }
}

/// How a new conversation is on its way into a seat, the owner's keys waiting for its brief.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Begins {
    /// terminumd cleared the one before
    Cleared,
    /// its agent was started
    Started,
}

impl Begins {
    /// Of a read of the seats: whether one is on its way, and whether a rotation says why.
    pub(in crate::boss) fn of(comes: bool, rotated: bool) -> Option<Begins> {
        comes.then_some(if rotated { Begins::Cleared } else { Begins::Started })
    }
}

/// The seat `was` as it stands, in the chapter it was in, which owes no brief: a rotation judged on another is no more true.
fn stands(tx: &Transaction, was: &Seat) -> Result<(), String> {
    match seat::still(tx, was)? {
        Some(now) if now.again.is_none() && now.owed.is_none() && now.chapter == was.chapter && now.chapter.is_some() => Ok(()),
        _ => Err("the seat changed meanwhile".into()),
    }
}

/// The chapter of the seat `was` is about to be asked for its note: the rotation's row of the journal, open.
pub(super) fn asks(tx: &Transaction, was: &Seat, why: &str, at: i64) -> Result<(), String> {
    stands(tx, was)?;
    journal::coming(tx, &was.project, ROTATION, why, at).map(drop)
}

/// `/clear` is about to be typed into the seat `was`.
pub(super) fn clears(tx: &Transaction, was: &Seat, why: &str, at: i64) -> Result<(), String> {
    stands(tx, was)?;
    tx.execute("UPDATE boss_seats SET begins_at = ?2, begins_why = ?3 WHERE project = ?1", (&was.project, at, why)).map(drop).map_err(sql)
}

/// The owner's keys wait for the seat's new conversation no more, and a rotation under way ends so, `words` in its row.
pub(super) fn over(tx: &Transaction, project: &str, outcome: Outcome, words: &str, at: i64) -> Result<(), String> {
    went_in(tx, project)?;
    ended(tx, project, outcome, words, at)
}

/// None of the owner's keys waits for the seat's new conversation any more.
pub(super) fn went_in(tx: &Transaction, project: &str) -> Result<(), String> {
    tx.execute("UPDATE boss_seats SET begins_at = NULL, begins_why = NULL WHERE project = ?1", [project]).map(drop).map_err(sql)
}

/// A rotation under way ends so, `words` in its row, while the owner's keys are on their way in: nothing starts over for
/// them where terminumd ends before they went (`cut`), which is said all the same.
pub(super) fn through(tx: &Transaction, project: &str, outcome: Outcome, words: &str, at: i64) -> Result<(), String> {
    tx.execute("UPDATE boss_seats SET begins_why = NULL WHERE project = ?1", [project]).map_err(sql)?;
    ended(tx, project, outcome, words, at)
}

fn ended(tx: &Transaction, project: &str, outcome: Outcome, words: &str, at: i64) -> Result<(), String> {
    for row in ops::rows(tx, "SELECT id FROM boss_journal WHERE project = ?1 AND kind = 'seat' AND what = ?2 AND outcome IS NULL", (project, ROTATION), |r| r.get::<_, i64>(0))? {
        journal::end(tx, row, outcome, words, None, at)?;
    }
    Ok(())
}

/// A terminumd that ended left the conversation of the seat `was` on its way: its row says so from here on. Whether it was
/// so still.
pub(super) fn cut(tx: &Transaction, was: &Seat, at: i64) -> Result<bool, String> {
    let cut = tx.execute("UPDATE boss_seats SET cut_at = begins_at WHERE project = ?1 AND begins_at IS NOT NULL", [&was.project]).map_err(sql)? == 1;
    if cut {
        over(tx, &was.project, Outcome::Partly, "Cut short: terminumd ended before the new conversation had its brief.", at)?;
    }
    Ok(cut)
}

/// Keys the owner typed at `at` did not reach the seat of `project`: its row says so, as of a conversation cut short.
pub(super) fn lost(tx: &Transaction, project: &str, at: i64) -> Result<(), String> {
    tx.execute("UPDATE boss_seats SET cut_at = ?2 WHERE project = ?1", (project, at)).map(drop).map_err(sql)
}

/// The owner typed into the seat again since one was cut short.
pub(super) fn typed_again(tx: &Transaction, project: &str) -> Result<(), String> {
    tx.execute("UPDATE boss_seats SET cut_at = NULL WHERE project = ?1", [project]).map(drop).map_err(sql)
}

/// What a hook of a seat's own agent said of its conversation.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Said {
    /// it goes on in the seat
    Runs,
    /// it took the prompt of this chapter's brief
    Taken(i64),
    /// its client compacts it, or has
    Compacts,
}

#[derive(Clone, Debug)]
pub struct Heard {
    pub project: String,
    pub key: String,
    pub session: String,
    pub said: Said,
    /// unix seconds
    pub at: i64,
}

/// Keeps what a hook said, in the order the hooks came: whether the beat has something to do for it.
pub(in crate::boss) fn heard(tx: &Transaction, h: &Heard) -> Result<bool, String> {
    if h.said == Said::Runs {
        return seat::heard(tx, &h.key, &h.session, h.at);
    }
    let Some(seat) = seat::in_pane(tx, &h.key)?.filter(|s| s.state == State::On) else { return Ok(false) };
    let Some(chapter) = seat.chapter.filter(|c| c.session == h.session) else { return Ok(false) };
    let Said::Taken(id) = h.said else {
        tx.execute("UPDATE boss_chapters SET compacted = 1 WHERE id = ?1", [chapter.id]).map_err(sql)?;
        return Ok(false);                              // its turn goes on: the beat after its end
    };
    if id != chapter.id {
        return Ok(false);                              // another conversation's prompt, typed again
    }
    let words = format!("Conversation {} goes on, {}.", seat::number(tx, &seat.project, chapter.id)?, if before(tx, &seat.project, chapter.id)?.is_some() { "the note of the one before in its brief" } else { "with no note of the one before" });
    through(tx, &seat.project, Outcome::Done, &words, h.at)?;
    Ok(seat.begins.is_some())
}

/// The size chapter `id` started at.
pub(super) fn started_at(tx: &Transaction, id: i64, size: i64) -> Result<(), String> {
    tx.execute("UPDATE boss_chapters SET start_size = ?2 WHERE id = ?1", (id, size)).map(drop).map_err(sql)
}

/// The last chapter `project`'s seat had until now.
pub(in crate::boss) fn last(tx: &Transaction, project: &str) -> Result<i64, String> {
    tx.query_row("SELECT coalesce(max(id), 0) FROM boss_chapters WHERE project = ?1", [project], |r| r.get(0)).map_err(sql)
}

/// note {chapter}: what `project`'s chapter that goes on leaves the next one, in place of what it left before, and the end
/// of its `row` of the journal.
pub(super) fn note(tx: &Transaction, project: &str, text: &str, row: Option<i64>, at: i64) -> Result<String, String> {
    let text = crate::sent::redact(&crate::plans::rules::clean(text));
    match words(&text) {
        0 => return Err("chapter is required: the note's words.".into()),
        n if n > NOTE_MOST => return Err(format!("A note of {n} words: a chapter's holds {NOTE_MOST}. Keep what the next one must know.")),
        _ => {}
    }
    if tx.execute("UPDATE boss_chapters SET note = ?2 WHERE project = ?1 AND ended_at IS NULL", (project, &text)).map_err(sql)? == 0 {
        return Err("No conversation of the Boss goes on: nothing to note for the next.".into());
    }
    let said = "Kept as this conversation's note: the next one has it in its brief.";
    if let Some(row) = row {
        journal::done(tx, row, said, None, at)?;
    }
    Ok(said.into())
}

/// The chapter before `chapter` that lived, its brief read: one whose agent ended before that left nothing. When it began.
fn lived(tx: &Transaction, project: &str, chapter: i64) -> Result<Option<(i64, Option<String>)>, String> {
    tx.query_row("SELECT began_at, note FROM boss_chapters WHERE project = ?1 AND id < ?2 AND brief IS NOT 'owed' ORDER BY id DESC LIMIT 1", (project, chapter), |r| Ok((r.get(0)?, r.get(1)?))).optional().map_err(sql)
}

/// The note the chapter before `chapter` left.
pub(in crate::boss) fn before(tx: &Transaction, project: &str, chapter: i64) -> Result<Option<String>, String> {
    Ok(lived(tx, project, chapter)?.and_then(|(_, note)| note))
}

/// Since when an act with no end is told to `chapter` as open: the beginning of the one before.
pub(super) fn acts_since(tx: &Transaction, project: &str, chapter: i64) -> Result<i64, String> {
    Ok(lived(tx, project, chapter)?.map_or(0, |(began, _)| began))
}
