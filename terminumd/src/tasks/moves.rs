// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Commercial
//! A task's move to another project with its session (AC-113): the session follows, else the
//! task goes back, so the two stores never disagree (D02).

use rusqlite::{OptionalExtension, Transaction};

use super::api::store;
use super::ops::{self, check_project, get, key_of, link, log, project_place, rows, sql, user_name, Task};
use super::store::{DEFAULT_PROJECT, HUMAN};
use crate::app::Shared;
use crate::http::off;

/// Its session could not follow `task` (`why`): the task goes back to project `was`, and what
/// the answer says.
pub(super) async fn move_back(app: &Shared, task: Task, was: String, why: String) -> (Task, Option<String>) {
    let id = task.id.clone();
    let back = store(app, move |tx| {
        change_project(tx, HUMAN, &id, &was, Some("move"), ops::now())?;
        get(tx, &id)
    }).await;
    match back {
        Ok(t) => {
            let note = format!("Its session could not move ({why}): {} stays in its project.", t.id);
            (t, Some(note))
        }
        Err(e) => (task, Some(format!("The task moved, its session did not: {why}; moving the task back failed: {e}"))),
    }
}

/// A session goes where its task went, Default meaning no project (AC-113).
pub(super) async fn follow_session(app: &Shared, session: String, project: String) -> Result<(), String> {
    let a = app.clone();
    let joined = off(move || {
        let mut ps = a.projects.lock();
        if project == DEFAULT_PROJECT { ps.remove(&session) } else { ps.add_to(&session, &project, None) }
    }).await;
    crate::page::projects::tell(app);
    joined
}

/// What became of a move to another project.
#[derive(Debug, PartialEq)]
pub enum ProjectMove {
    Done,
    /// the task moved, and this session goes where it went
    SessionFollows(String),
    /// it has a session: nothing moved until the human says what becomes of that
    Ask,
}

/// A human moves a task to `project` (AC-113): a session goes with it (`choice` "move") unless it
/// holds another open task, or is unlinked (any other choice); with no choice, that is asked first.
pub fn change_project(tx: &Transaction, author: &str, id: &str, project: &str, choice: Option<&str>, at: i64) -> Result<ProjectMove, String> {
    let task = get(tx, id)?;
    if task.project == project {
        return Ok(ProjectMove::Done);
    }
    let Some(session) = task.session else {
        set_project(tx, author, id, project, at)?;
        return Ok(ProjectMove::Done);
    };
    match choice {
        None => Ok(ProjectMove::Ask),
        Some("move") => {
            crate::boss::seat::may_leave(tx, &session)?;
            let other: Option<String> = tx.query_row("SELECT slug FROM tasks WHERE session_key = ?1 AND id <> ?2 AND status <> 'DONE' AND archived_at IS NULL", (&session, &task.key), |r| r.get(0))
                .optional().map_err(sql)?;
            if let Some(other) = other {
                return Err(format!("This session also holds {other}: unlink it, or move {other} first."));
            }
            set_project(tx, author, id, project, at)?;
            Ok(ProjectMove::SessionFollows(session))
        }
        Some(_) => {
            link(tx, author, id, None, at)?;
            set_project(tx, author, id, project, at)?;
            Ok(ProjectMove::Done)
        }
    }
}

/// Another project, its subtasks with it, in one transaction (AC-112).
pub(super) fn set_project(tx: &Transaction, author: &str, id: &str, project: &str, at: i64) -> Result<(), String> {
    check_project(tx, project)?;
    let key = key_of(tx, id)?;
    let who = user_name(tx, author)?;
    let (name, _, _) = project_place(tx, project)?;
    let kids: Vec<String> = rows(tx, "SELECT id FROM tasks WHERE parent = ?1", [&key], |r| r.get(0))?;
    let held: Option<String> = tx.query_row("SELECT slug FROM tasks WHERE parent = ?1 AND session_key IS NOT NULL", [&key], |r| r.get(0)).optional().map_err(sql)?;
    if let Some(kid) = held {
        return Err(format!("{kid} has a session of its own: unlink it first."));
    }
    for k in std::iter::once(&key).chain(kids.iter()) {
        // the agent a human chose for it is its old project's (terminum-dispatcher.md AC-137): none is named now
        tx.execute("UPDATE tasks SET project = ?1, agent = NULL, updated_at = ?2 WHERE id = ?3", (project, at, k)).map_err(sql)?;
        // it takes the project's next ID; the one it had still finds it (AC-148)
        let slug = super::slugs::assign(tx, k, project, "")?;
        log(tx, k, author, "project", &format!("{who} moved it to {name}, as {slug}"), None, at)?;
        super::attrs::moved(tx, author, k, at)?;
    }
    Ok(())
}
