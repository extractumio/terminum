// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Commercial
//! The owner's purge of a project's journal (`terminum-boss.md` AC-321). The routes of a signed-in page alone reach it: it
//! is no tool of any role, and no call of terminumd's socket. The page asks what would go (`Weighed`), and what the owner
//! confirms is that, or nothing. What something still depends on stays (`STAYS`); the purge is a row that no purge takes.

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
use crate::tasks::ops::{self, sql};

/// The rows of the journal `j` that a purge leaves: an earlier purge; one whose end is still to come, a wake that waits among
/// them (a project deleted has none to come); the owner's presses, which say when the Boss was on (AC-329), and the project's
/// name; and an answer in the owner's place, which he may reverse (AC-326), given, or in a kept text or a run that waits.
/// What a new table keeps by a row's ID joins here.
const STAYS: &str = "(j.kind = 'purge' OR (j.outcome IS NULL AND EXISTS (SELECT 1 FROM projects p WHERE p.id = j.project))
    OR (j.kind = 'seat' AND j.what IN ('Turned on', 'Turned off', 'Project deleted'))
    OR EXISTS (SELECT 1 FROM boss_answers a WHERE a.row = j.id)
    OR EXISTS (SELECT 1 FROM boss_texts t WHERE CASE WHEN json_valid(t.answer) THEN json_extract(t.answer, '$.row') END = j.id)
    OR EXISTS (SELECT 1 FROM run_waits w WHERE CASE WHEN json_valid(w.body) THEN json_extract(w.body, '$.by_rule.row') END = j.id))";

pub(super) fn routes() -> Router<Shared> {
    Router::new().route("/api/task-projects/{id}/boss/journal/purge", get(shown).post(pressed))
}

/// What a purge up to the row `last` would do.
#[derive(Debug, PartialEq, Serialize)]
struct Weighed {
    last: i64,
    /// how many rows go, and when the newest of them was made
    rows: i64,
    until: Option<i64>,
    /// how many up to `last` stay
    stay: i64,
}

/// What the owner confirms: the rows he was told of.
#[derive(Clone, Copy, Deserialize)]
struct Confirmed {
    last: i64,
    rows: i64,
}

/// `project`'s journal up to its row `last`; none: up to its newest.
fn weigh(tx: &Transaction, project: &str, last: Option<i64>) -> Result<Weighed, String> {
    tx.query_row(&format!("SELECT coalesce(?2, max(id), 0), count(*) FILTER (WHERE goes), max(at) FILTER (WHERE goes), count(*) FILTER (WHERE NOT goes)
        FROM (SELECT j.id, j.at, NOT {STAYS} AS goes FROM boss_journal j WHERE j.project = ?1 AND j.id <= coalesce(?2, {}))", i64::MAX), (project, last),
        |r| Ok(Weighed { last: r.get(0)?, rows: r.get(1)?, until: r.get(2)?, stay: r.get(3)? })).map_err(sql)
}

/// The purge at `now`, whole or not at all: the rows the owner confirmed, with their remarks and what a look and a told wake
/// kept beside theirs. That an event was told of stays, so none wakes the Boss twice.
fn purge(tx: &Transaction, project: &str, said: Confirmed, now: i64) -> Result<Weighed, String> {
    let goes = weigh(tx, project, Some(said.last))?;
    if goes.rows != said.rows {
        return Err("The journal changed since you were asked. Nothing was purged.".into());
    }
    let Some(until) = goes.until else { return Err("No row of this journal can go.".into()) };
    let row = journal::purging(tx, project, now)?;
    let ids: Vec<i64> = ops::rows(tx, &format!("SELECT j.id FROM boss_journal j WHERE j.project = ?1 AND j.id <= ?2 AND NOT {STAYS}"), (project, said.last), |r| r.get(0))?;
    let ids = json!(ids).to_string();
    for step in ["DELETE FROM boss_remarks WHERE row", "DELETE FROM boss_looks WHERE row", "UPDATE boss_wakes SET data = '{}' WHERE state <> 'waiting' AND row", "DELETE FROM boss_journal WHERE id"] {
        tx.execute(&format!("{step} IN (SELECT value FROM json_each(?1))"), [&ids]).map_err(sql)?;
    }
    journal::done(tx, row, &format!("Rows purged: {}, the newest of {}. Rows that stayed: {}.", goes.rows, stamp(until), goes.stay), None, now)?;
    Ok(goes)
}

async fn shown(State(app): State<Shared>, Path(project): Path<String>) -> Response {
    answer(snapshot(&app, move |tx| Ok(json!(weigh(tx, &project, None)?))).await)
}

async fn pressed(State(app): State<Shared>, Path(project): Path<String>, Json(said): Json<Confirmed>) -> Response {
    let p = project.clone();
    let done = store(&app, move |tx| purge(tx, &p, said, ops::now())).await;
    if let Ok(gone) = &done {
        tracing::info!(event = "boss.purge", project, rows = gone.rows, stay = gone.stay);
        scrub(&app).await;
    }
    answer(done.map(|gone| json!(gone)))
}

/// The projects deleted since whose rows are still kept, the last one first: each its ID, its name where a row tells it, and
/// when its newest row was made.
pub(super) fn deleted(tx: &Transaction) -> Result<Vec<Value>, String> {
    ops::rows(tx, "SELECT g.project, (SELECT n.result FROM boss_journal n WHERE n.project = g.project AND n.kind = 'seat' AND n.what = 'Project deleted' ORDER BY n.id DESC LIMIT 1),
            (SELECT l.at FROM boss_journal l WHERE l.project = g.project ORDER BY l.id DESC LIMIT 1) AS newest
        FROM (SELECT DISTINCT project FROM boss_journal) g WHERE g.project NOT IN (SELECT id FROM projects) ORDER BY newest DESC", [],
        |r| Ok(json!({"id": r.get::<_, String>(0)?, "name": r.get::<_, Option<String>>(1)?, "at": r.get::<_, i64>(2)?})))
}

#[cfg(test)]
#[path = "purge_tests.rs"]
mod tests;
