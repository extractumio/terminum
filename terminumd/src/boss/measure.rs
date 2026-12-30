// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Commercial
//! What a project's Boss is judged by (`terminum-boss.md` AC-329): the last 7 and 28 days, neither from before it was first
//! turned on, against the 28 days before that. Every number is counted here, from the store, the input log and the journal.
//! One whose source began within the period says since when; one with no source has no number, never a zero.

use rusqlite::{OptionalExtension, Transaction};
use serde_json::{json, Value};

use super::answers;
use crate::dashboard::median;
use crate::dispatcher::usage::Totals;
use crate::tasks::ops::{rows, sql, ARCHIVED};

const DAY: i64 = 86_400;
/// The days of the two periods, and of the one before the Boss.
const PERIODS: [i64; 2] = [7, 28];
const BEFORE: i64 = 28;
/// A text of the Boss's within this many ms of a human's key in its pane broke the gate's rule (AC-322).
const HANDS_OFF: i64 = 60_000;
/// A row of typed keys has no pause over 2 s (inputs/mod.rs `IDLE`): one this many ms long is none.
const LONGEST: i64 = 3_600_000;
/// A share under this many answers is shown as a count.
const FEW: i64 = 10;

/// From `from` up to `to`, unix seconds.
#[derive(Clone, Copy)]
struct Span {
    from: i64,
    to: i64,
}

impl Span {
    /// `numbers` of a source that `began` then, with `since` where that is within the period; null where it began after it
    /// or never.
    fn told(self, began: Option<i64>, numbers: impl FnOnce(Span) -> Result<Value, String>) -> Result<Value, String> {
        let Some(began) = began.filter(|at| *at < self.to) else { return Ok(Value::Null) };
        let since = (began > self.from).then_some(began);
        let mut told = numbers(Span { from: since.unwrap_or(self.from), ..self })?;
        if !told.is_null() {
            told["since"] = json!(since);
        }
        Ok(told)
    }
}

/// The numbers of `project`'s Boss at `now`; `on_since` null: it never had one.
pub(super) fn numbers(tx: &Transaction, project: &str, now: i64) -> Result<Value, String> {
    let seat: Option<(Option<i64>, Option<i64>, bool)> = tx.query_row("SELECT first_on, counted_from, state = 'on' FROM boss_seats WHERE project = ?1", [project], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?))).optional().map_err(sql)?;
    let Some((Some(first), counted_from, is_on)) = seat else { return Ok(json!({"on_since": null})) };
    let (waits, board, presses) = (waits(tx, project)?, board(tx, project)?, presses(tx, project)?);
    let log = log(tx)?.max(counted_from);
    let on = |span: Span| on_for(first, &presses, is_on, span);
    let periods = PERIODS.map(|days| {
        let span = Span { from: first.max(now - days * DAY), to: now };
        Ok(json!({
            "days": days, "from": span.from, "to": span.to, "on": on(span),
            "waits": span.told(board, |span| Ok(waited(&waits, span)))?,
            "answers": answered(tx, project, span)?,
            "texts": span.told(log, |span| texts(tx, project, span))?,
            "looks": looks(tx, project, span, on(span))?,
            "spent": span.told(counted_from, |span| spent(tx, project, span, on(span)))?,
        }))
    }).into_iter().collect::<Result<Vec<Value>, String>>()?;
    let span = Span { from: first - BEFORE * DAY, to: first };
    Ok(json!({"on_since": first, "periods": periods, "before": {"days": BEFORE, "waits": span.told(board, |span| Ok(waited(&waits, span)))?}}))
}

/// Since when the board says something of the project: its first task was made, or came from another project.
fn board(tx: &Transaction, project: &str) -> Result<Option<i64>, String> {
    tx.query_row("SELECT min(coalesce((SELECT max(m.at) FROM events m WHERE m.task = t.id AND m.kind = 'project'), t.created_at)) FROM tasks t WHERE t.project = ?1", [project], |r| r.get(0)).map_err(sql)
}

/// The first row the input log holds, whatever its project: unix seconds.
fn log(tx: &Transaction) -> Result<Option<i64>, String> {
    tx.query_row("SELECT min(at) / 1000 FROM inputs", [], |r| r.get(0)).map_err(sql)
}

/// The owner's presses, oldest first: when, and whether it turned the Boss on.
fn presses(tx: &Transaction, project: &str) -> Result<Vec<(i64, bool)>, String> {
    rows(tx, "SELECT at, what = 'Turned on' FROM boss_journal WHERE project = ?1 AND kind = 'seat' AND what IN ('Turned on', 'Turned off') ORDER BY id", [project], |r| Ok((r.get(0)?, r.get(1)?)))
}

/// How many seconds of `span` the Boss was on, first turned on at `first`. The journal keeps 180 days of `presses`: before
/// the first of them it was what that one changed, and with none it is what it `is_on` now.
fn on_for(first: i64, presses: &[(i64, bool)], is_on: bool, span: Span) -> i64 {
    let mut on = presses.first().map_or(is_on, |(_, turned_on)| !turned_on).then_some(first);
    let within = |from: i64, to: i64| (to.min(span.to) - from.max(span.from)).max(0);
    let mut seconds = 0;
    for (at, turned_on) in presses {
        if *turned_on {
            on.get_or_insert(*at);
        } else if let Some(from) = on.take() {
            seconds += within(from, *at);
        }
    }
    seconds + on.map_or(0, |from| within(from, span.to))
}

/// `total` a day of `on` seconds; none for under one day: some hours say nothing of a day.
fn a_day(total: i64, on: i64) -> Option<f64> {
    (on >= DAY).then(|| total as f64 * DAY as f64 / on as f64)
}

/// Each stay of the project's tasks in WAIT FOR HUMAN: from when, until when. One begins as the task comes to wait on the
/// project's board: moved there, brought back from the archive, or moved here from another project as it waits, whose own
/// stays are not this one's; it ends as the task is moved on or archived.
fn waits(tx: &Transaction, project: &str) -> Result<Vec<(i64, Option<i64>)>, String> {
    let events: Vec<(String, i64, Option<bool>, Option<bool>)> = rows(tx, "SELECT e.task, e.at, CASE e.kind WHEN 'move' THEN json_extract(e.data, '$.to') IS 'WAIT FOR HUMAN' END,
            CASE e.kind WHEN 'archive' THEN coalesce(substr(e.text, 1, length(?2)) = ?2, 0) END
        FROM tasks t JOIN events e ON e.task = t.id AND e.kind IN ('move', 'archive', 'project') WHERE t.project = ?1 ORDER BY e.task, e.rowid",
        (project, ARCHIVED), |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)))?;
    let mut waits: Vec<(i64, Option<i64>)> = Vec::new();
    let (mut task, mut first, mut waiting, mut archived) = ("", 0, false, false);
    for (of, at, moved, put_away) in &events {
        if task != of {
            (task, first, waiting, archived) = (of, waits.len(), false, false);
        }
        let mut stood = waiting && !archived;
        if moved.is_none() && put_away.is_none() {
            waits.truncate(first);
            stood = false;
        }
        (waiting, archived) = (moved.unwrap_or(waiting), put_away.unwrap_or(archived));
        match (stood, waiting && !archived) {
            (true, false) => waits.last_mut().expect("the one that stood").1 = Some(*at),
            (false, true) => waits.push((*at, None)),
            _ => {}
        }
    }
    Ok(waits)
}

/// Those of `waits` that stood at some time in `span`, each as long as it had lasted by its end or the period's.
fn waited(waits: &[(i64, Option<i64>)], span: Span) -> Value {
    let long: Vec<i64> = waits.iter().filter(|(began, ended)| *began < span.to && ended.is_none_or(|at| at > span.from))
        .map(|(began, ended)| ended.map_or(span.to, |at| at.min(span.to)) - began).collect();
    json!({"count": long.len(), "median": median(long.clone()), "longest": long.iter().max(), "over_day": long.iter().filter(|s| **s > DAY).count()})
}

/// The Boss's answers in the owner's place, and how many he reversed since; `few`: too few for a share.
fn answered(tx: &Transaction, project: &str, span: Span) -> Result<Value, String> {
    let (given, reversed) = answers::counted(tx, project, span.from, span.to)?;
    Ok(json!({"count": given, "reversed": reversed, "few": given < FEW}))
}

/// The Boss's texts that tmux took, and how many of them a human's key in the same pane came less than 60 s before; none
/// where the log holds nothing of the period.
fn texts(tx: &Transaction, project: &str, span: Span) -> Result<Value, String> {
    let logged: bool = tx.query_row("SELECT EXISTS (SELECT 1 FROM inputs WHERE at >= ?1 AND at < ?2)", (span.from * 1000, span.to * 1000), |r| r.get(0)).map_err(sql)?;
    if !logged { return Ok(Value::Null) }
    tx.query_row("SELECT count(*), coalesce(sum(EXISTS (SELECT 1 FROM inputs k WHERE k.at BETWEEN i.at - ?4 AND i.at AND k.pane = i.pane AND k.sender = 'human'
            AND k.kind IN ('typed', 'paste', 'path') AND k.ended > i.at - ?5)), 0)
        FROM inputs i WHERE i.at >= ?2 AND i.at < ?3 AND i.sender = 'boss' AND i.project = ?1 AND i.bytes > 0",
        (project, span.from * 1000, span.to * 1000, LONGEST, HANDS_OFF), |r| Ok(json!({"count": r.get::<_, i64>(0)?, "at_a_key": r.get::<_, i64>(1)?}))).map_err(sql)
}

/// The looks the Boss took: a day, and on average the tokens of those whose tokens were read.
fn looks(tx: &Transaction, project: &str, span: Span, on: i64) -> Result<Value, String> {
    let (count, read, sum) = tx.query_row("SELECT count(*), count(l.output), coalesce(sum(l.input), 0), coalesce(sum(l.output), 0), coalesce(sum(l.cache_write), 0), coalesce(sum(l.cache_read), 0)
        FROM boss_journal j JOIN boss_looks l ON l.row = j.id WHERE j.project = ?1 AND j.kind = 'look' AND j.at >= ?2 AND j.at < ?3", (project, span.from, span.to), |r| {
        Ok((r.get::<_, i64>(0)?, r.get::<_, i64>(1)?, Totals { input: r.get(2)?, output: r.get(3)?, cache_write: r.get(4)?, cache_read: r.get(5)?, ..Totals::default() }))
    }).map_err(sql)?;
    let each = |sum: i64| (read > 0).then(|| (sum as f64 / read as f64).round() as i64);
    Ok(json!({"count": count, "read": read, "counted": each(sum.counted()), "cache_read": each(sum.cache_read), "a_day": a_day(count, on)}))
}

/// The tokens that count (`terminum-dispatcher.md` AC-143) the Boss took, a day, and its share of them and those of the
/// project's runs together; none where its agent reported none.
fn spent(tx: &Transaction, project: &str, span: Span, on: i64) -> Result<Value, String> {
    let counted = |from: &str, whose: &str| tx.query_row(&format!("SELECT sum(u.input + u.output + u.cache_write) FROM {from} WHERE {whose} = ?1 AND u.at >= ?2 AND u.at < ?3"),
        (project, span.from, span.to), |r| r.get::<_, Option<i64>>(0)).map_err(sql);
    let Some(boss) = counted("boss_usage u", "u.project")? else { return Ok(Value::Null) };
    let all = boss + counted("usage u JOIN runs r ON r.id = u.run", "r.project")?.unwrap_or(0);
    Ok(json!({"count": boss, "a_day": a_day(boss, on), "share": (all > 0).then(|| boss as f64 / all as f64)}))
}

/// `project`'s Boss is turned on at `at`: the first time, its days and what is counted of it begin.
pub(super) fn turned_on(tx: &Transaction, project: &str, at: i64) -> Result<(), String> {
    tx.execute("UPDATE boss_seats SET first_on = coalesce(first_on, ?2), counted_from = coalesce(counted_from, ?2) WHERE project = ?1", (project, at)).map(drop).map_err(sql)
}

#[cfg(test)]
#[path = "measure_tests.rs"]
mod tests;
