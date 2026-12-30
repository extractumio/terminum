// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Commercial
//! A Boss's request for a report (`terminum-boss.md` AC-334), as the store keeps it: one a session, open from terminumd's
//! typing of it until the turn it began ended, or something closed it before; either wakes the Boss, which is told which.

use std::collections::{HashMap, HashSet};

use parking_lot::Mutex;
use rusqlite::{OptionalExtension, Transaction};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

use super::kept::Kept;
use super::lives::{self, Said, ITS_OWN};
use super::wakes;
use crate::app::Shared;
use crate::dispatcher::{scale, Missed};
use crate::inputs::now_ms;
use crate::tasks::ops::{rows, sql};

/// What terminumd types, under the first line of every text of the Boss's.
pub(crate) const WORDS: &str = "Report in at most 8 lines: the task, what is done, what is left, what blocks you, your next step. Do nothing else in this turn.";
/// Whose the turn is that such a request begins.
pub(crate) const REPORT: &str = "report";
/// A request with no end closes after as long, ms.
const OPEN: i64 = 30 * 60_000;
/// How long after the plan's question reached an agent nothing it says can be its answer yet, ms: another machine's clock
/// is not this one's to the second.
const APART: i64 = 1000;

/// Why a report's turn is not over at its end's hook.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Pause {
    /// the plan's question held it then (unix ms), and the agent goes on to answer that (terminum-agents.md AC-97)
    Held(i64),
    /// background work of its own runs on
    GoesOn,
}

/// How a request closed.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub(super) enum End {
    Given,
    Failed,
    /// a new prompt came into the session
    Prompted,
    /// its agent's conversation ended, or its session closed
    Gone,
    /// 30 minutes passed
    Late,
}

/// An open request.
#[derive(Clone, Debug)]
pub(super) struct Open {
    pub life: i64,
    pub project: String,
    pub conversation: i64,
    pub title: String,
    pub at: i64,
    pub turn: Option<String>,
    held: Option<i64>,
    goes_on: bool,
}

/// Where a report stands in its transcript: said in this turn, which ended `at`, and not after `until`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub(crate) struct Place {
    pub conversation: i64,
    pub turn: String,
    pub at: i64,
    pub until: Option<i64>,
}

const COLUMNS: &str = "SELECT a.life, a.project, a.conversation, a.title, a.asked_at, a.turn, a.held_at, a.goes_on FROM boss_asks a";

fn of_row(r: &rusqlite::Row) -> rusqlite::Result<Open> {
    Ok(Open { life: r.get(0)?, project: r.get(1)?, conversation: r.get(2)?, title: r.get(3)?, at: r.get(4)?, turn: r.get(5)?, held: r.get(6)?, goes_on: r.get(7)? })
}

/// Whether a report is asked of the session in pane `key`, and `project`'s Boss was not told of its end yet.
pub(crate) fn asked(tx: &Transaction, project: &str, key: &str) -> Result<bool, String> {
    tx.query_row("SELECT EXISTS (SELECT 1 FROM session_lives l WHERE l.pane_key = ?2 AND l.gone = 0 AND (EXISTS (SELECT 1 FROM boss_asks a WHERE a.life = l.id)
        OR EXISTS (SELECT 1 FROM boss_wakes w JOIN session_stays s ON s.id = w.stay WHERE w.project = ?1 AND w.kind = 'report' AND w.state = 'waiting' AND s.life = l.id)))",
        (project, key), |r| r.get(0)).map_err(sql)
}

/// The words are about to go into the session of `text`, or, `begun`, their Enter: the request is open, or still is.
pub(crate) fn stands(tx: &Transaction, text: &Kept, begun: bool) -> Result<Result<(), Missed>, String> {
    let life = "(SELECT life FROM session_stays WHERE id = ?1)";
    if begun {
        let open = tx.query_row(&format!("SELECT EXISTS (SELECT 1 FROM boss_asks WHERE life = {life})"), [text.facts.stay], |r| r.get::<_, bool>(0)).map_err(sql)?;
        return Ok(if open { Ok(()) } else { Err(Missed::CalledOff("another prompt came first".into())) });
    }
    let made = tx.execute(&format!("INSERT INTO boss_asks (life, project, conversation, title, asked_at)
        SELECT {life}, ?2, c.id, ?3, ?4 FROM conversations c WHERE c.session = ?5 AND EXISTS (SELECT 1 FROM conversation_runs r WHERE r.conversation = c.id AND r.life = {life}) LIMIT 1"),
        (text.facts.stay, &text.project, &text.title, now_ms(), &text.facts.conversation)).map_err(sql)?;
    Ok(if made == 1 { Ok(()) } else { Err(Missed::NotNow("terminumd has not heard yet which conversation it holds".into())) })
}

/// Nothing of the request was typed into the session of `text`: it was never made.
pub(super) fn untyped(tx: &Transaction, text: &Kept) -> Result<(), String> {
    tx.execute("DELETE FROM boss_asks WHERE turn IS NULL AND life = (SELECT life FROM session_stays WHERE id = ?1)", [text.facts.stay]).map(drop).map_err(sql)
}

/// The owner turned `project`'s Boss off: nobody waits for its reports.
pub(super) fn turned_off(tx: &Transaction, project: &str) -> Result<(), String> {
    tx.execute("DELETE FROM boss_asks WHERE project = ?1", [project]).map(drop).map_err(sql)
}

fn open(tx: &Transaction, conversation: i64) -> Result<Option<Open>, String> {
    tx.query_row(&format!("{COLUMNS} WHERE a.conversation = ?1"), [conversation], of_row).optional().map_err(sql)
}

/// The end of the turn in `conversation` is no end of its report yet.
pub(super) fn paused(tx: &Transaction, conversation: i64, why: Pause) -> Result<(), String> {
    match why {
        // the first question's: a second one asks of what was said since
        Pause::Held(at) => tx.execute("UPDATE boss_asks SET held_at = coalesce(held_at, ?2) WHERE conversation = ?1 AND turn IS NOT NULL", (conversation, at)),
        Pause::GoesOn => tx.execute("UPDATE boss_asks SET goes_on = 1 WHERE conversation = ?1 AND turn IS NOT NULL", [conversation]),
    }.map(drop).map_err(sql)
}

/// `conversation` is at `turn` since `at` (unix ms), which ended as `how` says: a request there takes its turn, gets its
/// end by that turn's, or is closed by another prompt's.
pub(super) fn turned(tx: &Transaction, conversation: i64, turn: &str, how: Option<&str>, at: i64) -> Result<(), String> {
    let Some(open) = open(tx, conversation)? else { return Ok(()) };
    if open.turn.as_deref() == Some(turn) {
        return match how {
            Some(how) if !open.goes_on => close(tx, &open, if how == "failed" { End::Failed } else { End::Given }, how == "asks", at),
            _ => Ok(()),
        };
    }
    let by: Option<String> = tx.query_row("SELECT sender FROM conversation_turns WHERE conversation = ?1 AND turn = ?2", (conversation, turn), |r| r.get(0)).optional().map_err(sql)?;
    let takes = |tx: &Transaction| tx.execute("UPDATE boss_asks SET turn = ?2, held_at = NULL, goes_on = 0 WHERE conversation = ?1", (conversation, turn)).map(drop).map_err(sql);
    match (by.as_deref(), &open.turn) {
        (Some(REPORT), None) => takes(tx),
        // the end of a turn of before, or one its agent began as the words came: they wait behind it
        (_, None) if how.is_some() => Ok(()),
        (Some(ITS_OWN), None) => Ok(()),
        // its background work ended, and the agent goes on by itself
        (Some(ITS_OWN), Some(_)) if open.goes_on => takes(tx),
        _ => close(tx, &open, End::Prompted, false, at),
    }
}

/// The agent of `conversation` ended it at `at`.
pub(super) fn gone(tx: &Transaction, conversation: i64, at: i64) -> Result<(), String> {
    open(tx, conversation)?.map_or(Ok(()), |open| close(tx, &open, End::Gone, false, at))
}

fn close(tx: &Transaction, open: &Open, how: End, asks: bool, at: i64) -> Result<(), String> {
    tx.execute("DELETE FROM boss_asks WHERE life = ?1", [open.life]).map_err(sql)?;
    let place = open.turn.clone().map(|turn| Place { conversation: open.conversation, turn, at, until: open.held.map(|held| held + APART) });
    if how == End::Given && let Some(place) = &place {
        tx.execute("INSERT INTO boss_sessions (project, life, report) VALUES (?1, ?2, ?3) ON CONFLICT DO UPDATE SET report = ?3", (&open.project, open.life, json!(place).to_string())).map_err(sql)?;
    }
    wakes::reported(tx, open, json!({"how": how, "asks": asks, "place": place, "asked": open.at, "title": open.title}), at)
}

/// The open requests of `project` that no hook closes, and how each is over: its session closed, or holds another
/// conversation now, or 30 minutes passed.
fn over(tx: &Transaction, project: &str, now: i64) -> Result<Vec<(Open, End)>, String> {
    let all = rows(tx, &format!("{COLUMNS} WHERE a.project = ?1"), [project], of_row)?;
    all.into_iter().filter_map(|open| {
        let there = tx.query_row("SELECT EXISTS (SELECT 1 FROM session_stays s JOIN session_lives l ON l.id = s.life WHERE s.life = ?1 AND s.project = ?2 AND s.ended_at IS NULL AND l.gone = 0)
            AND ?3 = (SELECT conversation FROM conversation_runs WHERE life = ?1 ORDER BY id DESC LIMIT 1)", (open.life, project, open.conversation), |r| r.get::<_, bool>(0)).map_err(sql);
        match there {
            Err(error) => Some(Err(error)),
            Ok(false) => Some(Ok((open, End::Gone))),
            Ok(true) => (now - open.at >= OPEN / scale()).then_some(Ok((open, End::Late))),
        }
    }).collect()
}

/// Whether a request of `project` is over with no hook's word (`pass`).
pub(super) fn is_over(tx: &Transaction, project: &str, now: i64) -> Result<bool, String> {
    Ok(!over(tx, project, now)?.is_empty())
}

pub(super) fn pass(tx: &Transaction, project: &str, now: i64) -> Result<(), String> {
    over(tx, project, now)?.iter().try_for_each(|(open, how)| close(tx, open, *how, false, now))
}

/// Whether the end of `turn` in `conversation` is a report's own: its request waits for it, or told the Boss of it.
pub(super) fn holds(tx: &Transaction, project: &str, conversation: i64, turn: &str) -> Result<bool, String> {
    tx.query_row("SELECT EXISTS (SELECT 1 FROM boss_asks WHERE conversation = ?2 AND turn = ?3)
        OR EXISTS (SELECT 1 FROM boss_wakes WHERE project = ?1 AND kind = 'report' AND json_extract(data, '$.how') IN ('given', 'failed')
            AND json_extract(data, '$.place.conversation') = ?2 AND json_extract(data, '$.place.turn') = ?3)", (project, conversation, turn), |r| r.get(0)).map_err(sql)
}

/// Where the last report of session `life` stands, for `project`'s Boss.
pub(crate) fn last(tx: &Transaction, project: &str, life: i64) -> Result<Option<Place>, String> {
    let kept: Option<String> = tx.query_row("SELECT report FROM boss_sessions WHERE project = ?1 AND life = ?2", (project, life), |r| r.get(0)).optional().map_err(sql)?.flatten();
    Ok(kept.and_then(|kept| serde_json::from_str(&kept).ok()))
}

/// The session in stay `stay` answered a text of `project`'s Boss, which is woken for it at once.
pub(super) fn answered(tx: &Transaction, project: &str, stay: i64) -> Result<(), String> {
    tx.execute("INSERT INTO boss_sessions (project, life, replies) SELECT ?1, life, 1 FROM session_stays WHERE id = ?2 ON CONFLICT DO UPDATE SET replies = replies + 1", (project, stay)).map(drop).map_err(sql)
}

/// A human's prompt went into pane `key`: its answers to the Boss count anew.
pub(super) fn prompted(tx: &Transaction, key: &str) -> Result<(), String> {
    tx.execute("UPDATE boss_sessions SET replies = 0 WHERE replies > 0 AND life IN (SELECT id FROM session_lives WHERE pane_key = ?1 AND gone = 0)", [key]).map(drop).map_err(sql)
}

/// The background work each pane's agent had at its last turn's end, by the agent's own IDs.
#[derive(Default)]
pub(crate) struct Background(Mutex<HashMap<String, Ran>>);

#[derive(Default)]
struct Ran {
    last: HashSet<String>,
    /// what ran as the report was asked, until its turn is over
    before: Option<HashSet<String>>,
}

impl Background {
    /// A prompt went into pane `key`, one that asks for a `report` or another.
    pub(super) fn prompted(&self, key: &str, report: bool) {
        if let Some(ran) = self.0.lock().get_mut(key) {
            ran.before = report.then(|| ran.last.clone());
        }
    }

    /// `running` as pane `key`'s turn ended: whether some of it is a report's own. What ran before terminumd started is not
    /// known, and counts as older.
    fn left(&self, key: &str, running: HashSet<String>) -> bool {
        let mut all = self.0.lock();
        let ran = all.entry(key.to_string()).or_default();
        let own = ran.before.as_ref().is_some_and(|before| !running.is_subset(before));
        ran.last = running;
        if !own {
            ran.before = None;
        }
        own
    }
}

/// A main agent's Stop in pane `key`, before its turn's end is told: background work of a report's own keeps that open.
pub(crate) fn stopped(app: &Shared, key: &str, ev: &Value) {
    if ev["event"] == "Stop" && ev["sub"].as_str().is_none_or(str::is_empty) {
        let running = ev["background_ids"].as_array().into_iter().flatten().filter_map(|id| id.as_str().map(str::to_string)).collect();
        if app.boss.background.left(key, running) {
            pause(app, ev, Pause::GoesOn);
        }
    }
}

/// The plan's question held this Stop back: what the agent said until now is its report, if it gave one.
pub(crate) fn held(app: &Shared, ev: &Value) {
    pause(app, ev, Pause::Held(now_ms()));
}

fn pause(app: &Shared, ev: &Value, why: Pause) {
    if let (Some(agent), Some(session)) = (ev["agent"].as_str(), ev["session"].as_str()) {
        lives::push(app, Said::Paused(agent.into(), session.into(), why));
    }
}

#[cfg(test)]
#[path = "reports_tests.rs"]
mod tests;
