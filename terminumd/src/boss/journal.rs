// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Commercial
//! The Boss's journal (`terminum-boss.md` AC-321): terminumd's own row for each act of the Boss and each event of its
//! seat. An act's row is opened before the act runs, and its end is written with the act: in the same transaction where
//! the act is one. The store itself (schema82.sql) lets a row take its end once and refuses every other change of it,
//! and its deletion for 180 days; nothing here but `prune` deletes one.

use rusqlite::Transaction;
use serde::Deserialize;
use serde_json::{json, Value};

use crate::plans::rules::clean;
use crate::tasks::ops::{self, sql};

/// The most a row keeps of a call's result, and an owner's remark holds, in characters.
const RESULT_MOST: usize = 300;
const REMARK_MOST: usize = 1000;
/// The rows of one page of the panel.
const PAGE: usize = 100;
/// A call with no end after this many seconds has none to come: terminumd ended before it did.
const ENDS_WITHIN: i64 = 600;
/// What a look with nothing to do answers (AC-324).
const ON_PLAN: &str = "on plan";

/// Whose row it is; `look` and `wake` are what a look and a wake will write (AC-323, AC-324).
pub(crate) const ACT: &str = "act";
const SEAT: &str = "seat";

/// A row as it is opened.
#[derive(Default)]
pub(crate) struct New<'a> {
    pub kind: &'a str,
    /// the tool, or the event
    pub what: &'a str,
    /// the task's ID, or the session's title; never a pane's key, which names another pane after its server restarts
    pub subject: Option<&'a str>,
    pub why: Option<&'a str>,
    /// the words typed into a session; no other argument's text has a place here
    pub typed: Option<&'a str>,
    /// it cannot be undone
    pub lasting: bool,
}

/// `text` on one line of at most `most` characters, with no control character and no secret.
fn line(text: &str, most: usize) -> String {
    clean(text).lines().map(str::trim).filter(|l| !l.is_empty()).collect::<Vec<_>>().join(" ").chars().take(most).collect()
}

/// Opens a row before what it tells of happens: its ID.
pub(crate) fn open(tx: &Transaction, project: &str, new: &New, at: i64) -> Result<i64, String> {
    let why = new.why.map(|w| line(w, crate::roles::boss::WHY_MOST));
    tx.execute("INSERT INTO boss_journal (project, at, kind, what, subject, why, typed, lasting) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)",
        (project, at, new.kind, new.what, new.subject, why, new.typed.map(crate::sent::redact), new.lasting)).map_err(sql)?;
    Ok(tx.last_insert_rowid())
}

/// What became of an act.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum Outcome {
    Done,
    /// refused, and what it had written by then stays
    Partly,
    Refused,
}

/// The end of a row still open: what became of it, in terminumd's words. `made`: the task the act made, where the row
/// named none. Whether the row took it: one that has its end keeps it.
pub(crate) fn end(tx: &Transaction, row: i64, outcome: Outcome, words: &str, made: Option<&str>, at: i64) -> Result<bool, String> {
    let word = match outcome { Outcome::Done => "done", Outcome::Partly => "partly", Outcome::Refused => "refused" };
    tx.execute("UPDATE boss_journal SET outcome = ?2, result = ?3, subject = coalesce(subject, ?4), lasting = lasting AND ?5, ended_at = ?6
        WHERE id = ?1 AND outcome IS NULL", (row, word, line(words, RESULT_MOST), made, outcome == Outcome::Done, at)).map(|n| n == 1).map_err(sql)
}

/// The end of the row of an act that is one transaction, in it: without its row the act is not kept.
pub(crate) fn done(tx: &Transaction, row: i64, words: &str, made: Option<&str>, at: i64) -> Result<(), String> {
    if end(tx, row, Outcome::Done, words, made, at)? { Ok(()) } else { Err("Not done: its row of the Boss's journal has ended.".into()) }
}

/// An event of `project`'s seat, whole at once, in the transaction that makes it.
pub(super) fn seat(tx: &Transaction, project: &str, what: &str, cause: &str, at: i64) -> Result<(), String> {
    let row = open(tx, project, &New { kind: SEAT, what, ..New::default() }, at)?;
    done(tx, row, cause, None, at)
}

/// The rows older than the 180 days the store keeps them, with their remarks: how many.
pub(crate) fn prune(tx: &Transaction) -> Result<usize, String> {
    let old = "SELECT id FROM boss_journal WHERE at <= unixepoch() - 180 * 86400";
    tx.execute(&format!("DELETE FROM boss_remarks WHERE row IN ({old})"), []).map_err(sql)?;
    tx.execute(&format!("DELETE FROM boss_journal WHERE id IN ({old})"), []).map_err(sql)
}

/// Deletes rows of `boss_journal` by `rows`, younger ones too: for a relocated copy of the store alone, which leaves a
/// removed project's rows in its source (relocate/projects.rs).
pub(crate) fn leaving(tx: &Transaction, rows: impl FnOnce() -> Result<usize, String>) -> Result<usize, String> {
    const GUARD: &str = "boss_journal_kept";
    let made: String = tx.query_row("SELECT sql FROM sqlite_master WHERE type = 'trigger' AND name = ?1", [GUARD], |r| r.get(0)).map_err(sql)?;
    tx.execute_batch(&format!("DROP TRIGGER {GUARD}")).map_err(sql)?;
    let n = rows()?;
    tx.execute_batch(&made).map_err(sql)?;
    Ok(n)
}

/// The panel's filters.
#[derive(Clone, Copy, Default, Deserialize)]
#[serde(rename_all = "lowercase")]
pub(super) enum Show {
    #[default]
    All,
    Acts,
    Plan,
    Wakes,
    Seat,
}

impl Show {
    fn rows(self) -> String {
        match self {
            Show::All => "1".into(),
            Show::Acts => "kind = 'act'".into(),
            Show::Plan => format!("kind = 'look' AND result = '{ON_PLAN}'"),
            Show::Wakes => "kind = 'wake'".into(),
            Show::Seat => "kind = 'seat'".into(),
        }
    }
}

/// A page of `project`'s rows at `now`, newest first, from below `before`, each with the owner's remarks; and whether
/// more follow. One with no end is `running`, or `unknown`.
pub(super) fn page(tx: &Transaction, project: &str, show: Show, before: Option<i64>, now: i64) -> Result<(Vec<Value>, bool), String> {
    let query = format!("SELECT id, at, kind, what, subject, why, typed, outcome, result, lasting, (SELECT json_group_array(json_object('text', r.text, 'at', r.at)
          ORDER BY r.id) FROM boss_remarks r WHERE r.row = boss_journal.id) FROM boss_journal
        WHERE project = ?1 AND id < ?2 AND {} ORDER BY id DESC LIMIT ?3", show.rows());
    let mut rows = ops::rows(tx, &query, (project, before.unwrap_or(i64::MAX), PAGE as i64 + 1), |r| {
        let text = |i: usize| r.get::<_, Option<String>>(i);
        let at: i64 = r.get(1)?;
        let outcome = text(7)?.unwrap_or_else(|| if now - at < ENDS_WITHIN { "running" } else { "unknown" }.into());
        Ok(json!({"id": r.get::<_, i64>(0)?, "at": at, "kind": text(2)?, "what": text(3)?, "subject": text(4)?, "why": text(5)?, "typed": text(6)?,
            "outcome": outcome, "result": text(8)?, "lasting": r.get::<_, bool>(9)?, "remarks": serde_json::from_str::<Value>(&r.get::<_, String>(10)?).unwrap_or_default()}))
    })?;
    let more = rows.len() > PAGE;
    rows.truncate(PAGE);
    Ok((rows, more))
}

/// The owner's remark on `project`'s row, as it is kept.
pub(super) fn remark(tx: &Transaction, project: &str, row: i64, text: &str, at: i64) -> Result<Value, String> {
    let text = clean(text);
    if text.is_empty() || text.chars().count() > REMARK_MOST {
        return Err(format!("A remark: 1 to {REMARK_MOST} characters."));
    }
    let kept = tx.execute("INSERT INTO boss_remarks (row, text, at) SELECT id, ?3, ?4 FROM boss_journal WHERE id = ?1 AND project = ?2", (row, project, &text, at)).map_err(sql)?;
    if kept == 1 { Ok(json!({"text": text, "at": at})) } else { Err("That row is gone: rows are kept 180 days.".into()) }
}

#[cfg(test)]
#[path = "journal_tests.rs"]
mod tests;
