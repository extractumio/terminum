// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Commercial
//! What a seat's row in the session list says (`terminum-boss.md` AC-318): the one place that decides it. Where nothing else
//! is to be said, its project's counts (AC-328).

use std::collections::HashMap;

use rusqlite::Transaction;
use serde_json::{json, Value};

use super::chapters::Begins;
use super::looks;
use super::seat::{Seat, State};
use super::Boss;
use crate::tasks::ops::{self, sql};
use crate::tasks::{integration, marks};

/// What a project's row counts, from the store.
#[derive(serde::Serialize)]
pub(crate) struct Counts {
    /// its tasks IN PROGRESS
    run: i64,
    /// its tasks whose work integration landed on the target since midnight; none: its integration is off and landed
    /// nothing, so terminumd does not know what lands
    landed: Option<i64>,
    /// its Boss's open cards, and its tasks in WAIT FOR HUMAN as the Kanban key counts them (terminum-kanban.md AC-117)
    waits: i64,
}

/// The counts of the projects whose seat of `seats` is on, at `now`.
pub(super) fn counted(tx: &Transaction, seats: &[Seat], now: i64) -> Result<HashMap<String, Counts>, String> {
    seats.iter().filter(|s| s.state == State::On).map(|s| Ok((s.project.clone(), counts(tx, &s.project, now)?))).collect()
}

fn counts(tx: &Transaction, project: &str, now: i64) -> Result<Counts, String> {
    // the board's index and not the project's (`+`): it leaves out all that is DONE
    let (run, waits): (i64, i64) = tx.prepare_cached(&format!("SELECT (SELECT count(*) FROM tasks t WHERE +t.project = ?1 AND t.status = 'IN PROGRESS' AND t.archived_at IS NULL),
        (SELECT count(*) FROM tasks t WHERE +t.project = ?1 AND t.status = 'WAIT FOR HUMAN' AND {}) + (SELECT count(*) FROM boss_cards c WHERE c.project = ?1 AND c.answer IS NULL)", marks::human_cards()))
        .map_err(sql)?.query_row([project], |r| Ok((r.get(0)?, r.get(1)?))).map_err(sql)?;
    // by the batches: a task moved to another project since has landed in the one whose batch took it
    let landed: i64 = tx.prepare_cached("WITH today (at) AS (SELECT unixepoch(?2, 'unixepoch', 'localtime', 'start of day', 'utc'))
        SELECT count(DISTINCT e.task) FROM today JOIN integration_batches b ON b.project = ?1 AND coalesce(b.ended_at, today.at) >= today.at JOIN json_each(b.tasks) k
        JOIN events e ON e.task = k.value AND e.kind = 'comment' AND e.at >= today.at AND json_extract(e.data, '$.left') = 'landed' AND json_extract(e.data, '$.batch') = b.id")
        .map_err(sql)?.query_row((project, now), |r| r.get(0)).map_err(sql)?;
    let known = landed > 0 || integration::read(tx, project)?.on;
    Ok(Counts { run, landed: known.then_some(landed), waits })
}

impl Boss {
    /// The row of `project`'s seat; none where it never had a Boss.
    pub fn row(&self, project: &str) -> Option<Value> {
        self.rows.lock().get(project).cloned()
    }

    /// The seats as the store holds them, and what those that are on count; whether a row changed.
    pub(crate) fn took(&self, seats: &[Seat], counts: &HashMap<String, Counts>) -> bool {
        *self.panes.lock() = seats.iter().filter(|s| s.state != State::Off).filter_map(|s| s.pane.clone().map(|key| (key, s.project.clone()))).collect();
        let (asking, clocks) = (self.asking.lock(), self.clocks.lock());
        let rows: HashMap<String, Value> = seats.iter().filter(|s| s.state != State::Off || s.started > 0).map(|s| {
            let draft = clocks.get(&s.project).is_some_and(|c| c.draft);
            (s.project.clone(), row(s, asking.contains(&s.project), draft, self.chapters.long(s), counts.get(&s.project)))
        }).collect();
        let mut held = self.rows.lock();
        let changed = *held != rows;
        *held = rows;
        changed
    }
}

/// A conversation too long to go on, whose row offers a Restart (AC-325).
const LONG: &str = "The Boss's conversation is long";

/// The seat's row: its state, its pane and terminumd's words (AC-318). `stopped`: on, but its agent does not start;
/// `draft`: the owner's draft holds its look back; `long`: its conversation is, and is not rotated (AC-325). Its `counts`
/// stand where it has no words (AC-328).
pub(super) fn row(s: &Seat, asks: bool, draft: bool, long: bool, counts: Option<&Counts>) -> Value {
    let (state, says) = match (s.state, &s.cause) {
        (State::Off, _) => ("off", "Boss is off".to_string()),
        (State::Ending, _) => ("ending", "Boss is off · its agent is ending".into()),
        (State::On, Some(cause)) => ("stopped", format!("The Boss does not start: {cause}")),
        (State::On, None) if asks && !s.heard => ("on", "The Boss's agent asks something before it starts: answer in its terminal".into()),
        (State::On, None) if s.begins.is_some_and(|b| b == Begins::Cleared || s.heard) => ("on", "Starting a new chapter…".into()),
        (State::On, None) if s.cut.is_some() => ("on", format!("A new chapter was cut short: what you typed around {} may not have reached the Boss.", looks::clock(s.cut.unwrap_or(0), ops::now()))),
        (State::On, None) if !s.heard || s.again.is_some() => ("on", "The Boss is starting".into()),
        (State::On, None) if s.owed.as_ref().is_some_and(|o| o.unread(ops::now())) => ("on", "The Boss has not read its brief: press Restart".into()),
        (State::On, None) if long => ("on", LONG.into()),
        (State::On, None) => ("on", String::new()),
    };
    // the press its words offer, where the state alone does not say it
    let press = (says == LONG).then_some("restart");
    let says = looks::said(s, draft, says);
    json!({"state": state, "key": s.pane, "says": says, "press": press, "counts": counts.filter(|_| says.is_empty())})
}
