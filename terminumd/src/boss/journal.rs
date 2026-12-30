// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Commercial
//! The Boss's journal (`terminum-boss.md` AC-321): terminumd's own row for each act of the Boss and each event of its
//! seat. An act's row is opened before the act runs, and its end is written with the act: in the same transaction where
//! the act is one. The store itself (schema82.sql, schema96.sql) lets a row take its end once and refuses every other
//! change of it, and its deletion for 180 days but by the owner's purge (purge.rs); nothing here but `prune` deletes one.

use std::hash::{DefaultHasher, Hash, Hasher};

use rusqlite::{Connection, OptionalExtension, Transaction};
use serde::Deserialize;
use serde_json::{json, Value};

use crate::inputs::text::cut_marked;
use crate::plans::rules::clean;
use crate::tasks::cron::stamp;
use crate::tasks::ops::{self, sql};

/// The most a row keeps of a call's result and of a session's title, and an owner's remark holds, in characters.
const RESULT_MOST: usize = 300;
const SESSION_MOST: usize = 100;
const REMARK_MOST: usize = 1000;
/// The rows of one page of the panel.
const PAGE: usize = 100;
/// What a look with nothing to do answers (AC-324).
pub(super) const ON_PLAN: &str = "on plan";

/// Whose row it is.
pub(crate) const ACT: &str = "act";
pub(super) const WAKE: &str = "wake";
pub(super) const LOOK: &str = "look";
const SEAT: &str = "seat";
/// The owner's purge: while such a row has no end, the store lets rows made before it go.
const PURGE: &str = "purge";
/// The event of a project's end, which tells its name.
const DELETED: &str = "Project deleted";

/// A row as it is opened.
#[derive(Default)]
pub(crate) struct New<'a> {
    pub kind: &'a str,
    /// the tool, or the event
    pub what: &'a str,
    /// on whom: a task's ID, a session's title; never a pane's key, which names another pane after its server restarts
    pub task: Option<&'a str>,
    pub session: Option<&'a str>,
    /// the call's own words, an event's cause
    pub why: Option<&'a str>,
    /// the words typed into a session; no other argument's text has a place here
    pub typed: Option<&'a str>,
    /// it cannot be undone
    pub lasting: bool,
    /// the row of the look in whose turn it is made (AC-324)
    pub look: Option<i64>,
    /// on the owner's word: "turn", his own, or "confirm", a card's, whose exact `call` it keeps (AC-333)
    pub owner: Option<&'a str>,
    pub call: Option<&'a str>,
}

/// `text` on one line of at most `most` characters, with no control character and no secret.
pub(crate) fn line(text: &str, most: usize) -> String {
    clean(text).lines().map(str::trim).filter(|l| !l.is_empty()).collect::<Vec<_>>().join(" ").chars().take(most).collect()
}

pub(crate) const ENDED: &str = "Not done: its row of the Boss's journal has ended.";

/// Opens a row before what it tells of happens: its ID.
pub(crate) fn open(tx: &Transaction, project: &str, new: &New, at: i64) -> Result<i64, String> {
    let why = new.why.map(|w| line(w, crate::roles::boss::WHY_MOST));
    let session = new.session.map(|s| line(s, SESSION_MOST));
    tx.execute("INSERT INTO boss_journal (project, at, kind, what, task, session, why, typed, lasting, look, owner, call) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12)",
        (project, at, new.kind, new.what, new.task, session, why, new.typed.map(crate::sent::redact), new.lasting, new.look, new.owner, new.call)).map_err(sql)?;
    Ok(tx.last_insert_rowid())
}

/// What became of an act.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum Outcome {
    Done,
    /// done, and nothing more than a wait: a person can still call it off
    Waits,
    /// refused, and what it had written by then stays
    Partly,
    Refused,
}

/// The end of a row still open: what became of it, in terminumd's words. `made`: the task the act made, where the row
/// named none. Whether the row took it: one that has its end keeps it.
pub(crate) fn end(tx: &Transaction, row: i64, outcome: Outcome, words: &str, made: Option<&str>, at: i64) -> Result<bool, String> {
    let word = match outcome { Outcome::Done | Outcome::Waits => "done", Outcome::Partly => "partly", Outcome::Refused => "refused" };
    tx.execute("UPDATE boss_journal SET outcome = ?2, result = nullif(?3, ''), task = coalesce(task, ?4), lasting = lasting AND ?5, ended_at = ?6
        WHERE id = ?1 AND outcome IS NULL", (row, word, line(words, RESULT_MOST), made, outcome == Outcome::Done, at)).map(|n| n == 1).map_err(sql)
}

/// Whether the call of `row` runs on the owner's word: in his turn, or at his Confirm (AC-333).
pub(crate) fn on_his_word(tx: &Transaction, row: i64) -> Result<bool, String> {
    tx.query_row("SELECT owner IS NOT NULL FROM boss_journal WHERE id = ?1", [row], |r| r.get(0)).map_err(sql)
}

/// The end of the row of an act that is one transaction, in it: without its row the act is not kept.
pub(crate) fn done(tx: &Transaction, row: i64, words: &str, made: Option<&str>, at: i64) -> Result<(), String> {
    if end(tx, row, Outcome::Done, words, made, at)? { Ok(()) } else { Err(ENDED.into()) }
}

/// An event of `project`'s seat about to happen: its row, to be ended once it has.
pub(super) fn coming(tx: &Transaction, project: &str, what: &str, cause: &str, at: i64) -> Result<i64, String> {
    open(tx, project, &New { kind: SEAT, what, why: Some(cause), ..New::default() }, at)
}

/// An event of `project`'s seat, whole at once, in the transaction that makes it.
pub(super) fn seat(tx: &Transaction, project: &str, what: &str, cause: &str, at: i64) -> Result<(), String> {
    let row = coming(tx, project, what, cause, at)?;
    done(tx, row, "", None, at)
}

/// `project`, called `name`, is deleted: the last row of its journal, where it has one, says which project it was.
pub(crate) fn deleted(tx: &Transaction, project: &str, name: &str, at: i64) -> Result<(), String> {
    if !tx.query_row("SELECT EXISTS (SELECT 1 FROM boss_journal WHERE project = ?1)", [project], |r| r.get(0)).map_err(sql)? {
        return Ok(());
    }
    let row = open(tx, project, &New { kind: SEAT, what: DELETED, ..New::default() }, at)?;
    done(tx, row, name, None, at)
}

/// The name `project` had when it was deleted, where a row of its journal says so still.
pub(super) fn last_name(tx: &Transaction, project: &str) -> Result<Option<String>, String> {
    tx.query_row("SELECT result FROM boss_journal WHERE project = ?1 AND kind = ?2 AND what = ?3 ORDER BY id DESC LIMIT 1", (project, SEAT, DELETED), |r| r.get(0)).optional().map(Option::flatten).map_err(sql)
}

/// The owner purges `project`'s journal: the row that says so, to be ended in the same transaction.
pub(super) fn purging(tx: &Transaction, project: &str, at: i64) -> Result<i64, String> {
    open(tx, project, &New { kind: PURGE, what: "Journal purged", why: Some("by the owner"), lasting: true, ..New::default() }, at)
}

/// When `project`'s journal was last purged: what is counted from its rows is known from then on alone (AC-329).
pub(super) fn purged(tx: &Transaction, project: &str) -> Result<Option<i64>, String> {
    tx.query_row("SELECT max(at) FROM boss_journal WHERE project = ?1 AND kind = ?2", (project, PURGE), |r| r.get(0)).map_err(sql)
}

/// The rows older than the 180 days the store keeps them, with what hangs on them: how many.
pub(crate) fn prune(tx: &Transaction) -> Result<usize, String> {
    let old: i64 = tx.query_row("SELECT unixepoch() - 180 * 86400", [], |r| r.get(0)).map_err(sql)?;
    // but for an answer whose day after the owner took it back, or prompted there, is not over (answers.rs, `acts`), and
    // the row that names a deleted project, which goes last
    let ids = ops::rows(tx, "SELECT j.id FROM boss_journal j WHERE j.at <= ?1
        AND NOT EXISTS (SELECT 1 FROM boss_answers a WHERE a.row = j.id AND max(coalesce(a.reversed_at, 0), coalesce(a.prompted_at, 0)) > unixepoch() - 86400)
        AND NOT (j.kind = ?2 AND j.what = ?3 AND EXISTS (SELECT 1 FROM boss_journal n WHERE n.project = j.project AND n.at > ?1))", (old, SEAT, DELETED), |r| r.get(0))?;
    super::wakes::prune(tx, old)?;
    tx.execute("DELETE FROM boss_answers WHERE row IN (SELECT value FROM json_each(?1))", [json!(ids).to_string()]).map_err(sql)?;
    drop_rows(tx, &ids)
}

/// The rows `ids` go, with their remarks, a look's tokens and the words a told wake kept; that the event was told of stays,
/// so none wakes the Boss twice. How many went.
pub(super) fn drop_rows(tx: &Transaction, ids: &[i64]) -> Result<usize, String> {
    let ids = json!(ids).to_string();
    let step = |change: &str| tx.execute(&format!("{change} IN (SELECT value FROM json_each(?1))"), [&ids]).map_err(sql);
    step("DELETE FROM boss_remarks WHERE row")?;
    step("DELETE FROM boss_looks WHERE row")?;
    step("UPDATE boss_wakes SET data = '{}' WHERE state <> 'waiting' AND row")?;
    step("DELETE FROM boss_journal WHERE id")
}

/// Every row and remark with all their columns, as one number.
#[derive(PartialEq)]
pub(crate) struct Seal {
    columns: [String; 2],
    all: u64,
}

/// The journal's seal, over the columns it had at `before`; none before its own migration. An upgrade leaves it as it was,
/// or fails (tasks/store.rs).
pub(crate) fn seal(conn: &Connection, before: Option<&Seal>) -> rusqlite::Result<Option<Seal>> {
    if conn.query_row("SELECT 1 FROM sqlite_master WHERE name = 'boss_journal'", [], |_| Ok(())).optional()?.is_none() {
        return Ok(None);
    }
    let of = |table: &str| conn.query_row("SELECT group_concat(name) FROM (SELECT name FROM pragma_table_info(?1) ORDER BY cid)", [table], |r| r.get(0));
    let columns = match before { Some(was) => was.columns.clone(), None => [of("boss_journal")?, of("boss_remarks")?] };
    let mut all = DefaultHasher::new();
    for (table, columns) in ["boss_journal", "boss_remarks"].into_iter().zip(&columns) {
        let mut st = conn.prepare(&format!("SELECT json_array({columns}) FROM {table} ORDER BY id"))?;
        let mut rows = st.query([])?;
        while let Some(row) = rows.next()? {
            row.get::<_, String>(0)?.hash(&mut all);
        }
    }
    Ok(Some(Seal { columns, all: all.finish() }))
}

/// The panel's filters.
#[derive(Clone, Copy, Default, Deserialize)]
#[serde(rename_all = "lowercase")]
pub(crate) enum Show {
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
            Show::Seat => "kind IN ('seat', 'purge')".into(),
        }
    }
}

/// A page of `project`'s rows, newest first, from below `before`, each with the owner's remarks; and whether more
/// follow. One with no end is `running`, or `unknown` where it is none of this terminumd's, whose first follows `found`; a wake's
/// `waits`. An answer's in the owner's place has its `answer`: the question, the rule, how it was reversed (AC-326). A look's row has its `tokens`, an act's the time of the `look` in whose turn it was made (AC-324).
/// One on the owner's word has its `owner`, and a card's its `call` (AC-333).
pub(crate) fn page(tx: &Transaction, project: &str, show: Show, before: Option<i64>, found: i64) -> Result<(Vec<Value>, bool), String> {
    let mut rows = read(tx, project, &format!("id < {} AND {}", before.unwrap_or(i64::MAX), show.rows()), PAGE as i64 + 1, found)?;
    let more = rows.len() > PAGE;
    rows.truncate(PAGE);
    Ok((rows, more))
}

/// The newest row: one with no end up to it, as a terminumd finds the store at its start, never gets one.
pub(crate) fn last(conn: &Connection) -> rusqlite::Result<i64> {
    conn.query_row("SELECT coalesce(max(id), 0) FROM boss_journal", [], |r| r.get(0))
}

/// What `row` says of its end: as it `ended`, else whether one may still come: to one after `found`, the last before this
/// terminumd.
pub(super) fn outcome(ended: Option<String>, row: i64, found: i64) -> String {
    ended.unwrap_or_else(|| if row <= found { "unknown" } else { "running" }.into())
}

/// `project`'s rows that `which` names, the newest first, `most` of them; -1: all.
fn read(tx: &Transaction, project: &str, which: &str, most: i64, found: i64) -> Result<Vec<Value>, String> {
    let query = format!("SELECT id, at, kind, what, task, session, why, typed, outcome, result, lasting, (SELECT json_group_array(json_object('id', r.id, 'text', r.text, 'at', r.at)
          ORDER BY r.id) FROM boss_remarks r WHERE r.row = boss_journal.id),
          (SELECT json_object('input', l.input, 'cache_read', l.cache_read, 'cache_write', l.cache_write, 'output', l.output) FROM boss_looks l WHERE l.row = boss_journal.id AND l.output IS NOT NULL),
          (SELECT l.at FROM boss_journal l WHERE l.id = boss_journal.look), {}, owner, call FROM boss_journal
        WHERE project = ?1 AND {which} ORDER BY id DESC LIMIT ?2", super::answers::of_row());
    ops::rows(tx, &query, (project, most), |r| {
        let text = |i: usize| r.get::<_, Option<String>>(i);
        let id: i64 = r.get(0)?;
        let kind = text(2)?;
        let ended = text(8)?.or_else(|| (kind.as_deref() == Some(WAKE)).then(|| "waits".into()));
        let outcome = outcome(ended, id, found);
        Ok(json!({"id": id, "at": r.get::<_, i64>(1)?, "kind": kind, "what": text(3)?, "task": text(4)?, "session": text(5)?, "why": text(6)?, "typed": text(7)?,
            "outcome": outcome, "result": text(9)?, "lasting": r.get::<_, bool>(10)?, "remarks": serde_json::from_str::<Value>(&r.get::<_, String>(11)?).unwrap_or_default(),
            "tokens": text(12)?.and_then(|t| serde_json::from_str::<Value>(&t).ok()), "look": r.get::<_, Option<i64>>(13)?,
            "answer": text(14)?.and_then(|a| serde_json::from_str::<Value>(&a).ok()),
            "owner": text(15)?, "call": text(16)?.and_then(|c| serde_json::from_str::<Value>(&c).ok())}))
    })
}

/// `project`'s rows from `from` on for a brief (AC-320), the oldest first; over `most` characters of JSON the oldest are
/// left out: how many.
pub(super) fn since(tx: &Transaction, project: &str, from: i64, most: usize, found: i64) -> Result<(Vec<Value>, usize), String> {
    let mut rows = read(tx, project, &format!("at >= {from}"), -1, found)?;
    let (all, mut size) = (rows.len(), 0);
    for (n, row) in rows.iter_mut().enumerate() {
        if let Some(fields) = row.as_object_mut() {
            fields.retain(|name, value| !["id", "lasting", "tokens", "look", "call"].contains(&name.as_str()) && !value.is_null() && *value != json!([]));
        }
        row["at"] = json!(stamp(row["at"].as_i64().unwrap_or_default()));
        for remark in row.get_mut("remarks").and_then(Value::as_array_mut).into_iter().flatten() {
            *remark = remark["text"].take();
        }
        size += row.to_string().chars().count();
        if size > most {
            rows.truncate(n);
            break;
        }
    }
    let left = all - rows.len();
    rows.reverse();
    Ok((rows, left))
}

/// `words` of the owner's said elsewhere, as a remark holds them: the first of a long one.
pub(super) fn remark_of(words: &str) -> String {
    cut_marked(&clean(words), REMARK_MOST)
}

/// The owner's remark on `project`'s row, as it is kept; it wakes the Boss (AC-323).
pub(super) fn remark(tx: &Transaction, project: &str, row: i64, text: &str, at: i64) -> Result<Value, String> {
    let text = clean(text);
    if text.is_empty() || text.chars().count() > REMARK_MOST {
        return Err(format!("A remark: 1 to {REMARK_MOST} characters."));
    }
    let kept = tx.execute("INSERT INTO boss_remarks (row, text, at) SELECT id, ?3, ?4 FROM boss_journal WHERE id = ?1 AND project = ?2", (row, project, &text, at)).map_err(sql)?;
    if kept == 0 {
        return Err("That row is gone: it was purged, or its 180 days are over.".into());
    }
    let id = tx.last_insert_rowid();
    super::wakes::remarked(tx, project, row, id, &text, at)?;
    Ok(json!({"id": id, "text": text, "at": at}))
}

#[cfg(test)]
#[path = "journal_tests.rs"]
mod tests;
