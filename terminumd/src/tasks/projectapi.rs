// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Commercial
//! A project's routes from the board (AC-110, AC-139): made, renamed, its folder, the letters of its
//! tasks' IDs (AC-148), its template for agents' tasks (AC-145) and the language its agents write in
//! (terminum-dispatcher.md AC-166).

use std::collections::HashMap;

use axum::extract::{Path, State};
use axum::http::StatusCode;
use axum::response::Response;
use axum::routing::{patch, post};
use axum::{Json, Router};
use rusqlite::Transaction;
use serde_json::{json, Value};

use super::api::{store, text, told, told_projects};
use super::ops::rows;
use super::store::DEFAULT_PROJECT;
use crate::app::Shared;
use crate::http::{off, refuse};

pub fn routes() -> Router<Shared> {
    Router::new()
        .route("/api/task-projects", post(new_project))
        .route("/api/task-projects/{id}", patch(edit_project))
}

/// Each project's letters, its own template and language (none: the default) and Auto-Dispatcher's setting
/// (terminum-dispatcher.md AC-170), by its id.
pub fn settings(tx: &Transaction) -> Result<HashMap<String, Value>, String> {
    let all = rows(tx, "SELECT id, prefix, task_template, language FROM projects", [], |r| Ok((r.get::<_, String>(0)?, json!({"prefix": r.get::<_, Option<String>>(1)?, "template": r.get::<_, Option<String>>(2)?, "language": r.get::<_, Option<String>>(3)?}))))?;
    let mut all: HashMap<String, Value> = all.into_iter().collect();
    let started = super::auto::started_in_day_all(tx, super::ops::now())?;
    for (id, auto) in super::auto::all(tx)? {
        if let Some(p) = all.get_mut(&id) {
            p["auto"] = auto.shown();
            p["auto"]["started_day"] = json!(started.get(&id).copied().unwrap_or(0));
        }
    }
    Ok(all)
}

/// New project on the board: no session yet (AC-110).
async fn new_project(State(app): State<Shared>, Json(body): Json<Value>) -> Response {
    let (name, dir, host) = (text(&body, "name").unwrap_or_default(), text(&body, "dir").unwrap_or_default(), text(&body, "host").filter(|h| !h.is_empty()));
    let a = app.clone();
    let done = off(move || a.projects.lock().create(&name, host, dir)).await;
    told_projects(&app, done.map(|id| json!({"id": id})))
}

/// A project's name, folder and server from its window (AC-139): a server terminumd knows, "" for this machine.
async fn edit_project(State(app): State<Shared>, Path(id): Path<String>, Json(body): Json<Value>) -> Response {
    let (prefix, template, language) = (text(&body, "prefix"), text(&body, "template"), text(&body, "language"));
    if prefix.is_some() || template.is_some() || language.is_some() {
        let p = id.clone();
        let done = store(&app, move |tx| {
            super::ops::check_project(tx, &p)?;
            if let Some(t) = &template {
                super::template::set(tx, &p, t)?;
            }
            if let Some(l) = &language {
                super::closeout::set_language(tx, &p, l)?;
            }
            if let Some(x) = &prefix {
                super::slugs::set_prefix(tx, &p, x)?;
            }
            Ok(())
        }).await;
        if let Err(e) = done {
            return refuse(StatusCode::BAD_REQUEST, e);
        }
        told(&app, "");                                // every card's ID may have changed
        if text(&body, "name").is_none() && text(&body, "dir").is_none() && text(&body, "host").is_none() {
            return told_projects(&app, Ok(json!({"ok": true})));
        }
    }
    if id == DEFAULT_PROJECT {
        return refuse(StatusCode::BAD_REQUEST, "Default is no real project: it has no name or folder to change.");
    }
    let (name, dir) = (text(&body, "name"), text(&body, "dir"));
    let host = text(&body, "host").map(|h| Some(h).filter(|h| !h.is_empty()));
    if let Some(Some(h)) = &host {
        if !crate::hosts::names(&app).contains(h) {
            return refuse(StatusCode::BAD_REQUEST, format!("terminum knows no server {h}: add it to the session list first."));
        }
        let p = id.clone();
        if let Err(e) = store(&app, move |tx| integrating(tx, &p)).await {
            return refuse(StatusCode::BAD_REQUEST, e);
        }
    }
    let a = app.clone();
    let done = off(move || a.projects.lock().edit(&id, name.as_deref(), dir, host)).await;
    told_projects(&app, done.map(|()| json!({"ok": true})))
}


/// Integration runs only on this machine (terminum-integration.md AC-186): a project with it on, or a batch not ended,
/// stays here until it is off and done, or its queue and batches would wait for good.
pub(crate) fn integrating(tx: &Transaction, project: &str) -> Result<(), String> {
    let busy: bool = tx.query_row("SELECT EXISTS (SELECT 1 FROM project_integration WHERE project = ?1 AND is_on = 1)
        OR EXISTS (SELECT 1 FROM integration_batches WHERE project = ?1 AND state NOT IN ('ended', 'given up'))", [project], |r| r.get(0))
        .map_err(super::ops::sql)?;
    if busy {
        return Err("Integration runs on this machine: turn it off in the Integration tab, and let its batch end, before choosing another server.".into());
    }
    Ok(())
}
