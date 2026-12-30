// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Commercial
//! The owner's purge of a project's journal (`terminum-boss.md` AC-321). The routes of a signed-in page alone reach it: it
//! is no tool of any role, and no call of terminumd's socket. The page asks what would go (`Weighed`), and what the owner
//! confirms is that, or nothing. What something still depends on stays (`STAYS`); the purge is a row that no purge takes.

use std::collections::HashSet;
use std::hash::{DefaultHasher, Hash, Hasher};

use axum::extract::{Path, State};
use axum::response::Response;
use axum::routing::get;
use axum::{Json, Router};
use rusqlite::Transaction;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

use super::journal;
use crate::app::Shared;
use crate::tasks::api::{answer, scrub, snapshot, store};
use crate::tasks::cron::stamp;
use crate::tasks::ops;

/// The rows of the journal `j` that a purge leaves: an earlier purge; one whose end is still to come, a wake that waits among
/// them (a project deleted has none to come); the owner's presses, which say when the Boss was on (AC-329), and the project's
/// name; a call the owner confirmed, whose card says how it ended (AC-333); and an answer in the owner's place, which he may
/// reverse (AC-326), given, or in a kept text or a run that waits. What a new table keeps by a row's ID joins here.
const STAYS: &str = "(j.kind = 'purge' OR (j.outcome IS NULL AND EXISTS (SELECT 1 FROM projects p WHERE p.id = j.project))
    OR (j.kind = 'seat' AND j.what IN ('Turned on', 'Turned off', 'Project deleted'))
    OR EXISTS (SELECT 1 FROM boss_cards c WHERE c.row = j.id)
    OR EXISTS (SELECT 1 FROM boss_answers a WHERE a.row = j.id)
    OR j.id IN (SELECT CASE WHEN json_valid(t.answer) THEN json_extract(t.answer, '$.row') END AS row FROM boss_texts t WHERE row IS NOT NULL)
    OR j.id IN (SELECT CASE WHEN json_valid(w.body) THEN json_extract(w.body, '$.by_rule.row') END AS row FROM run_waits w WHERE row IS NOT NULL))";

pub(super) fn routes() -> Router<Shared> {
    Router::new().route("/api/task-projects/{id}/boss/journal/purge", get(shown).post(pressed))
}

/// What a purge up to the row `last` would do.
#[derive(Debug, PartialEq, Serialize)]
struct Weighed {
    last: i64,
    /// how many rows go, and when the newest of them was made
    rows: usize,
    until: Option<i64>,
    /// how many up to `last` stay
    stay: usize,
    /// the very rows and remarks that go, as one word: as many others are not what the owner was asked about
    which: String,
    #[serde(skip)]
    ids: Vec<i64>,
}

/// What the owner confirms: the rows he was told of.
#[derive(Deserialize)]
struct Confirmed {
    last: i64,
    which: String,
}

/// `project`'s journal up to its row `last`; none: up to its newest. A look stays with an act of it that stays, which says so.
fn weigh(tx: &Transaction, project: &str, last: Option<i64>) -> Result<Weighed, String> {
    let rows = ops::rows(tx, &format!("SELECT j.id, j.at, j.look, {STAYS} FROM boss_journal j WHERE j.project = ?1 AND j.id <= ?2 ORDER BY j.id"), (project, last.unwrap_or(i64::MAX)),
        |r| Ok((r.get::<_, i64>(0)?, r.get::<_, i64>(1)?, r.get::<_, Option<i64>>(2)?, r.get::<_, bool>(3)?)))?;
    let looks: HashSet<i64> = rows.iter().filter(|(.., stays)| *stays).filter_map(|(_, _, look, _)| *look).collect();
    let go = || rows.iter().filter(|(id, .., stays)| !stays && !looks.contains(id));
    let ids: Vec<i64> = go().map(|(id, ..)| *id).collect();
    let going: HashSet<i64> = ids.iter().copied().collect();
    let remarks = ops::rows(tx, "SELECT r.id, r.row FROM boss_remarks r JOIN boss_journal j ON j.id = r.row WHERE j.project = ?1 ORDER BY r.id", [project], |r| Ok((r.get::<_, i64>(0)?, r.get::<_, i64>(1)?)))?;
    let mut which = DefaultHasher::new();
    (&ids, remarks.iter().filter(|(_, row)| going.contains(row)).collect::<Vec<_>>()).hash(&mut which);
    Ok(Weighed { last: last.or(rows.last().map(|(id, ..)| *id)).unwrap_or(0), rows: ids.len(), until: go().map(|(_, at, ..)| *at).max(), stay: rows.len() - ids.len(), which: format!("{:x}", which.finish()), ids })
}

/// The purge at `now`, whole or not at all: the rows the owner confirmed, with what hangs on them.
fn purge(tx: &Transaction, project: &str, said: &Confirmed, now: i64) -> Result<Weighed, String> {
    let goes = weigh(tx, project, Some(said.last))?;
    if goes.which != said.which {
        return Err("The journal changed since you were asked. Nothing was purged.".into());
    }
    let Some(until) = goes.until else { return Err("No row of this journal can go.".into()) };
    let row = journal::purging(tx, project, now)?;
    journal::drop_rows(tx, &goes.ids)?;
    journal::done(tx, row, &format!("Rows purged: {}, the newest of {}. Rows that stayed: {}.", goes.rows, stamp(until), goes.stay), None, now)?;
    Ok(goes)
}

async fn shown(State(app): State<Shared>, Path(project): Path<String>) -> Response {
    answer(snapshot(&app, move |tx| Ok(json!(weigh(tx, &project, None)?))).await)
}

async fn pressed(State(app): State<Shared>, Path(project): Path<String>, Json(said): Json<Confirmed>) -> Response {
    let p = project.clone();
    let done = store(&app, move |tx| purge(tx, &p, &said, ops::now())).await;
    if let Ok(gone) = &done {
        tracing::info!(event = "boss.purge", project, rows = gone.rows, stay = gone.stay);
        scrub(&app).await;
    }
    answer(done.map(|gone| json!(gone)))
}

/// The projects deleted since whose rows are still kept, the last one first: each its ID, its name where a row tells it, and
/// when its newest row was made.
pub(super) fn deleted(tx: &Transaction) -> Result<Vec<Value>, String> {
    let gone: Vec<(String, i64)> = ops::rows(tx, "SELECT g.project, (SELECT l.at FROM boss_journal l WHERE l.project = g.project ORDER BY l.id DESC LIMIT 1) AS newest
        FROM (SELECT DISTINCT project FROM boss_journal) g WHERE g.project NOT IN (SELECT id FROM projects) ORDER BY newest DESC", [], |r| Ok((r.get(0)?, r.get(1)?)))?;
    gone.iter().map(|(id, at)| Ok(json!({"id": id, "name": journal::last_name(tx, id)?, "at": at}))).collect()
}

#[cfg(test)]
#[path = "purge_tests.rs"]
mod tests;
