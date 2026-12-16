// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Commercial
//! Project CI/CD (terminum-kanban.md AC-306). The page's routes only.
use axum::extract::{Path, Query, State};
use axum::response::Response;
use axum::routing::{get, post};
use axum::{Json, Router};
use rusqlite::{OptionalExtension, Transaction};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use super::api::{answer, snapshot, store};
use super::ops::{check_project, sql};
use crate::app::Shared;

mod provider;
mod actions;
#[cfg(test)]
mod tests;

pub fn routes() -> Router<Shared> {
    Router::new()
        .route("/api/task-projects/{id}/ci", get(view).put(connect))
        .route("/api/task-projects/{id}/ci/jobs/{run}", get(jobs))
        .route("/api/task-projects/{id}/ci/action", post(act))
}

#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
struct Repo {
    provider: String,
    path: String,
}

impl Repo {
    fn github(&self) -> bool {
        self.provider == "github"
    }

    fn validate(&self) -> Result<(), String> {
        let parts = self.path.split('/').count();
        let valid = match self.provider.as_str() {
            "github" => parts == 2,
            "gitlab" => parts >= 2,
            _ => false,
        };
        if !valid || self.path.len() > 255 || self.path.split('/').any(|p| {
            p.is_empty() || p.starts_with('-') || p.ends_with('.') ||
                !p.bytes().all(|b| b.is_ascii_alphanumeric() || b"-_.".contains(&b))
        }) {
            return Err("Use owner/repository on GitHub or group/project on GitLab, without a URL.".into());
        }
        Ok(())
    }
}

fn linked(tx: &Transaction, project: &str) -> Result<Option<Repo>, String> {
    check_project(tx, project)?;
    let repo = tx.query_row("SELECT provider, path FROM project_ci WHERE project = ?1", [project],
        |r| Ok(Repo { provider: r.get(0)?, path: r.get(1)? })).optional().map_err(sql)?;
    if let Some(r) = &repo {
        r.validate()?;
    }
    Ok(repo)
}

const CHANGED: &str = "The CI/CD connection changed. Refresh and check the repository.";

#[derive(Deserialize)]
struct Change {
    previous: Option<Repo>,
    repo: Option<Repo>,
}

fn save(tx: &Transaction, project: &str, change: Change) -> Result<(), String> {
    if linked(tx, project)? != change.previous {
        return Err(CHANGED.into());
    }
    if let Some(r) = change.repo {
        r.validate()?;
        tx.execute("INSERT INTO project_ci (project, provider, path) VALUES (?1, ?2, ?3)
            ON CONFLICT(project) DO UPDATE SET provider = ?2, path = ?3", (project, r.provider, r.path)).map_err(sql)?;
    } else {
        tx.execute("DELETE FROM project_ci WHERE project = ?1", [project]).map_err(sql)?;
    }
    Ok(())
}

async fn connect(State(app): State<Shared>, Path(id): Path<String>, Json(change): Json<Change>) -> Response {
    let result = async {
        if let Some(repo) = &change.repo {
            repo.validate()?;
            check_link(&app, &id, change.previous.clone()).await?;
            repo.verify().await?;
        }
        store(&app, move |tx| save(tx, &id, change)).await
    }.await;
    answer(result.map(|()| json!({"ok":true})))
}

async fn check_link(app: &Shared, id: &str, expected: Option<Repo>) -> Result<(), String> {
    let project = id.to_owned();
    if snapshot(app, move |tx| linked(tx, &project)).await? != expected {
        return Err(CHANGED.into());
    }
    Ok(())
}

async fn view(State(app): State<Shared>, Path(id): Path<String>) -> Response {
    let result = match snapshot(&app, move |tx| linked(tx, &id)).await {
        Ok(Some(repo)) => Ok(repo.overview().await),
        Ok(None) => Ok(json!({"repo":null})),
        Err(e) => Err(e),
    };
    answer(result)
}

async fn jobs(State(app): State<Shared>, Path((id, run)): Path<(String, u64)>, Query(repo): Query<Repo>) -> Response {
    answer(async {
        check_link(&app, &id, Some(repo.clone())).await?;
        repo.jobs(run).await
    }.await)
}

async fn act(State(app): State<Shared>, Path(id): Path<String>, Json(action): Json<actions::Action>) -> Response {
    answer(async {
        let current = || check_link(&app, &id, Some(action.repo.clone()));
        current().await?;
        let write = action.prepare().await?;
        current().await?;
        write.send(&action.repo).await?;
        Ok::<Value, String>(json!({"ok":true}))
    }.await)
}
