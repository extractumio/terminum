// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Commercial
//! What terminumd asks of a machine's transcripts (`terminum-boss.md` AC-330), as it is asked there: by a call on this
//! machine, by one request to a host's Agent elsewhere. It names conversations by its own record; the machine that holds a
//! transcript judges its path, reads it and redacts what it answers.

use std::time::Duration;

use serde::{Deserialize, Serialize};

use super::lines::Budget;
use super::rows::{Place, Row, Rows, Which};
use super::search::{Found, Query};
use super::turns::{Conversation, Since, Source, Turns};
use super::words::{Of, Words};
use crate::files::Refused;
use crate::inputs::now_ms;

/// The most one call reads, and the longest it takes.
pub const BYTES: u64 = 200 << 20;
pub const TIME: Duration = Duration::from_secs(10);
/// An agent says its turn has ended a moment before its last lines are in the file: one written to this lately is
/// given that moment, once a call.
const FRESH: Duration = Duration::from_millis(400);

/// A conversation's turns since a place.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct Reading {
    pub source: Source,
    pub since: Since,
    /// the turn its agent is at work on, as `Conversation::turns` takes it
    pub running: Option<String>,
}

#[derive(Debug, Serialize, Deserialize)]
pub enum Ask {
    /// one after another, `most` turns of all given
    Turns(Vec<Reading>, usize),
    Rows(Source, Which, usize),
    /// an item's page: from which character, how many
    Item(Source, Place, usize, usize),
    Search(Vec<Source>, Query),
    /// the last words of a turn that ended, and when they were said
    Words(Source, Of),
    /// the tokens its model read for its last message
    Size(Source),
}

#[derive(Debug, Serialize, Deserialize)]
pub enum Answer {
    Turns(Vec<Result<Turns, Refused>>),
    Rows(Result<Option<Rows>, Refused>),
    Item(Result<Option<Row>, Refused>),
    Search(Result<Found, String>),
    Words(Result<Option<Words>, Refused>),
    Size(Result<Option<i64>, Refused>),
}

#[derive(Debug, Serialize, Deserialize)]
pub struct Request {
    /// terminumd's clock as it asks, unix ms
    pub now: i64,
    /// how much this machine may read of what the call may, and for how long
    pub bytes: u64,
    pub time: Duration,
    pub ask: Ask,
}

/// Two clocks this near are one: a request's own way counts in what is seen of the other, and changes from call to call.
pub(super) const SAME_CLOCK_MS: i64 = 1500;

/// How far another machine's clock is before this one's, given what one reads as the other's word comes: in whole
/// seconds, so what one call answers is where the next looks for it.
fn clock_of(apart: i64) -> i64 {
    if apart.abs() < SAME_CLOCK_MS { 0 } else { (apart + 500).div_euclid(1000) * 1000 }
}

fn fresh(source: &Source) -> bool {
    std::fs::metadata(&source.path).and_then(|m| m.modified()).is_ok_and(|at| at.elapsed().is_ok_and(|age| age < FRESH))
}

impl Request {
    pub fn new(ask: Ask) -> Request {
        Request { now: now_ms(), bytes: BYTES, time: TIME, ask }
    }

    /// As a host's Agent reads it: its own clock beside terminumd's.
    pub fn received(mut self) -> Request {
        let clock = clock_of(now_ms() - self.now);
        match &mut self.ask {
            Ask::Turns(list, _) => list.iter_mut().for_each(|r| r.source.clock = clock),
            Ask::Rows(source, ..) | Ask::Item(source, ..) | Ask::Size(source) => source.clock = clock,
            Ask::Words(source, of) => {
                source.clock = clock;
                of.until = of.until.map(|at| at + SAME_CLOCK_MS);      // what a clock may still be apart
            }
            Ask::Search(sources, _) => sources.iter_mut().for_each(|s| s.clock = clock),
        }
        self
    }

    /// Reads files: off the async workers.
    pub fn answer(self) -> Answer {
        let budget = Budget::new(self.bytes, self.time);
        let unread = |e: std::io::Error| Refused::Unread(e.to_string());
        match self.ask {
            Ask::Turns(list, most) => {
                if list.iter().any(|r| r.running.is_none() && fresh(&r.source)) {
                    std::thread::sleep(FRESH);
                }
                let mut left = most;
                Answer::Turns(list.iter().map(|r| {
                    let turns = Conversation::open(&r.source, &budget)?.turns(&r.since, left, r.running.as_deref()).map_err(unread)?;
                    left = left.saturating_sub(turns.given + turns.again_given);
                    Ok(turns)
                }).collect())
            }
            Ask::Rows(source, which, most) => Answer::Rows(Conversation::open(&source, &budget).and_then(|c| c.rows(&which, most).map_err(unread))),
            Ask::Item(source, place, from, most) => Answer::Item(Conversation::open(&source, &budget).and_then(|c| c.whole(&place, from, most))),
            Ask::Search(sources, query) => Answer::Search(super::search::search(&sources, &query, &budget)),
            Ask::Words(source, of) => {
                if fresh(&source) {
                    std::thread::sleep(FRESH);
                }
                Answer::Words(Conversation::open(&source, &budget).and_then(|c| c.words_of(&of).map_err(unread)))
            }
            Ask::Size(source) => Answer::Size(Conversation::open(&source, &budget).map(|c| crate::cli::hooktokens::last_message(&source.agent, &c.main.file))),
        }
    }
}
