// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Commercial
//! The project window's Boss tab and the seat's menu (`terminum-boss.md` AC-318): only a signed-in page turns a Boss
//! on or off, answers whether a landing reaches production, or restarts the seat. No tool does.

use axum::extract::{Path, State};
use axum::response::Response;
use axum::routing::{get, post};
use axum::{Json, Router};
use rusqlite::Transaction;
use serde_json::{json, Value};

use super::seat::{self, Change};
use crate::app::Shared;
use crate::tasks::agents;
use crate::tasks::api::{answer, store};

pub fn routes() -> Router<Shared> {
    Router::new()
        .route("/api/task-projects/{id}/boss", get(shown).put(set))
        .route("/api/task-projects/{id}/boss/restart", post(restart))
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

/// A field left out stays; `production`: true, false or null, not answered.
fn change_of(body: &Value) -> Result<Change, String> {
    let given = body.as_object().ok_or("The Boss tab's fields: on, production, agent.")?;
    Ok(Change {
        production: match given.get("production") {
            None => None,
            Some(Value::Null) => Some(None),
            Some(v) => Some(Some(v.as_bool().ok_or("production: true, false or null.")?)),
        },
        agent: match given.get("agent") { None | Some(Value::Null) => None, Some(v) => Some(v.as_str().ok_or("agent: a pool agent's id.")?.to_string()) },
        on: match given.get("on") { None | Some(Value::Null) => None, Some(v) => Some(v.as_bool().ok_or("on: true or false.")?) },
    })
}

async fn set(State(app): State<Shared>, Path(project): Path<String>, Json(body): Json<Value>) -> Response {
    let change = match change_of(&body) {
        Ok(change) => change,
        Err(why) => return answer::<Value>(Err(why)),
    };
    pressed(&app, project, move |tx, p| seat::change(tx, p, &change)).await
}

async fn restart(State(app): State<Shared>, Path(project): Path<String>) -> Response {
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
