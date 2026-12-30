// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Commercial
//! What a session leaves running until a time, and said so, or its project's Boss for it (`terminum-boss.md` AC-332), as the
//! store keeps it. The mark quiets the turn that left it; it stops and starts nothing. call.rs makes and changes one,
//! watch.rs sees its processes end and its time pass, left.rs says which processes an agent left.

mod call;
mod left;
mod watch;

use rusqlite::{OptionalExtension, Transaction};
use serde_json::{json, Value};

use self::left::Held;
use super::{journal, lives, seat, wakes};
use crate::tasks::cron::stamp;
use crate::tasks::ops::{self, sql};

pub(crate) use call::{expect, By, Of};
pub(crate) use watch::{of_closed, of_sessions};
pub(super) use watch::{look, Machines};

/// The tool that makes, moves and removes a mark.
pub(crate) const EXPECT: &str = "expect";

/// A mark that stands, or whose processes are over.
#[derive(Clone, Debug)]
pub(crate) struct Mark {
    pub id: i64,
    pub project: String,
    pub life: i64,
    /// its session's pane, by which its machine is known: once it closed another may have the number
    key: String,
    /// its session's title as it was marked
    pub title: String,
    pub what: String,
    /// in unix seconds
    pub until: i64,
    pub by: By,
    held: Vec<Held>,
    /// in unix ms: a reading asked for before then says nothing of its end
    made: i64,
    /// its time was seen to have come
    past: bool,
    /// when the last of its processes was seen to have ended, or nothing was left to wait for, in unix ms
    over: Option<i64>,
    /// its session is open, in its project
    open: bool,
}

const COLUMNS: &str = "SELECT e.id, e.project, e.life, l.pane_key, e.title, e.what, e.until, e.by, e.procs, e.made_at, e.past_at IS NOT NULL, e.over_at,
    EXISTS (SELECT 1 FROM session_stays s WHERE s.life = e.life AND s.project = e.project AND s.ended_at IS NULL)
    FROM expected e JOIN session_lives l ON l.id = e.life";

fn of_row(r: &rusqlite::Row) -> rusqlite::Result<Mark> {
    // processes nobody can read are none: its time stands
    Ok(Mark { id: r.get(0)?, project: r.get(1)?, life: r.get(2)?, key: r.get(3)?, title: r.get(4)?, what: r.get(5)?, until: r.get(6)?, by: By::of(&r.get::<_, String>(7)?),
        held: serde_json::from_str(&r.get::<_, String>(8)?).unwrap_or_default(), made: r.get(9)?, past: r.get(10)?, over: r.get(11)?, open: r.get(12)? })
}

fn get(tx: &Transaction, id: i64) -> Result<Option<Mark>, String> {
    tx.query_row(&format!("{COLUMNS} WHERE e.id = ?1"), [id], of_row).optional().map_err(sql)
}

/// The marks of `project` that stand, the oldest first.
pub(super) fn standing(tx: &Transaction, project: &str) -> Result<Vec<Mark>, String> {
    ops::rows(tx, &format!("{COLUMNS} WHERE e.project = ?1 AND e.over_at IS NULL ORDER BY e.id"), [project], of_row)
}

/// Those of its session `life`.
fn of_session(tx: &Transaction, project: &str, life: i64) -> Result<Vec<Mark>, String> {
    Ok(standing(tx, project)?.into_iter().filter(|m| m.life == life).collect())
}

/// `project`'s for its Boss panel.
pub(super) fn list(tx: &Transaction, project: &str) -> Result<Vec<Value>, String> {
    Ok(standing(tx, project)?.iter().map(|m| json!({"id": m.id, "session": m.title, "what": m.what, "until": m.until, "past": m.past, "by": m.by.word(), "runs": m.processes()})).collect())
}

/// `all` by name and pid, the programs before the shells they run in.
fn named(all: &[Held]) -> Option<String> {
    let programs: Vec<&Held> = all.iter().filter(|p| !p.is_shell()).collect();
    let shown = if programs.is_empty() { all.iter().collect() } else { programs };
    (!shown.is_empty()).then(|| wakes::named(shown.iter().map(|p| format!("{} (pid {})", p.name, p.pid)).collect()))
}

impl Mark {
    /// The processes it holds; none: it is kept by its time alone.
    fn processes(&self) -> Option<String> {
        named(&self.held)
    }

    /// Its line for the Boss: data, but its number and time.
    pub fn line(&self) -> String {
        let runs = self.processes().unwrap_or_else(|| "by its time alone".into());
        format!("mark {}, “{}”, until {}{}, made by {}: {runs}", self.id, self.what, stamp(self.until), if self.past { ", which has passed" } else { "" }, self.by.whose())
    }
}

/// `mark` was `what`, by no call of the Boss's: a row of its project's journal, where that has or had a Boss.
fn told(tx: &Transaction, mark: &Mark, what: &str, words: &str, now: i64) -> Result<(), String> {
    if seat::of(tx, &mark.project)?.is_none() {
        return Ok(());
    }
    let row = journal::open(tx, &mark.project, &journal::New { kind: journal::ACT, what, session: Some(&mark.title), ..Default::default() }, now)?;
    journal::done(tx, row, words, None, now)
}

/// The mark goes, and the end of the turn it quieted is news again.
fn drop_it(tx: &Transaction, mark: &Mark) -> Result<(), String> {
    let quieted: (Option<i64>, Option<String>) = tx.query_row("DELETE FROM expected WHERE id = ?1 RETURNING conversation, turn", [mark.id], |r| Ok((r.get(0)?, r.get(1)?))).map_err(sql)?;
    match quieted { (Some(conversation), Some(turn)) => wakes::anew(tx, &mark.project, conversation, &turn), _ => Ok(()) }
}

const REMOVED: &str = "Expected process: mark removed";

/// The owner's Remove of mark `id`: its turn is watched as any again.
pub(super) fn removed(tx: &Transaction, project: &str, id: i64) -> Result<(), String> {
    let mark = get(tx, id)?.filter(|m| m.project == project && m.over.is_none()).ok_or("That mark stands no more: its process ended, or it was removed.")?;
    drop_it(tx, &mark)?;
    told(tx, &mark, REMOVED, &format!("Mark {id}, removed by the owner."), ops::now())
}

/// Session `life` left `project`: what it leaves running is not that Boss's to hear of any more.
pub(super) fn left(tx: &Transaction, project: &str, life: i64) -> Result<(), String> {
    for mark in ops::rows(tx, &format!("{COLUMNS} WHERE e.project = ?1 AND e.life = ?2"), (project, life), of_row)? {
        drop_it(tx, &mark)?;
        if mark.over.is_none() {
            told(tx, &mark, REMOVED, &format!("Mark {}, removed: the session went to another project.", mark.id), ops::now())?;
        }
    }
    Ok(())
}

/// Conversation `number` is at `turn` since `at` (unix ms), or that `ended` then: one whose beginning nobody heard began as
/// the one before it was over.
pub(super) fn turned(tx: &Transaction, number: i64, turn: &str, ended: bool, at: i64) -> Result<(), String> {
    if !ended {
        return tx.execute("INSERT INTO turn_times (conversation, turn, began_at) VALUES (?1, ?2, ?3) ON CONFLICT DO NOTHING", (number, turn, at)).map(drop).map_err(sql);
    }
    tx.execute("INSERT INTO turn_times (conversation, turn, began_at, ended_at) VALUES (?1, ?2, coalesce((SELECT max(ended_at) FROM turn_times WHERE conversation = ?1), ?3), ?3)
        ON CONFLICT DO UPDATE SET ended_at = ?3", (number, turn, at)).map(drop).map_err(sql)
}

/// The agent of conversation `number` ended at `at` (unix ms), its turn with it.
pub(super) fn gone(tx: &Transaction, number: i64, at: i64) -> Result<(), String> {
    tx.execute("UPDATE turn_times SET ended_at = ?2 WHERE conversation = ?1 AND ended_at IS NULL", (number, at)).map(drop).map_err(sql)
}

/// The turns of session `life`, of each conversation that ran there, since it came to `project` where that was another's.
fn turns(tx: &Transaction, project: &str, life: i64) -> Result<Vec<left::Turn>, String> {
    let came = lives::came_at(tx, project, life)?.unwrap_or(0);
    ops::rows(tx, "SELECT began_at, ended_at FROM turn_times WHERE conversation IN (SELECT conversation FROM conversation_runs WHERE life = ?1) AND began_at >= ?2", (life, came),
        |r| Ok(left::Turn { began: r.get(0)?, ended: r.get(1)? }))
}

#[cfg(test)]
#[path = "tests.rs"]
mod tests;
