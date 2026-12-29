// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Commercial
//! What wakes a project's Boss (`terminum-boss.md` AC-323), as the store keeps it: an event makes one wake, a row of the
//! journal from its beginning, which waits until its facts reached the Boss, in a prompt (give.rs) or a chapter's brief,
//! or its cause has passed. A new kind of wake joins here (`Kind`, `passed`), in find.rs, which raises it, and in facts.rs,
//! which tells of it.

mod facts;
mod find;
mod give;
mod quiet;

use rusqlite::{OptionalExtension, Transaction};
use serde_json::{json, Value};

use self::facts::Facts;
use super::journal::{self, New, Outcome};
use crate::app::Shared;
use crate::tasks::api::store;
use crate::tasks::ops::{self, sql};

pub(super) use find::{find, turned_on};
pub(super) use give::give;
pub(crate) use give::{handed, heard, ours, Offer};
pub(super) use quiet::Looked;

/// A chapter begins with the wakes of this many seconds before it; a Boss turned on is woken by nothing older.
pub(crate) const LATEST: i64 = 15 * 60;
/// Of the wakes that are not the owner's word, as many wait behind his draft.
const BEHIND_A_DRAFT: usize = 10;

/// What woke the Boss.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum Kind {
    /// a session's turn ended, and no human typed there since
    Turn,
    /// a task entered WAIT FOR HUMAN
    Asks,
    /// a subagent has been silent and idle while its main agent waits
    Silent,
    /// the owner's remark on a row of the journal
    Remark,
}

impl Kind {
    const ALL: [Kind; 4] = [Kind::Turn, Kind::Asks, Kind::Silent, Kind::Remark];

    /// As the store and `about` name it.
    fn word(self) -> &'static str {
        match self { Kind::Turn => "turn", Kind::Asks => "asks", Kind::Silent => "silent", Kind::Remark => "remark" }
    }

    /// As its row of the journal says it.
    fn what(self) -> &'static str {
        match self {
            Kind::Turn => "Turn ended",
            Kind::Asks => "Task waits for a human",
            Kind::Silent => "Subagent silent",
            Kind::Remark => "The owner's remark",
        }
    }

    /// Whether it is the owner's own word: never dropped, never left out.
    fn owners(self) -> bool {
        self == Kind::Remark
    }
}

/// An event as it is raised.
struct Event<'a> {
    kind: Kind,
    /// what tells it from every other of its kind
    of: String,
    /// its session's stay in the project (boss/lives.rs), and title
    stay: Option<i64>,
    session: Option<&'a str>,
    task: Option<&'a str>,
    data: Value,
}

/// A wake that waits.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Wake {
    pub id: i64,
    pub kind: Kind,
    pub stay: Option<i64>,
    pub data: Value,
    /// its row of the journal
    pub row: i64,
    /// how often a prompt with its facts was typed, and when last
    pub tries: i64,
    pub typed: i64,
    pub at: i64,
}

/// Keeps `event` for `project`'s Boss, with its row of the journal: whether it is a new one.
fn raise(tx: &Transaction, project: &str, event: &Event, at: i64) -> Result<bool, String> {
    let about = format!("{}:{}", event.kind.word(), event.of);
    let known: bool = tx.query_row("SELECT EXISTS (SELECT 1 FROM boss_wakes WHERE project = ?1 AND about = ?2)", (project, &about), |r| r.get(0)).map_err(sql)?;
    if known {
        return Ok(false);
    }
    let row = journal::open(tx, project, &New { kind: journal::WAKE, what: event.kind.what(), task: event.task, session: event.session, ..New::default() }, at)?;
    tx.execute("INSERT INTO boss_wakes (project, kind, about, stay, data, row, at) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
        (project, event.kind.word(), &about, event.stay, event.data.to_string(), row, at)).map_err(sql)?;
    Ok(true)
}

/// The owner's remark `remark` on row `on` of `project`'s journal wakes its Boss, on or not, in the remark's transaction;
/// a project deleted since has its rows still, and no Boss.
pub(super) fn remarked(tx: &Transaction, project: &str, on: i64, remark: i64, at: i64) -> Result<(), String> {
    if !tx.query_row("SELECT EXISTS (SELECT 1 FROM projects WHERE id = ?1)", [project], |r| r.get::<_, bool>(0)).map_err(sql)? {
        return Ok(());
    }
    raise(tx, project, &Event { kind: Kind::Remark, of: remark.to_string(), stay: None, session: None, task: None, data: json!({"row": on, "remark": remark}) }, at).map(drop)
}

/// `project`'s wakes that wait, the oldest first.
fn waiting(tx: &Transaction, project: &str) -> Result<Vec<Wake>, String> {
    let all = ops::rows(tx, "SELECT id, kind, stay, data, row, tries, typed_at, at FROM boss_wakes WHERE project = ?1 AND state = 'waiting' ORDER BY id", [project], |r| {
        let kind = r.get::<_, String>(1)?;
        let Some(kind) = Kind::ALL.into_iter().find(|k| k.word() == kind) else { return Ok(None) };
        let data = serde_json::from_str(&r.get::<_, String>(3)?).unwrap_or_default();
        Ok(Some(Wake { id: r.get(0)?, kind, stay: r.get(2)?, data, row: r.get(4)?, tries: r.get(5)?, typed: r.get(6)?, at: r.get(7)? }))
    })?;
    Ok(all.into_iter().flatten().collect())
}

/// The end of a wake that waits, and of its row: `state`, and what the row says of it.
fn end(tx: &Transaction, wake: i64, row: i64, state: &str, words: &str, at: i64) -> Result<(), String> {
    if tx.execute("UPDATE boss_wakes SET state = ?2 WHERE id = ?1 AND state = 'waiting'", (wake, state)).map_err(sql)? == 1 {
        journal::end(tx, row, if state == "given" { Outcome::Done } else { Outcome::Refused }, words, None, at)?;
    }
    Ok(())
}

/// The wakes that wait and still have their cause; the others end, their rows say why.
fn standing(tx: &Transaction, project: &str, at: i64) -> Result<Vec<Wake>, String> {
    let mut all = Vec::new();
    for wake in waiting(tx, project)? {
        match passed(tx, project, &wake)? {
            Some(why) => end(tx, wake.id, wake.row, "gone", &format!("Not given: {why}."), at)?,
            None => all.push(wake),
        }
    }
    Ok(all)
}

/// Why `wake` has nothing to tell any more.
fn passed(tx: &Transaction, project: &str, wake: &Wake) -> Result<Option<&'static str>, String> {
    let there = |query: &str, id: Option<i64>, word: Option<&str>| match word {
        Some(word) => tx.query_row(query, (id, word), |r| r.get::<_, bool>(0)).map_err(sql),
        None => tx.query_row(query, [id], |r| r.get(0)).map_err(sql),
    };
    if wake.stay.is_some() && !there("SELECT EXISTS (SELECT 1 FROM session_stays WHERE id = ?1 AND ended_at IS NULL)", wake.stay, None)? {
        return Ok(Some("the session closed, or left the project"));
    }
    let data = &wake.data;
    Ok(match wake.kind {
        Kind::Turn => {
            let over = "SELECT EXISTS (SELECT 1 FROM last_turns WHERE conversation = ?1 AND turn = ?2 AND how IS NOT NULL)";
            (!there(over, data["conversation"].as_i64(), data["turn"].as_str())?).then_some("the session went on")
        }
        Kind::Asks => {
            let entered = find::entered(tx, project, data["task"].as_str().unwrap_or_default())?;
            (entered.map(|e| e.event).as_deref() != data["event"].as_str()).then_some("the task waits no more, or anew")
        }
        Kind::Silent => quiet::still(tx, data)?.is_empty().then_some("the subagent went on, or ended"),
        Kind::Remark => (!there("SELECT EXISTS (SELECT 1 FROM boss_remarks WHERE id = ?1)", data["remark"].as_i64(), None)?).then_some("its row went with its 180 days"),
    })
}

/// Of the wakes that wait behind the owner's draft, all that are his word and the ten oldest others stay.
fn behind_a_draft(tx: &Transaction, project: &str, at: i64) -> Result<(), String> {
    for wake in waiting(tx, project)?.iter().filter(|w| !w.kind.owners()).skip(BEHIND_A_DRAFT) {
        end(tx, wake.id, wake.row, "left", "Left out: ten older ones wait behind the owner's draft.", at)?;
    }
    Ok(())
}

/// The wakes left out that the Boss was not told of: how many, and the last of them.
fn left_out(tx: &Transaction, project: &str) -> Result<(i64, i64), String> {
    tx.query_row("SELECT count(*), coalesce(max(id), 0) FROM boss_wakes WHERE project = ?1 AND state = 'left'", [project], |r| Ok((r.get(0)?, r.get(1)?))).map_err(sql)
}

/// The facts of `told` reached `project`'s Boss, `by` a prompt or a brief: these wakes are over, and the ones left out
/// that it said are counted in a row.
pub(super) fn given(tx: &Transaction, project: &str, told: &Told, by: &str, at: i64) -> Result<(), String> {
    for id in &told.wakes {
        let row = tx.query_row("SELECT row FROM boss_wakes WHERE id = ?1 AND project = ?2", (id, project), |r| r.get(0)).optional().map_err(sql)?;
        if let Some(row) = row {
            end(tx, *id, row, "given", by, at)?;
        }
    }
    let counted = tx.execute("UPDATE boss_wakes SET state = 'counted' WHERE project = ?1 AND state = 'left' AND id <= ?2", (project, told.left)).map_err(sql)?;
    if counted > 0 {
        let row = journal::open(tx, project, &New { kind: journal::WAKE, what: "Wakes left out", ..New::default() }, at)?;
        journal::done(tx, row, &format!("{counted} left out behind the owner's draft: the Boss was told how many."), None, at)?;
    }
    Ok(())
}

/// What a text of facts told of: its wakes, and the last of those left out that it counted (0: none).
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct Told {
    pub wakes: Vec<i64>,
    pub left: i64,
}

/// A chapter of `project` begins: what waited longer than 15 minutes is dropped, but the owner's word.
pub(super) fn begins(tx: &Transaction, project: &str, at: i64) -> Result<(), String> {
    for wake in waiting(tx, project)?.iter().filter(|w| !w.kind.owners() && w.at < at - LATEST / crate::dispatcher::scale()) {
        end(tx, wake.id, wake.row, "gone", "Not given: older than 15 minutes when the Boss's conversation began.", at)?;
    }
    Ok(())
}

/// The facts of the wakes that wait as `project`'s chapter reads its brief: they are given once it has (`given`).
pub(super) async fn of_brief(app: &Shared, project: &str) -> Result<Option<Facts>, String> {
    let p = project.to_string();
    let wakes = store(app, move |tx| standing(tx, &p, ops::now())).await?;
    facts::compose(app, project, wakes, facts::OF_A_BRIEF).await
}

/// The wakes whose rows of the journal went with their 180 days go too.
pub(super) fn prune(tx: &Transaction, old: i64) -> Result<usize, String> {
    tx.execute("DELETE FROM boss_wakes WHERE state <> 'waiting' AND at <= ?1", [old]).map_err(sql)
}

#[cfg(test)]
#[path = "tests.rs"]
mod tests;
