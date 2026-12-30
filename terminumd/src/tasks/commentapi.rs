// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Commercial
//! A human's comments on a task, from its window (`terminum-kanban.md` AC-107, `terminum-dispatcher.md` AC-209).

use axum::extract::{Path, State};
use axum::response::Response;
use axum::routing::{patch, post};
use axum::{Json, Router};
use serde_json::{json, Value};

use super::api::{scrub, store, text, told_answer};
use super::store::HUMAN;
use super::{files, ops};
use crate::app::Shared;

pub(super) fn routes() -> Router<Shared> {
    Router::new()
        .route("/api/tasks/{id}/comments", post(add_comment))
        .route("/api/tasks/{id}/comments/{event}", patch(edit_comment).delete(drop_comment))
}

async fn add_comment(State(app): State<Shared>, Path(id): Path<String>, Json(body): Json<Value>) -> Response {
    let (wanted, said, attached) = (id.clone(), text(&body, "text").unwrap_or_default(), crate::config::strings(&body["files"]));
    let done = store(&app, move |tx| {
        let event = ops::comment(tx, HUMAN, &wanted, &said, ops::now())?;
        files::attach(tx, &attached, &wanted, Some(&event))?;
        crate::boss::answers::commented(tx, &ops::key_of(tx, &wanted)?, &said, ops::now())?;
        Ok(json!({"event": event}))
    }).await;
    // its session hears of it on its next prompt or tool call (terminum-dispatcher.md AC-209)
    if let Ok(v) = &done && let Some(event) = v["event"].as_str() {
        super::notify::comment_added(&app, &id, event, None);
        app.boss.soon();                           // it may be a word against its Boss's (terminum-boss.md AC-326)
    }
    told_answer(&app, &id, done)
}

async fn edit_comment(State(app): State<Shared>, Path((id, event)): Path<(String, String)>, Json(body): Json<Value>) -> Response {
    let (wanted, said, changed) = (id.clone(), text(&body, "text").unwrap_or_default(), event.clone());
    let done = store(&app, move |tx| ops::change_comment(tx, HUMAN, &wanted, &event, Some(&said), ops::now())).await;
    // a changed text is a new comment to its session (terminum-dispatcher.md AC-209)
    if done == Ok(true) {
        super::notify::comment_added(&app, &id, &changed, None);
    }
    told_answer(&app, &id, done.map(|_| json!({"ok": true})))
}

async fn drop_comment(State(app): State<Shared>, Path((id, event)): Path<(String, String)>) -> Response {
    let wanted = id.clone();
    let done = store(&app, move |tx| ops::change_comment(tx, HUMAN, &wanted, &event, None, ops::now()).map(|_| json!({"ok": true}))).await;
    if done.is_ok() {
        scrub(&app).await;
    }
    told_answer(&app, &id, done)
}
