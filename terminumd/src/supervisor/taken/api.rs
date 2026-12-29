// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Commercial
//! AC-240: the signed-in owner's readings of what was decided without them, and their presses on it.

use axum::{Json, Router, extract::{Path, Query, State}, response::Response, routing::{get, post}};
use serde::Deserialize;
use serde_json::json;

use crate::{app::Shared, http::off, supervisor::SCHEMA, tasks::{api::{answer, store, told}, notify, ops::{check_project, now}}};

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
pub(super) struct Press { pub key: String }

pub(super) async fn press(State(app): State<Shared>, Path((project, id)): Path<(String, i64)>, Json(input): Json<Press>) -> Response {
    let done = store(&app, move |tx| {
        check_project(tx, &project)?;
        super::press(tx, &project, id, &input.key, now())
    }).await;
    answer(done.map(|done| {
        if let Some(task) = done.as_ref().and_then(|done| done.task.as_ref()) {
            if let Some(event) = done.as_ref().and_then(|done| done.comment.as_deref()) { notify::comment_added(&app, &task.id, event, None); }
            told(&app, &task.id);
        }
        app.supervisor.wake();
        json!({"ok": true})
    }))
}
