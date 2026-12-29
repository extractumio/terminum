// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Commercial
//! The Boss's look (`terminum-boss.md` AC-324): when one is due, what holds it back, and what terminumd does as the seat
//! takes none. What it says is digest.rs's, how it reaches the Boss wakes/give.rs's, as a wake does; its answer and its
//! tokens are answer.rs's.

mod answer;
mod digest;
mod sessions;

use std::time::{Duration, Instant};

use rusqlite::Transaction;

use super::journal::{self, New};
use super::seat::{self, Seat, State};
use crate::app::Shared;
use crate::dispatcher::{human_at, scale, GAP};
use crate::idle_exit::DRAFT;
use crate::tasks::api::store;
use crate::tasks::cron::stamp;
use crate::tasks::ops::{self, sql};
use crate::tasks::schedules;
use crate::tmux::Server;

pub(super) use answer::{cut, read, OPEN};
pub(super) use digest::{digest, size};

/// The look's words: what it is about comes by the prompt hook alone (CLAUDE.md §2).
pub(super) const WORDS: &str = "Look.";

/// From one digest to the next look, in seconds: while anything in the project is active, and while nothing is.
const ACTIVE: i64 = 15 * 60;
const QUIET: i64 = 50 * 60;
/// No seat is restarted while a human was at its keys within this time.
const HANDS_OFF: Duration = Duration::from_secs(60);

/// What terminumd did as a seat took no digest for two intervals.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Missed {
    Restarted,
    Reported,
}

impl Missed {
    fn word(self) -> &'static str {
        match self { Missed::Restarted => "restarted", Missed::Reported => "reported" }
    }

    pub(super) fn of(word: Option<String>) -> Option<Missed> {
        [Missed::Restarted, Missed::Reported].into_iter().find(|m| Some(m.word()) == word.as_deref())
    }
}

/// A digest as it was shown.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Shown {
    /// a look's, not a wake's
    pub look: bool,
    /// the failed runs of routines it told of
    pub fires: Vec<i64>,
}

/// How long a look has been due, in memory: time terminumd did not watch counts for nothing.
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct Clock {
    /// when the digest it counts from was taken
    from: i64,
    /// the last beat
    beat: i64,
    /// since when a look has been due with nothing that holds it back
    due: Option<i64>,
    /// the owner's draft holds it back
    pub draft: bool,
    /// how often `Look.` was typed since that digest, and when last
    tries: i64,
    typed: i64,
}

impl Clock {
    /// One beat more, at `now`, of a seat that took its last digest at `from`; `due`: whether a look is.
    fn beat(&mut self, from: i64, due: bool, now: i64) {
        if self.from != from {
            *self = Clock { from, ..Clock::default() };
        }
        self.due = match self.due {
            _ if !due => None,
            Some(since) if now - self.beat <= GAP => Some(since),
            _ => Some(now),
        };
        self.draft &= due;
        self.beat = now;
    }

    /// Whether the seat has taken none for one whole interval since it was due, `held` back at no time: that and the
    /// interval before it are two.
    fn missed(&mut self, held: bool, every: i64, now: i64) -> bool {
        if held {
            self.due = Some(now);
        }
        self.due.is_some_and(|since| now - since >= every)
    }
}

/// How often a look comes now to the seat `s`, in seconds, where one is due; its clock is one beat on.
pub(super) async fn due(app: &Shared, s: &Seat) -> Result<Option<i64>, String> {
    let (now, scale) = (ops::now(), scale());
    let runs = s.state == State::On && s.heard && s.again.is_none() && s.cause.is_none();
    let since = now - s.digest;
    let every = if runs && since >= ACTIVE / scale { Some(if sessions::active(app, s).await? { ACTIVE } else { QUIET } / scale) } else { None };
    let every = every.filter(|every| since >= *every);
    app.boss.clocks.lock().entry(s.project.clone()).or_default().beat(s.digest, every.is_some(), now);
    Ok(every)
}

/// A look has been due for the seat `s`, one `every` so many seconds; `why` it takes no prompt now, none: it would. Its
/// owner's draft and a turn that goes on hold the look back; held back by neither for too long, it is missed. Whether the
/// seat's row changed.
pub(super) async fn stands(app: &Shared, s: &Seat, (server, pane): (&Server, &str), every: i64, why: Option<&str>) -> Result<bool, String> {
    let draft = why == Some(DRAFT);
    let held = draft || why.is_some() && goes_on(app, &server.key(pane), Duration::from_secs(every as u64));
    let (changed, missed) = {
        let mut clocks = app.boss.clocks.lock();
        let clock = clocks.entry(s.project.clone()).or_default();
        let changed = std::mem::replace(&mut clock.draft, draft) != draft;
        (changed, clock.missed(held, every, ops::now()))
    };
    if !missed || s.missed == Some(Missed::Reported) || human_at(app, server, pane, HANDS_OFF).await.unwrap_or(true) {
        return Ok(changed);
    }
    // nothing is being typed there meanwhile
    let _still = super::typing::still(app).await;
    let was = s.clone();
    let done = store(app, move |tx| missed_by(tx, &was, ops::now())).await?;
    tracing::warn!(event = "boss.look", project = %s.project, missed = ?done);
    if done == Some(Missed::Reported) {
        crate::reports::changed(app);
    }
    Ok(changed || done.is_some())
}

/// Whether the agent in pane `key` is in the middle of a turn, one that said something within `every`: another hangs.
fn goes_on(app: &Shared, key: &str, every: Duration) -> bool {
    let quiet = match app.hooks.silent(key, Instant::now()) {
        Some((_, true)) => Duration::ZERO,
        Some((quiet, false)) => quiet,
        None => app.files.started.elapsed(),
    };
    crate::idle_exit::busy(app, key) && quiet < every
}

/// The seat `was` took no digest for two intervals: it is restarted, once, and after that the owner hears of it, once.
/// None: it is no more as it was.
fn missed_by(tx: &Transaction, was: &Seat, at: i64) -> Result<Option<Missed>, String> {
    if !seat::still(tx, was)?.is_some_and(|s| s.again.is_none() && (s.digest, s.missed) == (was.digest, was.missed)) {
        return Ok(None);
    }
    let next = if was.missed.is_none() { Missed::Restarted } else { Missed::Reported };
    tx.execute("UPDATE boss_seats SET missed = ?2 WHERE project = ?1", (&was.project, next.word())).map_err(sql)?;
    if next == Missed::Restarted {
        seat::anew(tx, &was.project, &none_since(was.digest, at).to_lowercase())?;
    } else {
        let name = ops::project_place(tx, &was.project)?.0;
        super::report(tx, &was.project, format!("The Boss of {name} takes no look"), &format!("{}: it was restarted once, and takes none still.", none_since(was.digest, at)),
            "terminum looks at the project with it every 15 minutes, or 50 while nothing is active, and it answered none of them.\n\nOpen its terminal to see what holds it, then press Restart in its row's menu.".into())?;
    }
    Ok(Some(next))
}

/// "No look since 10:15", with its day where that is not today.
fn none_since(digest: i64, now: i64) -> String {
    let (then, today) = (stamp(digest), stamp(now));
    format!("No look since {}", match then.split_once(' ') { Some((day, time)) if today.starts_with(day) => time, _ => &then })
}

/// What the row of the seat `s` says, with what is to be said of its looks before `says`; `draft`: one is held back.
pub(super) fn said(s: &Seat, draft: bool, says: String) -> String {
    match s.missed {
        _ if s.state != State::On || s.cause.is_some() => says,
        Some(_) if says.is_empty() => none_since(s.digest, ops::now()),
        Some(_) => format!("{} · {says}", none_since(s.digest, ops::now())),
        None if draft && says.is_empty() => "Looks paused: your draft".into(),
        None => says,
    }
}

/// Whether a look that is due may be typed: the last one's facts, never printed, have waited their time.
pub(super) fn waited(app: &Shared, project: &str) -> bool {
    app.boss.clocks.lock().get(project).is_some_and(|c| super::wakes::waited(c.tries, c.typed, ops::now()))
}

/// `Look.` was typed for `project`, or may have been.
pub(super) fn typed(app: &Shared, project: &str) {
    if let Some(clock) = app.boss.clocks.lock().get_mut(project) {
        (clock.tries, clock.typed) = (clock.tries + 1, ops::now());
    }
}

/// `project`'s Boss took the digest `shown`: the next is due an interval from now.
pub(super) fn taken(tx: &Transaction, project: &str, shown: &Shown, at: i64) -> Result<(), String> {
    tx.execute("UPDATE boss_seats SET digest_at = ?2, missed = NULL WHERE project = ?1", (project, at)).map_err(sql)?;
    schedules::told(tx, &shown.fires)
}

/// The look `project`'s Boss took is turn `turn` of its conversation: its row of the journal, open until its answer is read.
pub(super) fn begun(tx: &Transaction, project: &str, (conversation, turn): (&str, &str), at: i64) -> Result<(), String> {
    cut(tx, project, at)?;
    let row = journal::open(tx, project, &New { kind: journal::LOOK, what: "Look", ..New::default() }, at)?;
    tx.execute("INSERT INTO boss_looks (row, conversation, turn) VALUES (?1, ?2, ?3)", (row, conversation, turn)).map(drop).map_err(sql)
}

/// `project`'s Boss is turned on at `at`: its first look comes an interval later, and tells of no older failure.
pub(super) fn turned_on(tx: &Transaction, project: &str, at: i64) -> Result<(), String> {
    tx.execute("UPDATE boss_seats SET digest_at = ?2 WHERE project = ?1", (project, at)).map_err(sql)?;
    let failed: Vec<i64> = schedules::failed_untold(tx, project)?.into_iter().map(|f| f.fire).collect();
    schedules::told(tx, &failed)
}

#[cfg(test)]
#[path = "tests.rs"]
mod tests;
