// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Commercial
//! The Boss's look (`terminum-boss.md` AC-324): when one is due, what holds it back, and what terminumd does as the seat
//! takes none. What it says is digest.rs's, how it reaches the Boss wakes/give.rs's, as a wake does; its answer and its
//! tokens are answer.rs's.

mod answer;
mod digest;
mod sessions;

use std::time::{Duration, Instant};

use rusqlite::{OptionalExtension, Transaction};

use super::journal::{self, New};
use super::seat::{self, Seat, State};
use crate::app::Shared;
use crate::dispatcher::screen::Screen;
use crate::dispatcher::{human_at, read_screen, scale, GAP};
use crate::idle_exit::DRAFT;
use crate::tasks::api::store;
use crate::tasks::cron::stamp;
use crate::tasks::ops::{self, sql};
use crate::tasks::schedules;
use crate::tmux::Server;

pub(super) use answer::{cut, read, turned, OPEN};
pub(super) use digest::{digest, size, span};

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
    pub(super) fn word(self) -> &'static str {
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
    /// when the digest it counts from was taken, and the seat's agent started: an agent started anew has its time anew
    from: (i64, i64),
    /// the last beat
    beat: i64,
    /// since when a look has been due with nothing that holds it back
    due: Option<i64>,
    /// the owner's draft holds it back
    pub draft: bool,
}

impl Clock {
    /// One beat more, at `now`, of a seat that took its last digest and was started at `from`; `due`: whether a look is.
    fn beat(&mut self, from: (i64, i64), due: bool, now: i64) {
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
    app.boss.clocks.lock().entry(s.project.clone()).or_default().beat((s.digest, s.started), every.is_some(), now);
    Ok(every)
}

/// A look has been due for the seat `s`, one `every` so many seconds; `why` it takes no prompt now, none: it would. Its
/// owner's draft and a turn that goes on hold the look back; held back by neither for too long, it is missed. Whether the
/// seat's row changed.
pub(super) async fn stands(app: &Shared, s: &Seat, (server, pane): (&Server, &str), every: i64, why: Option<&str>) -> Result<bool, String> {
    // a turn at work and a tmux mode are said before the box is read
    let draft = why == Some(DRAFT) || why.is_some() && drafted(server, pane).await?;
    let held = draft || why.is_some() && goes_on(app, &server.key(pane), Duration::from_secs(every as u64));
    let (changed, missed) = {
        let mut clocks = app.boss.clocks.lock();
        let clock = clocks.entry(s.project.clone()).or_default();
        let changed = std::mem::replace(&mut clock.draft, draft) != draft;
        (changed, clock.missed(held, every, ops::now()))
    };
    if !missed || s.missed == Some(Missed::Reported) {
        return Ok(changed);
    }
    Ok(miss(app, s, server, pane).await? || changed)
}

/// Whether the agent in pane `key` is in the middle of a turn, one that said something within `every`: another hangs, in a
/// tool too, as each of the Boss's answers at once.
fn goes_on(app: &Shared, key: &str, every: Duration) -> bool {
    let quiet = app.hooks.silent(key, Instant::now()).map_or_else(|| app.files.started.elapsed(), |(quiet, _)| quiet);
    crate::idle_exit::busy(app, key) && quiet < every
}

/// Whether the agent's box in `pane` holds words, whatever else goes on there.
async fn drafted(server: &Server, pane: &str) -> Result<bool, String> {
    Ok(matches!(read_screen(server, pane, "claude").await?, Screen::Holds(_)))
}

/// The seat `s` took no digest for two intervals: it is restarted, once, and after that the owner hears of it, once; never
/// while a human is there or their draft is, and their keys wait on the pane's typing queue until it is done. Whether it did
/// either.
async fn miss(app: &Shared, s: &Seat, server: &Server, pane: &str) -> Result<bool, String> {
    let _still = super::typing::still(app).await;
    let queue = server.typing(pane).lock_owned().await;
    let (true, Some(place)) = (!human_at(app, server, pane, HANDS_OFF).await.unwrap_or(true), app.tmux.resolve(&server.key(pane))) else { return Ok(false) };
    if drafted(server, pane).await? {
        return Ok(false);
    }
    tracing::warn!(event = "boss.look", project = %s.project, restarted = s.missed.is_some(), "no look taken for two intervals");
    if s.missed.is_none() {
        // kept with the start it makes: one that cannot be made is a failed start, as any (AC-318)
        let mut was = s.clone();
        was.missed = Some(Missed::Restarted);
        super::chapters::keep(app, &s.project, server.key(pane), queue, None);
        super::again(app, &was, Some(place), &none_since(s.digest, ops::now()).to_lowercase(), None).await?;
        return Ok(true);
    }
    let was = s.clone();
    let told = store(app, move |tx| reported(tx, &was, ops::now())).await?;
    if told {
        crate::reports::changed(app);
    }
    Ok(told)
}

/// The owner is told that the seat `was`, restarted once, takes no look still: whether they are; not when it is no more as it
/// was.
fn reported(tx: &Transaction, was: &Seat, at: i64) -> Result<bool, String> {
    if !seat::still(tx, was)?.is_some_and(|s| s.again.is_none() && s.missed == was.missed) {
        return Ok(false);
    }
    tx.execute("UPDATE boss_seats SET missed = ?2 WHERE project = ?1", (&was.project, Missed::Reported.word())).map_err(sql)?;
    let name = ops::project_place(tx, &was.project)?.0;
    super::report(tx, &was.project, format!("The Boss of {name} takes no look"), &format!("{}: it was restarted once, and takes none still.", none_since(was.digest, at)),
        "terminum looks at the project with it every 15 minutes, or 50 while nothing is active, and it answered none of them.\n\nOpen its terminal to see what holds it, then press Restart in its row's menu.".into())?;
    Ok(true)
}

/// "No look since 10:15".
fn none_since(digest: i64, now: i64) -> String {
    format!("No look since {}", clock(digest, now))
}

/// "10:15", with its day where that is not today.
pub(super) fn clock(at: i64, now: i64) -> String {
    let (then, today) = (stamp(at), stamp(now));
    match then.split_once(' ') { Some((day, time)) if today.starts_with(day) => time.into(), _ => then }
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

/// `project`'s Boss took the digest `shown`: the next is due an interval from now.
pub(super) fn taken(tx: &Transaction, project: &str, shown: &Shown, at: i64) -> Result<(), String> {
    tx.execute("UPDATE boss_seats SET digest_at = ?2, look_tries = 0, missed = NULL WHERE project = ?1", (project, at)).map_err(sql)?;
    schedules::told(tx, &shown.fires)
}

/// The look `project`'s Boss took is turn `turn` of its conversation: its row of the journal, open until its answer is read.
pub(super) fn begun(tx: &Transaction, project: &str, (conversation, turn): (&str, &str), at: i64) -> Result<(), String> {
    cut(tx, project, at)?;
    let row = journal::open(tx, project, &New { kind: journal::LOOK, what: "Look", ..New::default() }, at)?;
    tx.execute("INSERT INTO boss_looks (row, conversation, turn) VALUES (?1, ?2, ?3)", (row, conversation, turn)).map(drop).map_err(sql)
}

/// The look of `project`'s Boss that goes on: the acts made in its turn are its.
pub(crate) fn going(tx: &Transaction, project: &str) -> Result<Option<i64>, String> {
    tx.query_row("SELECT l.row FROM boss_looks l JOIN boss_journal j ON j.id = l.row WHERE j.project = ?1 AND j.kind = 'look' AND j.ended_at IS NULL AND l.over_at IS NULL ORDER BY j.id DESC LIMIT 1",
        [project], |r| r.get(0)).optional().map_err(sql)
}

/// `project`'s Boss is turned on at `at`: its first look comes an interval later. The first Boss it has is told of no older
/// failure of a routine; one turned on again, of those it missed.
pub(super) fn turned_on(tx: &Transaction, project: &str, at: i64) -> Result<(), String> {
    if tx.execute("UPDATE boss_seats SET digest_at = ?2 WHERE project = ?1 AND digest_at > 0", (project, at)).map_err(sql)? == 0 {
        schedules::told_before(tx, project)?;
        tx.execute("UPDATE boss_seats SET digest_at = ?2 WHERE project = ?1", (project, at)).map_err(sql)?;
    }
    Ok(())
}

#[cfg(test)]
#[path = "tests.rs"]
mod tests;
