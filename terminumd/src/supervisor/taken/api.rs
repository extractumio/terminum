// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Commercial
//! AC-240: the signed-in owner's readings of what was decided without them, and their presses on it.

use axum::{Json, Router, extract::{Path, Query, State}, response::Response, routing::{get, post}};
use serde::Deserialize;
use serde_json::json;

use crate::{app::Shared, http::off, supervisor::SCHEMA, tasks::{api::{answer, store, told}, choices, ops::{check_project, now}}};

pub(in crate::supervisor) fn routes() -> Router<Shared> {
    Router::new()
        .route("/api/task-projects/{project}/supervisor/decided", get(more))
        .route("/api/task-projects/{project}/supervisor/decided/{id}", post(press))
}

#[derive(Deserialize)]
pub(super) struct Before { pub before: i64 }

pub(super) async fn more(State(app): State<Shared>, Path(project): Path<String>, Query(from): Query<Before>) -> Response {
    answer(off(move || app.tasks.snapshot(SCHEMA, |tx| {
        check_project(tx, &project)?;
        super::page(tx, &project, Some(from.before), now())
    })).await)
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Press {
    pub key: String,
    /// What the page said the key does next.
    pub next: String,
}

pub(super) async fn press(State(app): State<Shared>, Path((project, id)): Path<(String, i64)>, Json(input): Json<Press>) -> Response {
    let done = store(&app, move |tx| {
        check_project(tx, &project)?;
        super::press(tx, &project, id, &input.key, &input.next, now())
    }).await;
    answer(done.map(|done| {
        match done.map(|done| (done.task, done.comment)) {
            Some((Some(task), Some(event))) => choices::announce(&app, &task.id, &event),
            Some((Some(task), None)) => { told(&app, &task.id); app.supervisor.wake(); }
            _ => app.supervisor.wake(),
        }
        json!({"ok": true})
    }))
}
