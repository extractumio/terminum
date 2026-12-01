// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Commercial
//! AC-238: turn the highest-ranked problems into board tasks. Nothing starts them by itself: Auto-Dispatcher and the
//! Supervisor's own run_task pass them over; a human or the project's manager starts them.

use rusqlite::Transaction;

use crate::roles::supervisor::author;
use crate::tasks::ops::{self, NewTask, sql};

use super::{register::{self, Problem}, task_policy};

fn make(tx: &Transaction, project: &str, p: &Problem, at: i64) -> Result<String, String> {
    let by = author(tx, project)?;
    let exception = p.exception;
    let title = p.title.chars().take(ops::TITLE_MOST).collect();
    let text = super::problem_text::task(tx, project, p)?;
    let task = ops::create(tx, &by, NewTask { title, kind: Some("Bug".into()), text, project: Some(project.into()),
        severity: Some(if exception { "P0" } else { "P1" }.into()), owner: Some(by.clone()), ..NewTask::default() }, at)?;
    tx.execute("INSERT INTO supervisor_task_marks (task, project, estimate, exception) VALUES (?1, ?2, 0, ?3)",
        (&task.key, project, exception)).map_err(sql)?;
    register::follow_up(tx, p, &task, &by, at)?;
    if let Some(s) = super::action_tasks::problem_signal(tx, project, p.id)? {
        let cause: Option<String> = tx.query_row("SELECT source_round FROM supervisor_problems WHERE id = ?1",
            [p.id], |r| r.get(0)).map_err(sql)?;
        super::outcomes::record(tx, &s, super::outcomes::Kind::Fix, &task.key, &task.key, cause.as_deref().unwrap_or(""), at)?;
    }
    task_policy::propose(tx, project, p.id, &task, None, at)?;
    Ok(task.id)
}

/// Moves the register on, and makes a task for each problem that needs a fix (Advisor level and above).
pub(super) fn advance(tx: &Transaction, project: &str, at: i64) -> Result<Vec<String>, String> {
    register::advance(tx, project, at)?;
    task_policy::record_recent(tx, project, at)?;
    if !register::advisor_enabled(tx, project)? { return Ok(Vec::new()); }
    register::needing_fixes(tx, project, at)?.iter().map(|p| make(tx, project, p, at)).collect()
}
