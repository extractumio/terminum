// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Commercial
//! The project window's Boss tab and the seat's menu (`terminum-boss.md` AC-318): only a signed-in page turns a Boss
//! on or off, answers whether a landing reaches production, or restarts the seat. No tool does. And the Boss panel's
//! Decisions (AC-321): the journal read, a remark kept with a row, an answer marked Wrong (AC-326), the purge (purge.rs);
//! no other route deletes a row, and none changes one. And the texts kept for sessions (AC-322), each with its Cancel, and
//! the processes they left running (AC-332), each mark with its Remove; and Measure (AC-329).

use axum::extract::{Path, Query, State};
use axum::response::Response;
use axum::routing::{delete, get, post};
use axum::{Json, Router};
use rusqlite::Transaction;
use serde::Deserialize;
use serde_json::{json, Value};

use super::journal::{self, Show};
use super::{expected, kept};
use super::seat::{self, Change};
use crate::app::Shared;
use crate::tasks::agents;
use crate::tasks::api::{answer, snapshot, store};

pub fn routes() -> Router<Shared> {
    Router::new()
        .route("/api/task-projects/{id}/boss", get(shown).put(set))
        .route("/api/task-projects/{id}/boss/restart", post(restart))
        .route("/api/task-projects/{id}/boss/texts/{text}", delete(cancel))
        .route("/api/task-projects/{id}/boss/marks/{mark}", delete(unmark))
        .route("/api/task-projects/{id}/boss/journal", get(rows))
        .route("/api/task-projects/{id}/boss/journal/{row}/remarks", post(remark))
        .route("/api/task-projects/{id}/boss/journal/{row}/wrong", post(wrong))
        .route("/api/task-projects/{id}/boss/measure", get(measured))
        .merge(super::cards::routes())
        .merge(super::constitution::routes())
        .merge(super::purge::routes())
}

/// The tab's answer: the seat, the pool's agents with those that can hold it, and its past chapters.
fn view(tx: &Transaction, project: &str) -> Result<Value, String> {
    crate::tasks::ops::check_project(tx, project)?;
    let seat = seat::of(tx, project)?;
    let agent = seat::agent_of(tx, project, seat.as_ref().and_then(|s| s.agent.as_deref()))?;
    let pool: Vec<Value> = agents::of_project(tx, project)?.iter().map(|a| json!({"id": a.id, "name": a.name, "fits": seat::fits(a)})).collect();
    Ok(json!({
        "on": seat.as_ref().is_some_and(|s| s.state == seat::State::On),
        "production": seat.as_ref().and_then(|s| s.production),
        "integration": crate::tasks::integration::read(tx, project)?.on,
        "agent": agent.map(|a| a.id), "agents": pool,
        "refused": seat::refused(tx, project).err(),
        "chapters": seat::chapters(tx, project)?,
    }))
}

async fn shown(State(app): State<Shared>, Path(project): Path<String>) -> Response {
    answer(with_row(&app, &project, store(&app, { let p = project.clone(); move |tx| view(tx, &p) }).await))
}

/// The seat's row beside the tab's answer.
fn with_row(app: &Shared, project: &str, view: Result<Value, String>) -> Result<Value, String> {
    view.map(|mut v| { v["row"] = json!(app.boss.row(project)); v })
}

async fn set(State(app): State<Shared>, Path(project): Path<String>, Json(change): Json<Change>) -> Response {
    // nothing terminumd is typing goes on past the press
    let _still = if change.on == Some(false) { Some(super::typing::still(&app).await) } else { None };
    pressed(&app, project, move |tx, p| seat::change(tx, p, &change)).await
}

pub(super) async fn restart(State(app): State<Shared>, Path(project): Path<String>) -> Response {
    let _still = super::typing::still(&app).await;
    pressed(&app, project, seat::restart).await
}

/// A press, kept with the answer it makes in one transaction; the rows hear of it and the beat acts on it.
async fn pressed(app: &Shared, project: String, press: impl FnOnce(&Transaction, &str) -> Result<(), String> + Send + 'static) -> Response {
    let p = project.clone();
    let done = store(app, move |tx| { press(tx, &p)?; view(tx, &p) }).await;
    if done.is_ok() {
        let _ = super::read(app).await;
        app.boss.soon();
    }
    answer(with_row(app, &project, done))
}

#[derive(Deserialize)]
struct Asked {
    #[serde(default)]
    show: Show,
    /// the last row the page has
    before: Option<i64>,
}

/// The owner's Cancel of a text kept for a session (AC-322).
async fn cancel(State(app): State<Shared>, Path((project, text)): Path<(String, i64)>) -> Response {
    let done = store(&app, move |tx| kept::cancel(tx, &project, text)).await;
    let _ = super::read(&app).await;
    answer(done.map(|()| json!({"cancelled": text})))
}

/// The owner's Remove of a mark of an expected process (AC-332).
async fn unmark(State(app): State<Shared>, Path((project, mark)): Path<(String, i64)>) -> Response {
    let done = store(&app, move |tx| expected::removed(tx, &project, mark)).await;
    answer(done.map(|()| json!({"removed": mark})))
}

/// A page of the journal, the texts kept now and the processes expected, whatever the seat's state, which it says too; a project deleted since has
/// its rows still, and `deleted` names every such one.
async fn rows(State(app): State<Shared>, Path(project): Path<String>, Query(asked): Query<Asked>) -> Response {
    let (p, found) = (project.clone(), app.tasks.journal_found());
    let read = snapshot(&app, move |tx| {
        let (rows, more) = journal::page(tx, &p, asked.show, asked.before, found)?;
        let (name, gone) = named(tx, &p)?;
        Ok(json!({"name": name, "gone": gone, "rows": rows, "more": more, "kept": kept::list(tx, &p)?, "expected": expected::list(tx, &p)?, "deleted": super::purge::deleted(tx)?}))
    }).await;
    answer(with_row(&app, &project, read))
}

/// What the Boss is judged by (AC-329).
async fn measured(State(app): State<Shared>, Path(project): Path<String>) -> Response {
    let p = project.clone();
    let read = snapshot(&app, move |tx| {
        let mut told = super::measure::numbers(tx, &p, crate::tasks::ops::now())?;
        let (name, gone) = named(tx, &p)?;
        (told["name"], told["gone"]) = (json!(name), json!(gone));
        Ok(told)
    }).await;
    answer(with_row(&app, &project, read))
}

/// The name of `project` and whether it is deleted; then the name its journal kept, if it did.
fn named(tx: &Transaction, project: &str) -> Result<(Option<String>, bool), String> {
    Ok(match crate::tasks::ops::project_place(tx, project) {
        Ok((name, ..)) => (Some(name), false),
        Err(_) => (journal::last_name(tx, project)?, true),
    })
}

/// The owner marks the Boss's answer of a row Wrong (AC-326).
async fn wrong(State(app): State<Shared>, Path((project, row)): Path<(String, i64)>) -> Response {
    let done = store(&app, move |tx| super::answers::wrong(tx, &project, row, crate::tasks::ops::now())).await;
    let _ = super::read(&app).await;
    app.boss.soon();
    answer(done.map(|()| json!({"reversed": row})))
}

#[derive(Deserialize)]
struct Remark {
    text: String,
}

async fn remark(State(app): State<Shared>, Path((project, row)): Path<(String, i64)>, Json(said): Json<Remark>) -> Response {
    let kept = store(&app, move |tx| journal::remark(tx, &project, row, &said.text, crate::tasks::ops::now())).await;
    app.boss.soon();                               // the Boss hears of it now
    answer(kept)
}
