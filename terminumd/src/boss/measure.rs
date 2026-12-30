// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Commercial
//! What a project's Boss is judged by (`terminum-boss.md` AC-329): the last 7 and 28 days, neither from before it was first
//! turned on, against the 28 days before that. Every number is counted here, from the store, the input log and the journal.
//! One whose source began within the period says since when; one with no source has no number, never a zero.

use rusqlite::{OptionalExtension, Transaction};
use serde_json::{json, Value};

use super::answers;
use crate::dashboard::median;
use crate::dispatcher::usage::Totals;
use crate::tasks::ops::{rows, sql, CURRENT_PROJECT_HISTORY};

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

/// Where a source's records begin.
#[derive(Clone, Copy)]
enum Source {
    Whole,
    /// within the period
    Since(i64),
    /// after it, or never
    Missing,
}

impl Span {
    fn source(self, began: Option<i64>) -> Source {
        match began {
            None => Source::Missing,
            Some(at) if at >= self.to => Source::Missing,
            Some(at) if at > self.from => Source::Since(at),
            Some(_) => Source::Whole,
        }
    }

    /// `numbers` of a source that `began` then, with `since` where that is within the period; null without the source.
    fn told(self, began: Option<i64>, numbers: impl FnOnce(Span) -> Result<Value, String>) -> Result<Value, String> {
        let since = match self.source(began) {
            Source::Missing => return Ok(Value::Null),
            Source::Whole => None,
            Source::Since(at) => Some(at),
        };
        let mut told = numbers(Span { from: since.unwrap_or(self.from), ..self })?;
        if !told.is_null() {
            told["since"] = json!(since);
        }
        Ok(told)
    }
}

/// The numbers of `project`'s Boss at `now`; `on_since` null: it never had one.
pub(super) fn numbers(tx: &Transaction, project: &str, now: i64) -> Result<Value, String> {
    let seat: Option<(Option<i64>, Option<i64>)> = tx.query_row("SELECT first_on, spent_from FROM boss_seats WHERE project = ?1", [project], |r| Ok((r.get(0)?, r.get(1)?))).optional().map_err(sql)?;
    let Some((Some(first), spent_from)) = seat else { return Ok(json!({"on_since": null})) };
    let (waits, board, presses, log) = (waits(tx, project)?, board(tx, project)?, presses(tx, project)?, log(tx)?);
    let on = |span: Span| on_for(first, &presses, span);
    let periods = PERIODS.map(|days| {
        let span = Span { from: first.max(now - days * DAY), to: now };
        Ok(json!({
            "days": days, "from": span.from, "to": span.to, "on": on(span),
            "waits": span.told(board, |span| Ok(waited(&waits, span)))?,
            "answers": answered(tx, project, span)?,
            "texts": span.told(log, |span| texts(tx, project, span))?,
            "looks": looks(tx, project, span, on(span))?,
            "spent": span.told(spent_from, |span| spent(tx, project, span, on(span)))?,
        }))
    }).into_iter().collect::<Result<Vec<Value>, String>>()?;
    let span = Span { from: first - BEFORE * DAY, to: first };
    Ok(json!({"on_since": first, "periods": periods, "before": {"days": BEFORE, "from": span.from, "waits": span.told(board, |span| Ok(waited(&waits, span)))?}}))
}

/// The first task's time: the board says nothing of the project before it.
fn board(tx: &Transaction, project: &str) -> Result<Option<i64>, String> {
    tx.query_row("SELECT min(created_at) FROM tasks WHERE project = ?1", [project], |r| r.get(0)).map_err(sql)
}

/// The first row the input log holds, whatever its project: unix seconds.
fn log(tx: &Transaction) -> Result<Option<i64>, String> {
    tx.query_row("SELECT min(at) / 1000 FROM inputs", [], |r| r.get(0)).map_err(sql)
}

/// The owner's presses, oldest first: when, and whether it turned the Boss on.
fn presses(tx: &Transaction, project: &str) -> Result<Vec<(i64, bool)>, String> {
    rows(tx, "SELECT at, what = 'Turned on' FROM boss_journal WHERE project = ?1 AND kind = 'seat' AND what IN ('Turned on', 'Turned off') ORDER BY id", [project], |r| Ok((r.get(0)?, r.get(1)?)))
}

/// How many seconds of `span` the Boss was on, first turned on at `first`; the journal keeps 180 days of `presses`.
fn on_for(first: i64, presses: &[(i64, bool)], span: Span) -> i64 {
    let mut on = presses.first().is_none_or(|(_, turned_on)| !turned_on).then_some(first);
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

/// Each stay of a task of the project's in WAIT FOR HUMAN: from when, until when.
fn waits(tx: &Transaction, project: &str) -> Result<Vec<(i64, Option<i64>)>, String> {
    let moves: Vec<(String, i64, bool)> = rows(tx, &format!("SELECT e.task, e.at, e.kind = 'move' AND json_extract(e.data, '$.to') = 'WAIT FOR HUMAN'
        FROM tasks t JOIN events e ON e.task = t.id AND e.kind IN ('move', 'archive') WHERE t.project = ?1 {CURRENT_PROJECT_HISTORY} ORDER BY e.task, e.rowid"),
        [project], |r| Ok((r.get(0)?, r.get(1)?, r.get::<_, Option<bool>>(2)?.unwrap_or(false))))?;
    let mut waits: Vec<(i64, Option<i64>)> = Vec::new();
    let mut open: Option<&str> = None;                 // the task whose stay is the last of them, not over yet
    for (task, at, waiting) in &moves {
        match (open == Some(task), waiting) {
            (true, false) => { waits.last_mut().expect("the open one").1 = Some(*at); open = None; }
            (false, true) => { waits.push((*at, None)); open = Some(task); }
            _ => {}
        }
        if open != Some(task) { open = None; }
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

/// The Boss's texts, and how many of them a human's key in the same pane came less than 60 s before.
fn texts(tx: &Transaction, project: &str, span: Span) -> Result<Value, String> {
    tx.query_row("SELECT count(*), coalesce(sum(EXISTS (SELECT 1 FROM inputs k WHERE k.at BETWEEN i.at - ?4 AND i.at AND k.pane = i.pane AND k.sender = 'human'
            AND k.kind IN ('typed', 'paste', 'path') AND k.ended > i.at - ?5)), 0)
        FROM inputs i WHERE i.at >= ?2 AND i.at < ?3 AND i.sender = 'boss' AND i.project = ?1",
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
    let counted = |from: &str, whose: &str| tx.query_row(&format!("SELECT sum(u.input + u.output + u.cache_write), coalesce(sum(u.cache_read), 0) FROM {from} WHERE {whose} = ?1 AND u.at >= ?2 AND u.at < ?3"),
        (project, span.from, span.to), |r| Ok((r.get::<_, Option<i64>>(0)?, r.get::<_, i64>(1)?))).map_err(sql);
    let (Some(boss), cache_read) = counted("boss_usage u", "u.project")? else { return Ok(Value::Null) };
    let runs = counted("usage u JOIN runs r ON r.id = u.run", "r.project")?.0.unwrap_or(0);
    let all = boss + runs;
    Ok(json!({"count": boss, "a_day": a_day(boss, on), "cache_read_a_day": a_day(cache_read, on), "share": (all > 0).then(|| boss as f64 / all as f64)}))
}

/// `project`'s Boss is turned on at `at`: the first time, its days and the count of its tokens begin.
pub(super) fn turned_on(tx: &Transaction, project: &str, at: i64) -> Result<(), String> {
    tx.execute("UPDATE boss_seats SET first_on = coalesce(first_on, ?2), spent_from = coalesce(spent_from, ?2) WHERE project = ?1", (project, at)).map(drop).map_err(sql)
}

#[cfg(test)]
#[path = "measure_tests.rs"]
mod tests;
