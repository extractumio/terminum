// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Commercial
//! AC-253: owner controls for reverting a change and making a shadow detector live.

use axum::{Router, Json, extract::{Path, State}, response::Response, routing::post};
use serde::Deserialize;

use crate::{app::Shared, tasks::{api::{answer, store}, ops::{check_project, now}}};

use super::{config_changes, config_live};

pub(super) fn routes() -> Router<Shared> {
    Router::new()
        .route("/api/task-projects/{project}/supervisor/config/{change}/revert", post(revert))
        .route("/api/task-projects/{project}/supervisor/detectors/{detector}/live", post(make_live))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Press {}

/// The owner's press on `project`: `action` answers the configuration change it recorded or reverted.
async fn apply(app: Shared, project: String,
    action: impl FnOnce(&rusqlite::Transaction, &str, i64) -> Result<i64, String> + Send + 'static,
) -> Response {
    let result = store(&app, move |tx| {
        check_project(tx, &project)?;
        Ok(serde_json::json!({"change": action(tx, &project, now())?}))
    }).await;
    if result.is_ok() { app.supervisor.wake(); }
    answer(result)
}

async fn revert(State(app): State<Shared>, Path((project, id)): Path<(String, i64)>, Json(_): Json<Press>) -> Response {
    apply(app, project, move |tx, project, at| config_changes::revert(tx, project, id, at).map(|()| id)).await
}

async fn make_live(State(app): State<Shared>, Path((project, detector)): Path<(String, String)>, Json(_): Json<Press>) -> Response {
    apply(app, project, move |tx, project, at| config_live::make_live(tx, project, &detector, at)).await
}
